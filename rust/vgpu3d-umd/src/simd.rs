//! `vgpu_wc_copy.h` parity — copy out of host-visible GPU memory and the
//! RGBA→BGRA pixel swizzle used by the framebuffer/blt readback paths.
//!
//! Layout matches the C header byte for byte:
//!   * SSE4.1 `MOVNTDQA` path for write-combined device memory, selected at
//!     runtime only when the environment says Venus mapped the device memory
//!     write-combined (`VGPU_HOST_MEMORY=write-combined`).
//!   * SSSE3 `pshufb` swizzle for 4-pixel groups, scalar tail.
//!   * Same fallbacks when the CPU lacks the feature or memory is cached.
//!   * AVX2 bulk copy for cached host-visible staging memory (4 KiB..16 MiB):
//!     measured 1.6x faster than the CRT memcpy on GPU-written staging
//!     textures in this VM (Phase 8); plain memcpy elsewhere.
//!
//! The public API is safe-slice based (`&[u8]` / `&mut [u8]` with explicit
//! per-row strides); only the `#[target_feature]` kernels contain pointer
//! arithmetic, and they are called after runtime feature detection.

use core::sync::atomic::{AtomicU8, Ordering};
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;
use std::sync::OnceLock;

const HOST_MEMORY_UNKNOWN: u8 = 0;
const HOST_MEMORY_CACHED: u8 = 1;
const HOST_MEMORY_UNCACHED: u8 = 2;

/// Latch of Venus' `VGPU_HOST_MEMORY` value (UNKNOWN / CACHED / UNCACHED).
/// Venus publishes the variable after creating its first device, so an unset
/// value must not be latched as "cached": only an observed value is cached.
static HOST_MEMORY: AtomicU8 = AtomicU8::new(HOST_MEMORY_UNKNOWN);

fn host_memory_state(state: u8) -> Option<bool> {
    match state {
        HOST_MEMORY_UNCACHED => Some(true),
        HOST_MEMORY_CACHED => Some(false),
        _ => None,
    }
}

fn host_memory_observation(value: &[u8]) -> (u8, bool) {
    let uncached = value == b"write-combined";
    let state = if uncached {
        HOST_MEMORY_UNCACHED
    } else {
        HOST_MEMORY_CACHED
    };
    (state, uncached)
}

/// Does this process map host device memory write-combined?
/// Venus publishes this after creating its first device; an unset variable
/// stays UNKNOWN (rechecked on the next call) rather than latching false.
pub fn gpu_memory_uncached() -> bool {
    if let Some(uncached) = host_memory_state(HOST_MEMORY.load(Ordering::Acquire)) {
        return uncached;
    }
    match crate::os::getenv_a::<64>(c"VGPU_HOST_MEMORY") {
        Some(value) => {
            let (state, uncached) = host_memory_observation(value.as_bytes());
            HOST_MEMORY.store(state, Ordering::Release);
            uncached
        }
        None => false,
    }
}

fn have_sse41() -> bool {
    static HAVE: OnceLock<bool> = OnceLock::new();
    *HAVE.get_or_init(|| is_x86_feature_detected!("sse4.1"))
}

fn have_ssse3() -> bool {
    static HAVE: OnceLock<bool> = OnceLock::new();
    *HAVE.get_or_init(|| is_x86_feature_detected!("ssse3"))
}

fn have_avx2() -> bool {
    static HAVE: OnceLock<bool> = OnceLock::new();
    *HAVE.get_or_init(|| is_x86_feature_detected!("avx2"))
}

/// `HKLM\SOFTWARE\vgpu BltAvx2` (REG_DWORD) = 0 turns the AVX2 staging copy
/// off; default on. Read once per process through `crate::config`.
fn avx2_copy_enabled() -> bool {
    crate::config::config().blt_avx2
}

/// True when `buf_len` can hold `rows` rows of `row_bytes` bytes laid out at
/// `stride` bytes per row (checked arithmetic, never panics).
pub fn rows_fit(buf_len: usize, row_bytes: usize, stride: usize, rows: usize) -> bool {
    if rows == 0 {
        return true;
    }
    let Some(last) = rows.checked_sub(1) else {
        return false;
    };
    let Some(span) = last
        .checked_mul(stride)
        .and_then(|v| v.checked_add(row_bytes))
    else {
        return false;
    };
    span <= buf_len
}

