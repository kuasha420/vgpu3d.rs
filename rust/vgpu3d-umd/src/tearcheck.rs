//! Tear-check classification of frames handed to the KMD, and the on-demand
//! BMP dump used with `TearCheckDump`.
//!
//! Port of `vgpu_tearcheck`, `vgpu_tearcheck_dump` and
//! `vgpu_tearcheck_enabled` from `vgpu_triton_backend.c`.

use core::ffi::c_void;
use core::mem::zeroed;
use std::sync::Mutex;

use vgpu3d_abi::triton as tr;

use crate::tr_log;
use crate::winapi;

pub fn tearcheck_enabled() -> bool {
    crate::config::config().tear_check
}

/// Minimum row width for the tear-check dump; `w <= 0`, `h <= 0`, a null
/// pointer, a zero pitch, or a pitch narrower than the row returns early.
fn dump_geometry_ok(px: *const u8, pitch: u32, w: i32, h: i32) -> Option<usize> {
    if px.is_null() || pitch == 0 || w <= 0 || h <= 0 {
        return None;
    }
    let row_bytes = (w as usize).checked_mul(4)?;
    if (pitch as usize) < row_bytes {
        return None;
    }
    Some(row_bytes)
}

struct TearStats {
    frames: i32,
    red_frames: i32,
    blue_frames: i32,
    mixed: i32,
    other: i32,
    seen: u32,
    left: u32,
}

impl TearStats {
    const fn new() -> Self {
        Self {
            frames: 0,
            red_frames: 0,
            blue_frames: 0,
            mixed: 0,
            other: 0,
            seen: 0,
            left: 0,
        }
    }
}

static TEAR_STATS: Mutex<TearStats> = Mutex::new(TearStats::new());

/// TearCheckDump (REG_DWORD, polled every 60 frames): when it changes to a new
/// non-zero N, the next N handed-over frames are written as
/// `C:\vgpu\hand\<process>-<frame>.bmp` for inspecting exactly what went to the
/// host.
unsafe fn tearcheck_dump(
    px: *const u8,
    pitch: u32,
    w: i32,
    h: i32,
    fmt: tr::DXGI_FORMAT,
    s: &mut TearStats,
) {
    let Some(row_bytes) = dump_geometry_ok(px, pitch, w, h) else {
        return;
    };
    let Some(line_bytes) = (w as u32).checked_mul(4) else {
        return;
    };
    let Some(pixel_bytes) = (w as u32)
        .checked_mul(h as u32)
        .and_then(|n| n.checked_mul(4))
    else {
        return;
    };
    let off_bits: u32 = 14 + 40;
    let Some(size) = off_bits.checked_add(pixel_bytes) else {
        return;
    };
    if s.frames % 60 == 0 {
        let v = crate::stats::reg_dword("TearCheckDump", 0);
        if v != 0 && v != s.seen {
            s.left = v;
            // SAFETY: static C path string; CreateDirectoryA has no pointer
            // preconditions beyond the NUL-terminated name.
            unsafe {
                winapi::CreateDirectoryA(
                    c"C:\\vgpu\\hand".as_ptr(),
                    core::ptr::null_mut(),
                );
            }
        }
        s.seen = v;
    }
    if s.left == 0 {
        return;
    }
    s.left -= 1;
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut exe: [u8; winapi::MAX_PATH] = unsafe { zeroed() };
    // SAFETY: exe is MAX_PATH bytes; GetModuleFileNameA writes at most that.
    unsafe {
        winapi::GetModuleFileNameA(
            core::ptr::null_mut(),
            exe.as_mut_ptr() as *mut i8,
            winapi::MAX_PATH as u32,
        );
    }
    let end = exe.iter().position(|&b| b == 0).unwrap_or(exe.len());
    let exe_bytes = exe.get(..end).unwrap_or(&[]);
    let base_start = exe_bytes
        .iter()
        .rposition(|&b| b == b'\\')
        .map(|i| i + 1)
        .unwrap_or(0);
    let base = String::from_utf8_lossy(exe_bytes.get(base_start..).unwrap_or(&[]));
    let name = format!("C:\\vgpu\\hand\\{}-{:05}.bmp\0", base, s.frames);
    // SAFETY: name is NUL-terminated and the remaining args are constants/null.
    let raw_f = unsafe {
        winapi::CreateFileA(
            name.as_ptr() as *const i8,
            winapi::GENERIC_WRITE,
            0,
            core::ptr::null_mut(),
            winapi::CREATE_ALWAYS,
            winapi::FILE_ATTRIBUTE_NORMAL,
            core::ptr::null_mut(),
        )
    };
    // SAFETY: CreateFileA returns an owned handle, or INVALID_HANDLE_VALUE on
    // failure which `OwnedHandle::from_raw` rejects.
    let Some(file) = (unsafe { crate::os::OwnedHandle::from_raw(raw_f) }) else {
        return;
    };
    let f = file.as_raw();
    let mut wr: u32 = 0;
    // BITMAPFILEHEADER (14 bytes, packed)
    let mut fh = [0u8; 14];
    fh[0] = 0x42;
    fh[1] = 0x4d;
    fh[2..6].copy_from_slice(&size.to_le_bytes());
    fh[10..14].copy_from_slice(&off_bits.to_le_bytes());
    // SAFETY: fh is 14 bytes and wr is a valid out-pointer.
    unsafe {
        winapi::WriteFile(f, fh.as_ptr() as *const c_void, 14, &mut wr, core::ptr::null_mut());
    }
    // BITMAPINFOHEADER (40 bytes)
    let mut ih = [0u8; 40];
    ih[0..4].copy_from_slice(&40u32.to_le_bytes());
    ih[4..8].copy_from_slice(&(w as u32).to_le_bytes());
    ih[8..12].copy_from_slice(&(-h as u32).to_le_bytes());
    ih[12..14].copy_from_slice(&1u16.to_le_bytes());
    ih[14..16].copy_from_slice(&32u16.to_le_bytes());
    // SAFETY: ih is 40 bytes and wr is a valid out-pointer.
    unsafe {
        winapi::WriteFile(f, ih.as_ptr() as *const c_void, 40, &mut wr, core::ptr::null_mut());
    }
    let bgra = fmt == winapi::DXGI_FORMAT_B8G8R8A8_UNORM
        || fmt == winapi::DXGI_FORMAT_B8G8R8X8_UNORM
        || fmt == winapi::DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;
    let mut row = vec![0u8; row_bytes];
    for y in 0..h {
        let Some(row_off) = (y as usize).checked_mul(pitch as usize) else {
            break;
        };
        // SAFETY: px is the caller's frame buffer with `h` rows of `pitch`
        // bytes (pitch >= row_bytes checked above); row holds row_bytes bytes.
        unsafe {
            let src = px.add(row_off);
            row.copy_from_slice(core::slice::from_raw_parts(src, row_bytes));
        }
        if !bgra {
            crate::simd::swizzle_rgba_bgra_in_place(&mut row);
        }
        // SAFETY: row is row_bytes == line_bytes bytes and wr is a valid
        // out-pointer.
        unsafe {
            winapi::WriteFile(
                f,
                row.as_ptr() as *const c_void,
                line_bytes,
                &mut wr,
                core::ptr::null_mut(),
            );
        }
    }
    // `file` (an `os::OwnedHandle`) closes the handle when it drops here.
}

