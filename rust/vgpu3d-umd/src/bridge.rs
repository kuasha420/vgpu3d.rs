//! Cross-process shared-texture bridge: adapter probe, blob export (KMT share
//! handle -> KMD res_id/size + linear layout), import/release and shared
//! handle open against DXVK's IDXGIVkInteropDevice1.
//!
//! Port of `tritonSharedBridge*` from `vgpu_triton_backend.c`.

use core::ffi::c_void;
use core::mem::zeroed;
use std::sync::OnceLock;

use vgpu3d_abi::triton as tr;
use vgpu3d_abi::wddm_hw as wh;

use crate::com::{self, ComPtr};
use crate::error::Hr;
use crate::tr_log;
use crate::winapi::{self, HANDLE, HRESULT};

/// `VkImageSubresource` layout for `vkGetImageSubresourceLayout`.
#[repr(C)]
struct VkImageSubresource {
    aspect_mask: u32,
    mip_level: u32,
    array_layer: u32,
}

/// `VkSubresourceLayout`.
#[repr(C)]
struct VkSubresourceLayout {
    offset: u64,
    size: u64,
    row_pitch: u64,
    array_pitch: u64,
    depth_pitch: u64,
}

const VK_IMAGE_ASPECT_MEMORY_PLANE_0_BIT_EXT: u32 = 0x0000_0080;

type PfnGetInstanceProcAddr = unsafe extern "system" fn(*mut c_void, *const i8) -> *mut c_void;
type PfnGetDeviceProcAddr = unsafe extern "system" fn(*mut c_void, *const i8) -> *mut c_void;
type PfnGetImageSubresourceLayout = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    *const VkImageSubresource,
    *mut VkSubresourceLayout,
);

/// `vkGetInstanceProcAddr` from `vulkan-1.dll`, resolved once per process.
///
/// Stores only a successful resolution: `GetModuleHandleA` only finds an
/// already-loaded module, so a hybrid D3D11/D3D12 process that probes before
/// `vulkan-1.dll` loads must re-probe on later calls instead of latching
/// `None` for the whole process lifetime (mirrors `simd::HOST_MEMORY`).
static VK_GIPA: OnceLock<PfnGetInstanceProcAddr> = OnceLock::new();

pub(crate) fn vk_get_instance_proc_addr() -> Option<PfnGetInstanceProcAddr> {
    winapi::latch_probe(&VK_GIPA, || {
        // SAFETY: static NUL-terminated module name; GetModuleHandleA has no
        // out-pointers and returns a module handle or NULL.
        let vk = unsafe { winapi::GetModuleHandleA(c"vulkan-1.dll".as_ptr()) };
        // SAFETY: vk is a module handle or NULL (checked by get_proc_typed) and
        // the export name is a static NUL-terminated string.
        unsafe { winapi::get_proc_typed(vk, c"vkGetInstanceProcAddr") }
    })
}

/// Row pitch / offset of a shared texture's memory. Shareable images are
/// LINEAR DRM-modifier images on the host (Venus vgpu patch), so plane 0 is
/// what QEMU scans out (SET_SCANOUT_BLOB needs the real stride).
unsafe fn linear_layout(tex: *mut c_void) -> Option<(u64, u64)> {
    // SAFETY: tex is the caller's live COM resource wrapper; query_interface
    // rejects null and owns the returned surface reference.
    let surf = (unsafe { com::query_interface::<com::VkInteropSurface>(tex) }).ok()?;
    // SAFETY: surf is a live IDXGIVkInteropSurface object.
    let vtbl = unsafe { surf.as_vtbl() };
    let (Some(get_info), Some(get_dev)) = (vtbl.get_vulkan_image_info, vtbl.get_device) else {
        return None;
    };
    let mut img: *mut c_void = core::ptr::null_mut();
    let mut dev: *mut c_void = core::ptr::null_mut();
    // SAFETY: forwards the live surface and valid out-pointers.
    let info_hr = unsafe {
        get_info(surf.raw(), &mut img, core::ptr::null_mut(), core::ptr::null_mut())
    };
    // SAFETY: forwards the live surface and valid out-pointer.
    let dev_hr = unsafe { get_dev(surf.raw(), &mut dev) };
    if Hr::check(info_hr).is_err() || img.is_null() || Hr::check(dev_hr).is_err() {
        return None;
    }
    // SAFETY: get_device returned a live IDXGIVkInteropDevice1 reference or
    // null; from_raw rejects null.
    let dev_c = (unsafe { ComPtr::<com::VkInteropDevice1>::from_raw(dev) })?;
    // SAFETY: dev_c is a live IDXGIVkInteropDevice1 object.
    let dvtbl = unsafe { dev_c.as_vtbl() };
    let gvh = dvtbl.get_vulkan_handles?;
    let mut inst: *mut c_void = core::ptr::null_mut();
    let mut pd: *mut c_void = core::ptr::null_mut();
    let mut vkdev: *mut c_void = core::ptr::null_mut();
    // SAFETY: writes the device's Vulkan handles to valid local out-pointers.
    unsafe { gvh(dev_c.raw(), &mut inst, &mut pd, &mut vkdev) };
    if inst.is_null() || vkdev.is_null() {
        return None;
    }
    let gipa = vk_get_instance_proc_addr()?;
    // SAFETY: inst is the live Vulkan instance and gipa is its resolved
    // vkGetInstanceProcAddr entry point.
    let gdpa = unsafe {
        winapi::pfn_from_addr::<PfnGetDeviceProcAddr>(
            gipa(inst, c"vkGetDeviceProcAddr".as_ptr()),
        )
    }?;
    // SAFETY: vkdev is the live Vulkan device and gdpa is its resolved
    // vkGetDeviceProcAddr entry point.
    let layout_fn = unsafe {
        winapi::pfn_from_addr::<PfnGetImageSubresourceLayout>(
            gdpa(vkdev, c"vkGetImageSubresourceLayout".as_ptr()),
        )
    }?;
    let sub = VkImageSubresource {
        aspect_mask: VK_IMAGE_ASPECT_MEMORY_PLANE_0_BIT_EXT,
        mip_level: 0,
        array_layer: 0,
    };
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut lay: VkSubresourceLayout = unsafe { zeroed() };
    // SAFETY: layout_fn is the resolved Vulkan entry point and vkdev/img are
    // the DXVK interop handles.
    unsafe { layout_fn(vkdev, img, &sub, &mut lay) };
    if lay.row_pitch != 0 {
        Some((lay.row_pitch, lay.offset))
    } else {
        None
    }
}