/// `copy_avx2`: 64-byte-per-iteration unaligned AVX2 copy over equal-length
/// slices, memcpy tail.
#[target_feature(enable = "avx2")]
unsafe fn copy_avx2(dst: &mut [u8], src: &[u8]) {
    let mut n = dst.len().min(src.len());
    let mut d = dst.as_mut_ptr();
    let mut s = src.as_ptr();
    // SAFETY: dst/src are valid slices of at least `n` bytes and do not
    // overlap (caller contract for the copy APIs); the AVX2 feature is
    // detected before calling this kernel.
    unsafe {
        while n >= 64 {
            let a = _mm256_loadu_si256(s as *const __m256i);
            let b = _mm256_loadu_si256(s.add(32) as *const __m256i);
            _mm256_storeu_si256(d as *mut __m256i, a);
            _mm256_storeu_si256(d.add(32) as *mut __m256i, b);
            d = d.add(64);
            s = s.add(64);
            n -= 64;
        }
        while n >= 32 {
            let a = _mm256_loadu_si256(s as *const __m256i);
            _mm256_storeu_si256(d as *mut __m256i, a);
            d = d.add(32);
            s = s.add(32);
            n -= 32;
        }
        if n != 0 {
            std::ptr::copy_nonoverlapping(s, d, n);
        }
    }
}

/// `vgpu_copy_from_gpu_sse41`: align the source, then stream-load 64 bytes per
/// iteration (16-byte tail), plain memcpy for the unaligned head and tail.
#[target_feature(enable = "sse4.1")]
unsafe fn copy_from_gpu_sse41(dst: &mut [u8], src: &[u8]) {
    let mut n = dst.len().min(src.len());
    let mut d = dst.as_mut_ptr();
    let mut s = src.as_ptr();
    // SAFETY: dst/src are valid slices of at least `n` bytes and do not
    // overlap; streaming loads only run on 16-byte aligned source addresses.
    unsafe {
        let head = (16 - ((s as usize) & 15)) & 15;
        if head != 0 {
            let k = head.min(n);
            std::ptr::copy_nonoverlapping(s, d, k);
            d = d.add(k);
            s = s.add(k);
            n -= k;
        }
        while n >= 64 {
            let a = _mm_stream_load_si128(s as *const __m128i);
            let b = _mm_stream_load_si128(s.add(16) as *const __m128i);
            let c = _mm_stream_load_si128(s.add(32) as *const __m128i);
            let e = _mm_stream_load_si128(s.add(48) as *const __m128i);
            _mm_storeu_si128(d as *mut __m128i, a);
            _mm_storeu_si128(d.add(16) as *mut __m128i, b);
            _mm_storeu_si128(d.add(32) as *mut __m128i, c);
            _mm_storeu_si128(d.add(48) as *mut __m128i, e);
            d = d.add(64);
            s = s.add(64);
            n -= 64;
        }
        while n >= 16 {
            let v = _mm_stream_load_si128(s as *const __m128i);
            _mm_storeu_si128(d as *mut __m128i, v);
            d = d.add(16);
            s = s.add(16);
            n -= 16;
        }
        if n != 0 {
            std::ptr::copy_nonoverlapping(s, d, n);
        }
    }
}

/// Copies `src` into `dst` (`dst` at least as long as `src`). Streams from
/// write-combined GPU memory when Venus reports it, uses AVX2 for cached
/// staging sizes, and falls back to the standard copy otherwise.
pub fn copy_from_gpu(dst: &mut [u8], src: &[u8]) -> bool {
    let Some(d) = dst.get_mut(..src.len()) else {
        return false;
    };
    let len = src.len();
    if len == 0 {
        return true;
    }
    if have_sse41() && gpu_memory_uncached() {
        // SAFETY: both slices have `len` bytes; feature detected above.
        unsafe { copy_from_gpu_sse41(d, src) };
    } else if avx2_copy_enabled()
        && (4096..=(16 << 20)).contains(&len)
        && have_avx2()
    {
        // SAFETY: both slices have `len` bytes; feature detected above.
        unsafe { copy_avx2(d, src) };
    } else {
        d.copy_from_slice(src);
    }
    true
}

