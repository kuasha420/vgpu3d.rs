//! Rust port of `src/umd/d3d11test/d3d11test.c` — headless D3D11 smoke test.

use core::ffi::c_void;

use windows::core::{Interface, PCSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIEWPORT,
    ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
    D3D11CreateDevice,
};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameA, LoadLibraryA};

use vgpu3d_tools::util::{cstr, qpc, qpf, wide_str};

const W: u32 = 256;
const H: u32 = 256;

static SRC: &str = "struct V { float4 pos : SV_Position; float4 col : COLOR; };\nV vs(uint id : SV_VertexID) {\n  V o; float2 p[3] = { float2(-0.5,-0.5), float2(0.0,0.5), float2(0.5,-0.5) };\n  o.pos = float4(p[id], 0, 1); o.col = float4(1, 0.5, 0, 1); return o; }\nfloat4 ps(V i) : SV_Target { return i.col; }\n";

unsafe fn compile(entry: &str, target: &str) -> Option<ID3DBlob> {
    let mut ez = entry.as_bytes().to_vec();
    ez.push(0);
    let mut tz = target.as_bytes().to_vec();
    tz.push(0);
    let mut src_z = SRC.as_bytes().to_vec();
    src_z.push(0);
    let mut blob: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    let r = D3DCompile(
        SRC.as_ptr() as *const c_void,
        SRC.len(),
        PCSTR::from_raw(c"d3d11test".as_ptr() as *const u8),
        None,
        None::<&ID3DInclude>,
        PCSTR::from_raw(ez.as_ptr()),
        PCSTR::from_raw(tz.as_ptr()),
        0,
        0,
        &mut blob,
        Some(&mut err),
    );
    let _ = src_z;
    if r.is_err() {
        let msg = err.map(|b| {
            cstr(b.GetBufferPointer() as *const u8)
        }).unwrap_or_else(|| "?".to_string());
        println!("[FAIL] compile {}: {}", entry, msg);
        return None;
    }
    blob
}

