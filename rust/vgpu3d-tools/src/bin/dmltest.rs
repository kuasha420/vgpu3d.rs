//! Rust port of `src/umd/dmltest/dmltest.cpp` — DirectML smoke test: creates a
//! D3D12 device, a DirectML device on it, runs one element-wise add of two
//! float tensors and checks the result.

use core::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::null_mut;

use windows::core::{Interface, PCSTR};
use windows::Win32::AI::MachineLearning::DirectML::{
    DML_BINDING_DESC, DML_BINDING_TABLE_DESC, DML_BINDING_TYPE_BUFFER, DML_BUFFER_BINDING,
    DML_BUFFER_TENSOR_DESC, DML_ELEMENT_WISE_ADD_OPERATOR_DESC, DML_EXECUTION_FLAG_NONE,
    DML_OPERATOR_DESC, DML_OPERATOR_ELEMENT_WISE_ADD, DML_TENSOR_DATA_TYPE_FLOAT32,
    DML_TENSOR_DESC, DML_TENSOR_TYPE_BUFFER, IDMLBindingTable, IDMLCommandRecorder,
    IDMLCompiledOperator, IDMLDevice, IDMLDispatchable, IDMLOperator, IDMLOperatorInitializer,
};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D12::{
    D3D12CreateDevice, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC,
    D3D12_DESCRIPTOR_HEAP_DESC, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
    D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_READBACK, D3D12_HEAP_TYPE_UPLOAD,
    D3D12_RANGE, D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_0,
    D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
    D3D12_RESOURCE_BARRIER_TYPE_UAV, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE,
    D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATES,
    D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_RESOURCE_UAV_BARRIER, D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
    ID3D12CommandAllocator, ID3D12CommandList, ID3D12CommandQueue, ID3D12DescriptorHeap,
    ID3D12Device, ID3D12Fence, ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use vgpu3d_tools::util::{qpc, qpf, wide_str};

macro_rules! check {
    ($r:expr, $what:literal) => {
        match $r {
            Ok(v) => v,
            Err(e) => {
                println!(
                    "[FAIL] {} = 0x{:08x} (line {})",
                    $what,
                    e.code().0 as u32,
                    line!()
                );
                std::process::exit(1);
            }
        }
    };
}

unsafe fn buffer(
    dev: &ID3D12Device,
    heap: windows::Win32::Graphics::Direct3D12::D3D12_HEAP_TYPE,
    size: u64,
    flags: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAGS,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let hp = D3D12_HEAP_PROPERTIES {
        Type: heap,
        ..Default::default()
    };
    let mut d: D3D12_RESOURCE_DESC = std::mem::zeroed();
    d.Dimension = D3D12_RESOURCE_DIMENSION_BUFFER;
    d.Width = size;
    d.Height = 1;
    d.DepthOrArraySize = 1;
    d.MipLevels = 1;
    d.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
    d.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
    d.Flags = flags;
    let mut r: Option<ID3D12Resource> = None;
    if dev
        .CreateCommittedResource(&hp, D3D12_HEAP_FLAG_NONE, &d, state, None, &mut r)
        .is_err()
    {
        return None;
    }
    r
}

unsafe fn barrier(
    cl: &ID3D12GraphicsCommandList,
    r: &ID3D12Resource,
    from: D3D12_RESOURCE_STATES,
    to: D3D12_RESOURCE_STATES,
) {
    let t = D3D12_RESOURCE_TRANSITION_BARRIER {
        pResource: ManuallyDrop::new(Some(r.clone())),
        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
        StateBefore: from,
        StateAfter: to,
    };
    let b = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: Default::default(),
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(t),
        },
    };
    cl.ResourceBarrier(&[b]);
}

unsafe fn uav_barrier(cl: &ID3D12GraphicsCommandList) {
    let b = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: Default::default(),
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                pResource: ManuallyDrop::new(None),
            }),
        },
    };
    cl.ResourceBarrier(&[b]);
}

unsafe fn map_buffer(r: &ID3D12Resource, range: Option<*const D3D12_RANGE>) -> *mut f32 {
    let mut p: *mut c_void = null_mut();
    check!(r.Map(0, range, Some(&mut p)), "Map");
    p as *mut f32
}

