//! Rust port of `src/umd/dxrtest/dxrtest.c` — DirectX Raytracing (DXR 1.0 and
//! 1.1) test through the system D3D12 runtime.
//!
//! Same scene and rays as rttest (Vulkan): a BLAS with one quad, a TLAS with
//! two instances of it at different depths, a 64x64 grid of rays along +Z. Two
//! paths, each checked ray by ray:
//!   1. a ray tracing pipeline state object (DXIL library, hit group,
//!      shader/pipeline config, global root signature, and an empty local root
//!      signature associated with the hit group) + DispatchRays;
//!   2. DXR 1.1 inline RayQuery in a compute shader, the TLAS bound through an
//!      acceleration-structure SRV.
//!
//! usage: dxrtest.exe    exit 0 = both correct, 1 = mismatch, 2 = setup failure / DXR not supported

use core::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::{null, null_mut};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL_12_0, ID3DBlob};
use windows::Win32::Graphics::Direct3D12::{
    D3D12CreateDevice, D3D12SerializeRootSignature, D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC,
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS, D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0,
    D3D12_CLEAR_VALUE, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_COMPUTE_PIPELINE_STATE_DESC,
    D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, D3D12_DESCRIPTOR_HEAP_DESC,
    D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_RANGE,
    D3D12_DESCRIPTOR_RANGE_TYPE_SRV, D3D12_DISPATCH_RAYS_DESC, D3D12_DXIL_LIBRARY_DESC, D3D12_ELEMENTS_LAYOUT_ARRAY,
    D3D12_EXPORT_DESC, D3D12_EXPORT_FLAGS, D3D12_FEATURE_DATA_D3D12_OPTIONS5, D3D12_FEATURE_D3D12_OPTIONS5,
    D3D12_FENCE_FLAG_NONE, D3D12_GPU_DESCRIPTOR_HANDLE, D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE,
    D3D12_GPU_VIRTUAL_ADDRESS_RANGE, D3D12_GPU_VIRTUAL_ADDRESS_RANGE_AND_STRIDE, D3D12_GLOBAL_ROOT_SIGNATURE,
    D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_READBACK,
    D3D12_HEAP_TYPE_UPLOAD, D3D12_HIT_GROUP_DESC, D3D12_HIT_GROUP_TYPE_TRIANGLES, D3D12_LOCAL_ROOT_SIGNATURE,
    D3D12_RANGE, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL, D3D12_RAYTRACING_GEOMETRY_DESC,
    D3D12_RAYTRACING_GEOMETRY_DESC_0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
    D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC, D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
    D3D12_RAYTRACING_INSTANCE_DESC, D3D12_RAYTRACING_INSTANCE_FLAG_TRIANGLE_CULL_DISABLE,
    D3D12_RAYTRACING_PIPELINE_CONFIG, D3D12_RAYTRACING_SHADER_CONFIG, D3D12_RAYTRACING_SHADER_TABLE_BYTE_ALIGNMENT,
    D3D12_RAYTRACING_TIER_1_0, D3D12_RAYTRACING_TIER_1_1, D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_0,
    D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
    D3D12_RESOURCE_BARRIER_TYPE_UAV, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_FLAGS, D3D12_RESOURCE_STATE_COPY_DEST,
    D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_GENERIC_READ,
    D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
    D3D12_RESOURCE_STATES, D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_RESOURCE_UAV_BARRIER,
    D3D12_ROOT_DESCRIPTOR_TABLE, D3D12_ROOT_PARAMETER, D3D12_ROOT_PARAMETER_0, D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
    D3D12_ROOT_PARAMETER_TYPE_SRV, D3D12_ROOT_PARAMETER_TYPE_UAV, D3D12_ROOT_SIGNATURE_DESC,
    D3D12_ROOT_SIGNATURE_FLAG_LOCAL_ROOT_SIGNATURE, D3D12_ROOT_SIGNATURE_FLAGS, D3D12_SHADER_BYTECODE,
    D3D12_SHADER_IDENTIFIER_SIZE_IN_BYTES, D3D12_SHADER_RESOURCE_VIEW_DESC, D3D12_SHADER_RESOURCE_VIEW_DESC_0,
    D3D12_SHADER_VISIBILITY_ALL, D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
    D3D12_STATE_OBJECT_CONFIG, D3D12_STATE_OBJECT_DESC, D3D12_STATE_OBJECT_FLAG_ALLOW_STATE_OBJECT_ADDITIONS,
    D3D12_STATE_OBJECT_TYPE_RAYTRACING_PIPELINE, D3D12_STATE_SUBOBJECT,
    D3D12_STATE_SUBOBJECT_TYPE_DXIL_LIBRARY, D3D12_STATE_SUBOBJECT_TYPE_GLOBAL_ROOT_SIGNATURE,
    D3D12_STATE_SUBOBJECT_TYPE_HIT_GROUP, D3D12_STATE_SUBOBJECT_TYPE_LOCAL_ROOT_SIGNATURE,
    D3D12_STATE_SUBOBJECT_TYPE_RAYTRACING_PIPELINE_CONFIG, D3D12_STATE_SUBOBJECT_TYPE_RAYTRACING_SHADER_CONFIG,
    D3D12_STATE_SUBOBJECT_TYPE_STATE_OBJECT_CONFIG, D3D12_STATE_SUBOBJECT_TYPE_SUBOBJECT_TO_EXPORTS_ASSOCIATION,
    D3D12_SUBOBJECT_TO_EXPORTS_ASSOCIATION, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, D3D_ROOT_SIGNATURE_VERSION_1,
    ID3D12CommandAllocator, ID3D12CommandList, ID3D12CommandQueue, ID3D12DescriptorHeap, ID3D12Device5,
    ID3D12Device7, ID3D12Fence, ID3D12GraphicsCommandList4, ID3D12PipelineState, ID3D12Resource,
    ID3D12RootSignature, ID3D12StateObject, ID3D12StateObjectProperties,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::System::Threading::{CreateEventA, WaitForSingleObject};

use vgpu3d_tools::data::dxr_dxil::{DXR_LIB_CSO, DXR_RQ_CSO};
use vgpu3d_tools::util::wide;

const N: u32 = 64;

const INST_OFF: [[f32; 3]; 2] = [[-0.4, -0.4, 1.0], [0.4, 0.4, 2.0]];
const INST_ID: [u32; 2] = [7, 9];

macro_rules! check {
    ($r:expr, $what:literal) => {
        if let Err(e) = $r {
            println!(
                "[FAIL] {} = 0x{:08x} (line {})",
                $what,
                e.code().0 as u32,
                line!()
            );
            std::process::exit(2);
        }
    };
}

macro_rules! unwrap_or_exit {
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
                std::process::exit(2);
            }
        }
    };
}

