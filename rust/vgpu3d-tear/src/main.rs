//! vgpu_tear_check — automated tear-free frame validator (port of
//! src/umd/vgpu_bench/vgpu_tear_check.cpp).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows::core::{Interface, BOOL, PCSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
    D3D_FEATURE_LEVEL,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Buffer, ID3D11ClassLinkage, ID3D11Device, ID3D11DeviceContext,
    ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11Texture2D,
    ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_WRITE,
    D3D11_CREATE_DEVICE_FLAG, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_MAP_READ,
    D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DYNAMIC, D3D11_USAGE_STAGING, D3D11_VIEWPORT, D3D11_BOX,
    D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory2, IDXGIDevice, IDXGIOutput1,
    IDXGIOutputDuplication, IDXGIResource, IDXGISwapChain1, DXGI_OUTDUPL_FRAME_INFO,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT, DXGI_SWAP_EFFECT_DISCARD, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, DXGI_ERROR_WAIT_TIMEOUT, IDXGIOutput,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    GetDC, ReleaseDC, SelectObject, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HDC, HGDIOBJ, SRCCOPY,
};
use windows::Win32::Graphics::Gdi::MonitorFromWindow;
use windows::Win32::Graphics::OpenGL as gl;
use windows::Win32::Graphics::OpenGL::{
    ChoosePixelFormat, PIXELFORMATDESCRIPTOR, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW,
    PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::Sleep;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetSystemMetrics, PeekMessageW, RegisterClassW, SetForegroundWindow, ShowWindow,
    TranslateMessage, WNDCLASSW, WM_DESTROY, PM_REMOVE, SM_REMOTESESSION, SW_SHOW, WS_EX_TOPMOST,
    WS_OVERLAPPEDWINDOW,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn now_ms() -> f64 {
    use std::sync::OnceLock;
    static QPF: OnceLock<i64> = OnceLock::new();
    let qpf = *QPF.get_or_init(|| {
        let mut f = 0i64;
    // SAFETY: QueryPerformanceFrequency writes through a valid stack pointer.
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        f
    });
    let mut t = 0i64;
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
    }
    (t as f64) * 1000.0 / (qpf as f64)
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_DESTROY {
        return LRESULT(0);
    }
    DefWindowProcW(h, m, w, l)
}

fn make_window(title: &str, w: i32, h: i32) -> HWND {
    use std::sync::OnceLock;
    static REG: OnceLock<()> = OnceLock::new();
    // SAFETY: Registers the window class and creates the tear-check window via Win32.
    unsafe {
        let _ = REG.get_or_init(|| {
            let cls = wide("VgpuTearCheckWnd");
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = GetModuleHandleW(None).unwrap().into();
            wc.lpszClassName = PCWSTR::from_raw(cls.as_ptr());
            RegisterClassW(&wc);
        });
        let mut rc = RECT { left: 0, top: 0, right: w, bottom: h };
        let _ = AdjustWindowRect(&mut rc, WS_OVERLAPPEDWINDOW, false);
        let wt = wide(title);
        let cls = wide("VgpuTearCheckWnd");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            PCWSTR::from_raw(cls.as_ptr()),
            PCWSTR::from_raw(wt.as_ptr()),
            WS_OVERLAPPEDWINDOW | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0x10000000),
            80,
            60,
            rc.right - rc.left,
            rc.bottom - rc.top,
            None,
            None,
            Some(GetModuleHandleW(None).unwrap().into()),
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = UpdateWindow(hwnd);
        hwnd
    }
}

