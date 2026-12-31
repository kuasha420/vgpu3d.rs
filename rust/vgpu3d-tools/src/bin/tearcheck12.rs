//! Rust port of `src/umd/tearcheck/tearcheck12.cpp` — D3D12 flip-model
//! tear detector (presents through vkd3d-proton / Vulkan Win32 WSI).
//! Usage: tearcheck12 [seconds [shader_loops [sync_interval [buffers [fs]]]]]

use core::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::{
    D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D12::{
    D3D12CreateDevice, D3D12_BLEND_DESC, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC,
    D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_DESCRIPTOR_HEAP_DESC, D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
    D3D12_DESCRIPTOR_HEAP_TYPE_RTV, D3D12_FENCE_FLAG_NONE, D3D12_FILL_MODE_SOLID,
    D3D12_GRAPHICS_PIPELINE_STATE_DESC, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
    D3D12_RASTERIZER_DESC, D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_0,
    D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
    D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET,
    D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_ROOT_CONSTANTS, D3D12_ROOT_PARAMETER,
    D3D12_ROOT_PARAMETER_0, D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
    D3D12_ROOT_SIGNATURE_DESC, D3D12_ROOT_SIGNATURE_FLAGS, D3D12_SHADER_BYTECODE,
    D3D12_SHADER_VISIBILITY_PIXEL, D3D12_VIEWPORT, D3D_ROOT_SIGNATURE_VERSION_1,
    D3D12SerializeRootSignature, ID3D12CommandAllocator, ID3D12CommandList, ID3D12CommandQueue,
    ID3D12DescriptorHeap, ID3D12Device, ID3D12Fence, ID3D12GraphicsCommandList,
    ID3D12PipelineState, ID3D12Resource, ID3D12RootSignature,
};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_CULL_MODE_NONE, D3D12_COLOR_WRITE_ENABLE_ALL,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory4, IDXGIOutput, IDXGISwapChain1, IDXGISwapChain3,
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
    DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::Threading::{CreateEventW, Sleep, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SetForegroundWindow, SetProcessDPIAware, SM_CXSCREEN, SM_CYSCREEN, WS_POPUP,
    WS_VISIBLE, WS_OVERLAPPEDWINDOW,
};

use vgpu3d_tools::tear::{spawn_capture_thread, TearCounters};
use vgpu3d_tools::util::{atoi, compile_shader, make_window_ansi, pump_msgs_any, tick_count64};

const SHADER_SRC: &str = "cbuffer C : register(b0) { float4 col; uint loops; };\n\
float4 vs(uint id : SV_VertexID) : SV_Position {\n\
  float2 p = float2((id << 1) & 2, id & 2); return float4(p * float2(2, -2) + float2(-1, 1), 0, 1); }\n\
float4 ps(float4 pos : SV_Position) : SV_Target {\n\
  float a = pos.x * 0.001 + pos.y * 0.002;\n\
  [loop] for (uint i = 0; i < loops; i++) a = frac(sin(a * 12.9898 + i) * 43758.5453);\n\
  return col + a * 1e-6; }\n";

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

unsafe fn removed_reason(dev: &ID3D12Device) -> u32 {
    let vt = windows::core::Interface::vtable(dev);
    (vt.GetDeviceRemovedReason)(windows::core::Interface::as_raw(dev)).0 as u32
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seconds = if args.len() > 1 { atoi(&args[1]) } else { 20 };
    let loops = if args.len() > 2 { atoi(&args[2]) as u32 } else { 400 };
    let interval = if args.len() > 3 { atoi(&args[3]) as u32 } else { 0 };
    let mut buffers = if args.len() > 4 { atoi(&args[4]) as u32 } else { 3 };
    if !(2..=4).contains(&buffers) {
        buffers = 3;
    }
    let fs = if args.len() > 5 { atoi(&args[5]) } else { 0 };

    // SAFETY: D3D12/DXGI/Win32 calls use checked results; the window, device,
    // swapchain and per-buffer resources stay alive until the capture worker has joined.
    unsafe {
        let _ = SetProcessDPIAware();
        let (x, y, w, h) = if fs != 0 {
            (
                0,
                0,
                GetSystemMetrics(SM_CXSCREEN),
                GetSystemMetrics(SM_CYSCREEN),
            )
        } else {
            (100, 100, 1600, 900)
        };
        let style = if fs != 0 {
            WS_POPUP | WS_VISIBLE
        } else {
            WS_OVERLAPPEDWINDOW | WS_VISIBLE
        };
        let hwnd = make_window_ansi(
            "tearcheck12",
            "tearcheck12 (flip-model D3D12)",
            Default::default(),
            style,
            x,
            y,
            w,
            h,
            true,
        );
        let _ = SetForegroundWindow(hwnd);

        let mut dev_opt: Option<ID3D12Device> = None;
        if D3D12CreateDevice(None::<&windows::core::IUnknown>, D3D_FEATURE_LEVEL_11_0, &mut dev_opt).is_err() || dev_opt.is_none() {
            println!("[FAIL] D3D12CreateDevice");
            std::process::exit(1);
        }
        let dev = dev_opt.unwrap();
        let qd = D3D12_COMMAND_QUEUE_DESC::default();
        let queue: ID3D12CommandQueue = dev.CreateCommandQueue(&qd).unwrap();
        let fac: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
        let sd = DXGI_SWAP_CHAIN_DESC1 {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: buffers,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let sc1: IDXGISwapChain1 = match fac.CreateSwapChainForHwnd(
            &queue,
            hwnd,
            &sd,
            None,
            None::<&IDXGIOutput>,
        ) {
            Ok(s) => s,
            Err(_) => {
                println!("[FAIL] CreateSwapChainForHwnd");
                std::process::exit(1);
            }
        };
        let sc: IDXGISwapChain3 = sc1.cast().unwrap();
        if fs == 2 {
            let mut hr: u32 = 0x8000_4005;
            for _ in 0..50 {
                let _ = SetForegroundWindow(hwnd);
                match sc.SetFullscreenState(true, None::<&IDXGIOutput>) {
                    Ok(()) => {
                        hr = 0;
                        break;
                    }
                    Err(e) => {
                        hr = e.code().0 as u32;
                        if e.code() != DXGI_ERROR_NOT_CURRENTLY_AVAILABLE {
                            break;
                        }
                    }
                }
                Sleep(200);
            }
            println!("SetFullscreenState hr=0x{:08x}", hr);
            let _ = sc.ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG::default());
        }

        let hd = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            NumDescriptors: buffers,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        };
        let heap: ID3D12DescriptorHeap = dev.CreateDescriptorHeap(&hd).unwrap();
        let inc = dev.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
        let mut bb: Vec<ID3D12Resource> = Vec::new();
        let mut alloc: Vec<ID3D12CommandAllocator> = Vec::new();
        let mut used = vec![0u64; buffers as usize];
        let base_h = heap.GetCPUDescriptorHandleForHeapStart();
        for i in 0..buffers {
            let b: ID3D12Resource = sc.GetBuffer(i).unwrap();
            let h = D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: base_h.ptr + i as usize * inc as usize,
            };
            dev.CreateRenderTargetView(&b, None, h);
            alloc.push(dev.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap());
            bb.push(b);
        }
        let rd = bb[0].GetDesc();

        let rp = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                    Num32BitValues: 5,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        };
        let rsd = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 1,
            pParameters: &rp,
            NumStaticSamplers: 0,
            pStaticSamplers: null_mut(),
            Flags: D3D12_ROOT_SIGNATURE_FLAGS(0),
        };
        let mut rsb: Option<ID3DBlob> = None;
        let _ = D3D12SerializeRootSignature(
            &rsd,
            D3D_ROOT_SIGNATURE_VERSION_1,
            &mut rsb,
            None::<*mut Option<ID3DBlob>>,
        );
        let rsb = rsb.unwrap();
        let rbytes = std::slice::from_raw_parts(rsb.GetBufferPointer() as *const u8, rsb.GetBufferSize());
        let rs: ID3D12RootSignature = dev.CreateRootSignature(0, rbytes).unwrap();

        let vsb = match compile_shader(SHADER_SRC, "vs", "vs_5_0", "tearcheck12") {
            Some(b) => b,
            None => {
                println!("[FAIL] shader compile");
                std::process::exit(1);
            }
        };
        let psb = match compile_shader(SHADER_SRC, "ps", "ps_5_0", "tearcheck12") {
            Some(b) => b,
            None => {
                println!("[FAIL] shader compile");
                std::process::exit(1);
            }
        };
        let mut pd = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(rs.clone())),
            VS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: vsb.GetBufferPointer(),
                BytecodeLength: vsb.GetBufferSize(),
            },
            PS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: psb.GetBufferPointer(),
                BytecodeLength: psb.GetBufferSize(),
            },
            BlendState: D3D12_BLEND_DESC::default(),
            ..Default::default()
        };
        pd.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
        pd.SampleMask = u32::MAX;
        pd.RasterizerState = D3D12_RASTERIZER_DESC::default();
        pd.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
        pd.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
        pd.RasterizerState.DepthClipEnable = windows::core::BOOL(1);
        pd.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
        pd.NumRenderTargets = 1;
        pd.RTVFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
        pd.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
        let pso: ID3D12PipelineState = match dev.CreateGraphicsPipelineState(&pd) {
            Ok(p) => p,
            Err(_) => {
                println!("[FAIL] CreateGraphicsPipelineState");
                std::process::exit(1);
            }
        };
        let cl: ID3D12GraphicsCommandList = dev
            .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc[0], Some(&pso))
            .unwrap();
        let _ = cl.Close();
        let list_dyn: ID3D12CommandList = cl.cast().unwrap();
        let fence: ID3D12Fence = dev.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let ev = CreateEventW(None, false, false, None).unwrap();
        let mut fv: u64 = 0;

        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(TearCounters::default());
        let cap = spawn_capture_thread(hwnd, "tearcheck12", stop.clone(), stats.clone());

        let start = tick_count64();
        let end = start + seconds as u64 * 1000;
        let mut frame: u32 = 0;
        while tick_count64() < end {
            pump_msgs_any();
            let i = sc.GetCurrentBackBufferIndex() as usize;
            if fence.GetCompletedValue() < used[i] {
                let _ = fence.SetEventOnCompletion(used[i], ev);
                let _ = WaitForSingleObject(ev, u32::MAX);
            }
            let _ = alloc[i].Reset();
            let _ = cl.Reset(&alloc[i], Some(&pso));
            let b = transition(&bb[i], D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET);
            cl.ResourceBarrier(&[b]);
            let h = D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: base_h.ptr + i * inc as usize,
            };
            cl.OMSetRenderTargets(1, Some(&h), false, None::<*const D3D12_CPU_DESCRIPTOR_HANDLE>);
            let vp = D3D12_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: rd.Width as f32,
                Height: rd.Height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            let sr = RECT {
                left: 0,
                top: 0,
                right: rd.Width as i32,
                bottom: rd.Height as i32,
            };
            cl.RSSetViewports(&[vp]);
            cl.RSSetScissorRects(&[sr]);
            cl.SetGraphicsRootSignature(&rs);
            let odd = (frame & 1) != 0;
            let col: [f32; 4] = [
                if odd { 0.0 } else { 1.0 },
                0.0,
                if odd { 1.0 } else { 0.0 },
                1.0,
            ];
            cl.SetGraphicsRoot32BitConstants(0, 4, col.as_ptr() as *const c_void, 0);
            cl.SetGraphicsRoot32BitConstants(0, 1, &loops as *const u32 as *const c_void, 4);
            cl.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            cl.DrawInstanced(3, 1, 0, 0);
            let b2 = transition(&bb[i], D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PRESENT);
            cl.ResourceBarrier(&[b2]);
            let _ = cl.Close();
            queue.ExecuteCommandLists(&[Some(list_dyn.clone())]);
            let phr = sc.Present(interval, DXGI_PRESENT(0));
            if phr == DXGI_ERROR_DEVICE_REMOVED || phr == DXGI_ERROR_DEVICE_RESET {
                println!(
                    "device lost at present: 0x{:08x} (removed reason 0x{:08x})",
                    phr.0 as u32,
                    removed_reason(&dev)
                );
                break;
            }
            let _ = queue.Signal(&fence, fv + 1);
            fv += 1;
            used[i] = fv;
            frame += 1;
        }
        let _ = queue.Signal(&fence, fv + 1);
        fv += 1;
        let _ = fence.SetEventOnCompletion(fv, ev);
        let _ = WaitForSingleObject(ev, 5000);
        if fs == 2 {
            let _ = sc.SetFullscreenState(false, None::<&IDXGIOutput>);
        }
        stop.store(true, Ordering::SeqCst);
        let _ = cap.join();
        let secs = (tick_count64() - start) as f64 / 1000.0;
        println!(
            "frames {} ({:.1} fps, {} shader loops, interval {}, {} buffers, fs {})",
            frame,
            frame as f64 / secs,
            loops,
            interval,
            buffers,
            fs
        );
        let (captures, red, blue, mixed, other) = stats.read();
        println!(
            "captures {}: red {}, blue {}, mixed {}, mostly-other {}",
            captures, red, blue, mixed, other
        );
        println!(
            "[{}] mixed-frame captures: {} of {}",
            if mixed != 0 { "FAIL" } else { "PASS" },
            mixed,
            captures
        );
        std::process::exit(if mixed != 0 { 2 } else { 0 });
    }
}