unsafe fn make_buf(
    dev: &ID3D12Device5,
    size: u64,
    heap: D3D12_HEAP_TYPE,
    flags: D3D12_RESOURCE_FLAGS,
    state: D3D12_RESOURCE_STATES,
) -> ID3D12Resource {
    let hp = D3D12_HEAP_PROPERTIES {
        Type: heap,
        CPUPageProperty: Default::default(),
        MemoryPoolPreference: Default::default(),
        CreationNodeMask: 0,
        VisibleNodeMask: 0,
    };
    let rd = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Alignment: 0,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
    };
    let mut r: Option<ID3D12Resource> = None;
    check!(
        dev.CreateCommittedResource(
            &hp,
            D3D12_HEAP_FLAG_NONE,
            &rd,
            state,
            None::<*const D3D12_CLEAR_VALUE>,
            &mut r
        ),
        "ID3D12Device5_CreateCommittedResource"
    );
    r.unwrap()
}

unsafe fn map(r: &ID3D12Resource) -> *mut c_void {
    let none = D3D12_RANGE { Begin: 0, End: 0 };
    let mut p: *mut c_void = null_mut();
    check!(r.Map(0, Some(&none), Some(&mut p)), "ID3D12Resource_Map");
    p
}

unsafe fn root_sig(dev: &ID3D12Device5, d: &D3D12_ROOT_SIGNATURE_DESC) -> ID3D12RootSignature {
    let mut blob: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    let hr = D3D12SerializeRootSignature(
        d,
        D3D_ROOT_SIGNATURE_VERSION_1,
        &mut blob,
        Some(&mut err),
    );
    if hr.is_err() {
        let msg = match &err {
            Some(e) => {
                let bytes = std::slice::from_raw_parts(
                    e.GetBufferPointer() as *const u8,
                    e.GetBufferSize(),
                );
                String::from_utf8_lossy(bytes).into_owned()
            }
            None => "?".to_string(),
        };
        println!("[FAIL] serialize root signature: {}", msg);
        std::process::exit(2);
    }
    let blob = blob.unwrap();
    let bytes = std::slice::from_raw_parts(
        blob.GetBufferPointer() as *const u8,
        blob.GetBufferSize(),
    );
    unwrap_or_exit!(
        dev.CreateRootSignature::<ID3D12RootSignature>(0, bytes),
        "ID3D12Device5_CreateRootSignature"
    )
}

unsafe fn uav_barrier(cl: &ID3D12GraphicsCommandList4, r: &ID3D12Resource) {
    let u = D3D12_RESOURCE_UAV_BARRIER {
        pResource: ManuallyDrop::new(Some(r.clone())),
    };
    let b = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: Default::default(),
        Anonymous: ManuallyDrop::into_inner(ManuallyDrop::new(D3D12_RESOURCE_BARRIER_0 {
            UAV: ManuallyDrop::new(u),
        })),
    };
    cl.ResourceBarrier(&[b]);
}

unsafe fn transition(
    cl: &ID3D12GraphicsCommandList4,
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
        Anonymous: ManuallyDrop::into_inner(ManuallyDrop::new(D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(t),
        })),
    };
    cl.ResourceBarrier(&[b]);
}

