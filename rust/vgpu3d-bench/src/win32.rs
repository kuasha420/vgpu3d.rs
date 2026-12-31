use crate::util::*;
use windows::Win32::Foundation::{RECT, HWND};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    ScrollWindowEx, SetWindowPos, SWP_NOZORDER, SW_INVALIDATE,
};

pub fn run_win32_bench(r: &mut Results) {
    let (w, h) = (1280i32, 720i32);
    let hwnd = create_bench_window("vgpu_bench - Win32", w, h);
    // SAFETY: Win32 window/message calls on the live benchmark window.
    unsafe {
        // 2a. Move + Resize + UpdateWindow
        let mut samples: Vec<f64> = Vec::new();
        let n_mr = 120;
        let mut t0 = now_ms();
        for i in 0..n_mr {
            let s0 = now_ms();
            let dw = if (i & 1) != 0 { 40 } else { 0 };
            let _ = SetWindowPos(
                hwnd,
                None,
                40 + (i % 40),
                40 + (i % 20),
                w + dw,
                h + dw,
                SWP_NOZORDER,
            );
            let _ = InvalidateRect(Some(hwnd), None, false);
            let _ = UpdateWindow(hwnd);
            pump_msgs(hwnd);
            samples.push(now_ms() - s0);
        }
        let mut dt = now_ms() - t0;
        r.record("Win32", "win32_move_resize", n_mr as f64 / (dt / 1000.0), "ops/s", samples, "");

        // 2b. ScrollWindowEx
        samples = Vec::new();
        let n_scr = 200;
        t0 = now_ms();
        for _ in 0..n_scr {
            let s0 = now_ms();
            let _ = ScrollWindowEx(
                hwnd,
                0,
                -16,
                None,
                None,
                None,
                None,
                SW_INVALIDATE,
            );
            let _ = UpdateWindow(hwnd);
            samples.push(now_ms() - s0);
        }
        dt = now_ms() - t0;
        r.record("Win32", "win32_scroll_720p", n_scr as f64 / (dt / 1000.0), "ops/s", samples, "");

        // 2c. DwmFlush pacing
        samples = Vec::new();
        let n_dwm = 60;
        let _ = DwmFlush();
        t0 = now_ms();
        for _ in 0..n_dwm {
            let s0 = now_ms();
            if DwmFlush().is_err() {
                break;
            }
            samples.push(now_ms() - s0);
        }
        dt = now_ms() - t0;
        if !samples.is_empty() {
            r.record(
                "Win32",
                "win32_dwm_flush",
                samples.len() as f64 / (dt / 1000.0),
                "FPS",
                samples,
                "",
            );
        }
        destroy_window(hwnd);
    }
    let _: RECT;
    let _: HWND;
}
