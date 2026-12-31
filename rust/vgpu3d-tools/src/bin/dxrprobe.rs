//! Rust port of `src/umd/dxrtest/dxrprobe.c` — ask vkd3d-proton directly (as
//! Triton loads it) which DXR tier it supports on this device.
//! usage: dxrprobe.exe <driver-store-folder>

use core::ffi::c_void;
use std::ptr::null_mut;

use windows::core::{Interface, PCSTR};
use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_12_0};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_DATA_D3D12_OPTIONS5, D3D12_FEATURE_DATA_SHADER_MODEL, D3D12_FEATURE_D3D12_OPTIONS5,
    D3D12_FEATURE_SHADER_MODEL, D3D_SHADER_MODEL_6_7, ID3D12Device,
};
use windows::Win32::Graphics::Dxgi::IDXGIFactory1;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExA, LOAD_WITH_ALTERED_SEARCH_PATH};

// vkd3d-proton's private D3D12GetInterface factory (same CLSID/IID as the C probe).
const CLSID_FAC: windows::core::GUID =
    windows::core::GUID::from_u128(0x1148_63bf_c386_4aee_b39d_8f0b_bb06_2955);
const IID_FAC: windows::core::GUID =
    windows::core::GUID::from_u128(0x61f3_07d3_d34e_4e7c_8374_3ba4_de23_cccb);

#[repr(C)]
struct FacVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const windows::core::GUID, *mut *mut c_void) -> windows::core::HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    f: [*const c_void; 6],
    create_device: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        D3D_FEATURE_LEVEL,
        *const windows::core::GUID,
        *mut *mut c_void,
    ) -> windows::core::HRESULT,
}

#[repr(C)]
struct Fac {
    lp_vtbl: *const FacVtbl,
}

fn nz(s: &str) -> Vec<u8> {
    s.bytes().chain(std::iter::once(0)).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        std::process::exit(2);
    }

    // SAFETY: the loaded vkd3d/DXVK DLLs export the probed entry points; the
    // factory vtable layout matches the C probe and pointers are checked before use.
    unsafe {
        let dir = &args[1];
        let p1 = nz(&format!("{dir}\\vkd3d_d3d12core.dll"));
        let p2 = nz(&format!("{dir}\\dxvk_dxgi.dll"));
        let core = LoadLibraryExA(
            PCSTR::from_raw(p1.as_ptr()),
            None,
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
        .ok();
        let dx = LoadLibraryExA(
            PCSTR::from_raw(p2.as_ptr()),
            None,
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
        .ok();
        let (Some(core), Some(dx)) = (core, dx) else {
            println!(
                "load failed {:p} {:p}",
                core.map(|m| m.0).unwrap_or(null_mut()),
                dx.map(|m| m.0).unwrap_or(null_mut())
            );
            std::process::exit(2);
        };

        let gi = GetProcAddress(
            core,
            PCSTR::from_raw(c"D3D12GetInterface".as_ptr() as *const u8),
        );
        let cf = GetProcAddress(
            dx,
            PCSTR::from_raw(c"CreateDXGIFactory1".as_ptr() as *const u8),
        );
        let gi = gi.expect("D3D12GetInterface");
        let cf = cf.expect("CreateDXGIFactory1");

        type FnGetInterface = unsafe extern "system" fn(
            *const windows::core::GUID,
            *const windows::core::GUID,
            *mut *mut c_void,
        ) -> windows::core::HRESULT;
        type FnCreateFactory = unsafe extern "system" fn(
            *const windows::core::GUID,
            *mut *mut c_void,
        ) -> windows::core::HRESULT;
        let gi: FnGetInterface = std::mem::transmute_copy(&gi);
        let cf: FnCreateFactory = std::mem::transmute_copy(&cf);

        let mut f_raw: *mut c_void = null_mut();
        let fhr = cf(&<IDXGIFactory1 as Interface>::IID, &mut f_raw);
        let mut a_raw: *mut c_void = null_mut();
        if fhr.is_ok() && !f_raw.is_null() {
            let f: IDXGIFactory1 = Interface::from_raw(f_raw);
            if let Ok(a) = f.EnumAdapters(0) {
                a_raw = a.as_raw();
                std::mem::forget(a);
            }
            std::mem::forget(f);
        }

        let mut fa_raw: *mut c_void = null_mut();
        let mut hr = gi(&CLSID_FAC, &IID_FAC, &mut fa_raw);
        let mut d_raw: *mut c_void = null_mut();
        if hr.is_ok() && !fa_raw.is_null() {
            let fa = fa_raw as *const Fac;
            let vtbl = &*(*fa).lp_vtbl;
            hr = (vtbl.create_device)(
                fa_raw,
                a_raw,
                D3D_FEATURE_LEVEL_12_0,
                &<ID3D12Device as Interface>::IID,
                &mut d_raw,
            );
        }
        if hr.is_err() || d_raw.is_null() {
            println!("device 0x{:08x}", hr.0 as u32);
            std::process::exit(2);
        }
        let d: ID3D12Device = Interface::from_raw(d_raw);
        let mut o5: D3D12_FEATURE_DATA_D3D12_OPTIONS5 = std::mem::zeroed();
        let r5 = d.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS5,
            &mut o5 as *mut _ as *mut c_void,
            std::mem::size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS5>() as u32,
        );
        let hr5 = match &r5 {
            Ok(()) => 0u32,
            Err(e) => e.code().0 as u32,
        };
        println!(
            "OPTIONS5 hr=0x{:08x} RaytracingTier=0x{:x} RenderPassesTier={}",
            hr5, o5.RaytracingTier.0, o5.RenderPassesTier.0
        );
        let mut sm = D3D12_FEATURE_DATA_SHADER_MODEL {
            HighestShaderModel: D3D_SHADER_MODEL_6_7,
        };
        let _ = d.CheckFeatureSupport(
            D3D12_FEATURE_SHADER_MODEL,
            &mut sm as *mut _ as *mut c_void,
            std::mem::size_of::<D3D12_FEATURE_DATA_SHADER_MODEL>() as u32,
        );
        println!("HighestShaderModel=0x{:x}", sm.HighestShaderModel.0);
    }
}
