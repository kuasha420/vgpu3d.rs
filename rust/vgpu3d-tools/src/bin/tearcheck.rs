//! Rust port of `src/umd/tearcheck/tearcheck.c` — D3D11 flip/blt swapchain
//! tear detector: alternating red/blue full-window clear with a heavy pixel
//! shader, screen-capture worker counts mixed frames.
//! Usage: tearcheck [seconds [shader_loops [sync_interval [buffers [blt [fs]]]]]]

use core::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT, ID3D11Buffer, ID3D11ClassLinkage,
    ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
    ID3D11RenderTargetView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGIOutput, IDXGISwapChain1, DXGI_ERROR_DEVICE_REMOVED,
    DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE, DXGI_PRESENT,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_DISCARD,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::Threading::Sleep;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SetForegroundWindow, SetProcessDPIAware, SM_CXSCREEN, SM_CYSCREEN, WS_POPUP,
    WS_VISIBLE, WS_OVERLAPPEDWINDOW,
};

use vgpu3d_tools::tear::{spawn_capture_thread, TearCounters};
use vgpu3d_tools::util::{atoi, compile_shader, make_window_ansi, pump_msgs_any, tick_count64};

const SHADER_SRC: &str = "cbuffer C : register(b0) { float4 col; uint loops; uint3 pad; };\n\
float4 vs(uint id : SV_VertexID) : SV_Position {\n\
  float2 p = float2((id << 1) & 2, id & 2); return float4(p * float2(2, -2) + float2(-1, 1), 0, 1); }\n\
float4 ps(float4 pos : SV_Position) : SV_Target {\n\
  float a = pos.x * 0.001 + pos.y * 0.002;\n\
  [loop] for (uint i = 0; i < loops; i++) a = frac(sin(a * 12.9898 + i) * 43758.5453);\n\
  return col + a * 1e-6; }\n";

#[repr(C)]
struct Cb {
    col: [f32; 4],
    loops: u32,
    pad: [u32; 3],
}