fn pump_msgs(hwnd: HWND) {
    // SAFETY: Pumps messages for a live HWND with a valid MSG buffer.
    unsafe {
        let mut msg = std::mem::zeroed();
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[derive(Default)]
struct TearStats {
    captured: i32,
    red_frames: i32,
    blue_frames: i32,
    torn_color: i32,
    torn_shear: i32,
    corrupt_other: i32,
    capture_method: &'static str,
}

unsafe fn analyze_frame(bgra: *const u8, pitch: i32, w: i32, h: i32, st: &mut TearStats) {
    if w < 128 || h < 128 {
        return;
    }
    let margin_x = w / 20;
    let margin_y = h / 20;
    let rows = 32;
    let mut red_rows = 0;
    let mut blue_rows = 0;
    let mut other_rows = 0;
    let mut first_red_y = -1;
    let mut first_blue_y = -1;
    let mut bar_min_x = 1000000;
    let mut bar_max_x = -1;
    let mut bar_rows = 0;

    for ri in 0..rows {
        let y = margin_y + (ri * (h - 2 * margin_y)) / (rows - 1);
        let row = bgra.add((y as usize) * (pitch as usize));
        let mut rc = 0;
        let mut bc = 0;
        let mut wc = 0;
        let mut oc = 0;
        let mut white_x_sum: i64 = 0;
        let mut samples = 0;
        let mut x = margin_x;
        while x < w - margin_x {
            let b = *row.add((x as usize) * 4);
            let g = *row.add((x as usize) * 4 + 1);
            let r = *row.add((x as usize) * 4 + 2);
            samples += 1;
            if r > 200 && g > 200 && b > 200 {
                wc += 1;
                white_x_sum += x as i64;
            } else if r > 180 && g < 80 && b < 80 {
                rc += 1;
            } else if b > 180 && g < 80 && r < 80 {
                bc += 1;
            } else {
                oc += 1;
            }
            x += 4;
        }
        if samples == 0 {
            continue;
        }
        let bg_samples = samples - wc;
        if bg_samples > 0 {
            if rc > bg_samples * 8 / 10 {
                red_rows += 1;
                if first_red_y < 0 {
                    first_red_y = y;
                }
            } else if bc > bg_samples * 8 / 10 {
                blue_rows += 1;
                if first_blue_y < 0 {
                    first_blue_y = y;
                }
            } else {
                other_rows += 1;
            }
        }
        if wc >= 4 {
            let cx = (white_x_sum / wc as i64) as i32;
            if cx < bar_min_x {
                bar_min_x = cx;
            }
            if cx > bar_max_x {
                bar_max_x = cx;
            }
            bar_rows += 1;
        }
        let _ = oc;
    }

    st.captured += 1;
    if st.captured <= 3 {
        let p1 = bgra
            .add((h / 4) as usize * pitch as usize)
            .add((w / 4) as usize * 4);
        let p2 = bgra
            .add((3 * h / 4) as usize * pitch as usize)
            .add((3 * w / 4) as usize * 4);
        println!(
            "    [SAMPLE #{}] ({}x{}) topL=(R={},G={},B={}) botR=(R={},G={},B={}) red_rows={} blue_rows={} other={}",
            st.captured, w, h,
            *p1.add(2), *p1.add(1), *p1.add(0),
            *p2.add(2), *p2.add(1), *p2.add(0),
            red_rows, blue_rows, other_rows
        );
    }
    if red_rows > 0 && blue_rows > 0 {
        st.torn_color += 1;
        if st.torn_color <= 5 {
            println!(
                "    [TEAR:COLOR] frame #{} mixed red_rows={} (y={}) blue_rows={} (y={})",
                st.captured, red_rows, first_red_y, blue_rows, first_blue_y
            );
        }
    } else if other_rows > rows / 4 {
        st.corrupt_other += 1;
        if st.corrupt_other <= 5 {
            println!(
                "    [CORRUPT] frame #{} red_rows={} blue_rows={} other_rows={}",
                st.captured, red_rows, blue_rows, other_rows
            );
        }
    } else {
        if red_rows > 0 {
            st.red_frames += 1;
        } else if blue_rows > 0 {
            st.blue_frames += 1;
        }
        if bar_rows >= rows / 2 && (bar_max_x - bar_min_x) > 6 {
            st.torn_shear += 1;
            if st.torn_shear <= 5 {
                println!(
                    "    [TEAR:SHEAR] frame #{} bar_x range=[{}..{}] delta={} px",
                    st.captured, bar_min_x, bar_max_x, bar_max_x - bar_min_x
                );
            }
        }
    }
}

unsafe fn try_init_dxgi_dup(
    hwnd: HWND,
) -> Option<(ID3D11Device, ID3D11DeviceContext, IDXGIOutputDuplication, RECT)> {
    let hmon = MonitorFromWindow(hwnd, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY);
    let fac: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
    let mut ai = 0u32;
    loop {
        let ad: IDXGIAdapter1 = match fac.EnumAdapters1(ai) {
            Ok(a) => a,
            Err(_) => break,
        };
        let mut oi = 0u32;
        loop {
            let out: IDXGIOutput = match ad.EnumOutputs(oi) {
                Ok(o) => o,
                Err(_) => break,
            };
            let od = out.GetDesc().unwrap_or_default();
            if od.Monitor == hmon || hmon.is_invalid() {
                let mut d: Option<ID3D11Device> = None;
                let mut c: Option<ID3D11DeviceContext> = None;
                let mut fl = D3D_FEATURE_LEVEL(0);
                let ad_parent: IDXGIAdapter = ad.cast().unwrap();
                let hr = D3D11CreateDevice(
                    Some(&ad_parent),
                    D3D_DRIVER_TYPE_UNKNOWN,
                    windows::Win32::Foundation::HMODULE(std::ptr::null_mut()),
                    D3D11_CREATE_DEVICE_FLAG(0),
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d),
                    Some(&mut fl),
                    Some(&mut c),
                );
                let _ = &ad_parent;
                if hr.is_ok() {
                    let d = d.unwrap();
                    let c = c.unwrap();
                    if let Ok(out1) = out.cast::<IDXGIOutput1>() {
                        if let Ok(dup) = out1.DuplicateOutput(&d) {
                            return Some((d, c, dup, od.DesktopCoordinates));
                        }
                    }
                }
            }
            drop(out);
            oi += 1;
        }
        drop(ad);
        ai += 1;
    }
    None
}

fn observer_thread(hwnd_raw: usize, stop: Arc<AtomicBool>) -> TearStats {
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    let mut st = TearStats::default();
    // SAFETY: Observer thread queries/writes the live HWND/DWM via Win32 with valid buffers.
    unsafe {
        Sleep(150);
        let mut tl = POINT { x: 0, y: 0 };
        let mut cr = RECT::default();
        let _ = GetClientRect(hwnd, &mut cr);
        let _ = ClientToScreen(hwnd, &mut tl);
        let cw = cr.right - cr.left;
        let ch = cr.bottom - cr.top;

        let remote = GetSystemMetrics(SM_REMOTESESSION) != 0;
        if !remote {
            if let Some((d_dev, d_ctx, dup, desk_rc)) = try_init_dxgi_dup(hwnd) {
                st.capture_method = "DXGI OutputDuplication";
                let mut stg: Option<ID3D11Texture2D> = None;
                let ox = tl.x - desk_rc.left;
                let oy = tl.y - desk_rc.top;
                while !stop.load(Ordering::Relaxed) {
                    let mut fi: DXGI_OUTDUPL_FRAME_INFO = std::mem::zeroed();
                    let mut res: Option<IDXGIResource> = None;
                    let hr = dup.AcquireNextFrame(50, &mut fi, &mut res);
                    if let Err(e) = &hr {
                        if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                            continue;
                        }
                        break;
                    }
                    if let Some(res) = &res {
                        if let Ok(tex) = res.cast::<ID3D11Texture2D>() {
                            let mut td: D3D11_TEXTURE2D_DESC = std::mem::zeroed();
                            tex.GetDesc(&mut td);
                            let copy_w = cw.min(td.Width as i32 - ox);
                            let copy_h = ch.min(td.Height as i32 - oy);
                            if ox >= 0 && oy >= 0 && copy_w >= 128 && copy_h >= 128 {
                                if stg.is_none() {
                                    let mut sd: D3D11_TEXTURE2D_DESC = std::mem::zeroed();
                                    sd.Width = copy_w as u32;
                                    sd.Height = copy_h as u32;
                                    sd.MipLevels = 1;
                                    sd.ArraySize = 1;
                                    sd.Format = td.Format;
                                    sd.SampleDesc.Count = 1;
                                    sd.Usage = D3D11_USAGE_STAGING;
                                    sd.CPUAccessFlags = windows::Win32::Graphics::Direct3D11::D3D11_CPU_ACCESS_READ.0 as u32;
                                    let mut tmp: Option<ID3D11Texture2D> = None;
                                    let _ = d_dev.CreateTexture2D(&sd, None, Some(&mut tmp));
                                    stg = tmp;
                                }
                                if let Some(stg) = &stg {
                                    let bx = D3D11_BOX {
                                        left: ox as u32,
                                        top: oy as u32,
                                        front: 0,
                                        right: (ox + copy_w) as u32,
                                        bottom: (oy + copy_h) as u32,
                                        back: 1,
                                    };
                                    d_ctx.CopySubresourceRegion(
                                        stg, 0, 0, 0, 0, &tex, 0, Some(&bx),
                                    );
                                    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                                    if d_ctx
                                        .Map(stg, 0, D3D11_MAP_READ, 0, Some(&mut m))
                                        .is_ok()
                                    {
                                        analyze_frame(
                                            m.pData as *const u8,
                                            m.RowPitch as i32,
                                            copy_w,
                                            copy_h,
                                            &mut st,
                                        );
                                        d_ctx.Unmap(stg, 0);
                                    }
                                }
                            }
                        }
                    }
                    drop(res);
                    let _ = dup.ReleaseFrame();
                }
                drop(stg);
                drop(dup);
                drop(d_ctx);
                drop(d_dev);
                return st;
            }
        }

        // Fallback: DWM desktop DC BitBlt capture
        st.capture_method = "GDI DWM Desktop BitBlt";
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = cw;
        bi.bmiHeader.biHeight = -ch;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(
            Some(mem_dc),
            &bi,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        )
        .unwrap();
        let old = SelectObject(mem_dc, HGDIOBJ(dib.0));
        while !stop.load(Ordering::Relaxed) {
            if BitBlt(mem_dc, 0, 0, cw, ch, Some(screen_dc), tl.x, tl.y, SRCCOPY).is_ok() {
                analyze_frame(bits as *const u8, cw * 4, cw, ch, &mut st);
            }
            Sleep(4);
        }
        SelectObject(mem_dc, old);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
        st
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn run_mode(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    factory: &IDXGIFactory2,
    vs: &ID3D11VertexShader,
    ps: &ID3D11PixelShader,
    cb: &ID3D11Buffer,
    label: &str,
    eff: DXGI_SWAP_EFFECT,
    bufs: u32,
    sync_interval: u32,
) -> i32 {
    let (w, h) = (1280i32, 720i32);
    let hwnd = make_window("vgpu_tear_check", w, h);
    let mut scd: DXGI_SWAP_CHAIN_DESC1 = std::mem::zeroed();
    scd.Width = w as u32;
    scd.Height = h as u32;
    scd.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    scd.SampleDesc.Count = 1;
    scd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    scd.BufferCount = bufs;
    scd.SwapEffect = eff;
    let sc: IDXGISwapChain1 = match factory.CreateSwapChainForHwnd(dev, hwnd, &scd, None, None) {
        Ok(s) => s,
        Err(_) => {
            println!("[FAIL] {}: CreateSwapChainForHwnd failed", label);
            let _ = DestroyWindow(hwnd);
            return 1;
        }
    };
    let bb: ID3D11Texture2D = sc.GetBuffer(0).unwrap();
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    let _ = dev.CreateRenderTargetView(&bb, None, Some(&mut rtv));
    let rtv = rtv.unwrap();
    drop(bb);

    let mut rs_opt: Option<ID3D11RasterizerState> = None;
    let mut rd: D3D11_RASTERIZER_DESC = std::mem::zeroed();
    rd.FillMode = D3D11_FILL_SOLID;
    rd.CullMode = D3D11_CULL_NONE;
    let _ = dev.CreateRasterizerState(&rd, Some(&mut rs_opt));
    let rs = rs_opt;

    let vp = D3D11_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: w as f32,
        Height: h as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let hwnd_copy = hwnd.0 as usize;
    let handle = std::thread::spawn(move || observer_thread(hwnd_copy, stop2));

    let t0 = now_ms();
    let mut frames = 0i32;
    while now_ms() - t0 < 2500.0 {
        let is_red = (frames & 1) == 0;
        let bg = [
            if is_red { 0.95f32 } else { 0.08f32 },
            0.08f32,
            if is_red { 0.08f32 } else { 0.95f32 },
            1.0f32,
        ];
        ctx.RSSetViewports(Some(&[vp]));
        if let Some(rs) = &rs {
            ctx.RSSetState(rs);
        }
        ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None::<&windows::Win32::Graphics::Direct3D11::ID3D11DepthStencilView>);
        ctx.ClearRenderTargetView(&rtv, &bg);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        if ctx.Map(cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
            let p = m.pData as *mut f32;
            *p.add(0) = bg[0];
            *p.add(1) = bg[1];
            *p.add(2) = bg[2];
            *p.add(3) = 1.0f32;
            let bar_x = (64 + ((frames * 32) % (w - 160))) as f32;
            *p.add(4) = bar_x;
            *p.add(5) = bar_x + 32.0f32;
            *p.add(6) = 0.0f32;
            *p.add(7) = 0.0f32;
            ctx.Unmap(cb, 0);
        }
        ctx.IASetInputLayout(None::<&windows::Win32::Graphics::Direct3D11::ID3D11InputLayout>);
        ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        ctx.VSSetShader(vs, None);
        ctx.PSSetShader(ps, None);
        ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
        ctx.Draw(3, 0);
        let _ = sc.Present(sync_interval, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0));
        pump_msgs(hwnd);
        frames += 1;
    }
    drop(rs);
    let dt = now_ms() - t0;

    stop.store(true, Ordering::Relaxed);
    let stats = handle.join().unwrap_or_default();

    let _ = rtv;
    drop(sc);
    let _ = DestroyWindow(hwnd);

    let bad = stats.torn_color + stats.torn_shear + stats.corrupt_other;
    let pass = stats.captured >= 10 && bad == 0;
    println!(
        "[{}] {:<30} | prod={:>6.1} FPS | cap={:>3} ({}) | red={:>3} blue={:>3} | torn_color={} torn_shear={} corrupt={}",
        if pass { "PASS" } else { "FAIL" },
        label,
        frames as f64 / (dt / 1000.0),
        stats.captured,
        stats.capture_method,
        stats.red_frames,
        stats.blue_frames,
        stats.torn_color,
        stats.torn_shear,
        stats.corrupt_other
    );
    if pass { 0 } else { 1 }
}