struct Rt {
    queue: ID3D12CommandQueue,
    alloc: ID3D12CommandAllocator,
    cl: ID3D12GraphicsCommandList4,
    fence: ID3D12Fence,
    fence_value: u64,
}

unsafe fn submit_and_wait(st: &mut Rt, dev: &ID3D12Device5) {
    check!(st.cl.Close(), "ID3D12GraphicsCommandList4_Close");
    let list: ID3D12CommandList = st.cl.cast().unwrap();
    st.queue.ExecuteCommandLists(&[Some(list)]);
    st.fence_value += 1;
    check!(
        st.queue.Signal(&st.fence, st.fence_value),
        "ID3D12CommandQueue_Signal"
    );
    let ev: HANDLE = CreateEventA(None, false, false, None).unwrap();
    check!(
        st.fence.SetEventOnCompletion(st.fence_value, ev),
        "ID3D12Fence_SetEventOnCompletion"
    );
    if WaitForSingleObject(ev, 10000) != WAIT_OBJECT_0 {
        let reason = match dev.GetDeviceRemovedReason() {
            Ok(()) => 0u32,
            Err(e) => e.code().0 as u32,
        };
        println!(
            "[FAIL] GPU timeout (device removed reason 0x{:08x})",
            reason
        );
        std::process::exit(2);
    }
    let _ = CloseHandle(ev);
    check!(st.alloc.Reset(), "ID3D12CommandAllocator_Reset");
    check!(
        st.cl.Reset(&st.alloc, None::<&ID3D12PipelineState>),
        "ID3D12GraphicsCommandList4_Reset"
    );
}

unsafe fn verify(name: &str, px: *const u32) -> i32 {
    let mut bad = 0i32;
    for y in 0..N {
        for x in 0..N {
            let ox = -1.0f32 + (x as f32 + 0.5) / 32.0;
            let oy = -1.0f32 + (y as f32 + 0.5) / 32.0;
            let mut want_id = 0xFFFFu32;
            let mut want_t = 0.0f32;
            for i in 0..2usize {
                if (ox - INST_OFF[i][0]).abs() <= 0.5 && (oy - INST_OFF[i][1]).abs() <= 0.5 {
                    want_id = INST_ID[i];
                    want_t = INST_OFF[i][2];
                    break;
                }
            }
            let id = *px.add(((y * N + x) * 2) as usize);
            let tf = f32::from_bits(*px.add(((y * N + x) * 2 + 1) as usize));
            let ok = id == want_id && (want_id == 0xFFFF || (tf - want_t).abs() < 1e-3f32);
            if !ok {
                if bad < 5 {
                    println!(
                        "  {} ray ({},{}): got id {} t {}, want id {} t {}",
                        name, x, y, id, tf, want_id, want_t
                    );
                }
                bad += 1;
            }
        }
    }
    println!(
        "[{}] {}: {} of {} rays correct",
        if bad != 0 { "FAIL" } else { "PASS" },
        name,
        N * N - bad as u32,
        N * N
    );
    bad
}

