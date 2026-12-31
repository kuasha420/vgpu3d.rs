//! Rust port of `src/umd/readbacktest/readbacktest.c` — D3D11 render-to-texture
//! readback: fills every face/mip of a cube texture (and a plain 2D mip chain)
//! through render target views with known colours, copies it to a STAGING
//! texture (CopyResource and per-subresource CopySubresourceRegion) and maps
//! each subresource back.
//! Usage: readbacktest [format] (DXGI format number, default 10 = R16G16B16A16_FLOAT)

use core::ffi::c_void;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_DEPTH_STENCIL, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_CLEAR_DEPTH, D3D11_CPU_ACCESS_READ, D3D11_DSV_DIMENSION_TEXTURE2DARRAY,
    D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_QUERY_EVENT, D3D11_QUERY_DESC,
    D3D11_RESOURCE_MISC_TEXTURECUBE, D3D11_RTV_DIMENSION_TEXTURE2DARRAY, D3D11_SDK_VERSION,
    D3D11_TEX2D_ARRAY_DSV, D3D11_TEX2D_ARRAY_RTV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11_DEPTH_STENCIL_VIEW_DESC, D3D11_DEPTH_STENCIL_VIEW_DESC_0,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RENDER_TARGET_VIEW_DESC, D3D11_RENDER_TARGET_VIEW_DESC_0,
    D3D11CreateDevice, ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext, ID3D11Query,
    ID3D11RenderTargetView, ID3D11Resource, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16_TYPELESS,
    DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_WAS_STILL_DRAWING, IDXGIAdapter};
use windows::core::{BOOL, Interface};

fn half_to_float(h: u16) -> f32 {
    let s = h >> 15;
    let e = (h >> 10) & 31;
    let m = h & 1023;
    let v = if e != 0 {
        (m | 1024) as f32 * 2.0f32.powi(e as i32 - 25)
    } else {
        m as f32 * 2.0f32.powi(-24)
    };
    if s != 0 {
        -v
    } else {
        v
    }
}

unsafe fn check(
    ctx: &ID3D11DeviceContext,
    staging: &ID3D11Resource,
    sub: u32,
    fmt: DXGI_FORMAT,
    want: &[f32; 4],
    what: &str,
) -> i32 {
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    if let Err(e) = ctx.Map(staging, sub, D3D11_MAP_READ, 0, Some(&mut m)) {
        println!(
            "[FAIL] {} sub {}: Map 0x{:08x}",
            what,
            sub,
            e.code().0 as u32
        );
        return 1;
    }
    let mut got = [0f32; 4];
    if fmt == DXGI_FORMAT_R16G16B16A16_FLOAT {
        let p = m.pData as *const u16;
        for (i, g) in got.iter_mut().enumerate() {
            *g = half_to_float(*p.add(i));
        }
    } else if fmt == DXGI_FORMAT_R32G32B32A32_FLOAT {
        let p = m.pData as *const f32;
        for (i, g) in got.iter_mut().enumerate() {
            *g = *p.add(i);
        }
    } else {
        let p = m.pData as *const u8;
        for (i, g) in got.iter_mut().enumerate() {
            *g = *p.add(i) as f32 / 255.0;
        }
    }
    ctx.Unmap(staging, sub);
    let mut bad = 0;
    for i in 0..4 {
        if (got[i] - want[i]).abs() > 0.01 {
            bad = 1;
        }
    }
    if bad != 0 {
        println!(
            "[FAIL] {} sub {}: got {:.3} {:.3} {:.3} {:.3} want {:.3} {:.3} {:.3} {:.3}",
            what, sub, got[0], got[1], got[2], got[3], want[0], want[1], want[2], want[3]
        );
    }
    bad
}