fn main() {
    let n: usize = 1 << 16;
    let bytes: u64 = (n * 4) as u64;

    // SAFETY: DirectML/D3D12 calls use checked HRESULTs and self-created
    // resources; every COM object is released when its scope ends.
    unsafe {
        let mut dev_opt: Option<ID3D12Device> = None;
        check!(
            D3D12CreateDevice(
                None::<&windows::core::IUnknown>,
                D3D_FEATURE_LEVEL_11_0,
                &mut dev_opt
            ),
            "D3D12CreateDevice"
        );
        let dev = dev_opt.unwrap();

        let luid = dev.GetAdapterLuid();
        if let Ok(fac) = CreateDXGIFactory1::<IDXGIFactory4>() {
            if let Ok(ad) = fac.EnumAdapterByLuid::<IDXGIAdapter1>(luid) {
                if let Ok(ds) = ad.GetDesc1() {
                    println!("[INFO] D3D12 adapter: {}", wide_str(&ds.Description));
                }
            }
        }

        let dml = LoadLibraryA(PCSTR::from_raw(c"DirectML.dll".as_ptr() as *const u8));
        let create_addr = match &dml {
            Ok(m) => GetProcAddress(
                *m,
                PCSTR::from_raw(c"DMLCreateDevice".as_ptr() as *const u8),
            ),
            Err(_) => None,
        };
        let create_addr = match create_addr {
            Some(p) => p,
            None => {
                println!("[FAIL] DirectML.dll / DMLCreateDevice not found");
                std::process::exit(1);
            }
        };
        type FnDmlCreateDevice = unsafe extern "system" fn(
            *mut c_void,
            i32,
            *const windows::core::GUID,
            *mut *mut c_void,
        ) -> windows::core::HRESULT;
        let create: FnDmlCreateDevice = std::mem::transmute_copy(&create_addr);
        let mut dml_raw: *mut c_void = null_mut();
        let hr = create(
            dev.as_raw(),
            0,
            &<IDMLDevice as Interface>::IID,
            &mut dml_raw,
        );
        if hr.is_err() {
            println!("[FAIL] DMLCreateDevice = 0x{:08x} (line {})", hr.0 as u32, line!());
            std::process::exit(1);
        }
        let dml_dev: IDMLDevice = Interface::from_raw(dml_raw);
        println!("[PASS] DMLCreateDevice");

        let mut sizes: [u32; 4] = [1, 1, 1, n as u32];
        let mut btd: DML_BUFFER_TENSOR_DESC = std::mem::zeroed();
        btd.DataType = DML_TENSOR_DATA_TYPE_FLOAT32;
        btd.DimensionCount = 4;
        btd.Sizes = sizes.as_mut_ptr();
        btd.TotalTensorSizeInBytes = bytes;
        let td = DML_TENSOR_DESC {
            Type: DML_TENSOR_TYPE_BUFFER,
            Desc: &btd as *const _ as *const c_void,
        };
        let add = DML_ELEMENT_WISE_ADD_OPERATOR_DESC {
            ATensor: &td,
            BTensor: &td,
            OutputTensor: &td,
        };
        let od = DML_OPERATOR_DESC {
            Type: DML_OPERATOR_ELEMENT_WISE_ADD,
            Desc: &add as *const _ as *const c_void,
        };
        let mut op_opt: Option<IDMLOperator> = None;
        check!(dml_dev.CreateOperator(&od, &mut op_opt), "CreateOperator");
        let op = op_opt.unwrap();
        let mut cop_opt: Option<IDMLCompiledOperator> = None;
        check!(
            dml_dev.CompileOperator(&op, DML_EXECUTION_FLAG_NONE, &mut cop_opt),
            "CompileOperator"
        );
        let cop = cop_opt.unwrap();
        let ops = [Some(cop.clone())];
        let init: IDMLOperatorInitializer = check!(
            dml_dev.CreateOperatorInitializer(Some(&ops)),
            "CreateOperatorInitializer"
        );

        let init_disp: IDMLDispatchable = init.cast().unwrap();
        let cop_disp: IDMLDispatchable = cop.cast().unwrap();
        let ip = init_disp.GetBindingProperties();
        let ep = cop_disp.GetBindingProperties();
        let descs = ip.RequiredDescriptorCount.max(ep.RequiredDescriptorCount);
        let temp = ip.TemporaryResourceSize.max(ep.TemporaryResourceSize);
        let persist = ep.PersistentResourceSize;
        println!(
            "[INFO] descriptors={} temp={} persistent={}",
            descs, temp, persist
        );

        let qd = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            ..Default::default()
        };
        let q: ID3D12CommandQueue = check!(dev.CreateCommandQueue(&qd), "CreateCommandQueue");
        let alloc: ID3D12CommandAllocator =
            check!(dev.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT), "CreateCommandAllocator");
        let cl: ID3D12GraphicsCommandList = check!(
            dev.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None),
            "CreateCommandList"
        );
        let hd = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: if descs != 0 { descs } else { 1 },
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        let heap: ID3D12DescriptorHeap =
            check!(dev.CreateDescriptorHeap(&hd), "CreateDescriptorHeap");

        let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let a = buffer(&dev, D3D12_HEAP_TYPE_DEFAULT, bytes, uav, D3D12_RESOURCE_STATE_COPY_DEST);
        let b = buffer(&dev, D3D12_HEAP_TYPE_DEFAULT, bytes, uav, D3D12_RESOURCE_STATE_COPY_DEST);
        let c = buffer(&dev, D3D12_HEAP_TYPE_DEFAULT, bytes, uav, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let up = buffer(&dev, D3D12_HEAP_TYPE_UPLOAD, 2 * bytes, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_GENERIC_READ);
        let rb = buffer(&dev, D3D12_HEAP_TYPE_READBACK, bytes, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
        let tmp = if temp != 0 {
            buffer(&dev, D3D12_HEAP_TYPE_DEFAULT, temp, uav, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)
        } else {
            None
        };
        let per = if persist != 0 {
            buffer(&dev, D3D12_HEAP_TYPE_DEFAULT, persist, uav, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)
        } else {
            None
        };
        if a.is_none()
            || b.is_none()
            || c.is_none()
            || up.is_none()
            || rb.is_none()
            || (temp != 0 && tmp.is_none())
            || (persist != 0 && per.is_none())
        {
            println!("[FAIL] buffer creation");
            std::process::exit(1);
        }
        let a = a.unwrap();
        let b = b.unwrap();
        let c = c.unwrap();
        let up = up.unwrap();
        let rb = rb.unwrap();

        let p = map_buffer(&up, None);
        for i in 0..n {
            *p.add(i) = i as f32;
            *p.add(n + i) = 0.5f32 * i as f32;
        }
        up.Unmap(0, None);
        cl.CopyBufferRegion(&a, 0, &up, 0, bytes);
        cl.CopyBufferRegion(&b, 0, &up, bytes, bytes);
        barrier(&cl, &a, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        barrier(&cl, &b, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);

        cl.SetDescriptorHeaps(&[Some(heap.clone())]);
        let rec: IDMLCommandRecorder =
            check!(dml_dev.CreateCommandRecorder(), "CreateCommandRecorder");

        let cpu0 = heap.GetCPUDescriptorHandleForHeapStart();
        let gpu0 = heap.GetGPUDescriptorHandleForHeapStart();
        let tdsc = DML_BINDING_TABLE_DESC {
            Dispatchable: ManuallyDrop::new(Some(init_disp.clone())),
            CPUDescriptorHandle: cpu0,
            GPUDescriptorHandle: gpu0,
            SizeInDescriptors: descs,
        };
        let bt: IDMLBindingTable =
            check!(dml_dev.CreateBindingTable(Some(&tdsc)), "CreateBindingTable");
        let tmpb = DML_BUFFER_BINDING {
            Buffer: ManuallyDrop::new(tmp.clone()),
            Offset: 0,
            SizeInBytes: temp,
        };
        let perb = DML_BUFFER_BINDING {
            Buffer: ManuallyDrop::new(per.clone()),
            Offset: 0,
            SizeInBytes: persist,
        };
        let tmpd = DML_BINDING_DESC {
            Type: DML_BINDING_TYPE_BUFFER,
            Desc: &tmpb as *const _ as *const c_void,
        };
        let perd = DML_BINDING_DESC {
            Type: DML_BINDING_TYPE_BUFFER,
            Desc: &perb as *const _ as *const c_void,
        };
        if ip.TemporaryResourceSize != 0 {
            bt.BindTemporaryResource(Some(&tmpd));
        }
        if persist != 0 {
            bt.BindOutputs(Some(&[perd]));
        }
        let cl_list: ID3D12CommandList = cl.cast().unwrap();
        rec.RecordDispatch(&cl_list, &init_disp, &bt);

        uav_barrier(&cl);

        let tdsc2 = DML_BINDING_TABLE_DESC {
            Dispatchable: ManuallyDrop::new(Some(cop_disp.clone())),
            CPUDescriptorHandle: cpu0,
            GPUDescriptorHandle: gpu0,
            SizeInDescriptors: descs,
        };
        check!(bt.Reset(Some(&tdsc2)), "Reset");
        let ab = DML_BUFFER_BINDING {
            Buffer: ManuallyDrop::new(Some(a.clone())),
            Offset: 0,
            SizeInBytes: bytes,
        };
        let bb = DML_BUFFER_BINDING {
            Buffer: ManuallyDrop::new(Some(b.clone())),
            Offset: 0,
            SizeInBytes: bytes,
        };
        let cb = DML_BUFFER_BINDING {
            Buffer: ManuallyDrop::new(Some(c.clone())),
            Offset: 0,
            SizeInBytes: bytes,
        };
        let inb = [
            DML_BINDING_DESC {
                Type: DML_BINDING_TYPE_BUFFER,
                Desc: &ab as *const _ as *const c_void,
            },
            DML_BINDING_DESC {
                Type: DML_BINDING_TYPE_BUFFER,
                Desc: &bb as *const _ as *const c_void,
            },
        ];
        let outb = DML_BINDING_DESC {
            Type: DML_BINDING_TYPE_BUFFER,
            Desc: &cb as *const _ as *const c_void,
        };
        bt.BindInputs(Some(&inb));
        bt.BindOutputs(Some(&[outb]));
        if ep.TemporaryResourceSize != 0 {
            bt.BindTemporaryResource(Some(&tmpd));
        }
        if persist != 0 {
            bt.BindPersistentResource(Some(&perd));
        }
        rec.RecordDispatch(&cl_list, &cop_disp, &bt);

        uav_barrier(&cl);
        barrier(&cl, &c, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
        cl.CopyBufferRegion(&rb, 0, &c, 0, bytes);
        check!(cl.Close(), "Close");

        let fence: ID3D12Fence =
            check!(dev.CreateFence(0, D3D12_FENCE_FLAG_NONE), "CreateFence");
        let lists = [Some(cl.cast::<ID3D12CommandList>().unwrap())];
        let f = qpf();
        let t0 = qpc();
        q.ExecuteCommandLists(&lists);
        check!(q.Signal(&fence, 1), "Signal");
        let ev = check!(CreateEventW(None, false, false, None), "CreateEventA");
        check!(fence.SetEventOnCompletion(1, ev), "SetEventOnCompletion");
        if WaitForSingleObject(ev, 10000) != WAIT_OBJECT_0 {
            let vt = windows::core::Interface::vtable(&dev);
            let reason = (vt.GetDeviceRemovedReason)(dev.as_raw());
            println!(
                "[FAIL] GPU work did not finish in 10 s (device removed: 0x{:08x})",
                reason.0 as u32
            );
            std::process::exit(1);
        }
        let t1 = qpc();

        let all = D3D12_RANGE {
            Begin: 0,
            End: bytes as usize,
        };
        let r = map_buffer(&rb, Some(&all));
        let mut bad: u32 = 0;
        for i in 0..n {
            let want = 1.5f32 * i as f32;
            let got = *r.add(i);
            if got != want {
                if bad < 3 {
                    println!("[INFO] c[{}] = {:.6}, expected {:.6}", i, got, want);
                }
                bad += 1;
            }
        }
        rb.Unmap(0, None);
        println!(
            "[{}] DirectML element-wise add of {} floats: {} mismatches ({:.2} ms)",
            if bad != 0 { "FAIL" } else { "PASS" },
            n,
            bad,
            (t1 - t0) as f64 * 1000.0 / f as f64
        );
        std::process::exit(if bad != 0 { 1 } else { 0 });
    }
}
