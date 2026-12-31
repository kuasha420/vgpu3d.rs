//! D3D11 device factory: in-process DXVK (`dxvk_d3d11.dll`) and sibling module
//! loading next to this UMD in the DriverStore.
//!
//! Port of `vgpu_dxvk_create_device`, `npt_d3d11_create_device_internal` and
//! `vgpu_load_sibling` from `vgpu_triton_backend.c`.
//!
//! The Rust UMD builds for x64 only; the WOW64 UMD (`vgpu_d3d11_32.dll`) stays
//! on the legacy C backend. Sibling DLL names are `#[cfg(target_pointer_width)]`
//! gated (`dxvk32_d3d11.dll` on 32-bit) so enabling that target later needs no
//! loader changes.

use core::ffi::c_void;
use std::sync::OnceLock;

use crate::error::Hr;
use crate::tr_log;
use crate::winapi;

pub type PfnCreateDevice = unsafe extern "system" fn(
    adapter: *mut c_void,
    driver_type: u32,
    software: *mut c_void,
    flags: u32,
    feature_levels: *const u32,
    num_feature_levels: u32,
    sdk_version: u32,
    device: *mut *mut c_void,
    feature_level: *mut u32,
    immediate_context: *mut *mut c_void,
) -> i32;

/// `L"dxvk_d3d11.dll"` (x64); the WOW64 UMD uses its own `dxvk32` pair.
#[cfg(target_pointer_width = "64")]
const DXVK_D3D11: &[u16] = &winapi::wide(b"dxvk_d3d11.dll");
#[cfg(target_pointer_width = "32")]
const DXVK_D3D11: &[u16] = &winapi::wide(b"dxvk32_d3d11.dll");

/// Latch the DXVK entry point once per process (typed; `None` = failure).
static DXVK_PFN: OnceLock<Option<PfnCreateDevice>> = OnceLock::new();

fn dxvk_create_device() -> Option<PfnCreateDevice> {
    *DXVK_PFN.get_or_init(|| {
        let path = winapi::sibling_wide_path(DXVK_D3D11)?;
        // SAFETY: sibling_wide_path returns a NUL-terminated UTF-16 path built
        // from this module's own location; LoadLibraryExW resolves the DLL and
        // its imports from that directory via LOAD_WITH_ALTERED_SEARCH_PATH.
        let dxvk = unsafe {
            winapi::LoadLibraryExW(
                path.as_ptr(),
                core::ptr::null_mut(),
                winapi::LOAD_WITH_ALTERED_SEARCH_PATH,
            )
        };
        if dxvk.is_null() {
            // SAFETY: GetLastError has no pointer preconditions.
            let err = unsafe { winapi::GetLastError() };
            tr_log!(
                "vgpu: loading {} failed ({})",
                String::from_utf16_lossy(DXVK_D3D11),
                err
            );
            return None;
        }
        // SAFETY: dxvk is the loaded DXVK module handle and the export name is
        // a static NUL-terminated string matching PfnCreateDevice.
        unsafe { winapi::get_proc_typed(dxvk, c"D3D11CreateDevice") }
    })
}

/// `npt_d3d11_create_device_internal`: calls DXVK's `D3D11CreateDevice` and
/// retries up to 4 times after a failed attempt to recover from a stale
/// DxvkInstance singleton after an RDP display transition.
#[no_mangle]
pub unsafe extern "C" fn npt_d3d11_create_device_internal(
    _p_adapter: *mut c_void,
    _driver_type: u32,
    _software: *mut c_void,
    mut flags: u32,
    p_feature_levels: *const u32,
    feature_levels: u32,
    sdk_version: u32,
    pp_device: *mut *mut c_void,
    p_feature_level: *mut u32,
    pp_immediate_context: *mut *mut c_void,
) -> i32 {
    let Some(create) = dxvk_create_device() else {
        return winapi::E_FAIL;
    };
    // The runtime-side debug layer belongs to the app's d3d11.dll, not here.
    flags &= !winapi::D3D11_CREATE_DEVICE_DEBUG;
    // SAFETY: forwarding the runtime's pointers to DXVK's factory entry point.
    let mut hr = unsafe {
        create(
            core::ptr::null_mut(),
            winapi::D3D_DRIVER_TYPE_HARDWARE,
            core::ptr::null_mut(),
            flags,
            p_feature_levels,
            feature_levels,
            sdk_version,
            pp_device,
            p_feature_level,
            pp_immediate_context,
        )
    };
    let mut attempt = 1;
    while Hr::check(hr).is_err() && attempt <= 4 {
        // first argument is a plain u32 to the log formatter.
        tr_log!(
            "vgpu: DXVK D3D11CreateDevice failed 0x{:08x}, retry {}",
            hr as u32,
            attempt
        );
        // SAFETY: Win32 Sleep has no pointer preconditions.
        unsafe { winapi::Sleep(20) };
        // SAFETY: Calls the validated D3D11CreateDevice entry point with
        // valid argument out-pointers.
        unsafe {
            hr = create(
                core::ptr::null_mut(),
                winapi::D3D_DRIVER_TYPE_HARDWARE,
                core::ptr::null_mut(),
                flags,
                p_feature_levels,
                feature_levels,
                sdk_version,
                pp_device,
                p_feature_level,
                pp_immediate_context,
            )
        };
        attempt += 1;
    }
    if Hr::check(hr).is_err() {
        tr_log!("vgpu: DXVK D3D11CreateDevice failed 0x{:08x}", hr as u32);
    }
    hr
}

/// Load a DLL sitting next to this UMD in the DriverStore, never from
/// System32.
#[no_mangle]
pub unsafe extern "C" fn vgpu_load_sibling(name: *const u16) -> *mut c_void {
    if name.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: `name` is a NUL-terminated UTF-16 string; read at most MAX_PATH-1.
    let mut width = 0usize;
    while width + 1 < winapi::MAX_PATH {
        // SAFETY: `name` is a NUL-terminated UTF-16 string; read at most MAX_PATH-1.
        let ch = unsafe { *name.add(width) };
        if ch == 0 {
            break;
        }
        width += 1;
    }
    // SAFETY: name points to a width-wide UTF-16 path scanned up to and including the NUL.
    let sliced: Vec<u16> = unsafe { core::slice::from_raw_parts(name, width) }.to_vec();
    let Some(path) = winapi::sibling_wide_path(&sliced) else {
        return core::ptr::null_mut();
    };
    // SAFETY: path is a NUL-terminated UTF-16 path built from this module's
    // location; LoadLibraryExW resolves it with altered search path.
    let module = unsafe {
        winapi::LoadLibraryExW(
            path.as_ptr(),
            core::ptr::null_mut(),
            winapi::LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    if module.is_null() {
        let name_str = String::from_utf16_lossy(&sliced);
        // SAFETY: GetLastError has no pointer preconditions.
        let err = unsafe { winapi::GetLastError() };
        tr_log!(
            "vgpu: loading {} failed ({})",
            name_str,
            err
        );
    }
    module
}