unsafe fn run(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    fmt: DXGI_FORMAT,
    cube: bool,
    size: u32,
    mips: u32,
) -> i32 {
    let faces = if cube { 6 } else { 1 };
    let d = D3D11_TEXTURE2D_DESC {
        Width: size,
        Height: size,
        MipLevels: mips,
        ArraySize: faces,
        Format: fmt,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        MiscFlags: if cube {
            D3D11_RESOURCE_MISC_TEXTURECUBE.0 as u32
        } else {
            0
        },
        ..Default::default()
    };
    let mut tex: Option<ID3D11Texture2D> = None;
    if let Err(e) = dev.CreateTexture2D(&d, None, Some(&mut tex)) {
        println!("[FAIL] CreateTexture2D fmt {} -> 0x{:08x}", fmt.0, e.code().0 as u32);
        return 1;
    }
    let tex = tex.unwrap();
    let mut sd = d;
    sd.Usage = D3D11_USAGE_STAGING;
    sd.BindFlags = 0;
    sd.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    sd.MiscFlags = if cube {
        D3D11_RESOURCE_MISC_TEXTURECUBE.0 as u32
    } else {
        0
    };
    let mut st1: Option<ID3D11Texture2D> = None;
    let mut st2: Option<ID3D11Texture2D> = None;
    let _ = dev.CreateTexture2D(&sd, None, Some(&mut st1));
    let _ = dev.CreateTexture2D(&sd, None, Some(&mut st2));
    let st1 = st1.unwrap();
    let st2 = st2.unwrap();
    let tex_res: ID3D11Resource = tex.cast().unwrap();
    let st1_res: ID3D11Resource = st1.cast().unwrap();
    let st2_res: ID3D11Resource = st2.cast().unwrap();

    for f in 0..faces {
        for m in 0..mips {
            let rd = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: fmt,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_RTV {
                        MipSlice: m,
                        FirstArraySlice: f,
                        ArraySize: 1,
                    },
                },
            };
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            let _ = dev.CreateRenderTargetView(&tex_res, Some(&rd), Some(&mut rtv));
            let c = [0.1 * (f + 1) as f32, 0.1 * (m + 1) as f32, 0.5, 1.0];
            ctx.ClearRenderTargetView(rtv.as_ref().unwrap(), &c);
        }
    }
    ctx.CopyResource(&st1_res, &tex_res);
    for s in 0..faces * mips {
        ctx.CopySubresourceRegion(&st2_res, s, 0, 0, 0, &tex_res, s, None);
    }
    let mut bad = 0;
    for f in 0..faces {
        for m in 0..mips {
            let want = [0.1 * (f + 1) as f32, 0.1 * (m + 1) as f32, 0.5, 1.0];
            let sub = m + f * mips;
            let kind = if cube { "cube" } else { "2d" };
            let what = format!(
                "{} fmt {} CopyResource face {} mip {}",
                kind, fmt.0, f, m
            );
            bad += check(ctx, &st1_res, sub, fmt, &want, &what);
            let what = format!(
                "{} fmt {} CopySubresource face {} mip {}",
                kind, fmt.0, f, m
            );
            bad += check(ctx, &st2_res, sub, fmt, &want, &what);
        }
    }
    println!(
        "[{}] {} {}x{} fmt {}, {} faces x {} mips: {} bad subresources",
        if bad != 0 { "FAIL" } else { "PASS" },
        if cube { "cube" } else { "2d" },
        size,
        size,
        fmt.0,
        faces,
        mips,
        bad
    );
    bad
}

