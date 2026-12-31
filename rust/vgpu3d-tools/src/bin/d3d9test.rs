//! Rust port of `src/umd/d3d9test/d3d9test.c` — Direct3D 9 smoke test: HAL
//! device on the default adapter, clear + GetRenderTargetData pixel check,
//! present for a few seconds (optional leak counters), then a one-second
//! known-colour present checked on the composed screen.

use std::ptr::null_mut;

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct3D9::{
    Direct3DCreate9, D3DADAPTER_DEFAULT, D3DBACKBUFFER_TYPE_MONO, D3DCLEAR_TARGET,
    D3DCREATE_HARDWARE_VERTEXPROCESSING, D3DDEVTYPE_HAL, D3DFMT_X8R8G8B8, D3DLOCKED_RECT,
    D3DLOCK_READONLY, D3DPOOL_SYSTEMMEM, D3DPRESENT_INTERVAL_ONE, D3DPRESENT_PARAMETERS,
    D3DSWAPEFFECT_DISCARD, D3D_SDK_VERSION, IDirect3DDevice9, IDirect3DSurface9,
};
use windows::Win32::Graphics::Direct3D9::D3DADAPTER_IDENTIFIER9;
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetDC, GetPixel, ReleaseDC};
use windows::Win32::System::Threading::Sleep;
use windows::Win32::UI::WindowsAndMessaging::{WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE};

use vgpu3d_tools::util::{
    atoi, client_rect, cstr, make_window_ansi, process_handle_count, pump_msgs_any, reserved_mib,
    tick_count,
};

