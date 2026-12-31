//! Rust port of `src/umd/blttest/blttest.c` — windowed blt-model D3D11
//! swapchain (DXGI_SWAP_EFFECT_DISCARD) that clears to a solid colour every
//! frame; tests the classic redirected (blt) present path through DWM.
//! Usage: blttest [seconds [sync_interval [fullscreen [draw [buffers]]]]]
//! (default 30 s, interval 1, windowed).

use core::ffi::c_void;

use windows::core::{Interface, PCSTR};
use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_RESOURCE_MISC_SHARED, D3D11_RTV_DIMENSION_TEXTURE2D,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_VIEWPORT, D3D11CreateDeviceAndSwapChain,
    ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_NOT_CURRENTLY_AVAILABLE, DXGI_SWAP_CHAIN_DESC,
    DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGISwapChain,
};
use windows::Win32::System::Diagnostics::Debug::OutputDebugStringA;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
use windows::Win32::UI::WindowsAndMessaging::MessageBoxA;

use vgpu3d_tools::util::{make_window, pump_msgs, wide_str};

const SHADER_SRC: &str = "struct V { float4 pos : SV_Position; float4 col : COLOR; };
V vs(uint id : SV_VertexID) {
  V o; float2 p[3] = { float2(-0.5,-0.5), float2(0.0,0.5), float2(0.5,-0.5) };
  o.pos = float4(p[id], 0, 1); o.col = float4(0, 0.5, 1, 1); return o; }
float4 ps(V i) : SV_Target { return i.col; }
";

unsafe fn dbg(msg: &str) {
    let mut z = msg.as_bytes().to_vec();
    z.push(0);
    OutputDebugStringA(PCSTR::from_raw(z.as_ptr()));
}

