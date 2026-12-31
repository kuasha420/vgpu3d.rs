//! Rust port of `src/umd/sharetest/sharetest.c` — cross-process D3D11 shared
//! texture with a child-process pixel check.
//! Usage: sharetest                 parent create + open in child process
//!        sharetest child <handle>  child side

use core::ffi::c_void;

use windows::core::{BOOL, Interface};
use windows::Win32::Foundation::{HMODULE, HANDLE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_SHARED, D3D11_CPU_ACCESS_READ,
    D3D11_MAP_READ, D3D11_QUERY_DESC, D3D11_QUERY_EVENT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Device,
    ID3D11DeviceContext, ID3D11Query, ID3D11RenderTargetView, ID3D11Texture2D,
    D3D11CreateDevice,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIResource;
use windows::Win32::System::Threading::Sleep;

const W: u32 = 64;
const H: u32 = 64;
const CLEAR: [f32; 4] = [0.25, 0.5, 0.75, 1.0];

unsafe fn create_device() -> Option<(ID3D11Device, ID3D11DeviceContext)> {
    let mut dev: Option<ID3D11Device> = None;
    let mut ctx: Option<ID3D11DeviceContext> = None;
    let hr = D3D11CreateDevice(
        None::<&windows::Win32::Graphics::Dxgi::IDXGIAdapter>,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE(std::ptr::null_mut()),
        Default::default(),
        None,
        D3D11_SDK_VERSION,
        Some(&mut dev),
        None,
        Some(&mut ctx),
    );
    match hr {
        Ok(()) => Some((dev.unwrap(), ctx.unwrap())),
        Err(e) => {
            println!("[FAIL] D3D11CreateDevice -> 0x{:08x}", e.code().0 as u32);
            None
        }
    }
}

unsafe fn read_pixel(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    px: &mut [u8; 4],
) -> bool {
    let mut d: D3D11_TEXTURE2D_DESC = std::mem::zeroed();
    tex.GetDesc(&mut d);
    d.Usage = D3D11_USAGE_STAGING;
    d.BindFlags = 0;
    d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    d.MiscFlags = 0;
    let mut st: Option<ID3D11Texture2D> = None;
    if let Err(e) = dev.CreateTexture2D(&d, None, Some(&mut st as *mut Option<ID3D11Texture2D>)) {
        println!("[FAIL] staging CreateTexture2D 0x{:08x}", e.code().0 as u32);
        return false;
    }
    let st = st.unwrap();
    ctx.CopyResource(&st, tex);
    let mut m: windows::Win32::Graphics::Direct3D11::D3D11_MAPPED_SUBRESOURCE =
        std::mem::zeroed();
    if let Err(e) = ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m as *mut _)) {
        println!("[FAIL] Map 0x{:08x}", e.code().0 as u32);
        return false;
    }
    let p = m.pData as *const u8;
    px[0] = *p;
    px[1] = *p.add(1);
    px[2] = *p.add(2);
    px[3] = *p.add(3);
    ctx.Unmap(&st, 0);
    true
}

unsafe fn check(what: &str, px: &[u8; 4]) -> bool {
    let ok = px[0].abs_diff(0xbf) <= 1
        && px[1].abs_diff(0x80) <= 1
        && px[2].abs_diff(0x40) <= 1
        && px[3] == 0xff;
    println!(
        "[{}] {}: pixel B={:02x} G={:02x} R={:02x} A={:02x}",
        if ok { "PASS" } else { "FAIL" },
        what,
        px[0],
        px[1],
        px[2],
        px[3]
    );
    ok
}

