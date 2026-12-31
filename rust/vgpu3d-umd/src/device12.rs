//! D3D12 device factory: vkd3d-proton's `d3d12core` loaded in-process like
//! DXVK creates the ID3D12Device that Triton's D3D12 DDI layer drives.
//!
//! Port of `npt_d3d12_create_device_internal` from `vgpu_triton_backend.c`.

use core::ffi::c_void;
use std::sync::OnceLock;

use vgpu3d_abi::triton as tr;

use crate::com::{self, ComPtr};
use crate::error::Hr;
use crate::tr_log;
use crate::winapi::{self, Guid, HRESULT};

/// `L"vkd3d_d3d12core.dll"` (x64); the WOW64 UMD uses `vkd3d32_d3d12core.dll`.
#[cfg(target_pointer_width = "64")]
const VGPU_VKD3D_CORE: &[u16] = &winapi::wide(b"vkd3d_d3d12core.dll\0");
#[cfg(target_pointer_width = "32")]
const VGPU_VKD3D_CORE: &[u16] = &winapi::wide(b"vkd3d32_d3d12core.dll\0");

/// `L"dxvk_dxgi.dll"` (x64); the WOW64 UMD uses `dxvk32_dxgi.dll`.
#[cfg(target_pointer_width = "64")]
const VGPU_DXVK_DXGI: &[u16] = &winapi::wide(b"dxvk_dxgi.dll\0");
#[cfg(target_pointer_width = "32")]
const VGPU_DXVK_DXGI: &[u16] = &winapi::wide(b"dxvk32_dxgi.dll\0");