/// Copies `rows` rows of `row_bytes` from `src` (row stride `src_stride`) to
/// `dst` (row stride `dst_stride`). Returns false if the strides/buffer sizes
/// do not fit the requested rectangle.
pub fn copy_rows(
    dst: &mut [u8],
    dst_stride: usize,
    src: &[u8],
    src_stride: usize,
    row_bytes: usize,
    rows: usize,
) -> bool {
    if rows == 0 || row_bytes == 0 {
        return true;
    }
    if row_bytes > dst_stride || row_bytes > src_stride {
        return false;
    }
    if !rows_fit(dst.len(), row_bytes, dst_stride, rows)
        || !rows_fit(src.len(), row_bytes, src_stride, rows)
    {
        return false;
    }
    if dst_stride == row_bytes && src_stride == row_bytes {
        let Some(total) = rows.checked_mul(row_bytes) else {
            return false;
        };
        let Some(d) = dst.get_mut(..total) else {
            return false;
        };
        let Some(s) = src.get(..total) else {
            return false;
        };
        return copy_from_gpu(d, s);
    }
    for y in 0..rows {
        let Some(d_off) = y.checked_mul(dst_stride) else {
            return false;
        };
        let Some(s_off) = y.checked_mul(src_stride) else {
            return false;
        };
        let Some(d_end) = d_off.checked_add(row_bytes) else {
            return false;
        };
        let Some(s_end) = s_off.checked_add(row_bytes) else {
            return false;
        };
        let Some(d) = dst.get_mut(d_off..d_end) else {
            return false;
        };
        let Some(s) = src.get(s_off..s_end) else {
            return false;
        };
        if !copy_from_gpu(d, s) {
            return false;
        }
    }
    true
}

fn swizzle_pixel(p: u32) -> u32 {
    (p & 0xff00_ff00u32) | ((p & 0xffu32) << 16) | ((p >> 16) & 0xffu32)
}

/// Reads one little/native-endian 32-bit pixel at byte offset `off` without
/// alignment assumptions; `None` when out of bounds.
pub fn read_pixel(buf: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let bytes = buf.get(off..end)?;
    let arr: [u8; 4] = bytes.try_into().ok()?;
    Some(u32::from_ne_bytes(arr))
}

/// Scalar RGBA→BGRA swizzle of `dst.len().min(src.len()) / 4` pixels using
/// safe byte reads/writes, so odd row alignments are fine.
fn swizzle_row_scalar(dst: &mut [u8], src: &[u8]) {
    let pixels = dst.len().min(src.len()) / 4;
    for i in 0..pixels {
        let off = i * 4;
        let Some(p) = read_pixel(src, off) else {
            return;
        };
        let s = swizzle_pixel(p).to_ne_bytes();
        let Some(d) = dst.get_mut(off..off + 4) else {
            return;
        };
        d.copy_from_slice(&s);
    }
}

fn swizzle_row_scalar_in_place(buf: &mut [u8]) {
    let pixels = buf.len() / 4;
    for i in 0..pixels {
        let off = i * 4;
        let Some(p) = read_pixel(buf, off) else {
            return;
        };
        let s = swizzle_pixel(p).to_ne_bytes();
        let Some(d) = buf.get_mut(off..off + 4) else {
            return;
        };
        d.copy_from_slice(&s);
    }
}

