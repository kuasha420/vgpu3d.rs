//! Rust port of `src/umd/d3d12test/d3d12test.c` — D3D12 smoke test on the
//! default adapter: creates a device, clears a render target to a known colour,
//! copies it to a readback buffer, waits on a fence and checks the pixel. With
//! "present" as argument it also clears and presents a flip-model swapchain for
//! a few seconds.

use core::ffi::c_void;
use std::mem::ManuallyDrop;

use windows::core::Interface;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D12::{
    D3D12CreateDevice, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC,
    D3D12_COMMAND_QUEUE_FLAG_NONE, D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_FEATURE_DATA_D3D12_OPTIONS,
    D3D12_FEATURE_D3D12_OPTIONS, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_READBACK,
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_RANGE, D3D12_RESOURCE_BARRIER,
    D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_BARRIER_0,
    D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT,
    D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_TRANSITION_BARRIER,
    D3D12_TEXTURE_COPY_LOCATION, D3D12_TEXTURE_COPY_LOCATION_0, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
    D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
    ID3D12CommandAllocator, ID3D12CommandList, ID3D12CommandQueue, ID3D12Device, ID3D12Fence,
    ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIAdapter1, IDXGIFactory4, IDXGIOutput, IDXGISwapChain1, IDXGISwapChain3,
};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_DESCRIPTOR_HEAP_DESC, D3D12_DESCRIPTOR_HEAP_FLAG_NONE, D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use vgpu3d_tools::util::{destroy_window, make_window, pump_msgs, wide_str};

unsafe fn transition(
    r: &ID3D12Resource,
    before: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATES,
    after: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    let t = D3D12_RESOURCE_TRANSITION_BARRIER {
        pResource: ManuallyDrop::new(Some(r.clone())),
        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
        StateBefore: before,
        StateAfter: after,
    };
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: Default::default(),
        Anonymous: ManuallyDrop::into_inner(ManuallyDrop::new(D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(t),
        })),
    }
}