fn main() {
    // SAFETY: D3D12/DXGI/Win32 calls use checked HRESULTs; resources and state
    // objects stay alive for their use and COM refcounts drop on scope exit.
    unsafe {
        let mut dev_opt: Option<ID3D12Device5> = None;
        check!(
            D3D12CreateDevice(
                None::<&windows::core::IUnknown>,
                D3D_FEATURE_LEVEL_12_0,
                &mut dev_opt
            ),
            "D3D12CreateDevice"
        );
        let dev = dev_opt.unwrap();
        let mut o5: D3D12_FEATURE_DATA_D3D12_OPTIONS5 = std::mem::zeroed();
        let _ = dev.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS5,
            &mut o5 as *mut _ as *mut c_void,
            std::mem::size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS5>() as u32,
        );
        println!("RaytracingTier = 0x{:x}", o5.RaytracingTier.0);
        if o5.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_0.0 {
            println!("[FAIL] DXR not supported");
            std::process::exit(2);
        }

        let qd = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            Priority: 0,
            Flags: Default::default(),
            NodeMask: 0,
        };
        let queue: ID3D12CommandQueue =
            unwrap_or_exit!(dev.CreateCommandQueue(&qd), "ID3D12Device5_CreateCommandQueue");
        let alloc: ID3D12CommandAllocator = unwrap_or_exit!(
            dev.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT),
            "ID3D12Device5_CreateCommandAllocator"
        );
        let cl: ID3D12GraphicsCommandList4 = unwrap_or_exit!(
            dev.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                &alloc,
                None::<&ID3D12PipelineState>
            ),
            "ID3D12Device5_CreateCommandList"
        );
        let fence: ID3D12Fence = unwrap_or_exit!(
            dev.CreateFence(0, D3D12_FENCE_FLAG_NONE),
            "ID3D12Device5_CreateFence"
        );
        let mut st = Rt {
            queue,
            alloc,
            cl,
            fence,
            fence_value: 0,
        };

        // --- acceleration structures ---
        let verts: [f32; 18] = [
            -0.5, -0.5, 0.0, 0.5, -0.5, 0.0, 0.5, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, 0.5, 0.0, -0.5,
            0.5, 0.0,
        ];
        let vb = make_buf(
            &dev,
            std::mem::size_of_val(&verts) as u64,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        );
        std::ptr::copy_nonoverlapping(
            verts.as_ptr() as *const u8,
            map(&vb) as *mut u8,
            std::mem::size_of_val(&verts),
        );

        let mut geo: D3D12_RAYTRACING_GEOMETRY_DESC = std::mem::zeroed();
        geo.Type = D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES;
        geo.Flags = D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE;
        let tri = D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
            VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
            VertexCount: 6,
            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                StartAddress: vb.GetGPUVirtualAddress(),
                StrideInBytes: 12,
            },
            ..Default::default()
        };
        geo.Anonymous = D3D12_RAYTRACING_GEOMETRY_DESC_0 { Triangles: tri };
        let bin = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
            Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
            NumDescs: 1,
            DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                pGeometryDescs: &geo,
            },
        };
        let mut bpi = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        dev.GetRaytracingAccelerationStructurePrebuildInfo(&bin, &mut bpi);
        println!(
            "BLAS prebuild: result {}, scratch {}",
            bpi.ResultDataMaxSizeInBytes, bpi.ScratchDataSizeInBytes
        );
        if bpi.ResultDataMaxSizeInBytes == 0 {
            println!("[FAIL] empty prebuild info");
            std::process::exit(2);
        }
        let blas = make_buf(
            &dev,
            bpi.ResultDataMaxSizeInBytes,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        );

        let mut insts: [D3D12_RAYTRACING_INSTANCE_DESC; 2] = std::mem::zeroed();
        for i in 0..2usize {
            insts[i].Transform[0] = 1.0;
            insts[i].Transform[5] = 1.0;
            insts[i].Transform[10] = 1.0;
            insts[i].Transform[3] = INST_OFF[i][0];
            insts[i].Transform[7] = INST_OFF[i][1];
            insts[i].Transform[11] = INST_OFF[i][2];
            insts[i]._bitfield1 = INST_ID[i] | (0xFFu32 << 24);
            insts[i]._bitfield2 =
                (D3D12_RAYTRACING_INSTANCE_FLAG_TRIANGLE_CULL_DISABLE.0 as u32) << 24;
            insts[i].AccelerationStructure = blas.GetGPUVirtualAddress();
        }
        let ib = make_buf(
            &dev,
            std::mem::size_of_val(&insts) as u64,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        );
        std::ptr::copy_nonoverlapping(
            insts.as_ptr() as *const u8,
            map(&ib) as *mut u8,
            std::mem::size_of_val(&insts),
        );
        let mut tin = bin;
        tin.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL;
        tin.NumDescs = 2;
        tin.Anonymous =
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: ib.GetGPUVirtualAddress() };
        let mut tpi = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        dev.GetRaytracingAccelerationStructurePrebuildInfo(&tin, &mut tpi);
        let tlas = make_buf(
            &dev,
            tpi.ResultDataMaxSizeInBytes,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        );
        let scratch_size = if bpi.ScratchDataSizeInBytes > tpi.ScratchDataSizeInBytes {
            bpi.ScratchDataSizeInBytes
        } else {
            tpi.ScratchDataSizeInBytes
        };
        let scratch = make_buf(
            &dev,
            scratch_size,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        );

        let bd = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: blas.GetGPUVirtualAddress(),
            Inputs: bin,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        st.cl.BuildRaytracingAccelerationStructure(&bd, None);
        uav_barrier(&st.cl, &blas);
        uav_barrier(&st.cl, &scratch);
        let td = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: tlas.GetGPUVirtualAddress(),
            Inputs: tin,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        st.cl.BuildRaytracingAccelerationStructure(&td, None);
        uav_barrier(&st.cl, &tlas);
        submit_and_wait(&mut st, &dev);
        println!("acceleration structures built");

        // --- output + readback ---
        let out_size = (N * N * 8) as u64;
        let out = make_buf(
            &dev,
            out_size,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        );
        let rb = make_buf(
            &dev,
            out_size,
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        );
        let mut rbp: *mut c_void = null_mut();
        let all = D3D12_RANGE {
            Begin: 0,
            End: out_size as usize,
        };
        check!(rb.Map(0, Some(&all), Some(&mut rbp)), "ID3D12Resource_Map");

        // global root signature: t0 = TLAS (root SRV), u0 = output (root UAV)
        let mut gp: [D3D12_ROOT_PARAMETER; 2] = std::mem::zeroed();
        gp[0].ParameterType = D3D12_ROOT_PARAMETER_TYPE_SRV;
        gp[0].ShaderVisibility = D3D12_SHADER_VISIBILITY_ALL;
        gp[1].ParameterType = D3D12_ROOT_PARAMETER_TYPE_UAV;
        gp[1].ShaderVisibility = D3D12_SHADER_VISIBILITY_ALL;
        let grd = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 2,
            pParameters: gp.as_ptr(),
            NumStaticSamplers: 0,
            pStaticSamplers: null(),
            Flags: D3D12_ROOT_SIGNATURE_FLAGS(0),
        };
        let grs = root_sig(&dev, &grd);
        let lrd = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 0,
            pParameters: null(),
            NumStaticSamplers: 0,
            pStaticSamplers: null(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_LOCAL_ROOT_SIGNATURE,
        };
        let lrs = root_sig(&dev, &lrd);

        let mut bad = 0i32;

        let w_hitgroup = wide("HitGroup");
        let w_hit = wide("Hit");
        let w_raygen = wide("RayGen");
        let w_miss = wide("Miss");
        let names = [
            PCWSTR(w_raygen.as_ptr()),
            PCWSTR(w_miss.as_ptr()),
            PCWSTR(w_hitgroup.as_ptr()),
        ];
        let names_str = ["RayGen", "Miss", "HitGroup"];

        // --- 1: DXR pipeline ---
        let lib = D3D12_DXIL_LIBRARY_DESC {
            DXILLibrary: D3D12_SHADER_BYTECODE {
                pShaderBytecode: DXR_LIB_CSO.as_ptr() as *const c_void,
                BytecodeLength: DXR_LIB_CSO.len(),
            },
            NumExports: 0,
            pExports: null(),
        };
        let hg = D3D12_HIT_GROUP_DESC {
            HitGroupExport: PCWSTR(w_hitgroup.as_ptr()),
            Type: D3D12_HIT_GROUP_TYPE_TRIANGLES,
            AnyHitShaderImport: PCWSTR::null(),
            ClosestHitShaderImport: PCWSTR(w_hit.as_ptr()),
            IntersectionShaderImport: PCWSTR::null(),
        };
        let sc = D3D12_RAYTRACING_SHADER_CONFIG {
            MaxPayloadSizeInBytes: 8,
            MaxAttributeSizeInBytes: 8,
        };
        let pc = D3D12_RAYTRACING_PIPELINE_CONFIG {
            MaxTraceRecursionDepth: 1,
        };
        let gsub = D3D12_GLOBAL_ROOT_SIGNATURE {
            pGlobalRootSignature: ManuallyDrop::new(Some(grs.clone())),
        };
        let lsub = D3D12_LOCAL_ROOT_SIGNATURE {
            pLocalRootSignature: ManuallyDrop::new(Some(lrs.clone())),
        };
        let mut sub: [D3D12_STATE_SUBOBJECT; 7] = std::mem::zeroed();
        sub[0] = D3D12_STATE_SUBOBJECT {
            Type: D3D12_STATE_SUBOBJECT_TYPE_DXIL_LIBRARY,
            pDesc: &lib as *const _ as *const c_void,
        };
        sub[1] = D3D12_STATE_SUBOBJECT {
            Type: D3D12_STATE_SUBOBJECT_TYPE_HIT_GROUP,
            pDesc: &hg as *const _ as *const c_void,
        };
        sub[2] = D3D12_STATE_SUBOBJECT {
            Type: D3D12_STATE_SUBOBJECT_TYPE_RAYTRACING_SHADER_CONFIG,
            pDesc: &sc as *const _ as *const c_void,
        };
        sub[3] = D3D12_STATE_SUBOBJECT {
            Type: D3D12_STATE_SUBOBJECT_TYPE_RAYTRACING_PIPELINE_CONFIG,
            pDesc: &pc as *const _ as *const c_void,
        };
        sub[4] = D3D12_STATE_SUBOBJECT {
            Type: D3D12_STATE_SUBOBJECT_TYPE_GLOBAL_ROOT_SIGNATURE,
            pDesc: &gsub as *const _ as *const c_void,
        };
        sub[5] = D3D12_STATE_SUBOBJECT {
            Type: D3D12_STATE_SUBOBJECT_TYPE_LOCAL_ROOT_SIGNATURE,
            pDesc: &lsub as *const _ as *const c_void,
        };
        let hg_export = PCWSTR(w_hitgroup.as_ptr());
        let assoc = D3D12_SUBOBJECT_TO_EXPORTS_ASSOCIATION {
            pSubobjectToAssociate: &sub[5] as *const _,
            NumExports: 1,
            pExports: &hg_export as *const _,
        };
        sub[6] = D3D12_STATE_SUBOBJECT {
            Type: D3D12_STATE_SUBOBJECT_TYPE_SUBOBJECT_TO_EXPORTS_ASSOCIATION,
            pDesc: &assoc as *const _ as *const c_void,
        };
        let sod = D3D12_STATE_OBJECT_DESC {
            Type: D3D12_STATE_OBJECT_TYPE_RAYTRACING_PIPELINE,
            NumSubobjects: 7,
            pSubobjects: sub.as_ptr(),
        };
        let so: ID3D12StateObject =
            unwrap_or_exit!(dev.CreateStateObject(&sod), "ID3D12Device5_CreateStateObject");
        let props: ID3D12StateObjectProperties = so.cast().unwrap();
        println!(
            "state object created, pipeline stack size {}",
            props.GetPipelineStackSize()
        );

        // shader table: raygen | miss | hit group, one 64-byte-aligned record each
        let rec = D3D12_RAYTRACING_SHADER_TABLE_BYTE_ALIGNMENT as usize;
        let sbt = make_buf(
            &dev,
            (3 * rec) as u64,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        );
        let sbtp = map(&sbt) as *mut u8;
        for i in 0..3usize {
            let id = props.GetShaderIdentifier(names[i]);
            if id.is_null() {
                println!("[FAIL] no shader identifier for {}", names_str[i]);
                std::process::exit(2);
            }
            std::ptr::copy_nonoverlapping(
                id as *const u8,
                sbtp.add(i * rec),
                D3D12_SHADER_IDENTIFIER_SIZE_IN_BYTES as usize,
            );
        }
        let sbt_va = sbt.GetGPUVirtualAddress();
        let mut dr: D3D12_DISPATCH_RAYS_DESC = std::mem::zeroed();
        dr.RayGenerationShaderRecord = D3D12_GPU_VIRTUAL_ADDRESS_RANGE {
            StartAddress: sbt_va,
            SizeInBytes: D3D12_SHADER_IDENTIFIER_SIZE_IN_BYTES as u64,
        };
        dr.MissShaderTable = D3D12_GPU_VIRTUAL_ADDRESS_RANGE_AND_STRIDE {
            StartAddress: sbt_va + rec as u64,
            SizeInBytes: rec as u64,
            StrideInBytes: rec as u64,
        };
        dr.HitGroupTable = D3D12_GPU_VIRTUAL_ADDRESS_RANGE_AND_STRIDE {
            StartAddress: sbt_va + 2 * rec as u64,
            SizeInBytes: rec as u64,
            StrideInBytes: rec as u64,
        };
        dr.Width = N;
        dr.Height = N;
        dr.Depth = 1;

        st.cl.SetComputeRootSignature(&grs);
        st.cl.SetComputeRootShaderResourceView(0, tlas.GetGPUVirtualAddress());
        st.cl.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
        st.cl.SetPipelineState1(&so);
        st.cl.DispatchRays(&dr);
        transition(&st.cl, &out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
        st.cl.CopyResource(&rb, &out);
        transition(&st.cl, &out, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        submit_and_wait(&mut st, &dev);
        bad += verify("DXR pipeline (DispatchRays)", rbp as *const u32);

        // --- 2: inline RayQuery, TLAS through a descriptor table ---
        let hd = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: 1,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        let heap: ID3D12DescriptorHeap =
            unwrap_or_exit!(dev.CreateDescriptorHeap(&hd), "ID3D12Device5_CreateDescriptorHeap");
        let mut srv: D3D12_SHADER_RESOURCE_VIEW_DESC = std::mem::zeroed();
        srv.ViewDimension = D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE;
        srv.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
        srv.Anonymous = D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV {
                Location: tlas.GetGPUVirtualAddress(),
            },
        };
        let cpu: D3D12_CPU_DESCRIPTOR_HANDLE = heap.GetCPUDescriptorHandleForHeapStart();
        let gpu: D3D12_GPU_DESCRIPTOR_HANDLE = heap.GetGPUDescriptorHandleForHeapStart();
        dev.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&srv), cpu);

        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        };
        let mut cp: [D3D12_ROOT_PARAMETER; 2] = std::mem::zeroed();
        cp[0].ParameterType = D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE;
        cp[0].Anonymous = D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: &range,
            },
        };
        cp[1].ParameterType = D3D12_ROOT_PARAMETER_TYPE_UAV;
        let crd = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 2,
            pParameters: cp.as_ptr(),
            NumStaticSamplers: 0,
            pStaticSamplers: null(),
            Flags: D3D12_ROOT_SIGNATURE_FLAGS(0),
        };
        let crs = root_sig(&dev, &crd);
        let mut cpd: D3D12_COMPUTE_PIPELINE_STATE_DESC = std::mem::zeroed();
        cpd.pRootSignature = ManuallyDrop::new(Some(crs.clone()));
        cpd.CS = D3D12_SHADER_BYTECODE {
            pShaderBytecode: DXR_RQ_CSO.as_ptr() as *const c_void,
            BytecodeLength: DXR_RQ_CSO.len(),
        };
        let pso: ID3D12PipelineState = unwrap_or_exit!(
            dev.CreateComputePipelineState(&cpd),
            "ID3D12Device5_CreateComputePipelineState"
        );

        std::ptr::write_bytes(rbp as *mut u8, 0xAB, out_size as usize);
        st.cl.SetDescriptorHeaps(&[Some(heap.clone())]);
        st.cl.SetComputeRootSignature(&crs);
        st.cl.SetComputeRootDescriptorTable(0, gpu);
        st.cl.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
        st.cl.SetPipelineState(&pso);
        st.cl.Dispatch(N / 8, N / 8, 1);
        transition(&st.cl, &out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
        st.cl.CopyResource(&rb, &out);
        submit_and_wait(&mut st, &dev);
        if o5.RaytracingTier.0 >= D3D12_RAYTRACING_TIER_1_1.0 {
            bad += verify("DXR 1.1 inline RayQuery (compute)", rbp as *const u32);
        } else {
            println!("[SKIP] inline RayQuery: tier 1.0");
        }

        // --- 3: compaction (post-build info + compacting copy), then trace again ---
        {
            let mut cin = bin;
            cin.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION;
            let mut cpi = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
            dev.GetRaytracingAccelerationStructurePrebuildInfo(&cin, &mut cpi);
            let big = make_buf(
                &dev,
                cpi.ResultDataMaxSizeInBytes,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
            );
            let info = make_buf(
                &dev,
                256,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            );
            let info_rb = make_buf(
                &dev,
                256,
                D3D12_HEAP_TYPE_READBACK,
                D3D12_RESOURCE_FLAG_NONE,
                D3D12_RESOURCE_STATE_COPY_DEST,
            );
            let pb = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                DestBuffer: info.GetGPUVirtualAddress(),
                InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
            };
            let cd = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: big.GetGPUVirtualAddress(),
                Inputs: cin,
                SourceAccelerationStructureData: 0,
                ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
            };
            st.cl.BuildRaytracingAccelerationStructure(&cd, Some(&[pb]));
            uav_barrier(&st.cl, &big);
            // the same size again through the separate Emit call, 8 bytes later
            let src = big.GetGPUVirtualAddress();
            let pb2 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                DestBuffer: pb.DestBuffer + 8,
                InfoType: pb.InfoType,
            };
            st.cl.EmitRaytracingAccelerationStructurePostbuildInfo(&pb2, &[src]);
            transition(&st.cl, &info, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
            st.cl.CopyResource(&info_rb, &info);
            submit_and_wait(&mut st, &dev);
            let mut sizes: *mut c_void = null_mut();
            let r16 = D3D12_RANGE { Begin: 0, End: 16 };
            check!(info_rb.Map(0, Some(&r16), Some(&mut sizes)), "ID3D12Resource_Map");
            let s0 = *(sizes as *const u64);
            let s1 = *(sizes as *const u64).add(1);
            println!(
                "compaction: max {}, compacted {} (build) / {} (emit)",
                cpi.ResultDataMaxSizeInBytes, s0, s1
            );
            if s0 == 0 || s0 > cpi.ResultDataMaxSizeInBytes || s0 != s1 {
                println!("[FAIL] compacted size");
                bad += 1;
            } else {
                let small = make_buf(
                    &dev,
                    s0,
                    D3D12_HEAP_TYPE_DEFAULT,
                    D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
                );
                st.cl.CopyRaytracingAccelerationStructure(
                    small.GetGPUVirtualAddress(),
                    src,
                    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
                );
                uav_barrier(&st.cl, &small);
                // TLAS over the compacted BLAS
                let ib2 = make_buf(
                    &dev,
                    std::mem::size_of_val(&insts) as u64,
                    D3D12_HEAP_TYPE_UPLOAD,
                    D3D12_RESOURCE_FLAG_NONE,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                );
                for inst in &mut insts {
                    inst.AccelerationStructure = small.GetGPUVirtualAddress();
                }
                std::ptr::copy_nonoverlapping(
                    insts.as_ptr() as *const u8,
                    map(&ib2) as *mut u8,
                    std::mem::size_of_val(&insts),
                );
                let mut tin2 = tin;
                tin2.Anonymous =
                    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                        InstanceDescs: ib2.GetGPUVirtualAddress(),
                    };
                let td2 = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: tlas.GetGPUVirtualAddress(),
                    Inputs: tin2,
                    SourceAccelerationStructureData: 0,
                    ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
                };
                st.cl.BuildRaytracingAccelerationStructure(&td2, None);
                uav_barrier(&st.cl, &tlas);
                transition(&st.cl, &out, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                st.cl.SetComputeRootSignature(&grs);
                st.cl.SetComputeRootShaderResourceView(0, tlas.GetGPUVirtualAddress());
                st.cl.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                st.cl.SetPipelineState1(&so);
                st.cl.DispatchRays(&dr);
                transition(&st.cl, &out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
                std::ptr::write_bytes(rbp as *mut u8, 0xAB, out_size as usize);
                st.cl.CopyResource(&rb, &out);
                submit_and_wait(&mut st, &dev);
                bad += verify("compacted BLAS (CopyRaytracingAccelerationStructure)", rbp as *const u32);
            }
        }

        // --- 4: AddToStateObject: raygen + miss first, hit group added later ---
        {
            let soc = D3D12_STATE_OBJECT_CONFIG {
                Flags: D3D12_STATE_OBJECT_FLAG_ALLOW_STATE_OBJECT_ADDITIONS,
            };
            let base_ex = [
                D3D12_EXPORT_DESC {
                    Name: PCWSTR(w_raygen.as_ptr()),
                    ExportToRename: PCWSTR::null(),
                    Flags: D3D12_EXPORT_FLAGS(0),
                },
                D3D12_EXPORT_DESC {
                    Name: PCWSTR(w_miss.as_ptr()),
                    ExportToRename: PCWSTR::null(),
                    Flags: D3D12_EXPORT_FLAGS(0),
                },
            ];
            let lib1 = D3D12_DXIL_LIBRARY_DESC {
                DXILLibrary: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: DXR_LIB_CSO.as_ptr() as *const c_void,
                    BytecodeLength: DXR_LIB_CSO.len(),
                },
                NumExports: 2,
                pExports: base_ex.as_ptr(),
            };
            let s1 = [
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_STATE_OBJECT_CONFIG,
                    pDesc: &soc as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_DXIL_LIBRARY,
                    pDesc: &lib1 as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_RAYTRACING_SHADER_CONFIG,
                    pDesc: &sc as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_RAYTRACING_PIPELINE_CONFIG,
                    pDesc: &pc as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_GLOBAL_ROOT_SIGNATURE,
                    pDesc: &gsub as *const _ as *const c_void,
                },
            ];
            let d1 = D3D12_STATE_OBJECT_DESC {
                Type: D3D12_STATE_OBJECT_TYPE_RAYTRACING_PIPELINE,
                NumSubobjects: 5,
                pSubobjects: s1.as_ptr(),
            };
            let so1: ID3D12StateObject =
                unwrap_or_exit!(dev.CreateStateObject(&d1), "ID3D12Device5_CreateStateObject");
            let hit_ex = [D3D12_EXPORT_DESC {
                Name: PCWSTR(w_hit.as_ptr()),
                ExportToRename: PCWSTR::null(),
                Flags: D3D12_EXPORT_FLAGS(0),
            }];
            let lib2 = D3D12_DXIL_LIBRARY_DESC {
                DXILLibrary: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: DXR_LIB_CSO.as_ptr() as *const c_void,
                    BytecodeLength: DXR_LIB_CSO.len(),
                },
                NumExports: 1,
                pExports: hit_ex.as_ptr(),
            };
            let s2 = [
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_STATE_OBJECT_CONFIG,
                    pDesc: &soc as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_DXIL_LIBRARY,
                    pDesc: &lib2 as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_HIT_GROUP,
                    pDesc: &hg as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_RAYTRACING_SHADER_CONFIG,
                    pDesc: &sc as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_RAYTRACING_PIPELINE_CONFIG,
                    pDesc: &pc as *const _ as *const c_void,
                },
                D3D12_STATE_SUBOBJECT {
                    Type: D3D12_STATE_SUBOBJECT_TYPE_GLOBAL_ROOT_SIGNATURE,
                    pDesc: &gsub as *const _ as *const c_void,
                },
            ];
            let d2 = D3D12_STATE_OBJECT_DESC {
                Type: D3D12_STATE_OBJECT_TYPE_RAYTRACING_PIPELINE,
                NumSubobjects: 6,
                pSubobjects: s2.as_ptr(),
            };
            let dev7: ID3D12Device7 = dev.cast().unwrap();
            let ahr: windows::core::Result<ID3D12StateObject> =
                dev7.AddToStateObject(&d2, &so1);
            match ahr {
                Err(e) => {
                    println!(
                        "[FAIL] AddToStateObject = 0x{:08x}",
                        e.code().0 as u32
                    );
                    bad += 1;
                }
                Ok(so2) => {
                    let p2: ID3D12StateObjectProperties = so2.cast().unwrap();
                    for i in 0..3usize {
                        let id = p2.GetShaderIdentifier(names[i]);
                        if id.is_null() {
                            println!(
                                "[FAIL] grown state object: no identifier for {}",
                                names_str[i]
                            );
                            std::process::exit(1);
                        }
                        std::ptr::copy_nonoverlapping(
                            id as *const u8,
                            sbtp.add(i * rec),
                            D3D12_SHADER_IDENTIFIER_SIZE_IN_BYTES as usize,
                        );
                    }
                    transition(&st.cl, &out, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                    st.cl.SetComputeRootSignature(&grs);
                    st.cl.SetComputeRootShaderResourceView(0, tlas.GetGPUVirtualAddress());
                    st.cl.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                    st.cl.SetPipelineState1(&so2);
                    st.cl.DispatchRays(&dr);
                    transition(&st.cl, &out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
                    std::ptr::write_bytes(rbp as *mut u8, 0xAB, out_size as usize);
                    st.cl.CopyResource(&rb, &out);
                    submit_and_wait(&mut st, &dev);
                    bad += verify("AddToStateObject (hit group added later)", rbp as *const u32);
                }
            }
        }

        println!(
            "{}",
            if bad != 0 { "RESULT: FAIL" } else { "RESULT: PASS" }
        );
        std::process::exit(if bad != 0 { 1 } else { 0 });
    }
}