#[no_mangle]
pub unsafe extern "C" fn tritonSharedBridgeAdapterProbe(out: *mut tr::triton_adapter_probe) {
    if out.is_null() {
        return;
    }
    // Only loaded for our adapter (INF UserModeDriverName); its KMD is the
    // WDDM2 viogpu3d. The "host" is the in-process DXVK / vkd3d-proton pair:
    // vkd3d-proton is a D3D12 backend that consumes DXIL (SM 6.x) through
    // dxil-spirv.
    // SAFETY: out was checked non-null above.
    unsafe {
        (*out).viogpu = true;
        (*out).wddm2 = true;
        (*out).host_ok = true;
        (*out).caps_flags = tr::TRITON_HOSTCAP_D3D12 | tr::TRITON_HOSTCAP_DXIL;
        (*out).no_wddm2_ddi = false;
        (*out).wddm2_0_only = false;
    }
}

#[no_mangle]
pub unsafe extern "C" fn tritonSharedBridgeExportBlob(
    p_resource_wrapper: *mut c_void,
    desc: *mut tr::triton_shared_texture_desc,
) -> bool {
    if p_resource_wrapper.is_null() || desc.is_null() {
        return false;
    }
    let tex = p_resource_wrapper;
    let mut d3d12 = false;
    let mut share: *mut c_void = core::ptr::null_mut();
    let hr: HRESULT;
    // SAFETY: tex is the caller's non-null COM texture wrapper; query_interface
    // checks it for IDXGIResource and owns the returned reference.
    let dxgi = unsafe { com::query_interface::<com::DxgiResource>(tex) }.ok();
    if let Some(dxgi) = dxgi {
        // SAFETY: dxgi is a live IDXGIResource COM object.
        let vtbl = unsafe { dxgi.as_vtbl() };
        hr = match vtbl.GetSharedHandle {
            // SAFETY: forwards the live resource and a valid out-pointer.
            Some(f) => unsafe {
                f(dxgi.raw() as *mut tr::IDXGIResource, &mut share as *mut HANDLE)
            },
            None => winapi::E_NOINTERFACE,
        };
        // `dxgi` drops here, releasing the QueryInterface reference.
    } else {
        // a vkd3d-proton ID3D12Resource on a shared heap: our vkd3d build
        // exports its memory's KMT handle
        // SAFETY: forwards the caller's non-null COM pointer to the vkd3d
        // helper.
        share = unsafe { crate::kmt::vgpu_vkd3d_resource_kmt(tex) };
        hr = if !share.is_null() {
            winapi::S_OK
        } else {
            winapi::E_FAIL
        };
        d3d12 = true;
    }
    if Hr::check(hr).is_err() || share.is_null() || share == winapi::INVALID_HANDLE_VALUE {
        tr_log!(
            "vgpu: export: no shared handle (hr=0x{:08x}{})",
            hr as u32,
            if d3d12 { ", D3D12" } else { "" }
        );
        return false;
    }

    let mut res_id: u32 = 0;
    let mut size: u64 = 0;
    // SAFETY: forwards the share handle to the serialized KMT lookup with
    // valid local out-pointers.
    if !unsafe {
        crate::kmt::vgpu_kmt_res_info(
            share as usize as tr::D3DKMT_HANDLE,
            &mut res_id,
            &mut size,
        )
    } {
        return false;
    }

    // SAFETY: desc was checked non-null above.
    let d = unsafe { &mut *desc };
    d.blob_id = res_id as u64;
    d.create_ctx_id = wh::VIOGPU_SHARED_IMPORT_CTX;
    d.modifier = share as usize as u64;
    d.allocation_size = size;
    d.plane_count = 1;
    d.texture_layout = 0;
    let mut pitch: u64 = 0;
    let mut offset: u64 = 0;
    // D3D12 resources: no DXVK interop surface, and the stride only matters
    // for blob scanout.
    if !d3d12 {
        // SAFETY: tex is the caller's non-null live resource wrapper.
        match unsafe { linear_layout(tex) } {
            Some((p, o)) => {
                pitch = p;
                offset = o;
            }
            None => {
                tr_log!(
                    "vgpu: export res_id={}: no linear layout (scanout stride unknown)",
                    res_id
                );
            }
        }
    }
    d.planes[0].offset = offset;
    d.planes[0].pitch = pitch;
    tr_log!(
        "vgpu: export res_id={} share=0x{:x} size={} pitch={}",
        res_id,
        share as usize as u32,
        size,
        pitch
    );
    true
}

