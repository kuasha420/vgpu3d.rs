use crate::util::*;
use windows::core::BOOL;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::HGDIOBJ;
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BITMAPINFO, BITMAPINFOHEADER, BitBlt, BLENDFUNCTION, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    FillRect, GdiFlush, GetDC, ReleaseDC, SelectObject, SetBkMode, SetDIBitsToDevice, SetTextColor,
    AC_SRC_OVER, BI_RGB, SRCCOPY, TRANSPARENT,
};

pub fn run_gdi_bench(r: &mut Results) {
    let (w, h) = (1280i32, 720i32);
    let hwnd = create_bench_window("vgpu_bench - GDI", w, h);
    // SAFETY: GDI calls on the live benchmark window DC; GDI objects are released below.
    unsafe {
        let hdc = GetDC(Some(hwnd));
        let br1 = CreateSolidBrush(windows::Win32::Foundation::COLORREF(rgb(40, 120, 220)));
        let br2 = CreateSolidBrush(windows::Win32::Foundation::COLORREF(rgb(220, 100, 40)));
        let n_fill = 5000;
        for _ in 0..200 {
            let rc = RECT {
                left: 0,
                top: 0,
                right: 256,
                bottom: 256,
            };
            FillRect(hdc, &rc, br1);
        }
        let _ = GdiFlush();
        let mut t0 = now_ms();
        for i in 0..n_fill {
            let x = (i * 37) % (w - 256);
            let y = (i * 23) % (h - 256);
            let rc = RECT {
                left: x,
                top: y,
                right: x + 256,
                bottom: y + 256,
            };
            FillRect(hdc, &rc, if (i & 1) != 0 { br1 } else { br2 });
        }
        let _ = GdiFlush();
        let mut dt = now_ms() - t0;
        r.record("GDI", "gdi_fillrect_256", n_fill as f64 / (dt / 1000.0), "ops/s", vec![], "");
        let _ = DeleteObject(HGDIOBJ(br1.0));
        let _ = DeleteObject(HGDIOBJ(br2.0));

        // 1b. TextOutW
        let txt: Vec<u16> = "vgpu3d 2D GDI text rendering benchmark 0123456789"
            .encode_utf16()
            .collect();
        let tlen = txt.len();
        let n_txt = 5000;
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(rgb(240, 240, 240)));
        t0 = now_ms();
        for i in 0..n_txt {
            let _ = windows::Win32::Graphics::Gdi::TextOutW(
                hdc,
                (i * 19) % (w - 300),
                (i * 13) % (h - 20),
                &txt[..tlen],
            );
        }
        let _ = GdiFlush();
        dt = now_ms() - t0;
        r.record("GDI", "gdi_textout_49ch", n_txt as f64 / (dt / 1000.0), "ops/s", vec![], "");

        // 1c. BitBlt 1280x720
        let memdc = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(memdc, HGDIOBJ(bmp.0));
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(rgb(20, 80, 140)));
        FillRect(memdc, &full, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));

        for _ in 0..10 {
            let _ = BitBlt(hdc, 0, 0, w, h, Some(memdc), 0, 0, SRCCOPY);
        }
        let _ = GdiFlush();
        let mut samples: Vec<f64> = Vec::new();
        let n_blt = 200;
        t0 = now_ms();
        for _ in 0..n_blt {
            let s0 = now_ms();
            let _ = BitBlt(hdc, 0, 0, w, h, Some(memdc), 0, 0, SRCCOPY);
            let _ = GdiFlush();
            samples.push(now_ms() - s0);
        }
        dt = now_ms() - t0;
        let mpix = (n_blt as f64 * w as f64 * h as f64 / 1e6) / (dt / 1000.0);
        r.record("GDI", "gdi_bitblt_720p", mpix, "MPix/s", samples, "");

        // 1d. AlphaBlend 1280x720
        let bf = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 128,
            AlphaFormat: 0,
        };
        samples = Vec::new();
        let n_alpha = 120;
        t0 = now_ms();
        for _ in 0..n_alpha {
            let s0 = now_ms();
            let _ = AlphaBlend(hdc, 0, 0, w, h, memdc, 0, 0, w, h, bf);
            let _ = GdiFlush();
            samples.push(now_ms() - s0);
        }
        dt = now_ms() - t0;
        r.record(
            "GDI",
            "gdi_alphablend_720p",
            (n_alpha as f64 * w as f64 * h as f64 / 1e6) / (dt / 1000.0),
            "MPix/s",
            samples,
            "",
        );

        // 1e. SetDIBitsToDevice 1280x720 (3.68 MB)
        let dib: Vec<u32> = vec![0xFF336699u32; (w * h) as usize];
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        samples = Vec::new();
        let n_dib = 120;
        t0 = now_ms();
        for _ in 0..n_dib {
            let s0 = now_ms();
            let _ = SetDIBitsToDevice(
                hdc,
                0,
                0,
                w as u32,
                h as u32,
                0,
                0,
                0,
                h as u32,
                dib.as_ptr() as *const core::ffi::c_void,
                &bmi,
                DIB_RGB_COLORS,
            );
            let _ = GdiFlush();
            samples.push(now_ms() - s0);
        }
        dt = now_ms() - t0;
        let mbs = (n_dib as f64 * w as f64 * h as f64 * 4.0 / (1024.0 * 1024.0)) / (dt / 1000.0);
        r.record("GDI", "gdi_dib_upload_720p", mbs, "MB/s", samples, "");

        SelectObject(memdc, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(memdc);
        let _ = ReleaseDC(Some(hwnd), hdc);
        destroy_window(hwnd);
    }
    // keep BOOL import used in signatures above
    let _: BOOL = windows::Win32::Foundation::FALSE;
}