fn main() {
    // SAFETY: direct Win32/D3D11 calls with checked HRESULTs; handles stay live in scope.
    unsafe {
        let mut path = [0u8; 260];
        let n = GetModuleFileNameA(None, &mut path);
        let _ = n;
        println!(
            "[INFO] d3d11.dll loaded from {}",
            cstr(path.as_ptr())
        );
        let _ = LoadLibraryA(PCSTR::from_raw(c"d3dcompiler_47.dll".as_ptr() as *const u8));

        let want = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut dev: Option<ID3D11Device> = None;
        let mut ctx: Option<ID3D11DeviceContext> = None;
        let mut fl = D3D_FEATURE_LEVEL(0);
        let hr = D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE(std::ptr::null_mut()),
            Default::default(),
            Some(&want),
            D3D11_SDK_VERSION,
            Some(&mut dev),
            Some(&mut fl),
            Some(&mut ctx),
        );
        if let Err(e) = hr {
            println!("[FAIL] D3D11CreateDevice -> 0x{:08x}", e.code().0 as u32);
            std::process::exit(1);
        }
        let dev = dev.unwrap();
        let ctx = ctx.unwrap();
        println!(
            "[PASS] D3D11CreateDevice, feature level {:x}.{:x}",
            (fl.0 >> 12) & 0xf,
            (fl.0 >> 8) & 0xf
        );

        if let Ok(dxgi_dev) = dev.cast::<IDXGIDevice>() {
            if let Ok(ad) = dxgi_dev.GetAdapter() {
                if let Ok(desc) = ad.GetDesc() {
                    println!(
                        "[INFO] adapter: {} (vendor 0x{:04x} device 0x{:04x}, {} MiB dedicated)",
                        wide_str(&desc.Description),
                        desc.VendorId,
                        desc.DeviceId,
                        desc.DedicatedVideoMemory >> 20
                    );
                }
            }
        }

        let vsb = compile("vs", "vs_5_0").unwrap_or_else(|| std::process::exit(1));
        let psb = compile("ps", "ps_5_0").unwrap_or_else(|| std::process::exit(1));
        let vbytes = std::slice::from_raw_parts(vsb.GetBufferPointer() as *const u8, vsb.GetBufferSize());
        let pbytes = std::slice::from_raw_parts(psb.GetBufferPointer() as *const u8, psb.GetBufferSize());
        let mut vs = None;
        let mut ps = None;
        let hr = dev.CreateVertexShader(vbytes, None, Some(&mut vs as *mut _));
        if let Err(e) = hr {
            println!("[FAIL] CreateVertexShader -> 0x{:08x}", e.code().0 as u32);
            std::process::exit(1);
        }
        let hr = dev.CreatePixelShader(pbytes, None, Some(&mut ps as *mut _));
        if let Err(e) = hr {
            println!("[FAIL] CreatePixelShader -> 0x{:08x}", e.code().0 as u32);
            std::process::exit(1);
        }
        let vs = vs.unwrap();
        let ps = ps.unwrap();
        println!("[PASS] shaders created");

        let mut td = D3D11_TEXTURE2D_DESC {
            Width: W,
            Height: H,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut rt: Option<ID3D11Texture2D> = None;
        let mut st: Option<ID3D11Texture2D> = None;
        if let Err(e) = dev.CreateTexture2D(&td, None, Some(&mut rt as *mut Option<ID3D11Texture2D>)) {
            println!("[FAIL] CreateTexture2D (RT) -> 0x{:08x}", e.code().0 as u32);
            std::process::exit(1);
        }
        td.Usage = D3D11_USAGE_STAGING;
        td.BindFlags = 0;
        td.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        if let Err(e) = dev.CreateTexture2D(&td, None, Some(&mut st as *mut Option<ID3D11Texture2D>)) {
            println!("[FAIL] CreateTexture2D (staging) -> 0x{:08x}", e.code().0 as u32);
            std::process::exit(1);
        }
        let rt = rt.unwrap();
        let st = st.unwrap();
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        if let Err(e) = dev.CreateRenderTargetView(&rt, None, Some(&mut rtv as *mut Option<ID3D11RenderTargetView>)) {
            println!("[FAIL] CreateRenderTargetView -> 0x{:08x}", e.code().0 as u32);
            std::process::exit(1);
        }
        let rtv = rtv.unwrap();

        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: W as f32,
            Height: H as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let clear = [0.0f32, 0.25f32, 1.0f32, 1.0f32];
        let f = qpf();
        let mut t0 = 0i64;
        let mut fails = 0;
        let mut m: windows::Win32::Graphics::Direct3D11::D3D11_MAPPED_SUBRESOURCE =
            std::mem::zeroed();
        for iter in 0..101 {
            if iter == 1 {
                t0 = qpc();
            }
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None::<&windows::Win32::Graphics::Direct3D11::ID3D11DepthStencilView>);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.ClearRenderTargetView(&rtv, &clear);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&vs, None);
            ctx.PSSetShader(&ps, None);
            ctx.Draw(3, 0);
            ctx.CopyResource(&st, &rt);
            if let Err(e) = ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m as *mut _)) {
                println!("[FAIL] Map staging -> 0x{:08x}", e.code().0 as u32);
                std::process::exit(1);
            }
            if iter == 0 {
                let base = m.pData as *const u8;
                let c = base.add((H / 2) as usize * m.RowPitch as usize + (W / 2) as usize * 4);
                let e = base.add(4 * m.RowPitch as usize + 4 * 4);
                // SAFETY: pointing inside the mapped staging texture rows.
                let (c0, c1, c2, c3) = (*c, *c.add(1), *c.add(2), *c.add(3));
                let (e0, e1, e2, e3) = (*e, *e.add(1), *e.add(2), *e.add(3));
                println!(
                    "[INFO] center pixel {:02x} {:02x} {:02x} {:02x}, corner pixel {:02x} {:02x} {:02x} {:02x}",
                    c0, c1, c2, c3, e0, e1, e2, e3
                );
                let ok_c = c0 == 0xff && (0x7e..=0x81).contains(&c1) && c2 == 0x00;
                let ok_e = e0 == 0x00 && (0x3f..=0x41).contains(&e1) && e2 == 0xff;
                println!("[{}] triangle pixel (orange) correct", if ok_c { "PASS" } else { "FAIL" });
                println!("[{}] clear pixel (blue) correct", if ok_e { "PASS" } else { "FAIL" });
                if !ok_c {
                    fails += 1;
                }
                if !ok_e {
                    fails += 1;
                }
            }
            ctx.Unmap(&st, 0);
        }
        let t1 = qpc();
        println!(
            "[INFO] 100 x (clear+draw+copy+map readback): {:.3} ms each",
            (t1 - t0) as f64 * 1000.0 / f as f64 / 100.0
        );
        println!(
            "RESULT: {}",
            if fails != 0 { "FAILED" } else { "all checks passed" }
        );
        std::process::exit(if fails != 0 { 1 } else { 0 });
    }
}