#[no_mangle]
pub unsafe extern "C" fn tritonSharedBridgeImportRes(
    _p_device_wrapper: *mut c_void,
    _res_id: u32,
    _size: u64,
    out_alloc: *mut u32,
    out_res_kmt: *mut u32,
) -> bool {
    if out_alloc.is_null() || out_res_kmt.is_null() {
        return false;
    }
    // Venus attaches the memory to its own context when it imports the share
    // handle (CreateTexture2DFromSharedHandle); nothing to hold here.
    // SAFETY: out_alloc and out_res_kmt were checked non-null above.
    unsafe {
        *out_alloc = 0;
        *out_res_kmt = 0;
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn tritonSharedBridgeReleaseImportRes(
    _p_device_wrapper: *mut c_void,
    _alloc: u32,
    _res_kmt: u32,
) {
}

#[no_mangle]
pub unsafe extern "C" fn tritonSharedBridgeOpenRes(
    p_device_wrapper: *mut c_void,
    res_id: u32,
    desc: *const tr::triton_shared_texture_desc,
) -> *mut c_void {
    if p_device_wrapper.is_null() || desc.is_null() {
        tr_log!(
            "vgpu: open res_id={}: null device wrapper or descriptor",
            res_id
        );
        return core::ptr::null_mut();
    }
    // SAFETY: desc was checked non-null above.
    let d = unsafe { &*desc };
    if d.create_ctx_id != wh::VIOGPU_SHARED_IMPORT_CTX || d.modifier == 0 {
        tr_log!(
            "vgpu: open res_id={}: not a vgpu export (ctx=0x{:x})",
            res_id,
            d.create_ctx_id
        );
        return core::ptr::null_mut();
    }

    let dev = p_device_wrapper;
    // SAFETY: dev is the caller's non-null COM device wrapper; query_interface
    // owns the returned IDXGIVkInteropDevice1 reference.
    let Ok(interop) = (unsafe { com::query_interface::<com::VkInteropDevice1>(dev) }) else {
        tr_log!("vgpu: open: no DXVK interop interface");
        return core::ptr::null_mut();
    };

    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut td: tr::D3D11_TEXTURE2D_DESC1 = unsafe { zeroed() };
    td.Width = d.width;
    td.Height = d.height;
    td.MipLevels = if d.mip_levels != 0 { d.mip_levels } else { 1 };
    td.ArraySize = if d.array_size != 0 { d.array_size } else { 1 };
    td.Format = d.format as tr::DXGI_FORMAT;
    td.SampleDesc.Count = if d.sample_count != 0 { d.sample_count } else { 1 };
    td.Usage = d.usage;
    td.BindFlags = d.bind_flags;
    td.CPUAccessFlags = d.cpu_access_flags;
    // CreateTexture2DFromSharedHandle always imports a KMT handle and ORs in
    // D3D11_RESOURCE_MISC_SHARED. Strip SHARED_KEYEDMUTEX (illegal combined
    // with MISC_SHARED in DXVK) and SHARED_NTHANDLE (which would force NT
    // handle import on a KMT handle) so DWM can open XAML/DComp shared textures.
    td.MiscFlags = d.misc_flags
        & !(winapi::D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX
            | winapi::D3D11_RESOURCE_MISC_SHARED_NTHANDLE);
    td.TextureLayout = winapi::D3D11_TEXTURE_LAYOUT_UNDEFINED;

    // SAFETY: interop is a live IDXGIVkInteropDevice1 object.
    let vtbl = unsafe { interop.as_vtbl() };
    let mut tex: *mut c_void = core::ptr::null_mut();
    let hr = match vtbl.create_texture2d_from_shared_handle {
        // SAFETY: the resolved slot forwards valid descriptor/share/out
        // pointers to the live interop object.
        Some(f) => unsafe { f(interop.raw(), &td, d.modifier as usize as *mut c_void, &mut tex) },
        None => winapi::E_FAIL,
    };
    // `interop` drops here, releasing the QueryInterface reference.
    if Hr::check(hr).is_err() || tex.is_null() {
        tr_log!(
            "vgpu: open res_id={} share=0x{:x} {}x{} fmt={} failed 0x{:08x}",
            res_id,
            d.modifier,
            d.width,
            d.height,
            d.format,
            hr as u32
        );
        return core::ptr::null_mut();
    }
    tex
}