unsafe fn removed_reason(dev: &ID3D11Device) -> u32 {
    let vt = windows::core::Interface::vtable(dev);
    (vt.GetDeviceRemovedReason)(windows::core::Interface::as_raw(dev)).0 as u32
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seconds = if args.len() > 1 { atoi(&args[1]) } else { 20 };
    let loops = if args.len() > 2 { atoi(&args[2]) as u32 } else { 400 };
    let interval = if args.len() > 3 { atoi(&args[3]) as u32 } else { 0 };
    let buffers = if args.len() > 4 { atoi(&args[4]) as u32 } else { 3 };
    let blt = if args.len() > 5 { atoi(&args[5]) } else { 0 };
    let fs = if args.len() > 6 { atoi(&args[6]) } else { 0 };

    // SAFETY: D3D11/DXGI/Win32 calls use checked results; the window, device
    // and swapchain stay alive until the capture worker has joined.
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
            "tearcheck",
            "tearcheck (D3D11)",
            Default::default(),
            style,
            x,
            y,
            w,
            h,
            true,
        );
        let _ = SetForegroundWindow(hwnd);

        let mut dev_opt: Option<ID3D11Device> = None;
        let mut ctx_opt: Option<ID3D11DeviceContext> = None;
        let r = D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE(null_mut()),
            Default::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev_opt),
            None,
            Some(&mut ctx_opt),
        );
        if r.is_err() {
            println!("[FAIL] D3D11CreateDevice");
            std::process::exit(1);
        }
        let dev = dev_opt.unwrap();
        let ctx = ctx_opt.unwrap();
        let xdev: IDXGIDevice = dev.cast().unwrap();
        let ad = xdev.GetAdapter().unwrap();
        let fac: IDXGIFactory2 = ad.GetParent().unwrap();

        let mut sd: DXGI_SWAP_CHAIN_DESC1 = std::mem::zeroed();
        sd.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        sd.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
        sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
        sd.BufferCount = if blt != 0 { 1 } else { buffers };
        sd.SwapEffect = if blt != 0 {
            DXGI_SWAP_EFFECT_DISCARD
        } else {
            DXGI_SWAP_EFFECT_FLIP_DISCARD
        };
        let sc: IDXGISwapChain1 = match fac.CreateSwapChainForHwnd(
            &dev,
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

        if fs == 2 {
            let mut hr: u32 = 0x8000_4005; // E_FAIL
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
            let _ = sc.ResizeBuffers(
                0,
                0,
                0,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG::default(),
            );
        }

        let vsb: ID3DBlob = match compile_shader(SHADER_SRC, "vs", "vs_5_0", "tearcheck") {
            Some(b) => b,
            None => {
                println!("[FAIL] shader compile");
                std::process::exit(1);
            }
        };
        let psb: ID3DBlob = match compile_shader(SHADER_SRC, "ps", "ps_5_0", "tearcheck") {
            Some(b) => b,
            None => {
                println!("[FAIL] shader compile");
                std::process::exit(1);
            }
        };
        let vbytes = std::slice::from_raw_parts(vsb.GetBufferPointer() as *const u8, vsb.GetBufferSize());
        let pbytes = std::slice::from_raw_parts(psb.GetBufferPointer() as *const u8, psb.GetBufferSize());
        let mut vs: Option<ID3D11VertexShader> = None;
        let mut ps: Option<ID3D11PixelShader> = None;
        let _ = dev.CreateVertexShader(vbytes, None::<&ID3D11ClassLinkage>, Some(&mut vs));
        let _ = dev.CreatePixelShader(pbytes, None::<&ID3D11ClassLinkage>, Some(&mut ps));
        let vs = vs.unwrap();
        let ps = ps.unwrap();
        let mut bd: D3D11_BUFFER_DESC = std::mem::zeroed();
        bd.ByteWidth = 32;
        bd.Usage = D3D11_USAGE_DEFAULT;
        bd.BindFlags = D3D11_BIND_CONSTANT_BUFFER.0 as u32;
        let mut cb_opt: Option<ID3D11Buffer> = None;
        let _ = dev.CreateBuffer(&bd, None, Some(&mut cb_opt));
        let cb = cb_opt.unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(TearCounters::default());
        let cap = spawn_capture_thread(hwnd, "tearcheck", stop.clone(), stats.clone());

        let start = tick_count64();
        let end = start + seconds as u64 * 1000;
        let mut frame: u32 = 0;
        while tick_count64() < end {
            pump_msgs_any();
            // adapter restarts (driver updates) remove the device; stop cleanly
            let bb_res = sc.GetBuffer::<ID3D11Texture2D>(0);
            let mut hr_val: u32 = 0;
            let mut failed = false;
            let mut bb: Option<ID3D11Texture2D> = None;
            match bb_res {
                Ok(b) => bb = Some(b),
                Err(e) => {
                    hr_val = e.code().0 as u32;
                    failed = true;
                }
            }
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            if !failed {
                if let Err(e) = dev.CreateRenderTargetView(
                    bb.as_ref().unwrap(),
                    None,
                    Some(&mut rtv),
                ) {
                    hr_val = e.code().0 as u32;
                    failed = true;
                }
            }
            if failed {
                println!(
                    "device lost: 0x{:08x} (removed reason 0x{:08x})",
                    hr_val,
                    removed_reason(&dev)
                );
                break;
            }
            let bb = bb.unwrap();
            let rtv = rtv.unwrap();
            let mut td: D3D11_TEXTURE2D_DESC = std::mem::zeroed();
            bb.GetDesc(&mut td);
            let odd = (frame & 1) != 0;
            let c = Cb {
                col: [
                    if odd { 0.0 } else { 1.0 },
                    0.0,
                    if odd { 1.0 } else { 0.0 },
                    1.0,
                ],
                loops,
                pad: [0; 3],
            };
            ctx.UpdateSubresource(&cb, 0, None, &c as *const _ as *const c_void, 0, 0);
            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: td.Width as f32,
                Height: td.Height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None::<&ID3D11DepthStencilView>);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&vs, None);
            ctx.PSSetShader(&ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
            ctx.Draw(3, 0);
            drop(rtv);
            drop(bb);
            let phr = sc.Present(interval, DXGI_PRESENT(0));
            if phr == DXGI_ERROR_DEVICE_REMOVED || phr == DXGI_ERROR_DEVICE_RESET {
                println!(
                    "device lost at present: 0x{:08x} (removed reason 0x{:08x})",
                    phr.0 as u32,
                    removed_reason(&dev)
                );
                break;
            }
            frame += 1;
        }
        if fs == 2 {
            let _ = sc.SetFullscreenState(false, None::<&IDXGIOutput>);
        }
        stop.store(true, Ordering::SeqCst);
        let _ = cap.join();
        let secs = (tick_count64() - start) as f64 / 1000.0;
        println!(
            "frames {} ({:.1} fps, {} shader loops, interval {}, {} buffers, {})",
            frame,
            frame as f64 / secs,
            loops,
            interval,
            buffers,
            if blt != 0 { "blt model" } else { "flip model" }
        );
        println!("fs {}", fs);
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