unsafe fn run_polled(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, use_query: bool) -> i32 {
    let d = D3D11_TEXTURE2D_DESC {
        Width: 64,
        Height: 64,
        MipLevels: 1,
        ArraySize: 6,
        Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        MiscFlags: D3D11_RESOURCE_MISC_TEXTURECUBE.0 as u32,
        ..Default::default()
    };
    let mut probe: Option<ID3D11Texture2D> = None;
    let mut staging: Option<ID3D11Texture2D> = None;
    let mut big: Option<ID3D11Texture2D> = None;
    let _ = dev.CreateTexture2D(&d, None, Some(&mut probe));
    let mut sd = d;
    sd.Usage = D3D11_USAGE_STAGING;
    sd.BindFlags = 0;
    sd.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let _ = dev.CreateTexture2D(&sd, None, Some(&mut staging));
    let mut bd = d;
    bd.Width = 3840;
    bd.Height = 2160;
    bd.ArraySize = 1;
    bd.MiscFlags = 0;
    let _ = dev.CreateTexture2D(&bd, None, Some(&mut big));
    let probe_res: ID3D11Resource = probe.unwrap().cast().unwrap();
    let staging_res: ID3D11Resource = staging.unwrap().cast().unwrap();
    let big_res: ID3D11Resource = big.unwrap().cast().unwrap();
    let mut bigrtv: Option<ID3D11RenderTargetView> = None;
    let _ = dev.CreateRenderTargetView(&big_res, None, Some(&mut bigrtv));
    let bigrtv = bigrtv.unwrap();
    let qd = D3D11_QUERY_DESC {
        Query: D3D11_QUERY_EVENT,
        MiscFlags: 0,
    };
    let mut q: Option<ID3D11Query> = None;
    let _ = dev.CreateQuery(&qd, Some(&mut q));
    let q = q.unwrap();
    let mut bad = 0;
    for round in 0..8 {
        let junk = [0.3f32, 0.3, 0.3, 1.0];
        for _ in 0..300 {
            ctx.ClearRenderTargetView(&bigrtv, &junk);
        }
        for f in 0..6u32 {
            let rd = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: d.Format,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_RTV {
                        MipSlice: 0,
                        FirstArraySlice: f,
                        ArraySize: 1,
                    },
                },
            };
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            let _ = dev.CreateRenderTargetView(&probe_res, Some(&rd), Some(&mut rtv));
            let c = [0.1 * (f + 1) as f32, 0.05 * (round + 1) as f32, 0.5, 1.0];
            ctx.ClearRenderTargetView(rtv.as_ref().unwrap(), &c);
        }
        ctx.CopyResource(&staging_res, &probe_res);
        if use_query {
            ctx.End(&q);
            ctx.Flush();
            let mut done: BOOL = BOOL(0);
            while ctx
                .GetData(&q, Some(&mut done as *mut _ as *mut c_void), 4, 0)
                .is_err()
            {}
        }
        let mut spins = 0;
        for f in 0..6u32 {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            loop {
                match ctx.Map(
                    &staging_res,
                    f,
                    D3D11_MAP_READ,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                    Some(&mut m),
                ) {
                    Ok(()) => break,
                    Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => spins += 1,
                    Err(e) => {
                        println!("[FAIL] Map 0x{:08x}", e.code().0 as u32);
                        bad += 1;
                        break;
                    }
                }
            }
            if m.pData.is_null() {
                continue;
            }
            let px = m.pData as *const u16;
            let r = half_to_float(*px);
            let g = half_to_float(*px.add(1));
            if (r - 0.1 * (f + 1) as f32).abs() > 0.01
                || (g - 0.05 * (round + 1) as f32).abs() > 0.01
            {
                println!(
                    "[FAIL] {} round {} face {}: got {:.3} {:.3} want {:.3} {:.3} (spins {})",
                    if use_query { "event query" } else { "Map DO_NOT_WAIT" },
                    round,
                    f,
                    r,
                    g,
                    0.1 * (f + 1) as f32,
                    0.05 * (round + 1) as f32,
                    spins
                );
                bad += 1;
            }
            ctx.Unmap(&staging_res, f);
        }
    }
    println!(
        "[{}] polled readback ({}): {} bad faces over 8 rounds",
        if bad != 0 { "FAIL" } else { "PASS" },
        if use_query {
            "event query then Map DO_NOT_WAIT"
        } else {
            "Map DO_NOT_WAIT loop"
        },
        bad
    );
    bad
}