unsafe fn run_gl_mode(label: &str) -> i32 {
    let (w, h) = (1280i32, 720i32);
    let hwnd = make_window("vgpu_tear_check_gl", w, h);
    let hdc = GetDC(Some(hwnd));
    let mut pfd: PIXELFORMATDESCRIPTOR = std::mem::zeroed();
    pfd.nSize = std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16;
    pfd.nVersion = 1;
    pfd.dwFlags = PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER;
    pfd.iPixelType = PFD_TYPE_RGBA;
    pfd.cColorBits = 32;
    pfd.cDepthBits = 24;
    let pf = ChoosePixelFormat(hdc, &pfd);
    let _ = gl::SetPixelFormat(hdc, pf, &pfd);
    let rc = gl::wglCreateContext(hdc).unwrap();
    let _ = gl::wglMakeCurrent(hdc, rc);

    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let hwnd_copy = hwnd.0 as usize;
    let handle = std::thread::spawn(move || observer_thread(hwnd_copy, stop2));

    let t0 = now_ms();
    let mut frames = 0i32;
    while now_ms() - t0 < 2500.0 {
        let is_red = (frames & 1) == 0;
        gl::glViewport(0, 0, w, h);
        gl::glClearColor(
            if is_red { 0.95 } else { 0.08 },
            0.08,
            if is_red { 0.08 } else { 0.95 },
            1.0,
        );
        gl::glClear(gl::GL_COLOR_BUFFER_BIT);
        let bar_x = (64 + ((frames * 32) % (w - 160))) as f32;
        let x0 = (bar_x / w as f32) * 2.0 - 1.0;
        let x1 = ((bar_x + 32.0) / w as f32) * 2.0 - 1.0;
        gl::glBegin(gl::GL_TRIANGLES);
        gl::glColor3f(1.0, 1.0, 1.0);
        gl::glVertex2f(x0, -1.0);
        gl::glVertex2f(x1, -1.0);
        gl::glVertex2f(x1, 1.0);
        gl::glVertex2f(x0, -1.0);
        gl::glVertex2f(x1, 1.0);
        gl::glVertex2f(x0, 1.0);
        gl::glEnd();
        let _ = gl::SwapBuffers(hdc);
        pump_msgs(hwnd);
        frames += 1;
    }
    let dt = now_ms() - t0;

    stop.store(true, Ordering::Relaxed);
    let stats = handle.join().unwrap_or_default();

    let _ = gl::wglMakeCurrent(HDC(std::ptr::null_mut()), gl::HGLRC(std::ptr::null_mut()));
    let _ = gl::wglDeleteContext(rc);
    let _ = ReleaseDC(Some(hwnd), hdc);
    let _ = DestroyWindow(hwnd);

    let bad = stats.torn_color + stats.torn_shear + stats.corrupt_other;
    let pass = stats.captured >= 10 && bad == 0;
    println!(
        "[{}] {:<30} | prod={:>6.1} FPS | cap={:>3} ({}) | red={:>3} blue={:>3} | torn_color={} torn_shear={} corrupt={}",
        if pass { "PASS" } else { "FAIL" },
        label,
        frames as f64 / (dt / 1000.0),
        stats.captured,
        stats.capture_method,
        stats.red_frames,
        stats.blue_frames,
        stats.torn_color,
        stats.torn_shear,
        stats.corrupt_other
    );
    if pass { 0 } else { 1 }
}