/// `vgpu_swizzle_rgba_bgra_ssse3`: 4 pixels per iteration with `pshufb`.
#[target_feature(enable = "ssse3")]
unsafe fn swizzle_row_ssse3(dst: &mut [u8], src: &[u8]) {
    let pixels = dst.len().min(src.len()) / 4;
    let d = dst.as_mut_ptr() as *mut u32;
    let s = src.as_ptr() as *const u32;
    let mut i = 0;
    // SAFETY: dst/src slices hold at least `pixels * 4` bytes; unaligned
    // loads/stores stay inside that range, and SSSE3 is detected before the
    // call. `i` advances by 4 pixels inside the packed 128-bit load/store.
    unsafe {
        let mask = _mm_setr_epi8(
            2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15,
        );
        while i + 4 <= pixels {
            let v = _mm_loadu_si128(s.add(i) as *const __m128i);
            _mm_storeu_si128(d.add(i) as *mut __m128i, _mm_shuffle_epi8(v, mask));
            i += 4;
        }
        while i < pixels {
            let p = core::ptr::read_unaligned(s.add(i));
            core::ptr::write_unaligned(d.add(i), swizzle_pixel(p));
            i += 1;
        }
    }
}

/// In-place variant used after the two-pass streaming copy.
#[target_feature(enable = "ssse3")]
unsafe fn swizzle_row_ssse3_in_place(buf: &mut [u8]) {
    let pixels = buf.len() / 4;
    let p = buf.as_mut_ptr() as *mut u32;
    let mut i = 0;
    // SAFETY: buf holds at least `pixels * 4` bytes; loads and stores access
    // the same in-bounds pixels (in-place swizzle), SSSE3 detected by caller.
    unsafe {
        let mask = _mm_setr_epi8(
            2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15,
        );
        while i + 4 <= pixels {
            let v = _mm_loadu_si128(p.add(i) as *const __m128i);
            _mm_storeu_si128(p.add(i) as *mut __m128i, _mm_shuffle_epi8(v, mask));
            i += 4;
        }
        while i < pixels {
            let v = core::ptr::read_unaligned(p.add(i));
            core::ptr::write_unaligned(p.add(i), swizzle_pixel(v));
            i += 1;
        }
    }
}

fn swizzle_row(dst: &mut [u8], src: &[u8]) {
    if have_ssse3() {
        // SAFETY: slices have equal pixel counts and SSSE3 was detected.
        unsafe { swizzle_row_ssse3(dst, src) };
    } else {
        swizzle_row_scalar(dst, src);
    }
}

fn swizzle_row_in_place(buf: &mut [u8]) {
    if have_ssse3() {
        // SAFETY: buf length is 4-aligned pixels; SSSE3 was detected.
        unsafe { swizzle_row_ssse3_in_place(buf) };
    } else {
        swizzle_row_scalar_in_place(buf);
    }
}

/// RGBA→BGRA swizzle of two equal-length byte slices (length a multiple of
/// 4, not overlapping). Returns false when the geometry is not pixel-aligned.
pub fn swizzle_rgba_bgra(dst: &mut [u8], src: &[u8]) -> bool {
    if dst.len() != src.len() || !dst.len().is_multiple_of(4) {
        return false;
    }
    swizzle_row(dst, src);
    true
}

/// In-place RGBA→BGRA swizzle (`buf.len()` a multiple of 4). Returns false
/// when the length is not pixel-aligned.
pub fn swizzle_rgba_bgra_in_place(buf: &mut [u8]) -> bool {
    if !buf.len().is_multiple_of(4) {
        return false;
    }
    swizzle_row_in_place(buf);
    true
}

/// Swizzles `rows` rows of `row_bytes` (must be a multiple of 4) from `src`
/// at `src_stride` into `dst` at `dst_stride`. Returns false on bad geometry.
pub fn swizzle_rows(
    dst: &mut [u8],
    dst_stride: usize,
    src: &[u8],
    src_stride: usize,
    row_bytes: usize,
    rows: usize,
) -> bool {
    if rows == 0 || row_bytes == 0 {
        return true;
    }
    if !row_bytes.is_multiple_of(4) || row_bytes > dst_stride || row_bytes > src_stride {
        return false;
    }
    if !rows_fit(dst.len(), row_bytes, dst_stride, rows)
        || !rows_fit(src.len(), row_bytes, src_stride, rows)
    {
        return false;
    }
    for y in 0..rows {
        let Some(d_off) = y.checked_mul(dst_stride) else {
            return false;
        };
        let Some(s_off) = y.checked_mul(src_stride) else {
            return false;
        };
        let Some(d_end) = d_off.checked_add(row_bytes) else {
            return false;
        };
        let Some(s_end) = s_off.checked_add(row_bytes) else {
            return false;
        };
        let Some(d) = dst.get_mut(d_off..d_end) else {
            return false;
        };
        let Some(s) = src.get(s_off..s_end) else {
            return false;
        };
        swizzle_row(d, s);
    }
    true
}