pub unsafe fn tearcheck(
    px: *const u8,
    pitch: u32,
    w: i32,
    h: i32,
    fmt: tr::DXGI_FORMAT,
) {
    if dump_geometry_ok(px, pitch, w, h).is_none() {
        return;
    }
    let mut guard = TEAR_STATS.lock().unwrap_or_else(|e| e.into_inner());
    let s = &mut *guard;
    let bgra = fmt == winapi::DXGI_FORMAT_B8G8R8A8_UNORM
        || fmt == winapi::DXGI_FORMAT_B8G8R8X8_UNORM
        || fmt == winapi::DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;
    let mut red: u32 = 0;
    let mut blue: u32 = 0;
    let mut n: u32 = 0;
    let mut y = h / 64;
    while y < h {
        let mut x = w / 128;
        while x < w {
            let Some(off) = (y as usize)
                .checked_mul(pitch as usize)
                .and_then(|v| (x as usize).checked_mul(4).and_then(|o| v.checked_add(o)))
            else {
                break;
            };
            // SAFETY: px is the caller's frame buffer with `h` rows of `pitch`
            // bytes; x and y are inside the w/h box and off is checked.
            let (r, g, b) = unsafe {
                let p = px.add(off);
                if bgra {
                    (*p.add(2), *p.add(1), *p)
                } else {
                    (*p, *p.add(1), *p.add(2))
                }
            };
            if r > 180 && g < 80 && b < 80 {
                red += 1;
            } else if b > 180 && g < 80 && r < 80 {
                blue += 1;
            }
            n += 1;
            x += (w / 64).max(1);
        }
        y += (h / 32).max(1);
    }
    s.frames += 1;
    // SAFETY: px/pitch/w/h are the caller's frame buffer contract.
    unsafe { tearcheck_dump(px, pitch, w, h, fmt, s) };
    if red > n / 50 && blue > n / 50 {
        s.mixed += 1;
    } else if red > n / 50 {
        s.red_frames += 1;
    } else if blue > n / 50 {
        s.blue_frames += 1;
    } else {
        s.other += 1;
    }
    if s.frames % 300 == 0 {
        // SAFETY: zero-initialises this POD C struct/stack buffer.
        let mut exe: [u8; winapi::MAX_PATH] = unsafe { zeroed() };
        // SAFETY: exe is MAX_PATH bytes; GetModuleFileNameA writes at most that.
        unsafe {
            winapi::GetModuleFileNameA(
                core::ptr::null_mut(),
                exe.as_mut_ptr() as *mut i8,
                winapi::MAX_PATH as u32,
            );
        }
        let end = exe.iter().position(|&b| b == 0).unwrap_or(exe.len());
        let exe_bytes = exe.get(..end).unwrap_or(&[]);
        let base_start = exe_bytes
            .iter()
            .rposition(|&b| b == b'\\')
            .map(|i| i + 1)
            .unwrap_or(0);
        let base = String::from_utf8_lossy(exe_bytes.get(base_start..).unwrap_or(&[]));
        tr_log!(
            "vgpu: tearcheck {} frames={} red={} blue={} MIXED={} other={} (box {}x{})",
            base,
            s.frames,
            s.red_frames,
            s.blue_frames,
            s.mixed,
            s.other,
            w,
            h
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dump_geometry_rejects_bad_boxes() {
        let px = [0u8; 16].as_ptr();
        assert_eq!(dump_geometry_ok(px, 64, 16, 1), Some(64));
        assert_eq!(dump_geometry_ok(core::ptr::null(), 64, 16, 1), None);
        assert_eq!(dump_geometry_ok(px, 0, 16, 1), None);
        assert_eq!(dump_geometry_ok(px, 64, 0, 1), None);
        assert_eq!(dump_geometry_ok(px, 64, 16, 0), None);
        assert_eq!(dump_geometry_ok(px, 64, -4, 1), None);
        assert_eq!(dump_geometry_ok(px, 64, 16, -1), None);
        assert_eq!(dump_geometry_ok(px, 63, 16, 1), None);
    }
}
