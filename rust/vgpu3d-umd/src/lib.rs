//! vgpu_d3d11.dll — vgpu3d UMD.
//!
//! The backend modules (env/stats, device, kmt, bridge, staging, scanout,
//! tearcheck, blt, fb, device12, dx12 stubs, shared format tables) are Rust in
//! this crate. The Triton C DDI objects are linked into the same DLL. The DDI
//! exports and the DLL entry point live in Rust (`windows_exports`).

#![allow(clippy::missing_safety_doc)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(
    clippy::undocumented_unsafe_blocks,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]
// Unit tests use unwrap/indexing deliberately; the production library keeps the
// lints above at warn (and CI turns warnings into errors).
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::undocumented_unsafe_blocks
    )
)]

pub mod bridge;
pub mod com;
pub mod config;
pub mod error;
pub mod os;
pub mod staging;
pub mod scanout;
pub mod tearcheck;
pub mod blt;
pub mod fb;
pub mod device;
pub mod device12;
pub mod dx12_stubs;
pub mod env;
pub mod kmt;
pub mod pixel_format;
pub mod shared_fmt;
pub mod simd;
pub mod stats;
pub mod winapi;

#[cfg(target_os = "windows")]
mod windows_exports {
    use core::ffi::c_void;

    use crate::tr_log;

    extern "system" {
        fn vgpu_c_OpenAdapter10_2(p_open_data: *mut c_void) -> i32;
        fn vgpu_c_OpenAdapter12(p_open_data: *mut c_void) -> i32;
    }

    #[no_mangle]
    pub extern "system" fn DllMain(
        hinst: *mut c_void,
        reason: u32,
        _reserved: *mut c_void,
    ) -> i32 {
        if reason == crate::winapi::DLL_PROCESS_ATTACH {
            // Loader-lock safe: atomic module-handle store and stack-buffered
            // tr_log (no heap allocation) before any other export can run.
            crate::winapi::set_self_module(hinst);
            // SAFETY: hinst is this DLL's module handle from the loader.
            unsafe {
                crate::winapi::DisableThreadLibraryCalls(hinst);
            }
            tr_log!("vgpu UMD (Triton DDI + DXVK) DLL_PROCESS_ATTACH");
        } else if reason == crate::winapi::DLL_PROCESS_DETACH {
            // Best-effort: flag the async fb worker and try to stop it without
            // blocking or joining under the loader lock.
            crate::fb::process_detach();
        }
        1
    }

    #[no_mangle]
    pub extern "system" fn OpenAdapter10_2(p_open_data: *mut c_void) -> i32 {
        // SAFETY: Forwards the loader-provided OpenAdapter data pointer to the
        // Triton DDI export.
        unsafe { vgpu_c_OpenAdapter10_2(p_open_data) }
    }

    #[no_mangle]
    pub extern "system" fn OpenAdapter12(p_open_data: *mut c_void) -> i32 {
        // SAFETY: Forwards the loader-provided OpenAdapter data pointer to the
        // Triton DDI export.
        unsafe { vgpu_c_OpenAdapter12(p_open_data) }
    }

    /// C entry points for `vgpu_wc_copy.h` under `VGPU_RUST_SIMD`.
    #[no_mangle]
    pub unsafe extern "C" fn vgpu_rs_copy_from_gpu(
        dst: *mut c_void,
        src: *const c_void,
        len: usize,
    ) {
        if dst.is_null() || src.is_null() || len == 0 {
            return;
        }
        // SAFETY: the C caller provides buffers of at least `len` bytes; both
        // slices are built from checked non-null pointers for this one call.
        unsafe {
            let d = core::slice::from_raw_parts_mut(dst as *mut u8, len);
            let s = core::slice::from_raw_parts(src as *const u8, len);
            crate::simd::copy_from_gpu(d, s);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn vgpu_rs_swizzle_rgba_bgra(
        dst: *mut u32,
        src: *const u32,
        pixels: usize,
    ) {
        if dst.is_null() || src.is_null() || pixels == 0 {
            return;
        }
        let Some(len) = pixels.checked_mul(4) else {
            return;
        };
        // SAFETY: the C caller provides buffers of `pixels` u32s. `d` is built
        // for dst, and `s` only when src != dst, so the slices never alias.
        unsafe {
            let d = core::slice::from_raw_parts_mut(dst as *mut u8, len);
            if std::ptr::eq(dst, src) {
                crate::simd::swizzle_rgba_bgra_in_place(d);
            } else {
                let s = core::slice::from_raw_parts(src as *const u8, len);
                crate::simd::swizzle_rgba_bgra(d, s);
            }
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn vgpu_rs_gpu_memory_uncached() -> i32 {
        crate::simd::gpu_memory_uncached() as i32
    }

    /// vgpu P4: hand the D3D11 swapchain back-buffer KMT handles to the Vulkan
    /// WSI shared present path (`tritonVgpuTakeBackbuffers`). Returns 0 when
    /// `WsiShared`/`VGPU_WSI_SHARED` is off, so Venus falls back to the CPU
    /// upload path (pre-P4 behaviour).
    #[no_mangle]
    pub unsafe extern "C" fn vgpu_wsi_take_backbuffers(
        width: u32,
        height: u32,
        format: u32,
        count: u32,
        handles: *mut *mut c_void,
    ) -> u32 {
        extern "C" {
            fn tritonVgpuTakeBackbuffers(
                width: u32,
                height: u32,
                format: u32,
                count: u32,
                handles: *mut *mut c_void,
            ) -> u32;
        }
        if !crate::config::config().wsi_shared || handles.is_null() || count == 0 {
            return 0;
        }
        // SAFETY: the caller provides `handles` pointing to at least `count`
        // HANDLE-sized slots; Triton writes at most `count` entries.
        unsafe { tritonVgpuTakeBackbuffers(width, height, format, count, handles) }
    }
}