unsafe fn compile(src: &str, target: &str) -> Option<windows::Win32::Graphics::Direct3D::ID3DBlob> {
    let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
    let mut entry = b"main\0".to_vec();
    let mut tz = target.as_bytes().to_vec();
    tz.push(0);
    let r = D3DCompile(
        src.as_ptr() as *const c_void,
        src.len(),
        PCSTR::null(),
        None,
        None::<&windows::Win32::Graphics::Direct3D::ID3DInclude>,
        PCSTR::from_raw(entry.as_ptr()),
        PCSTR::from_raw(tz.as_ptr()),
        0,
        0,
        &mut blob,
        None,
    );
    let _ = &mut entry;
    if r.is_ok() { blob } else { None }
}

fn main() {
    // SAFETY: Process entry point: sets the env var and drives Win32/D3D11 handles checked below; single-threaded here.
    unsafe {
        std::env::set_var("VGPU_TEARCHECK", "1");
        let mut dev_opt: Option<ID3D11Device> = None;
        let mut ctx_opt: Option<ID3D11DeviceContext> = None;
        let mut fl = D3D_FEATURE_LEVEL(0);
        let hr = D3D11CreateDevice(
            None::<&windows::Win32::Graphics::Dxgi::IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            windows::Win32::Foundation::HMODULE(std::ptr::null_mut()),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev_opt),
            Some(&mut fl),
            Some(&mut ctx_opt),
        );
        if hr.is_err() {
            println!("D3D11CreateDevice failed");
            std::process::exit(1);
        }
        let dev = dev_opt.unwrap();
        let ctx = ctx_opt.unwrap();
        let dxgi_dev = dev.cast::<IDXGIDevice>().unwrap();
        let adapter = dxgi_dev.GetAdapter().unwrap();
        let factory = adapter.GetParent::<IDXGIFactory2>().unwrap();

        let ad = adapter.GetDesc().unwrap_or_default();
        println!(
            "=== vgpu3d Tear-Free Frame Validator ===\nAdapter: {}  SM_REMOTESESSION={}",
            String::from_utf16_lossy(
                &ad.Description[..ad.Description.iter().position(|&c| c == 0).unwrap_or(128)]
            ),
            GetSystemMetrics(SM_REMOTESESSION)
        );

        let vs_src = "float4 main(uint id : SV_VertexID) : SV_Position {\n  float2 p = float2((id << 1) & 2, id & 2);\n  return float4(p * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);\n}\n";
        let ps_src = "cbuffer CB : register(b0) { float4 bg; float4 bar; };\nfloat4 main(float4 pos : SV_Position) : SV_Target {\n  if (pos.x >= bar.x && pos.x < bar.y) return float4(1.0, 1.0, 1.0, 1.0);\n  return bg;\n}\n";
        let vsb = compile(vs_src, "vs_5_0").unwrap();
        let psb = compile(ps_src, "ps_5_0").unwrap();
        let mut vs: Option<ID3D11VertexShader> = None;
        let mut ps: Option<ID3D11PixelShader> = None;
        let vbytes = std::slice::from_raw_parts(vsb.GetBufferPointer() as *const u8, vsb.GetBufferSize());
        let pbytes = std::slice::from_raw_parts(psb.GetBufferPointer() as *const u8, psb.GetBufferSize());
        let _ = dev.CreateVertexShader(vbytes, None::<&ID3D11ClassLinkage>, Some(&mut vs));
        let _ = dev.CreatePixelShader(pbytes, None::<&ID3D11ClassLinkage>, Some(&mut ps));
        let vs = vs.unwrap();
        let ps = ps.unwrap();
        drop(vsb);
        drop(psb);

        let mut cbd: D3D11_BUFFER_DESC = std::mem::zeroed();
        cbd.ByteWidth = 32;
        cbd.Usage = D3D11_USAGE_DYNAMIC;
        cbd.BindFlags = D3D11_BIND_CONSTANT_BUFFER.0 as u32;
        cbd.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE.0 as u32;
        let mut cb_opt: Option<ID3D11Buffer> = None;
        let _ = dev.CreateBuffer(&cbd, None, Some(&mut cb_opt));
        let cb = cb_opt.unwrap();

        let mut fails = 0;
        fails += run_mode(&dev, &ctx, &factory, &vs, &ps, &cb, "FLIP_DISCARD 2buf sync=0", DXGI_SWAP_EFFECT_FLIP_DISCARD, 2, 0);
        fails += run_mode(&dev, &ctx, &factory, &vs, &ps, &cb, "FLIP_DISCARD 3buf sync=0", DXGI_SWAP_EFFECT_FLIP_DISCARD, 3, 0);
        fails += run_mode(&dev, &ctx, &factory, &vs, &ps, &cb, "FLIP_DISCARD 2buf sync=1", DXGI_SWAP_EFFECT_FLIP_DISCARD, 2, 1);
        fails += run_mode(&dev, &ctx, &factory, &vs, &ps, &cb, "DISCARD(Blt) 1buf sync=0", DXGI_SWAP_EFFECT_DISCARD, 1, 0);
        fails += run_gl_mode("OpenGL double-buffered");

        drop(cb);
        drop(vs);
        drop(ps);
        drop(factory);
        drop(adapter);
        drop(dxgi_dev);
        drop(ctx);
        drop(dev);
        println!(
            "=== Summary: {} ({} failures) ===",
            if fails == 0 { "ALL TEAR-FREE" } else { "TEARING DETECTED" },
            fails
        );
        std::process::exit(if fails != 0 { 1 } else { 0 });
    }
}

#[allow(dead_code)]
fn _unused(_: BOOL, _: &str, _: Duration) {}