unsafe fn wait_fence(q: &ID3D12CommandQueue, f: &ID3D12Fence, v: &mut u64, evt: HANDLE) {
    *v += 1;
    let _ = q.Signal(f, *v);
    if f.GetCompletedValue() < *v {
        let _ = f.SetEventOnCompletion(*v, evt);
        let _ = WaitForSingleObject(evt, 5000) == WAIT_OBJECT_0;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let do_present = args.first().map(|s| s == "present").unwrap_or(false);

    // SAFETY: D3D12/DXGI calls use checked HRESULTs; resources stay alive for
    // their use and COM refcounts are released on Drop.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
        let adapter: IDXGIAdapter1 = factory.EnumAdapters1(0).unwrap();
        let ad = adapter.GetDesc1().unwrap();
        println!("[INFO] adapter: {}", wide_str(&ad.Description));

        let mut dev: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut dev).unwrap();
        let dev = dev.unwrap();
        println!("[PASS] D3D12CreateDevice");

        let mut opt = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
        let _ = dev.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS,
            &mut opt as *mut _ as *mut c_void,
            std::mem::size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS>() as u32,
        );
        println!(
            "[INFO] ResourceBindingTier={} TiledResourcesTier={}",
            opt.ResourceBindingTier.0, opt.TiledResourcesTier.0
        );

        let qd = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            Priority: 0,
            Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
            NodeMask: 0,
        };
        let queue: ID3D12CommandQueue = dev.CreateCommandQueue(&qd).unwrap();
        let alloc: ID3D12CommandAllocator = dev
            .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
            .unwrap();
        let list: ID3D12GraphicsCommandList = dev
            .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
            .unwrap();
        let fence: ID3D12Fence = dev.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let evt = CreateEventW(None, false, false, None).unwrap();
        let mut fv: u64 = 0;

        // 64x64 RGBA8 render target
        let hp = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let rd = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 64,
            Height: 64,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let mut rt: Option<ID3D12Resource> = None;
        dev.CreateCommittedResource(
            &hp,
            D3D12_HEAP_FLAG_NONE,
            &rd,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            None,
            &mut rt,
        )
        .unwrap();
        let rt = rt.unwrap();

        let rhp = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_READBACK,
            ..Default::default()
        };
        let bd = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 256 * 64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut rb: Option<ID3D12Resource> = None;
        dev.CreateCommittedResource(
            &rhp,
            D3D12_HEAP_FLAG_NONE,
            &bd,
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
            &mut rb,
        )
        .unwrap();
        let rb = rb.unwrap();

        let hd = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            NumDescriptors: 4,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        };
        let rtvs: windows::Win32::Graphics::Direct3D12::ID3D12DescriptorHeap =
            dev.CreateDescriptorHeap(&hd).unwrap();
        let h = rtvs.GetCPUDescriptorHandleForHeapStart();
        dev.CreateRenderTargetView(&rt, None, h);

        let color = [0.25f32, 0.5, 0.75, 1.0];
        list.ClearRenderTargetView(h, &color, None);
        let b = transition(&rt, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
        list.ResourceBarrier(&[b]);
        let dst = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(rb.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: windows::Win32::Graphics::Direct3D12::D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                        Width: 64,
                        Height: 64,
                        Depth: 1,
                        RowPitch: 256,
                    },
                },
            },
        };
        let src = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(rt.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
        list.Close().unwrap();
        let cl: ID3D12CommandList = list.cast().unwrap();
        queue.ExecuteCommandLists(&[Some(cl)]);
        wait_fence(&queue, &fence, &mut fv, evt);
        println!(
            "[INFO] fence completed {} (want {})",
            fence.GetCompletedValue(),
            fv
        );

        let mut px: *mut c_void = std::ptr::null_mut();
        let range = D3D12_RANGE { Begin: 0, End: 256 * 64 };
        rb.Map(0, Some(&range), Some(&mut px)).unwrap();
        let c = (px as *mut u8).add(32 * 256 + 32 * 4);
        let (c0, c1, c2, c3) = (*c, *c.add(1), *c.add(2), *c.add(3));
        let ok = (c0 as i32 - 64).abs() <= 1
            && (c1 as i32 - 128).abs() <= 1
            && (c2 as i32 - 191).abs() <= 1
            && c3 == 255;
        println!(
            "[{}] readback pixel {} {} {} {} (expect 64 128 191 255)",
            if ok { "PASS" } else { "FAIL" },
            c0, c1, c2, c3
        );
        rb.Unmap(0, None);
        if !ok {
            std::process::exit(1);
        }
        if !do_present {
            std::process::exit(0);
        }

        // flip-model swapchain: clear to cycling colours for 5 s
        let hwnd = make_window("d3d12test", 800, 600);
        let sd = DXGI_SWAP_CHAIN_DESC1 {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let sc1: IDXGISwapChain1 = factory
            .CreateSwapChainForHwnd(&queue, hwnd, &sd, None, None::<&IDXGIOutput>)
            .unwrap();
        let sc: IDXGISwapChain3 = sc1.cast().unwrap();
        let mut bb: Vec<ID3D12Resource> = Vec::new();
        let mut bh: Vec<D3D12_CPU_DESCRIPTOR_HANDLE> = Vec::new();
        let incr = dev.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
        for i in 0..2 {
            let b: ID3D12Resource = sc.GetBuffer(i).unwrap();
            let handle = D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: h.ptr + (i as usize + 1) * incr as usize,
            };
            dev.CreateRenderTargetView(&b, None, handle);
            bb.push(b);
            bh.push(handle);
        }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut frames: u32 = 0;
        while std::time::Instant::now() < end {
            pump_msgs(hwnd);
            let i = sc.GetCurrentBackBufferIndex() as usize;
            alloc.Reset().unwrap();
            list.Reset(&alloc, None).unwrap();
            let b = transition(&bb[i], D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET);
            list.ResourceBarrier(&[b]);
            let cc = [(frames % 120) as f32 / 120.0, 0.3, 0.6, 1.0];
            list.ClearRenderTargetView(bh[i], &cc, None);
            let b = transition(&bb[i], D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PRESENT);
            list.ResourceBarrier(&[b]);
            list.Close().unwrap();
            let cl: ID3D12CommandList = list.cast().unwrap();
            queue.ExecuteCommandLists(&[Some(cl)]);
            if sc.Present(1, Default::default()).is_err() {
                println!("[FAIL] Present");
                std::process::exit(1);
            }
            wait_fence(&queue, &fence, &mut fv, evt);
            frames += 1;
        }
        println!(
            "[PASS] presented {} frames ({:.1} fps)",
            frames,
            frames as f64 / 5.0
        );
        destroy_window(hwnd);
    }
}