unsafe fn child(h: HANDLE) -> i32 {
    let (dev, ctx) = match create_device() {
        Some(x) => x,
        None => return 2,
    };
    let mut tex: Option<ID3D11Texture2D> = None;
    match dev.OpenSharedResource::<ID3D11Texture2D>(h, &mut tex as *mut Option<ID3D11Texture2D>) {
        Err(e) => {
            println!(
                "[FAIL] child: OpenSharedResource({:p}) 0x{:08x}",
                h.0,
                e.code().0 as u32
            );
            return 3;
        }
        Ok(()) if tex.is_none() => {
            println!(
                "[FAIL] child: OpenSharedResource({:p}) 0x{:08x}",
                h.0,
                0
            );
            return 3;
        }
        Ok(()) => {}
    }
    let tex = tex.unwrap();
    println!("[PASS] child: OpenSharedResource");
    let mut px = [0u8; 4];
    if !read_pixel(&dev, &ctx, &tex, &mut px) {
        println!("[FAIL] child: readback");
        return 4;
    }
    if check("child (other process) sees the parent's clear", &px) {
        0
    } else {
        5
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // SAFETY: Windows calls are guarded by checked results; handles remain in scope.
    unsafe {
        if args.len() == 3 && args[1] == "child" {
            let v = usize::from_str_radix(args[2].trim_start_matches("0x"), 16).unwrap_or(0);
            let h = HANDLE(v as *mut c_void);
            std::process::exit(child(h));
        }
        let (dev, ctx) = match create_device() {
            Some(x) => x,
            None => std::process::exit(1),
        };
        let d = D3D11_TEXTURE2D_DESC {
            Width: W,
            Height: H,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
        };
        let mut tex: Option<ID3D11Texture2D> = None;
        if let Err(e) = dev.CreateTexture2D(&d, None, Some(&mut tex as *mut Option<ID3D11Texture2D>)) {
            println!(
                "[FAIL] CreateTexture2D(MISC_SHARED) 0x{:08x}",
                e.code().0 as u32
            );
            std::process::exit(1);
        }
        let tex = tex.unwrap();
        println!("[PASS] CreateTexture2D(MISC_SHARED)");

        let mut rtv: Option<ID3D11RenderTargetView> = None;
        if let Err(e) = dev.CreateRenderTargetView(&tex, None, Some(&mut rtv as *mut Option<ID3D11RenderTargetView>)) {
            let _ = e;
            println!("[FAIL] CreateRenderTargetView");
            std::process::exit(1);
        }
        let rtv = rtv.unwrap();
        ctx.ClearRenderTargetView(&rtv, &CLEAR);

        let qd = D3D11_QUERY_DESC {
            Query: D3D11_QUERY_EVENT,
            MiscFlags: 0,
        };
        let mut q: Option<ID3D11Query> = None;
        let _ = dev.CreateQuery(&qd, Some(&mut q as *mut Option<ID3D11Query>));
        let q = q.unwrap();
        ctx.End(&q);
        ctx.Flush();
        let mut done: BOOL = BOOL(0);
        for _ in 0..5000 {
            if ctx.GetData(&q, Some(&mut done as *mut _ as *mut c_void), std::mem::size_of::<BOOL>() as u32, 0).is_ok() {
                break;
            }
            Sleep(1);
        }

        let mut px = [0u8; 4];
        if !read_pixel(&dev, &ctx, &tex, &mut px) || !check("parent readback", &px) {
            std::process::exit(1);
        }

        let dr = tex.cast::<IDXGIResource>().unwrap_or_else(|_| {
            println!("[FAIL] GetSharedHandle");
            std::process::exit(1);
        });
        let h = match dr.GetSharedHandle() {
            Ok(h) if !h.0.is_null() => h,
            _ => {
                println!("[FAIL] GetSharedHandle");
                std::process::exit(1);
            }
        };
        println!("[PASS] GetSharedHandle -> {:p}", h.0);

        let mut same: Option<ID3D11Texture2D> = None;
        match dev.OpenSharedResource::<ID3D11Texture2D>(h, &mut same as *mut Option<ID3D11Texture2D>) {
            Ok(()) if same.is_some() => {
                let same = same.unwrap();
                let mut px = [0u8; 4];
                if read_pixel(&dev, &ctx, &same, &mut px) {
                    check("same-process open", &px);
                }
            }
            Err(e) => {
                println!(
                    "[FAIL] same-process OpenSharedResource 0x{:08x}",
                    e.code().0 as u32
                );
            }
            Ok(()) => {
                println!("[FAIL] same-process OpenSharedResource 0x{:08x}", 0);
            }
        }

        let exe = std::env::var("SHARETEST_CHILD")
            .unwrap_or_else(|_| std::env::current_exe().unwrap().to_string_lossy().into_owned());
        let status = std::process::Command::new(&exe)
            .arg("child")
            .arg(format!("0x{:x}", h.0 as usize))
            .status();
        let code = match status {
            Ok(s) => s.code().unwrap_or(99) as u32,
            Err(_) => 99,
        };
        if code == 99 {
            println!("[FAIL] CreateProcess {}", code);
        }
        println!(
            "RESULT: {} (child exit {})",
            if code == 0 {
                "cross-process sharing works"
            } else {
                "FAILED"
            },
            code
        );
        std::process::exit(if code == 0 { 0 } else { 1 });
    }
}