const CLSID_D3D12_DEVICE_FACTORY: Guid = winapi::guid(
    0x1148_63bf,
    0xc386,
    0x4aee,
    [0xb3, 0x9d, 0x8f, 0x0b, 0xbb, 0x06, 0x29, 0x55],
);
const IID_ID3D12_DEVICE_FACTORY: Guid = winapi::guid(
    0x61f3_07d3,
    0xd34e,
    0x4e7c,
    [0x83, 0x74, 0x3b, 0xa4, 0xde, 0x23, 0xcc, 0xcb],
);
const IID_IDXGI_FACTORY1: Guid = winapi::guid(
    0x770a_ae78,
    0xf26f,
    0x4dba,
    [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
);

type PfnGetInterface =
    unsafe extern "system" fn(*const Guid, *const Guid, *mut *mut c_void) -> HRESULT;
type PfnCreateFactory1 = unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> HRESULT;

struct D3d12Procs {
    get_interface: Option<PfnGetInterface>,
    create_factory1: Option<PfnCreateFactory1>,
}

impl D3d12Procs {
    const fn empty() -> Self {
        Self {
            get_interface: None,
            create_factory1: None,
        }
    }
}

/// Typed `D3D12GetInterface` / `CreateDXGIFactory1` entry points, latched once
/// per process (C `InitOnce`); `None` = lookup failed.
static PROCS: OnceLock<D3d12Procs> = OnceLock::new();

fn load_procs() -> D3d12Procs {
    let mut procs = D3d12Procs::empty();
    // SAFETY: vgpu_load_sibling resolves the DLL next to this UMD and returns
    // a module handle or null; get_proc_typed rejects null modules and looks
    // up the named exports with the typed signatures above.
    unsafe {
        let core = crate::device::vgpu_load_sibling(VGPU_VKD3D_CORE.as_ptr());
        procs.get_interface = winapi::get_proc_typed(core, c"D3D12GetInterface");
        let dxgi = crate::device::vgpu_load_sibling(VGPU_DXVK_DXGI.as_ptr());
        procs.create_factory1 = winapi::get_proc_typed(dxgi, c"CreateDXGIFactory1");
    }
    procs
}

#[no_mangle]
pub unsafe extern "C" fn npt_d3d12_create_device_internal(
    p_adapter: *mut c_void,
    minimum_feature_level: tr::D3D_FEATURE_LEVEL,
    riid: *const Guid,
    pp_device: *mut *mut c_void,
) -> HRESULT {
    if pp_device.is_null() {
        return winapi::E_POINTER;
    }
    // SAFETY: pp_device is a valid caller out-pointer checked non-null above.
    unsafe { *pp_device = core::ptr::null_mut() };
    let procs = PROCS.get_or_init(load_procs);
    let Some(get_interface) = procs.get_interface else {
        return winapi::E_FAIL;
    };

    // Hand vkd3d-proton DXVK's adapter for the Venus device: without one it
    // would enumerate through the system DXGI, from inside the runtime's own
    // device creation.
    let mut adapter: Option<ComPtr<com::DxgiAdapter>> = None;
    if p_adapter.is_null() {
        if let Some(create_factory) = procs.create_factory1 {
            let mut factory_raw: *mut c_void = core::ptr::null_mut();
            // SAFETY: create_factory is the resolved CreateDXGIFactory1 entry
            // point and both arguments are valid.
            let hr = unsafe { create_factory(&IID_IDXGI_FACTORY1, &mut factory_raw) };
            if Hr::check(hr).is_ok() {
                // SAFETY: CreateDXGIFactory1 on success wrote a live
                // IDXGIFactory1 reference (or null, rejected by from_raw).
                let factory = unsafe { ComPtr::<com::DxgiFactory1>::from_raw(factory_raw) };
                if let Some(factory) = factory {
                    // SAFETY: factory is a live COM object; borrow its vtable.
                    let vtbl = unsafe { factory.as_vtbl() };
                    if let Some(enum_adapters) = vtbl.EnumAdapters {
                        let mut a: *mut tr::IDXGIAdapter = core::ptr::null_mut();
                        // SAFETY: forwards the runtime factory and adapter
                        // out-pointer.
                        unsafe {
                            let _ =
                                enum_adapters(factory.raw() as *mut tr::IDXGIFactory1, 0, &mut a);
                        }
                        // SAFETY: EnumAdapters wrote a live adapter reference
                        // (or null, rejected by from_raw) into `a`.
                        adapter =
                            unsafe { ComPtr::<com::DxgiAdapter>::from_raw(a as *mut c_void) };
                    }
                    // `factory` drops here, releasing the CreateDXGIFactory1 ref.
                }
            }
        }
    }

    let mut factory12_raw: *mut c_void = core::ptr::null_mut();
    // SAFETY: get_interface is the resolved D3D12GetInterface entry point;
    // passes the factory CLSID/IID and a valid out-pointer.
    let mut hr = unsafe {
        get_interface(
            &CLSID_D3D12_DEVICE_FACTORY,
            &IID_ID3D12_DEVICE_FACTORY,
            &mut factory12_raw,
        )
    };
    if Hr::check(hr).is_ok() {
        // SAFETY: D3D12GetInterface on success wrote a live device factory
        // (or null, rejected by from_raw).
        match unsafe { ComPtr::<com::D3d12DeviceFactory>::from_raw(factory12_raw) } {
            Some(factory12) => {
                let device_adapter = if !p_adapter.is_null() {
                    p_adapter
                } else {
                    adapter.as_ref().map_or(core::ptr::null_mut(), |a| a.raw())
                };
                // SAFETY: factory12 is a live ID3D12DeviceFactory; borrow its
                // vtable.
                let vtbl = unsafe { factory12.as_vtbl() };
                if let Some(create_device) = vtbl.create_device {
                    // SAFETY: forwards the adapter, feature level, requested
                    // IID and the caller's device out-pointer.
                    hr = unsafe {
                        create_device(
                            factory12.raw(),
                            device_adapter,
                            minimum_feature_level,
                            riid,
                            pp_device,
                        )
                    };
                } else {
                    // Never report S_OK with a NULL *pp_device: the factory has
                    // no CreateDevice slot, so no device was created.
                    hr = winapi::E_FAIL;
                    tr_log!("vgpu: D3D12 device factory has no CreateDevice slot");
                }
                // `factory12` drops here, releasing the D3D12GetInterface ref.
            }
            None => {
                // S_OK with a NULL factory/interpolation: report failure rather
                // than claiming a device was created.
                hr = winapi::E_FAIL;
            }
        }
    }
    // `adapter` drops here (if any), releasing the EnumAdapters reference.
    if Hr::check(hr).is_err() {
        tr_log!(
            "vgpu: vkd3d-proton D3D12 device creation failed 0x{:08x}",
            hr as u32
        );
    }
    hr
}