unsafe fn compile(src: &str, entry: &str, target: &str) -> Option<ID3DBlob> {
    let mut ez = entry.as_bytes().to_vec();
    ez.push(0);
    let mut tz = target.as_bytes().to_vec();
    tz.push(0);
    let mut blob: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    let r = D3DCompile(
        src.as_ptr() as *const c_void,
        src.len(),
        PCSTR::from_raw(c"blttest".as_ptr() as *const u8),
        None,
        None::<&ID3DInclude>,
        PCSTR::from_raw(ez.as_ptr()),
        PCSTR::from_raw(tz.as_ptr()),
        0,
        0,
        &mut blob,
        Some(&mut err),
    );
    if r.is_err() {
        None
    } else {
        blob
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |i: usize, def: i64| -> i64 {
        args.get(i).and_then(|s| s.parse::<i64>().ok()).unwrap_or(def)
    };
    let seconds = get(0, 30);
    let interval = get(1, 1) as u32;
    let fullscreen = get(2, 0) != 0;
    let draw_n = get(3, 0);
    let draw = draw_n != 0;
    let buffers = get(4, 1) as u32;

    // SAFETY: D3D11/DXGI calls run against a live window; COM objects stay alive
    // until the function returns and are released by Drop.
    unsafe {
        let hwnd = make_window("blttest (blt-model D3D11)", 640, 400);

        let mut sd = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: Default::default(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: if buffers != 0 { buffers } else { 1 },
            OutputWindow: hwnd,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: 0,
        };
        sd.BufferDesc.Width = 0;
        sd.BufferDesc.Height = 0;
        sd.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;

        let mut sc: Option<IDXGISwapChain> = None;
        let mut dev: Option<ID3D11Device> = None;
        let mut ctx: Option<ID3D11DeviceContext> = None;
        let hr = D3D11CreateDeviceAndSwapChain(
            None::<&windows::Win32::Graphics::Dxgi::IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE(std::ptr::null_mut()),
            Default::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&sd as *const _),
            Some(&mut sc as *mut _),
            Some(&mut dev as *mut _),
            None,
            Some(&mut ctx as *mut _),
        );
        if let Err(e) = hr {
            let _ = MessageBoxA(
                None,
                PCSTR::from_raw(c"CreateDeviceAndSwapChain failed".as_ptr() as *const u8),
                PCSTR::from_raw(c"blttest".as_ptr() as *const u8),
                Default::default(),
            );
            let _ = e;
            std::process::exit(1);
        }
        let sc = sc.unwrap();
        let dev = dev.unwrap();
        let ctx = ctx.unwrap();

        if fullscreen {
            // fullscreen needs the foreground window; retry while a helper may still be raising it
            for _ in 0..50 {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
                match sc.SetFullscreenState(true, None::<&windows::Win32::Graphics::Dxgi::IDXGIOutput>) {
                    Ok(()) => break,
                    Err(e) if e.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE => {
                        windows::Win32::System::Threading::Sleep(200);
                    }
                    Err(_) => break,
                }
            }
            dbg("blttest: SetFullscreenState done\n");
            let _ = sc.ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, Default::default());
        }

        let bb: ID3D11Texture2D = sc.GetBuffer(0).unwrap();
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        if draw_n > 1 {
            let rd = windows::Win32::Graphics::Direct3D11::D3D11_RENDER_TARGET_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            let hr = dev.CreateRenderTargetView(&bb, Some(&rd as *const _), Some(&mut rtv as *mut _));
            let code = hr.err().map(|e| e.code().0 as u32).unwrap_or(0);
            let m = format!("blttest: sRGB RTV hr=0x{:08x}\n", code);
            dbg(&m);
            if code != 0 {
                let _ = dev.CreateRenderTargetView(&bb, None, Some(&mut rtv as *mut _));
            }
        } else {
            let _ = dev.CreateRenderTargetView(&bb, None, Some(&mut rtv as *mut _));
        }
        let rtv = rtv.unwrap();

        let mut vs: Option<windows::Win32::Graphics::Direct3D11::ID3D11VertexShader> = None;
        let mut ps: Option<windows::Win32::Graphics::Direct3D11::ID3D11PixelShader> = None;
        if draw {
            let dc = LoadLibraryA(PCSTR::from_raw(c"d3dcompiler_47.dll".as_ptr() as *const u8))
                .unwrap_or_default();
            let _ = GetProcAddress(dc, PCSTR::from_raw(c"D3DCompile".as_ptr() as *const u8));
            let vsb = compile(SHADER_SRC, "vs", "vs_5_0");
            let psb = compile(SHADER_SRC, "ps", "ps_5_0");
            let (vsb, psb) = match (vsb, psb) {
                (Some(a), Some(b)) => (a, b),
                _ => {
                    dbg("blttest: shader compile failed\n");
                    std::process::exit(1);
                }
            };
            let vbytes = std::slice::from_raw_parts(
                vsb.GetBufferPointer() as *const u8,
                vsb.GetBufferSize(),
            );
            let pbytes = std::slice::from_raw_parts(
                psb.GetBufferPointer() as *const u8,
                psb.GetBufferSize(),
            );
            let _ = dev.CreateVertexShader(vbytes, None, Some(&mut vs as *mut _));
            let _ = dev.CreatePixelShader(pbytes, None, Some(&mut ps as *mut _));
        }

        let mut bbd = D3D11_TEXTURE2D_DESC::default();
        bb.GetDesc(&mut bbd);
        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: bbd.Width as f32,
            Height: bbd.Height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };

        let end = std::time::Instant::now() + std::time::Duration::from_millis((seconds * 1000) as u64);
        let mut frame: u32 = 0;
        while std::time::Instant::now() < end {
            pump_msgs(hwnd);
            let c = [
                1.0f32,
                0.4f32 + 0.1f32 * (((frame / 30) & 1) as f32),
                0.0f32,
                1.0f32,
            ];
            ctx.ClearRenderTargetView(&rtv, &c);
            if draw {
                ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
                ctx.RSSetViewports(Some(&[vp]));
                ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                ctx.VSSetShader(vs.as_ref().unwrap(), None);
                ctx.PSSetShader(ps.as_ref().unwrap(), None);
                ctx.Draw(3, 0);
            }
            let _ = sc.Present(interval, Default::default());
            frame += 1;
            let _ = &c;
        }
        if fullscreen {
            let _ = sc.SetFullscreenState(false, None::<&windows::Win32::Graphics::Dxgi::IDXGIOutput>);
        }
        let note = format!(
            "blttest frames={} fps={:.1} interval={} fullscreen={} draw={}\n",
            frame,
            frame as f64 / seconds as f64,
            interval,
            if fullscreen { 1 } else { 0 },
            if draw { 1 } else { 0 }
        );
        dbg(&note);
        let _ = (HANDLE::default(), D3D11_RESOURCE_MISC_SHARED, D3D11_BIND_RENDER_TARGET, wide_str(&[]), Interface::as_raw(&bb));
    }
}
