//! Shared screen-capture tear detector for the tearcheck family
//! (`tearcheck.c`, `tearcheckvk.c`, `tearcheck12.cpp`): a worker thread BitBlts
//! the window's client area from the screen every ~10 ms and counts captures
//! that contain both red and blue, saving the first five mixed frames as BMPs.

use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush,
    GetDC, HGDIOBJ, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    HDC, SRCCOPY,
};

use crate::util::client_rect;

#[derive(Default)]
pub struct TearCounters {
    pub captures: AtomicI32,
    pub mixed: AtomicI32,
    pub red: AtomicI32,
    pub blue: AtomicI32,
    pub other: AtomicI32,
}

impl TearCounters {
    pub fn read(&self) -> (i32, i32, i32, i32, i32) {
        (
            self.captures.load(Ordering::SeqCst),
            self.red.load(Ordering::SeqCst),
            self.blue.load(Ordering::SeqCst),
            self.mixed.load(Ordering::SeqCst),
            self.other.load(Ordering::SeqCst),
        )
    }
}

/// Start the capture thread; `hwnd` is passed as a raw integer because HWND is
/// not Send. Stop it by setting `stop` and joining the handle.
pub fn spawn_capture_thread(
    hwnd: HWND,
    prefix: &'static str,
    stop: Arc<AtomicBool>,
    stats: Arc<TearCounters>,
) -> JoinHandle<()> {
    let h = hwnd.0 as usize;
    thread::spawn(move || {
        // SAFETY: the window handle stays alive until the main thread joins
        // this worker after setting `stop`; GDI handles are checked and freed.
        unsafe {
            capture_loop(h, prefix, &stop, &stats);
        }
    })
}

unsafe fn save_bmp(name: &str, bi: &BITMAPINFO, bits: *const c_void, bytes: usize) {
    if bits.is_null() {
        return;
    }
    let bh = &bi.bmiHeader;
    let mut out: Vec<u8> = Vec::with_capacity(54 + bytes);
    out.extend_from_slice(&0x4d42u16.to_le_bytes());
    out.extend_from_slice(&((54 + bytes) as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&bh.biSize.to_le_bytes());
    out.extend_from_slice(&bh.biWidth.to_le_bytes());
    out.extend_from_slice(&bh.biHeight.to_le_bytes());
    out.extend_from_slice(&bh.biPlanes.to_le_bytes());
    out.extend_from_slice(&bh.biBitCount.to_le_bytes());
    out.extend_from_slice(&bh.biCompression.to_le_bytes());
    out.extend_from_slice(&bh.biSizeImage.to_le_bytes());
    out.extend_from_slice(&bh.biXPelsPerMeter.to_le_bytes());
    out.extend_from_slice(&bh.biYPelsPerMeter.to_le_bytes());
    out.extend_from_slice(&bh.biClrUsed.to_le_bytes());
    out.extend_from_slice(&bh.biClrImportant.to_le_bytes());
    out.extend_from_slice(std::slice::from_raw_parts(bits as *const u8, bytes));
    let _ = std::fs::write(name, out);
}

unsafe fn capture_loop(
    hwnd_raw: usize,
    prefix: &'static str,
    stop: &AtomicBool,
    stats: &TearCounters,
) {
    let hwnd = HWND(hwnd_raw as *mut c_void);
    let rc = client_rect(hwnd);
    let mut o = POINT { x: 0, y: 0 };
    let _ = ClientToScreen(hwnd, &mut o);
    let w = rc.right;
    let h = rc.bottom;
    let screen: HDC = GetDC(None);
    let mem: HDC = CreateCompatibleDC(Some(screen));
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = match CreateDIBSection(
        Some(screen),
        &bi,
        DIB_RGB_COLORS,
        &mut bits,
        None,
        0,
    ) {
        Ok(b) => b,
        Err(_) => {
            let _ = DeleteDC(mem);
            let _ = ReleaseDC(None, screen);
            return;
        }
    };
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    thread::sleep(Duration::from_millis(1500)); // let the window appear and the chain fill
    let mut saved = 0i32;
    while !stop.load(Ordering::Relaxed) {
        let _ = BitBlt(mem, 0, 0, w, h, Some(screen), o.x, o.y, SRCCOPY);
        let _ = GdiFlush();
        let mut red = 0i32;
        let mut blue = 0i32;
        let mut other = 0i32;
        let mut n = 0i32;
        let ystep = h / 20;
        let xstep = w / 32;
        if ystep > 0 && xstep > 0 {
            let mut y = h / 40;
            while y < h {
                let mut x = w / 64;
                while x < w {
                    let p = (bits as *const u8)
                        .add(((y as usize) * (w as usize) + x as usize) * 4);
                    let b = *p;
                    let g = *p.add(1);
                    let r = *p.add(2);
                    if r > 180 && b < 80 && g < 80 {
                        red += 1;
                    } else if b > 180 && r < 80 && g < 80 {
                        blue += 1;
                    } else {
                        other += 1;
                    }
                    n += 1;
                    x += xstep;
                }
                y += ystep;
            }
        }
        stats.captures.fetch_add(1, Ordering::SeqCst);
        if other > n / 2 {
            stats.other.fetch_add(1, Ordering::SeqCst);
        }
        if red > n / 33 && blue > n / 33 {
            stats.mixed.fetch_add(1, Ordering::SeqCst);
            if saved < 5 {
                saved += 1;
                let name = format!("{prefix}-{saved}.bmp");
                save_bmp(&name, &bi, bits as *const c_void, (w * h * 4) as usize);
            }
        } else if red >= blue {
            stats.red.fetch_add(1, Ordering::SeqCst);
        } else {
            stats.blue.fetch_add(1, Ordering::SeqCst);
        }
        thread::sleep(Duration::from_millis(10));
    }
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    let _ = ReleaseDC(None, screen);
}