fn xrgb(r: u32, g: u32, b: u32) -> u32 {
    0xff00_0000 | ((r & 0xff) << 16) | ((g & 0xff) << 8) | (b & 0xff)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg_secs = if args.len() > 1 { atoi(&args[1]) } else { 0 };
    let seconds: u32 = if arg_secs > 0 { arg_secs as u32 } else { 3 };

    // SAFETY: D3D9/DXGI/Win32 calls use checked HRESULTs and the window and
    // device handles stay alive for the lifetime of the process.
    unsafe {
        let d3d = match Direct3DCreate9(D3D_SDK_VERSION) {
            Some(d) => d,
            None => {
                println!("[FAIL] Direct3DCreate9");
                std::process::exit(1);
            }
        };
        let mut id: D3DADAPTER_IDENTIFIER9 = std::mem::zeroed();
        let _ = d3d.GetAdapterIdentifier(D3DADAPTER_DEFAULT, 0, &mut id);
        println!(
            "[INFO] adapter: {} (driver {})",
            cstr(id.Description.as_ptr() as *const u8),
            cstr(id.Driver.as_ptr() as *const u8)
        );

        let hwnd = make_window_ansi(
            "d3d9test",
            "d3d9test",
            WS_EX_TOPMOST,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            640,
            480,
            false,
        );

        let mut pp: D3DPRESENT_PARAMETERS = std::mem::zeroed();
        pp.Windowed = BOOL(1);
        pp.SwapEffect = D3DSWAPEFFECT_DISCARD;
        pp.BackBufferFormat = D3DFMT_X8R8G8B8;
        pp.BackBufferWidth = 64;
        pp.BackBufferHeight = 64;
        pp.hDeviceWindow = hwnd;
        pp.PresentationInterval = D3DPRESENT_INTERVAL_ONE as u32;

        let mut dev: Option<IDirect3DDevice9> = None;
        let hr = d3d.CreateDevice(
            D3DADAPTER_DEFAULT,
            D3DDEVTYPE_HAL,
            hwnd,
            D3DCREATE_HARDWARE_VERTEXPROCESSING as u32,
            &mut pp,
            &mut dev,
        );
        if let Err(e) = hr {
            println!("[FAIL] CreateDevice HAL = 0x{:08x}", e.code().0 as u32);
            std::process::exit(1);
        }
        let dev = dev.unwrap();
        println!("[PASS] CreateDevice HAL");

        let _ = dev.Clear(
            0,
            std::ptr::null(),
            D3DCLEAR_TARGET as u32,
            xrgb(64, 128, 191),
            1.0,
            0,
        );
        let bb = dev.GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO).ok();
        let mut sys: Option<IDirect3DSurface9> = None;
        let sysr = dev.CreateOffscreenPlainSurface(
            64,
            64,
            D3DFMT_X8R8G8B8,
            D3DPOOL_SYSTEMMEM,
            &mut sys,
            null_mut(),
        );
        let mut ok = false;
        let mut printed = false;
        let mut hr_val: u32 = 0;
        if let (Some(b), Ok(()), Some(s)) = (&bb, &sysr, &sys) {
            let r = dev.GetRenderTargetData(b, s);
            if let Err(e) = &r {
                hr_val = e.code().0 as u32;
            }
            if r.is_ok() {
                let mut lr: D3DLOCKED_RECT = std::mem::zeroed();
                if s.LockRect(&mut lr, std::ptr::null(), D3DLOCK_READONLY as u32).is_ok() {
                    let px = (lr.pBits as *const u8).offset((32 * lr.Pitch + 32 * 4) as isize);
                    let bv = (*px.add(0)) as i32;
                    let gv = (*px.add(1)) as i32;
                    let rv = (*px.add(2)) as i32;
                    ok = (rv - 64).abs() <= 1 && (gv - 128).abs() <= 1 && (bv - 191).abs() <= 1;
                    println!(
                        "[{}] readback pixel R={} G={} B={} (expect 64 128 191)",
                        if ok { "PASS" } else { "FAIL" },
                        rv,
                        gv,
                        bv
                    );
                    let _ = s.UnlockRect();
                    printed = true;
                }
            }
        }
        if !printed {
            println!("[FAIL] GetRenderTargetData/LockRect 0x{:08x}", hr_val);
        }

        let start = tick_count();
        let end = start.wrapping_add(seconds.wrapping_mul(1000));
        let mut handles0: u32 = 0;
        let mut reserved0 = 0.0f64;
        let mut frames: u32 = 0;
        while tick_count() < end {
            if handles0 == 0 && tick_count().wrapping_sub(start) >= 1000 {
                handles0 = process_handle_count();
                reserved0 = reserved_mib();
            }
            pump_msgs_any();
            let _ = dev.Clear(
                0,
                std::ptr::null(),
                D3DCLEAR_TARGET as u32,
                xrgb(frames % 256, 80, 160),
                1.0,
                0,
            );
            if dev
                .Present(
                    std::ptr::null(),
                    std::ptr::null(),
                    HWND(null_mut()),
                    std::ptr::null(),
                )
                .is_err()
            {
                println!("[FAIL] Present");
                std::process::exit(1);
            }
            frames += 1;
        }
        println!(
            "[PASS] presented {} frames ({:.1} fps)",
            frames,
            frames as f64 / seconds as f64
        );
        if seconds > 3 {
            let handles1 = process_handle_count();
            println!(
                "[INFO] after 1 s: {} handles, {:.1} MiB reserved; after {} s: {} handles, {:.1} MiB reserved",
                handles0,
                reserved0,
                seconds,
                handles1,
                reserved_mib()
            );
        }

        // the window must show what was presented, not only render it
        let end2 = tick_count().wrapping_add(1000);
        while tick_count() < end2 {
            pump_msgs_any();
            let _ = dev.Clear(
                0,
                std::ptr::null(),
                D3DCLEAR_TARGET as u32,
                xrgb(200, 40, 120),
                1.0,
                0,
            );
            if dev
                .Present(
                    std::ptr::null(),
                    std::ptr::null(),
                    HWND(null_mut()),
                    std::ptr::null(),
                )
                .is_err()
            {
                println!("[FAIL] Present");
                std::process::exit(1);
            }
        }
        Sleep(200);
        let rc = client_rect(hwnd);
        let mut c = POINT {
            x: rc.right / 2,
            y: rc.bottom / 2,
        };
        let _ = ClientToScreen(hwnd, &mut c);
        let screen = GetDC(None);
        let wpx = GetPixel(screen, c.x, c.y);
        let _ = ReleaseDC(None, screen);
        let rv = (wpx.0 & 0xff) as i32;
        let gv = ((wpx.0 >> 8) & 0xff) as i32;
        let bv = ((wpx.0 >> 16) & 0xff) as i32;
        let shown = (rv - 200).abs() <= 2 && (gv - 40).abs() <= 2 && (bv - 120).abs() <= 2;
        println!(
            "[{}] window pixel R={} G={} B={} (expect 200 40 120)",
            if shown { "PASS" } else { "FAIL" },
            rv,
            gv,
            bv
        );
        std::process::exit(if ok && shown { 0 } else { 1 });
    }
}