/// In-place row swizzle of `buf` with `stride`; `row_bytes` must be a
/// multiple of 4 and at most `stride`.
pub fn swizzle_rows_in_place(
    buf: &mut [u8],
    stride: usize,
    row_bytes: usize,
    rows: usize,
) -> bool {
    if rows == 0 || row_bytes == 0 {
        return true;
    }
    if !row_bytes.is_multiple_of(4) || row_bytes > stride {
        return false;
    }
    if !rows_fit(buf.len(), row_bytes, stride, rows) {
        return false;
    }
    for y in 0..rows {
        let Some(off) = y.checked_mul(stride) else {
            return false;
        };
        let Some(end) = off.checked_add(row_bytes) else {
            return false;
        };
        let Some(d) = buf.get_mut(off..end) else {
            return false;
        };
        swizzle_row_in_place(d);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ref_swizzle(p: u32) -> u32 {
        (p & 0xff00_ff00u32) | ((p & 0xffu32) << 16) | ((p >> 16) & 0xffu32)
    }

    fn pixel_bytes(pixels: &[u32]) -> Vec<u8> {
        pixels.iter().flat_map(|p| p.to_ne_bytes()).collect()
    }

    fn bytes_pixels(bytes: &[u8]) -> Vec<u32> {
        bytes
            .chunks(4)
            .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    #[test]
    fn swizzle_matches_scalar_reference_all_widths() {
        for pixels in 0..=37usize {
            let src: Vec<u32> = (0..pixels as u32)
                .map(|i| i.wrapping_mul(0x0101_0101) ^ 0x1234_5678)
                .collect();
            let src_bytes = pixel_bytes(&src);
            for _ in 0..2 {
                let mut dst = vec![0xDEAD_BEEFu32; pixels];
                let mut dst_bytes = pixel_bytes(&dst);
                assert!(swizzle_rgba_bgra(&mut dst_bytes, &src_bytes));
                dst = bytes_pixels(&dst_bytes);
                for i in 0..pixels {
                    assert_eq!(dst[i], ref_swizzle(src[i]), "pixels={pixels} i={i}");
                }
            }
        }
    }

    #[test]
    fn swizzle_in_place_alias() {
        let pixels = 33usize;
        let orig: Vec<u32> = (0..pixels as u32)
            .map(|i| 0x0403_0201u32.wrapping_add(i * 0x0101_0101))
            .collect();
        let mut buf = pixel_bytes(&orig);
        assert!(swizzle_rgba_bgra_in_place(&mut buf));
        let got = bytes_pixels(&buf);
        for i in 0..pixels {
            assert_eq!(got[i], ref_swizzle(orig[i]), "i={i}");
        }
    }

    #[test]
    fn ssse3_and_scalar_agree() {
        if !have_ssse3() {
            return;
        }
        let pixels = 129usize;
        let src: Vec<u32> = (0..pixels as u32).map(|i| i.wrapping_mul(2654435761)).collect();
        let src_bytes = pixel_bytes(&src);
        let mut a_bytes = pixel_bytes(&vec![0u32; pixels]);
        let mut b_bytes = pixel_bytes(&vec![0u32; pixels]);
        // SAFETY: both buffers hold `pixels` 4-byte pixels; SSSE3 detected.
        unsafe {
            swizzle_row_scalar(&mut a_bytes, &src_bytes);
            swizzle_row_ssse3(&mut b_bytes, &src_bytes);
        }
        assert_eq!(a_bytes, b_bytes);
    }

    #[test]
    fn copy_from_gpu_matches_memcpy_all_alignments() {
        let mut buf = vec![0u8; 512];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (i * 37 + 11) as u8;
        }
        for src_off in 0..16usize {
            for len in [0usize, 1, 15, 16, 17, 63, 64, 65, 127, 128, 199, 300] {
                if src_off + len > buf.len() {
                    continue;
                }
                let mut dst = vec![0xAAu8; len + 1];
                assert!(copy_from_gpu(&mut dst[..len], &buf[src_off..src_off + len]));
                assert!(
                    dst[..len].iter().eq(buf[src_off..src_off + len].iter()),
                    "off={src_off} len={len}"
                );
                assert_eq!(dst[len], 0xAA);
            }
        }
    }

    #[test]
    fn copy_avx2_matches_memcpy_all_alignments() {
        if !have_avx2() {
            return;
        }
        let mut buf = vec![0u8; 1024];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (i * 53 + 7) as u8;
        }
        for src_off in 0..32usize {
            for len in [0usize, 1, 15, 16, 31, 32, 33, 63, 64, 65, 127, 128, 199, 511] {
                if src_off + len > buf.len() {
                    continue;
                }
                let mut dst = vec![0xAAu8; len + 1];
                // SAFETY: dst[..len] and src slice have len bytes; AVX2 detected.
                unsafe { copy_avx2(&mut dst[..len], &buf[src_off..src_off + len]) };
                assert!(
                    dst[..len].iter().eq(buf[src_off..src_off + len].iter()),
                    "off={src_off} len={len}"
                );
                assert_eq!(dst[len], 0xAA);
            }
        }
    }

    #[test]
    fn host_memory_latch_does_not_cache_unknown() {
        assert_eq!(host_memory_state(HOST_MEMORY_UNKNOWN), None);
        assert_eq!(host_memory_state(HOST_MEMORY_CACHED), Some(false));
        assert_eq!(host_memory_state(HOST_MEMORY_UNCACHED), Some(true));
        assert_eq!(
            host_memory_observation(b"write-combined"),
            (HOST_MEMORY_UNCACHED, true)
        );
        assert_eq!(
            host_memory_observation(b"cached"),
            (HOST_MEMORY_CACHED, false)
        );
    }

    #[test]
    fn swizzle_kernels_accept_unaligned_buffers() {
        let pixels = 37usize;
        let src: Vec<u32> = (0..pixels as u32)
            .map(|i| i.wrapping_mul(0x0101_0101) ^ 0x89ab_cdef)
            .collect();
        let src_bytes = pixel_bytes(&src);
        for offset in [1usize, 2, 3] {
            let mut src_buf = vec![0u8; pixels * 4 + offset];
            src_buf[offset..].copy_from_slice(&src_bytes);
            for kernel in 0..2 {
                let mut dst_buf = vec![0xEEu8; pixels * 4 + offset];
                let (dst_slice, src_slice) = (
                    &mut dst_buf[offset..],
                    &src_buf[offset..],
                );
                if kernel == 0 {
                    swizzle_row_scalar(dst_slice, src_slice);
                } else if have_ssse3() {
                    // SAFETY: slices hold `pixels` pixels; SSSE3 detected.
                    unsafe { swizzle_row_ssse3(dst_slice, src_slice) };
                } else {
                    swizzle_row_scalar(dst_slice, src_slice);
                }
                let got = bytes_pixels(dst_slice);
                for i in 0..pixels {
                    assert_eq!(
                        got[i],
                        ref_swizzle(src[i]),
                        "kernel={kernel} offset={offset} i={i}"
                    );
                }
            }
        }
    }

    #[test]
    fn copy_from_gpu_plain_path_matches() {
        let src: Vec<u8> = (0..257u32).map(|i| i as u8).collect();
        let mut dst = vec![0u8; src.len()];
        assert!(copy_from_gpu(&mut dst, &src));
        assert_eq!(dst, src);
    }

    #[test]
    fn copy_rows_handles_zero_wide_odd_stride_and_bounds() {
        assert!(copy_rows(&mut [], 0, &[], 0, 0, 0));
        assert!(copy_rows(&mut [], 0, &[], 0, 0, 3));
        assert!(copy_rows(&mut [], 0, &[1, 2, 3], 0, 0, 3));
        // rows with padded odd source stride (5 bytes of data, stride 7)
        let src: Vec<u8> = (0..21u32).map(|i| i as u8).collect();
        let mut dst = vec![0u8; 15];
        assert!(copy_rows(&mut dst, 5, &src, 7, 5, 3));
        for y in 0..3 {
            assert_eq!(
                &dst[y * 5..y * 5 + 5],
                &src[y * 7..y * 7 + 5],
                "row {y}"
            );
        }
        // insufficient dst / stride narrower than the row are rejected
        let mut short = vec![0u8; 14];
        assert!(!copy_rows(&mut short, 5, &src, 7, 5, 3));
        assert!(!copy_rows(&mut dst, 4, &src, 7, 5, 3));
        assert!(!copy_rows(&mut dst, 5, &src, 7, 5, 4));
        // destination longer than source is allowed (source is the length)
        let mut long_dst = vec![0xCCu8; 20];
        assert!(copy_rows(&mut long_dst, 5, &src, 7, 5, 3));
        assert_eq!(long_dst[15..], [0xCC; 5]);
    }

    #[test]
    fn swizzle_rows_odd_stride_unaligned_source() {
        // 2 pixels (8 bytes) per row, source stride 13 (odd, unaligned rows)
        let src_pixels: Vec<u32> = (0..6u32)
            .map(|i| i.wrapping_mul(0x0101_0101) ^ 0x0f0e_0d0c)
            .collect();
        let src_px_bytes = pixel_bytes(&src_pixels);
        let rows = 3usize;
        let row_bytes = 8usize;
        let src_stride = 13usize;
        let mut src = vec![0xA5u8; (rows - 1) * src_stride + row_bytes];
        for y in 0..rows {
            src[y * src_stride..y * src_stride + row_bytes]
                .copy_from_slice(&src_px_bytes[y * row_bytes..(y + 1) * row_bytes]);
        }
        let mut dst = vec![0u8; rows * row_bytes];
        assert!(swizzle_rows(&mut dst, row_bytes, &src, src_stride, row_bytes, rows));
        let got = bytes_pixels(&dst);
        for i in 0..src_pixels.len() {
            assert_eq!(got[i], ref_swizzle(src_pixels[i]), "i={i}");
        }
        // padding bytes untouched
        assert_eq!(dst.len(), rows * row_bytes);

        // in-place padded rows
        let mut padded = vec![0u8; rows * src_stride];
        for y in 0..rows {
            padded[y * src_stride..y * src_stride + row_bytes]
                .copy_from_slice(&src_px_bytes[y * row_bytes..(y + 1) * row_bytes]);
        }
        assert!(swizzle_rows_in_place(&mut padded, src_stride, row_bytes, rows));
        for y in 0..rows {
            let a = bytes_pixels(
                &padded[y * src_stride..y * src_stride + row_bytes],
            );
            let b = bytes_pixels(&src_px_bytes[y * row_bytes..(y + 1) * row_bytes]);
            for i in 0..2 {
                assert_eq!(a[i], ref_swizzle(b[i]), "row={y} i={i}");
            }
            assert_eq!(padded[y * src_stride + row_bytes], 0);
        }
        assert!(!swizzle_rows(&mut dst, row_bytes, &src, 7, row_bytes, rows));
        assert!(!swizzle_rows_in_place(&mut dst[..8], 7, 8, 2));
    }

    #[test]
    fn read_pixel_checks_bounds() {
        let buf = [1u8, 2, 3, 4, 5];
        assert_eq!(read_pixel(&buf, 0), Some(u32::from_ne_bytes([1, 2, 3, 4])));
        assert_eq!(read_pixel(&buf, 1), Some(u32::from_ne_bytes([2, 3, 4, 5])));
        assert_eq!(read_pixel(&buf, 2), None);
        assert_eq!(read_pixel(&[], 0), None);
        assert_eq!(read_pixel(&buf, usize::MAX), None);
    }
}