unsafe fn run_depth_cube(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    size: u32,
    all_faces: bool,
    array: bool,
) -> i32 {
    let d = D3D11_TEXTURE2D_DESC {
        Width: size,
        Height: size,
        MipLevels: 1,
        ArraySize: if array { 12 } else { 6 },
        Format: DXGI_FORMAT_R16_TYPELESS,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_DEPTH_STENCIL.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        MiscFlags: D3D11_RESOURCE_MISC_TEXTURECUBE.0 as u32,
        ..Default::default()
    };
    let mut tex: Option<ID3D11Texture2D> = None;
    if let Err(e) = dev.CreateTexture2D(&d, None, Some(&mut tex)) {
        println!("[FAIL] create depth cube 0x{:08x}", e.code().0 as u32);
        return 1;
    }
    let tex = tex.unwrap();
    let mut sd = d;
    sd.Usage = D3D11_USAGE_STAGING;
    sd.BindFlags = 0;
    sd.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    sd.MiscFlags = 0;
    let mut staging: Option<ID3D11Texture2D> = None;
    let _ = dev.CreateTexture2D(&sd, None, Some(&mut staging));
    let staging = staging.unwrap();
    let tex_res: ID3D11Resource = tex.cast().unwrap();
    let stg_res: ID3D11Resource = staging.cast().unwrap();
    let nviews = if all_faces { 1 } else { d.ArraySize };
    for v in 0..nviews {
        let dd = D3D11_DEPTH_STENCIL_VIEW_DESC {
            Format: DXGI_FORMAT_D16_UNORM,
            ViewDimension: D3D11_DSV_DIMENSION_TEXTURE2DARRAY,
            Flags: 0,
            Anonymous: D3D11_DEPTH_STENCIL_VIEW_DESC_0 {
                Texture2DArray: D3D11_TEX2D_ARRAY_DSV {
                    MipSlice: 0,
                    FirstArraySlice: if all_faces { 0 } else { v },
                    ArraySize: if all_faces { d.ArraySize } else { 1 },
                },
            },
        };
        let mut dsv: Option<ID3D11DepthStencilView> = None;
        if let Err(e) = dev.CreateDepthStencilView(&tex_res, Some(&dd), Some(&mut dsv)) {
            println!("[FAIL] create DSV 0x{:08x}", e.code().0 as u32);
            return 1;
        }
        ctx.ClearDepthStencilView(
            dsv.as_ref().unwrap(),
            D3D11_CLEAR_DEPTH.0,
            1.0,
            0,
        );
    }
    ctx.CopyResource(&stg_res, &tex_res);
    let mut bad = 0;
    for f in 0..d.ArraySize {
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        if ctx.Map(&stg_res, f, D3D11_MAP_READ, 0, Some(&mut m)).is_err() {
            bad += 1;
            continue;
        }
        let v0 = *(m.pData as *const u16);
        let v1 = *((m.pData as *const u8)
            .add(((size - 1) * m.RowPitch) as usize)
            .add(((size - 1) * 2) as usize) as *const u16);
        if v0 != 0xffff || v1 != 0xffff {
            if bad < 4 {
                println!("  face {}: depth {:04x} {:04x}, want ffff", f, v0, v1);
            }
            bad += 1;
        }
        ctx.Unmap(&stg_res, f);
    }
    println!(
        "[{}] depth {} {}x{} cleared to 1.0 via {}: {} bad faces",
        if bad != 0 { "FAIL" } else { "PASS" },
        if array { "cube array" } else { "cube" },
        size,
        size,
        if all_faces {
            "one DSV over all faces"
        } else {
            "a DSV per face"
        },
        bad
    );
    bad
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // SAFETY: D3D11 calls use checked HRESULTs; COM resources stay alive for the
    // duration of their use and are released by Drop.
    unsafe {
        let mut dev: Option<ID3D11Device> = None;
        let mut ctx: Option<ID3D11DeviceContext> = None;
        let mut fl = D3D_FEATURE_LEVEL(0);
        let hr = D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE(std::ptr::null_mut()),
            Default::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            Some(&mut fl),
            Some(&mut ctx),
        );
        if hr.is_err() {
            println!("[FAIL] D3D11CreateDevice");
            std::process::exit(1);
        }
        let dev = dev.unwrap();
        let ctx = ctx.unwrap();
        let mut bad = 0;
        let mut fmts = [
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_FORMAT_R32G32B32A32_FLOAT,
        ];
        if !args.is_empty() {
            fmts[0] = DXGI_FORMAT(args[0].parse::<i32>().unwrap_or(10));
        }
        let n = if args.is_empty() { 3 } else { 1 };
        for fmt in fmts.iter().take(n) {
            bad += run(&dev, &ctx, *fmt, true, 64, 7);
            bad += run(&dev, &ctx, *fmt, false, 64, 7);
        }
        bad += run_polled(&dev, &ctx, true);
        bad += run_polled(&dev, &ctx, false);
        for sz in [4u32, 128u32] {
            for arr in [false, true] {
                bad += run_depth_cube(&dev, &ctx, sz, true, arr);
                bad += run_depth_cube(&dev, &ctx, sz, false, arr);
            }
        }
        println!(
            "[{}] readback",
            if bad != 0 { "FAIL" } else { "PASS" }
        );
        std::process::exit(if bad != 0 { 1 } else { 0 });
    }
}
