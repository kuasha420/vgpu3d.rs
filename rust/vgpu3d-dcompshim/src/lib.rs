//! Rust port of `src/umd/dcompshim/dcompshim.c` — per-application `dcomp.dll`
//! proxy for DXVK: `DCompositionCreateDevice*` fail with `E_NOTIMPL` so callers
//! fall back to plain swapchains; every other export is forwarded to the real
//! `dcomp_sys.dll` through `dcomp.def`.

use core::ffi::c_void;

const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;

/// `HRESULT WINAPI DCompositionCreateDevice(IUnknown*, REFIID, void**)`
///
/// # Safety
/// Callers pass a valid `void**` out pointer; the proxy writes null to it.
#[no_mangle]
pub unsafe extern "system" fn DCompositionCreateDevice(
    _dxgi_device: *mut c_void,
    _iid: *const c_void,
    dcomposition_device: *mut *mut c_void,
) -> i32 {
    if !dcomposition_device.is_null() {
        *dcomposition_device = std::ptr::null_mut();
    }
    E_NOTIMPL
}

/// `HRESULT WINAPI DCompositionCreateDevice2(IUnknown*, REFIID, void**)`
///
/// # Safety
/// Callers pass a valid `void**` out pointer; the proxy writes null to it.
#[no_mangle]
pub unsafe extern "system" fn DCompositionCreateDevice2(
    _rendering_device: *mut c_void,
    _iid: *const c_void,
    dcomposition_device: *mut *mut c_void,
) -> i32 {
    if !dcomposition_device.is_null() {
        *dcomposition_device = std::ptr::null_mut();
    }
    E_NOTIMPL
}

/// `HRESULT WINAPI DCompositionCreateDevice3(IUnknown*, REFIID, void**)`
///
/// # Safety
/// Callers pass a valid `void**` out pointer; the proxy writes null to it.
#[no_mangle]
pub unsafe extern "system" fn DCompositionCreateDevice3(
    _rendering_device: *mut c_void,
    _iid: *const c_void,
    dcomposition_device: *mut *mut c_void,
) -> i32 {
    if !dcomposition_device.is_null() {
        *dcomposition_device = std::ptr::null_mut();
    }
    E_NOTIMPL
}

// DllMain is provided by the MinGW CRT for this cdylib (returns TRUE); exporting
// a Rust DllMain would add an extra ordinal-1032 export the C dcomp.def lacks.
