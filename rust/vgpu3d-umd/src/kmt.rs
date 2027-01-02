//! Kernel-mode-thunk (D3DKMT) device on the viogpu adapter, global share
//! handle -> KMD res_id/size resolution, and the allocation lookup cookie.
//!
//! Port of `vgpu_kmt_*`, `vgpu_venus_export_info`, `vgpu_vkd3d_resource_kmt`
//! and `vgpuMintAllocCookie` from `vgpu_triton_backend.c`.

#![allow(non_snake_case)]

use core::ffi::c_void;
use core::mem::zeroed;
use core::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use vgpu3d_abi::triton as tr;
use vgpu3d_abi::wddm_hw as wh;

use crate::com;
use crate::error::NtStatus;
use crate::tr_log;
use crate::winapi;

type PfnEnumAdapters2 = unsafe extern "system" fn(*mut tr::D3DKMT_ENUMADAPTERS2) -> i32;
type PfnQueryAdapterInfo = unsafe extern "system" fn(*mut tr::D3DKMT_QUERYADAPTERINFO) -> i32;
type PfnCreateDevice = unsafe extern "system" fn(*mut tr::D3DKMT_CREATEDEVICE) -> i32;
type PfnDestroyDevice = unsafe extern "system" fn(*mut tr::D3DKMT_DESTROYDEVICE) -> i32;
type PfnCloseAdapter = unsafe extern "system" fn(*mut tr::D3DKMT_CLOSEADAPTER) -> i32;
type PfnQueryResourceInfo = unsafe extern "system" fn(*mut tr::D3DKMT_QUERYRESOURCEINFO) -> i32;
type PfnOpenResource = unsafe extern "system" fn(*mut tr::D3DKMT_OPENRESOURCE) -> i32;
type PfnDestroyAllocation = unsafe extern "system" fn(*mut tr::D3DKMT_DESTROYALLOCATION) -> i32;
type PfnEscape = unsafe extern "system" fn(*mut tr::D3DKMT_ESCAPE) -> i32;
type PfnExportHandleInfo = unsafe extern "system" fn(u32, *mut u32, *mut u64) -> i32;
type PfnVkd3dResourceKmt = unsafe extern "system" fn(*mut c_void) -> *mut c_void;

/// Strongly typed D3DKMT adapter handle (u32 on the wire).
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterHandle(pub u32);

impl AdapterHandle {
    pub const ZERO: Self = Self(0);

    pub const fn from_raw(raw: tr::D3DKMT_HANDLE) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> tr::D3DKMT_HANDLE {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// Strongly typed D3DKMT device handle.
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceHandle(pub u32);

impl DeviceHandle {
    pub const ZERO: Self = Self(0);

    pub const fn from_raw(raw: tr::D3DKMT_HANDLE) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> tr::D3DKMT_HANDLE {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// Strongly typed D3DKMT resource handle (transient D3DKMTOpenResource result).
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceHandle(pub u32);

impl ResourceHandle {
    pub const ZERO: Self = Self(0);

    pub const fn from_raw(raw: tr::D3DKMT_HANDLE) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> tr::D3DKMT_HANDLE {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// Strongly typed D3DKMT allocation handle (per-allocation within a resource).
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocHandle(pub u32);

impl AllocHandle {
    pub const ZERO: Self = Self(0);

    pub const fn from_raw(raw: tr::D3DKMT_HANDLE) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> tr::D3DKMT_HANDLE {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// The nine D3DKMT entry points, resolved once from `gdi32.dll`.
#[derive(Default)]
pub(crate) struct KmtProcs {
    enum_adapters2: Option<PfnEnumAdapters2>,
    query_adapter_info: Option<PfnQueryAdapterInfo>,
    create_device: Option<PfnCreateDevice>,
    destroy_device: Option<PfnDestroyDevice>,
    close_adapter: Option<PfnCloseAdapter>,
    query_resource_info: Option<PfnQueryResourceInfo>,
    open_resource: Option<PfnOpenResource>,
    destroy_allocation: Option<PfnDestroyAllocation>,
    escape: Option<PfnEscape>,
}

/// Entry-point table, looked up from `gdi32.dll` exactly once per process.
static PROCS: OnceLock<KmtProcs> = OnceLock::new();

/// Minimal IUnknown vtable for QI on foreign COM objects lives in `com`.
struct KmtState {
    initialized: bool,
    adapter: AdapterHandle,
    device: DeviceHandle,
    /// `GetTickCount64` of the last adapter re-enumeration attempt (0 = never).
    last_reopen_ms: u64,
}

impl KmtState {
    const fn new() -> Self {
        Self {
            initialized: false,
            adapter: AdapterHandle::ZERO,
            device: DeviceHandle::ZERO,
            last_reopen_ms: 0,
        }
    }
}

/// Serializes the whole QRI/OpenResource/Escape/DestroyAllocation sequence and
/// the adapter re-enum (audit C-4).
static KMT: Mutex<KmtState> = Mutex::new(KmtState::new());

/// One-shot allocation cookie counter (`InterlockedIncrement` on `static LONG`).
static COOKIE_COUNTER: AtomicU32 = AtomicU32::new(0);

/// Minimum interval between adapter re-enumerations after a failed lookup.
/// Cross-session RDP handle lookups are resolved by QRI / Venus / the shared
/// resolve escape; only a genuinely lost device reaches the re-enum retry, and
/// the cooldown keeps one lost device from re-enumerating on every lookup.
const REOPEN_COOLDOWN_MS: u64 = 2_000;

#[cfg(target_pointer_width = "64")]
const VENUS_DLL: &[u8] = b"vulkan_virtio.dll\0";
#[cfg(target_pointer_width = "32")]
const VENUS_DLL: &[u8] = b"vulkan_virtio32.dll\0";

#[cfg(target_pointer_width = "64")]
const VKD3D_CORE_NAME: [u16; 20] = winapi::wide(b"vkd3d_d3d12core.dll\0");
#[cfg(target_pointer_width = "32")]
const VKD3D_CORE_NAME: [u16; 22] = winapi::wide(b"vkd3d32_d3d12core.dll\0");

fn open_gdi() -> *mut c_void {
    // SAFETY: static NUL-terminated module name; neither call has out-pointers.
    unsafe {
        let mut gdi = winapi::GetModuleHandleA(c"gdi32.dll".as_ptr());
        if gdi.is_null() {
            gdi = winapi::LoadLibraryA(c"gdi32.dll".as_ptr());
        }
        gdi
    }
}

fn load_procs() -> KmtProcs {
    let gdi = open_gdi();
    // SAFETY: each name is a static NUL-terminated C string naming a D3DKMT
    // export whose signature matches the typed alias above. A missing module
    // or export resolves to None field-by-field.
    unsafe {
        KmtProcs {
            enum_adapters2: winapi::get_proc_typed(gdi, c"D3DKMTEnumAdapters2"),
            query_adapter_info: winapi::get_proc_typed(gdi, c"D3DKMTQueryAdapterInfo"),
            create_device: winapi::get_proc_typed(gdi, c"D3DKMTCreateDevice"),
            destroy_device: winapi::get_proc_typed(gdi, c"D3DKMTDestroyDevice"),
            close_adapter: winapi::get_proc_typed(gdi, c"D3DKMTCloseAdapter"),
            query_resource_info: winapi::get_proc_typed(gdi, c"D3DKMTQueryResourceInfo"),
            open_resource: winapi::get_proc_typed(gdi, c"D3DKMTOpenResource"),
            destroy_allocation: winapi::get_proc_typed(gdi, c"D3DKMTDestroyAllocation"),
            escape: winapi::get_proc_typed(gdi, c"D3DKMTEscape"),
        }
    }
}

fn kmt_procs() -> &'static KmtProcs {
    PROCS.get_or_init(load_procs)
}

fn monotonic_ms() -> u64 {
    // SAFETY: GetTickCount64 has no preconditions.
    unsafe { winapi::GetTickCount64() }
}

fn query_adapter_is_vgpu(query: PfnQueryAdapterInfo, h_adapter: AdapterHandle) -> bool {
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut ai: wh::VIOGPU_ADAPTERINFO = unsafe { zeroed() };
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut q: tr::D3DKMT_QUERYADAPTERINFO = unsafe { zeroed() };
    q.hAdapter = h_adapter.raw();
    q.Type = 0; // KMTQAITYPE_UMDRIVERPRIVATE
    q.pPrivateDriverData = &mut ai as *mut wh::VIOGPU_ADAPTERINFO as *mut c_void;
    q.PrivateDriverDataSize = core::mem::size_of::<wh::VIOGPU_ADAPTERINFO>() as u32;
    // SAFETY: query is the resolved D3DKMTQueryAdapterInfo entry point and q
    // carries a valid VIOGPU_ADAPTERINFO buffer.
    let st = unsafe { query(&mut q) };
    NtStatus::check(st).is_ok() && ai.IamVioGPU == wh::VIOGPU_IAM
}

/// Enumerates the adapter handles opened by `D3DKMTEnumAdapters2`: creates a
/// device on the first vgpu adapter and closes every other adapter handle.
/// Once a vgpu device is created it stops probing but keeps closing the
/// remaining adapters (the pattern `kmt_init_locked` uses), so no adapter
/// handle opened by the enumeration leaks.
fn select_vgpu_adapter(
    adapters: impl IntoIterator<Item = AdapterHandle>,
    mut is_vgpu: impl FnMut(AdapterHandle) -> bool,
    mut create_device: impl FnMut(AdapterHandle) -> Option<DeviceHandle>,
    mut close_adapter: impl FnMut(AdapterHandle),
) -> Option<(AdapterHandle, DeviceHandle)> {
    let mut found: Option<(AdapterHandle, DeviceHandle)> = None;
    for h_adapter in adapters {
        if found.is_none() && is_vgpu(h_adapter) {
            if let Some(device) = create_device(h_adapter) {
                found = Some((h_adapter, device));
                continue;
            }
        }
        close_adapter(h_adapter);
    }
    found
}

/// Re-enumerate the D3DKMT adapters and create a fresh device on the fresh
/// vgpu adapter handle. Caller holds the KMT lock. Rate-limited by
/// `REOPEN_COOLDOWN_MS` so a lost device cannot re-enumerate on every lookup.
fn kmt_reopen_locked(st: &mut KmtState) -> bool {
    let procs = kmt_procs();
    let (Some(enum_adapters2), Some(query_adapter_info), Some(create_device)) = (
        procs.enum_adapters2,
        procs.query_adapter_info,
        procs.create_device,
    ) else {
        return false;
    };
    let now = monotonic_ms();
    if st.last_reopen_ms != 0 && now.saturating_sub(st.last_reopen_ms) < REOPEN_COOLDOWN_MS {
        return false;
    }
    st.last_reopen_ms = now;
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut infos: [tr::D3DKMT_ADAPTERINFO; 16] = unsafe { zeroed() };
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut e: tr::D3DKMT_ENUMADAPTERS2 = unsafe { zeroed() };
    e.NumAdapters = 16;
    e.pAdapters = infos.as_mut_ptr();
    // SAFETY: enum_adapters2 is the resolved D3DKMTEnumAdapters2 entry point;
    // e carries a valid 16-slot adapter array.
    if NtStatus::check(unsafe { enum_adapters2(&mut e) }).is_err() {
        return false; // keep the old handles usable
    }
    let adapters = infos
        .iter()
        .take(e.NumAdapters as usize)
        .map(|ai| AdapterHandle::from_raw(ai.hAdapter));
    let selected = select_vgpu_adapter(
        adapters,
        |h| query_adapter_is_vgpu(query_adapter_info, h),
        |h| {
            // SAFETY: zero-initialises this POD C struct/stack buffer.
            let mut cd: tr::D3DKMT_CREATEDEVICE = unsafe { zeroed() };
            // Writes the adapter handle into the POD request union.
            cd.__bindgen_anon_1.hAdapter = h.raw();
            // SAFETY: create_device is the resolved D3DKMTCreateDevice entry
            // point and cd is a valid request.
            if NtStatus::check(unsafe { create_device(&mut cd) }).is_ok() {
                Some(DeviceHandle::from_raw(cd.hDevice))
            } else {
                None
            }
        },
        |h| {
            if let Some(close_adapter) = procs.close_adapter {
                // SAFETY: zero-initialises this POD C struct/stack buffer.
                let mut c: tr::D3DKMT_CLOSEADAPTER = unsafe { zeroed() };
                c.hAdapter = h.raw();
                // SAFETY: close_adapter is the resolved D3DKMTCloseAdapter
                // entry point; c is valid.
                unsafe { close_adapter(&mut c) };
            }
        },
    );
    let Some((h_adapter, new_device)) = selected else {
        tr_log!("vgpu: adapter re-enum: no usable vgpu adapter");
        return false;
    };
    let old_device = st.device;
    let old_adapter = st.adapter;
    st.adapter = h_adapter;
    st.device = new_device;
    if !old_device.is_zero() {
        if let Some(destroy_device) = procs.destroy_device {
            // SAFETY: zero-initialises this POD C struct/stack buffer.
            let mut dd: tr::D3DKMT_DESTROYDEVICE = unsafe { zeroed() };
            dd.hDevice = old_device.raw();
            // SAFETY: destroy_device is the resolved D3DKMTDestroyDevice entry
            // point; dd is valid.
            unsafe { destroy_device(&mut dd) };
        }
    }
    if !old_adapter.is_zero() && old_adapter != h_adapter {
        if let Some(close_adapter) = procs.close_adapter {
            // SAFETY: zero-initialises this POD C struct/stack buffer.
            let mut ca: tr::D3DKMT_CLOSEADAPTER = unsafe { zeroed() };
            ca.hAdapter = old_adapter.raw();
            // SAFETY: close_adapter is the resolved D3DKMTCloseAdapter entry
            // point; ca is valid.
            unsafe { close_adapter(&mut ca) };
        }
    }
    tr_log!(
        "vgpu: adapter re-enum ok hAdapter=0x{:x} hDevice=0x{:x}",
        st.adapter.raw(),
        st.device.raw()
    );
    true
}

/// One-shot init: open a device on the viogpu adapter using the cached entry
/// points.
fn kmt_init_locked(st: &mut KmtState) {
    st.initialized = true;
    let procs = kmt_procs();
    let (Some(enum_adapters2), Some(query_adapter_info), Some(create_device)) = (
        procs.enum_adapters2,
        procs.query_adapter_info,
        procs.create_device,
    ) else {
        return;
    };
    if procs.query_resource_info.is_none()
        || procs.open_resource.is_none()
        || procs.destroy_allocation.is_none()
        || procs.escape.is_none()
    {
        return;
    }
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut infos: [tr::D3DKMT_ADAPTERINFO; 16] = unsafe { zeroed() };
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut e: tr::D3DKMT_ENUMADAPTERS2 = unsafe { zeroed() };
    e.NumAdapters = 16;
    e.pAdapters = infos.as_mut_ptr();
    // SAFETY: enum_adapters2 is the resolved D3DKMTEnumAdapters2 entry point;
    // e carries a valid 16-slot adapter array.
    if NtStatus::check(unsafe { enum_adapters2(&mut e) }).is_err() {
        return;
    }
    for ai in infos.iter().take(e.NumAdapters as usize) {
        let h_adapter = AdapterHandle::from_raw(ai.hAdapter);
        if st.adapter.is_zero() && query_adapter_is_vgpu(query_adapter_info, h_adapter) {
            // SAFETY: zero-initialises this POD C struct/stack buffer.
            let mut cd: tr::D3DKMT_CREATEDEVICE = unsafe { zeroed() };
            // Writes the adapter handle into the POD request union.
            cd.__bindgen_anon_1.hAdapter = h_adapter.raw();
            // SAFETY: create_device is the resolved D3DKMTCreateDevice entry
            // point and cd is a valid request.
            if NtStatus::check(unsafe { create_device(&mut cd) }).is_ok() {
                st.adapter = h_adapter;
                st.device = DeviceHandle::from_raw(cd.hDevice);
                continue;
            }
        }
        if let Some(close_adapter) = procs.close_adapter {
            // SAFETY: zero-initialises this POD C struct/stack buffer.
            let mut c: tr::D3DKMT_CLOSEADAPTER = unsafe { zeroed() };
            c.hAdapter = h_adapter.raw();
            // SAFETY: close_adapter is the resolved D3DKMTCloseAdapter entry
            // point; c is valid.
            unsafe { close_adapter(&mut c) };
        }
    }
    if st.device.is_zero() {
        tr_log!("vgpu: no viogpu D3DKMT adapter for share-handle lookups");
    }
}

/// Cached `vn_vgpu_export_handle_info` from the Venus ICD (`vulkan_virtio.dll`,
/// loaded in the same process by DXVK).
static VENUS_EXPORT_INFO: OnceLock<Option<PfnExportHandleInfo>> = OnceLock::new();

fn load_venus_export_info() -> Option<PfnExportHandleInfo> {
    // SAFETY: static NUL-terminated module name; GetModuleHandleA/LoadLibraryA
    // have no out-pointers and return a module handle or NULL.
    let mut vk = unsafe { winapi::GetModuleHandleA(VENUS_DLL.as_ptr() as *const i8) };
    if vk.is_null() {
        // SAFETY: same static NUL-terminated module name.
        vk = unsafe { winapi::LoadLibraryA(VENUS_DLL.as_ptr() as *const i8) };
    }
    // SAFETY: vk is a module handle or NULL (checked by get_proc_typed) and the
    // name is a static NUL-terminated export string with the typed signature.
    unsafe { winapi::get_proc_typed(vk, c"vn_vgpu_export_handle_info") }
}

fn venus_export_info(global: tr::D3DKMT_HANDLE) -> Option<(u32, u64)> {
    let fn_ = (*VENUS_EXPORT_INFO.get_or_init(load_venus_export_info))?;
    let mut res_id: u32 = 0;
    let mut size: u64 = 0;
    // SAFETY: fn_ is the resolved vn_vgpu_export_handle_info entry point and
    // res_id/size are valid stack out-pointers.
    if unsafe { fn_(global, &mut res_id, &mut size) } != 0 {
        Some((res_id, size))
    } else {
        None
    }
}

/// Cross-session fallback when D3DKMTQueryResourceInfo on the current device
/// fails: try the Venus export table, then the KMD `RES_RESOLVE_SHARED`
/// escape on the existing adapter/device. Both resolve handles exported by
/// another RDP session without touching the adapter list.
fn resolve_shared_fallback(
    st: &KmtState,
    procs: &KmtProcs,
    global: tr::D3DKMT_HANDLE,
    qri_status: NtStatus,
) -> Option<(u32, u64)> {
    if let Some((rid, sz)) = venus_export_info(global) {
        tr_log!(
            "vgpu: QRI(0x{:x}) failed {}; venus handle res_id={} size={}",
            global,
            qri_status,
            rid,
            sz
        );
        return Some((rid, sz));
    }
    if st.device.is_zero() {
        return None;
    }
    let escape = procs.escape?;
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut esc: wh::VIOGPU_ESCAPE = unsafe { zeroed() };
    esc.Type = wh::VIOGPU_RES_RESOLVE_SHARED as u16;
    esc.DataLength = core::mem::size_of::<wh::VIOGPU_RES_RESOLVE_SHARED_REQ>() as u16;
    // Writes the request field into the POD escape union.
    esc.__bindgen_anon_1.ResResolveShared.KmtGlobal = global;
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut e: tr::D3DKMT_ESCAPE = unsafe { zeroed() };
    e.hAdapter = st.adapter.raw();
    e.hDevice = st.device.raw();
    e.pPrivateDriverData = &mut esc as *mut wh::VIOGPU_ESCAPE as *mut c_void;
    e.PrivateDriverDataSize = core::mem::size_of::<wh::VIOGPU_ESCAPE>() as u32;
    // SAFETY: escape is the resolved D3DKMTEscape entry point; e is valid and
    // points to the escape request above.
    let es = unsafe { escape(&mut e) };
    // SAFETY: reads the response fields the KMD wrote into the union.
    let (rr_id, rr_size) = unsafe {
        let rr = &esc.__bindgen_anon_1.ResResolveShared;
        (rr.ResId, rr.Size)
    };
    if NtStatus::check(es).is_ok() && rr_id != 0 && rr_size != 0 {
        tr_log!(
            "vgpu: QRI(0x{:x}) failed {}; escape resolve res_id={} size={}",
            global,
            qri_status,
            rr_id,
            rr_size
        );
        Some((rr_id, rr_size))
    } else {
        None
    }
}

/// RAII guard around a transient `D3DKMTOpenResource` allocation: `Drop`
/// unconditionally calls `D3DKMTDestroyAllocation`, including on early returns
/// (previously `o.hResource` leaked when `escape` was unavailable or the
/// RES_INFO escape failed validation).
pub(crate) struct TransientResource<'a> {
    procs: &'a KmtProcs,
    device: DeviceHandle,
    resource: ResourceHandle,
}

impl<'a> TransientResource<'a> {
    pub(crate) const fn new(
        procs: &'a KmtProcs,
        device: DeviceHandle,
        resource: ResourceHandle,
    ) -> Self {
        Self {
            procs,
            device,
            resource,
        }
    }
}

impl Drop for TransientResource<'_> {
    fn drop(&mut self) {
        if self.resource.is_zero() {
            return;
        }
        let Some(destroy_allocation) = self.procs.destroy_allocation else {
            return;
        };
        // SAFETY: zero-initialises this POD C struct/stack buffer.
        let mut d: tr::D3DKMT_DESTROYALLOCATION = unsafe { zeroed() };
        d.hDevice = self.device.raw();
        d.hResource = self.resource.raw();
        // SAFETY: destroy_allocation is the resolved D3DKMTDestroyAllocation
        // entry point and d holds the device/resource handles opened by the
        // caller.
        unsafe { destroy_allocation(&mut d) };
    }
}

/// Global share handle -> KMD res_id and size, via a transient open.
///
/// Lookup order keeps cross-session RDP handle lookups off the adapter list:
/// 1. `D3DKMTQueryResourceInfo` on the existing device (fast path);
/// 2. on failure, Venus `vn_vgpu_export_handle_info` and the KMD
///    `RES_RESOLVE_SHARED` escape, which resolve foreign-session shares;
/// 3. only if both fallbacks fail (device lost / escape failed) re-enumerate
///    the adapters, rate-limited by `REOPEN_COOLDOWN_MS`.
fn kmt_res_info_locked(st: &mut KmtState, global: tr::D3DKMT_HANDLE) -> Option<(u32, u64)> {
    // Fast path: check Venus's L-6-cleaned in-process export table first
    // (<1 us) before paying D3DKMTQueryResourceInfo + D3DKMTOpenResource +
    // D3DKMTEscape(VIOGPU_RES_INFO) + D3DKMTDestroyAllocation (~2 ms/op).
    if let Some((rid, sz)) = venus_export_info(global) {
        return Some((rid, sz));
    }
    if !st.initialized {
        kmt_init_locked(st);
    }
    if st.device.is_zero() {
        // recover from a failed init/reopen instead of disabling this path for
        // the rest of the process lifetime (audit C-4).
        if !kmt_reopen_locked(st) {
            return None;
        }
    }
    if st.device.is_zero() {
        return None;
    }
    let procs = kmt_procs();
    let query_resource_info = procs.query_resource_info?;
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut q: tr::D3DKMT_QUERYRESOURCEINFO = unsafe { zeroed() };
    q.hDevice = st.device.raw();
    q.hGlobalShare = global;
    // SAFETY: query_resource_info is the resolved D3DKMTQueryResourceInfo
    // entry point; q is a valid request.
    let mut raw_status = unsafe { query_resource_info(&mut q) };
    let mut qri_status = NtStatus::new(raw_status);
    let mut qri_ok = qri_status.is_success() && (1..=4).contains(&q.NumAllocations);

    if !qri_ok {
        // (b) Cross-session shares: QRI on the current device cannot see a
        // handle opened by another session; resolve without a re-enum.
        if let Some((rid, sz)) = resolve_shared_fallback(st, procs, global, qri_status) {
            return Some((rid, sz));
        }
        // (c) Both cross-session paths failed: the adapter/device may have been
        // removed. Re-enumerate at most once per cooldown.
        if kmt_reopen_locked(st) {
            q.hDevice = st.device.raw();
            // SAFETY: query_resource_info is the resolved entry point; q is
            // a valid request.
            raw_status = unsafe { query_resource_info(&mut q) };
            qri_status = NtStatus::new(raw_status);
            tr_log!(
                "vgpu: QRI(0x{:x}) after adapter re-enum -> 0x{:x} n={}",
                global,
                raw_status as u32,
                q.NumAllocations
            );
            qri_ok = qri_status.is_success() && (1..=4).contains(&q.NumAllocations);
            if !qri_ok {
                if let Some((rid, sz)) = resolve_shared_fallback(st, procs, global, qri_status) {
                    return Some((rid, sz));
                }
            }
        }
        if !qri_ok {
            tr_log!(
                "vgpu: D3DKMTQueryResourceInfo(0x{:x}) failed {} n={}",
                global,
                qri_status,
                q.NumAllocations
            );
            return None;
        }
    }

    let mut drvdata: [[u8; 512]; 4] = [[0; 512]; 4];
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut oai: [tr::D3DDDI_OPENALLOCATIONINFO; 4] = unsafe { zeroed() };
    for i in 0..q.NumAllocations as usize {
        match (oai.get_mut(i), drvdata.get_mut(i)) {
            (Some(info), Some(buf)) => {
                info.pPrivateDriverData = buf.as_ptr() as *const c_void;
                info.PrivateDriverDataSize = 512;
            }
            _ => {
                tr_log!(
                    "vgpu: share handle 0x{:x} NumAllocations {} out of range",
                    global,
                    q.NumAllocations
                );
                return None;
            }
        }
    }
    let mut rt = [0u8; 1024];
    let mut res = [0u8; 1024];
    if q.PrivateRuntimeDataSize > 1024
        || q.ResourcePrivateDriverDataSize > 1024
        || q.TotalPrivateDriverDataSize > 2048
    {
        tr_log!("vgpu: share handle 0x{:x} private data too large", global);
        return None;
    }
    let open_resource = procs.open_resource?;
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut o: tr::D3DKMT_OPENRESOURCE = unsafe { zeroed() };
    o.hDevice = st.device.raw();
    o.hGlobalShare = global;
    o.NumAllocations = q.NumAllocations;
    // Writes the allocation-info pointer into the POD request union.
    o.__bindgen_anon_1.pOpenAllocationInfo = oai.as_mut_ptr();
    o.pPrivateRuntimeData = rt.as_mut_ptr() as *mut c_void;
    o.PrivateRuntimeDataSize = q.PrivateRuntimeDataSize;
    o.pResourcePrivateDriverData = res.as_mut_ptr() as *mut c_void;
    o.ResourcePrivateDriverDataSize = q.ResourcePrivateDriverDataSize;
    o.pTotalPrivateDriverDataBuffer = drvdata.as_mut_ptr() as *mut c_void;
    o.TotalPrivateDriverDataBufferSize = q.TotalPrivateDriverDataSize;
    // SAFETY: open_resource is the resolved D3DKMTOpenResource entry point; o
    // carries valid pointers to the stack buffers above.
    let st_open = unsafe { open_resource(&mut o) };
    if NtStatus::check(st_open).is_err() {
        tr_log!(
            "vgpu: D3DKMTOpenResource(0x{:x}) failed 0x{:x}",
            global,
            st_open as u32
        );
        return None;
    }

    // RAII owns the transient resource from here on; every return path below
    // destroys the allocation via D3DKMTDestroyAllocation.
    let _transient = TransientResource::new(
        procs,
        st.device,
        ResourceHandle::from_raw(o.hResource),
    );

    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut esc: wh::VIOGPU_ESCAPE = unsafe { zeroed() };
    esc.Type = wh::VIOGPU_RES_INFO as u16;
    esc.DataLength = core::mem::size_of::<wh::VIOGPU_RES_INFO_REQ>() as u16;
    // Writes the request fields into the POD escape union.
    esc.__bindgen_anon_1.ResourceInfo.ResHandle = AllocHandle::from_raw(oai[0].hAllocation).raw();
    if oai[0].PrivateDriverDataSize
        >= core::mem::size_of::<wh::VIOGPU_CREATE_ALLOCATION_EXCHANGE_EX>() as u32
    {
        // SAFETY: the size check above guarantees the private data is an EX struct.
        let p = oai[0].pPrivateDriverData as *const wh::VIOGPU_CREATE_ALLOCATION_EXCHANGE_EX;
        // SAFETY: p points at the KMD-filled EX struct validated by the size check.
        let cookie = unsafe { (*p).LookupCookie };
        // Writes the lookup cookie into the POD escape union.
        esc.__bindgen_anon_1.ResourceInfo.LookupCookie = cookie;
    }
    let escape = procs.escape?;
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut e: tr::D3DKMT_ESCAPE = unsafe { zeroed() };
    e.hAdapter = st.adapter.raw();
    e.hDevice = st.device.raw();
    e.pPrivateDriverData = &mut esc as *mut wh::VIOGPU_ESCAPE as *mut c_void;
    e.PrivateDriverDataSize = core::mem::size_of::<wh::VIOGPU_ESCAPE>() as u32;
    // SAFETY: escape is the resolved D3DKMTEscape entry point; e is valid and
    // points to the escape request above.
    let st_esc = unsafe { escape(&mut e) };
    // SAFETY: reads the response fields the KMD wrote into the union.
    let (created, id, res_size) = unsafe {
        let ri = &esc.__bindgen_anon_1.ResourceInfo;
        (ri.IsCreated, ri.Id, ri.Size)
    };
    let ok = NtStatus::check(st_esc).is_ok() && created != 0 && id != 0;
    if ok {
        Some((id, res_size))
    } else {
        tr_log!(
            "vgpu: RES_INFO for share 0x{:x} failed 0x{:x} created={} id={}",
            global,
            st_esc as u32,
            created,
            id
        );
        None
    }
}

/// Serialized share-handle lookup (exported for the shared-bridge module).
#[no_mangle]
pub unsafe extern "C" fn vgpu_kmt_res_info(
    global: tr::D3DKMT_HANDLE,
    res_id: *mut u32,
    size: *mut u64,
) -> bool {
    if res_id.is_null() || size.is_null() {
        return false;
    }
    let mut st = KMT.lock().unwrap_or_else(|e| e.into_inner());
    let Some((rid, sz)) = kmt_res_info_locked(&mut st, global) else {
        return false;
    };
    // SAFETY: res_id/size were checked non-null above.
    unsafe {
        *res_id = rid;
        *size = sz;
    }
    true
}

/// Cached `vkd3d_vgpu_resource_kmt` export from our vkd3d build.
///
/// Stores only a successful resolution: `GetModuleHandleW` finds only an
/// already-loaded module, so a probe made before `vkd3d_d3d12core.dll` is
/// loaded must be retried on later calls instead of latching `None` for the
/// rest of the process lifetime (which would silently break every D3D12
/// shared-texture export).
static VKD3D_RESOURCE_KMT: OnceLock<PfnVkd3dResourceKmt> = OnceLock::new();

fn probe_vkd3d_resource_kmt() -> Option<PfnVkd3dResourceKmt> {
    // SAFETY: static NUL-terminated UTF-16 module name; GetModuleHandleW
    // writes nothing through pointers. The export name is a static C string
    // matching the typed signature.
    unsafe {
        let core = winapi::GetModuleHandleW(VKD3D_CORE_NAME.as_ptr());
        winapi::get_proc_typed(core, c"vkd3d_vgpu_resource_kmt")
    }
}

fn vkd3d_resource_kmt() -> Option<PfnVkd3dResourceKmt> {
    winapi::latch_probe(&VKD3D_RESOURCE_KMT, probe_vkd3d_resource_kmt)
}

/// KMT handle of a vkd3d-proton shared resource (exported by our vkd3d build);
/// NULL for anything else.
#[no_mangle]
pub unsafe extern "C" fn vgpu_vkd3d_resource_kmt(res: *mut c_void) -> *mut c_void {
    if res.is_null() {
        return core::ptr::null_mut();
    }
    let Some(fn_) = vkd3d_resource_kmt() else {
        return core::ptr::null_mut();
    };
    // SAFETY: `res` is the caller's COM object pointer; query_interface owns
    // the returned ID3D12Resource reference.
    let Ok(d3d12) = (unsafe { com::query_interface::<com::D3d12Resource>(res) }) else {
        return core::ptr::null_mut();
    };
    // SAFETY: fn_ is the resolved vkd3d_vgpu_resource_kmt entry point and
    // d3d12 is the live ID3D12Resource from QueryInterface.
    let h = unsafe { fn_(d3d12.raw()) };
    // `d3d12` drops here, releasing the QueryInterface reference.
    h
}

/// Allocation lookup cookie: process id in the high word, bit 31 set to keep
/// blt cookies apart from Venus' per-process counter, low 31 bits monotonic.
#[no_mangle]
pub extern "C" fn vgpuMintAllocCookie() -> u64 {
    let old = COOKIE_COUNTER.fetch_add(1, Ordering::SeqCst);
    // SAFETY: GetCurrentProcessId has no preconditions.
    let pid = unsafe { winapi::GetCurrentProcessId() };
    ((pid as u64) << 32) | 0x8000_0000u64 | ((old.wrapping_add(1) & 0x7fff_ffff) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering};

    static DESTROY_CALLS: AtomicU32 = AtomicU32::new(0);
    static DESTROY_DEVICE: AtomicU32 = AtomicU32::new(0);
    static DESTROY_RESOURCE: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn fake_destroy_allocation(d: *mut tr::D3DKMT_DESTROYALLOCATION) -> i32 {
        // SAFETY: callers pass the address of a valid stack request.
        let dd = unsafe { &*d };
        DESTROY_CALLS.fetch_add(1, Ordering::SeqCst);
        DESTROY_DEVICE.store(dd.hDevice, Ordering::SeqCst);
        DESTROY_RESOURCE.store(dd.hResource, Ordering::SeqCst);
        0
    }

    #[test]
    fn handle_newtypes_roundtrip_and_compare() {
        let a = AdapterHandle::from_raw(0x1234);
        assert_eq!(a.raw(), 0x1234);
        assert!(!a.is_zero());
        assert_eq!(AdapterHandle::ZERO, AdapterHandle(0));
        assert_eq!(DeviceHandle(7), DeviceHandle::from_raw(7));
        assert_ne!(DeviceHandle(7), DeviceHandle(8));
        assert_eq!(ResourceHandle(3).raw(), 3);
        assert_eq!(AllocHandle(9).raw(), 9);
        assert!(AllocHandle::ZERO.is_zero());
    }

    #[test]
    fn select_vgpu_adapter_closes_every_other_adapter() {
        let mut closed = Vec::new();
        let mut created = Vec::new();
        let got = select_vgpu_adapter(
            [AdapterHandle(1), AdapterHandle(2), AdapterHandle(3), AdapterHandle(4)],
            |h| h == AdapterHandle(2),
            |h| {
                created.push(h);
                Some(DeviceHandle(0x20 + h.raw()))
            },
            |h| closed.push(h),
        );
        assert_eq!(got, Some((AdapterHandle(2), DeviceHandle(0x22))));
        assert_eq!(created, vec![AdapterHandle(2)]);
        assert_eq!(closed, vec![AdapterHandle(1), AdapterHandle(3), AdapterHandle(4)]);
    }

    #[test]
    fn select_vgpu_adapter_continues_after_failed_create() {
        let mut closed = Vec::new();
        let got = select_vgpu_adapter(
            [AdapterHandle(1), AdapterHandle(2)],
            |h| h == AdapterHandle(1),
            |_| None,
            |h| closed.push(h),
        );
        assert_eq!(got, None);
        assert_eq!(closed, vec![AdapterHandle(1), AdapterHandle(2)]);
    }

    #[test]
    fn select_vgpu_adapter_closes_adapters_after_selected() {
        let mut closed = Vec::new();
        let got = select_vgpu_adapter(
            [AdapterHandle(5), AdapterHandle(6), AdapterHandle(7)],
            |h| h == AdapterHandle(5),
            |h| Some(DeviceHandle(h.raw())),
            |h| closed.push(h),
        );
        assert_eq!(got, Some((AdapterHandle(5), DeviceHandle(5))));
        assert_eq!(closed, vec![AdapterHandle(6), AdapterHandle(7)]);
    }

    #[test]
    fn select_vgpu_adapter_none_usable_closes_all() {
        let mut closed = Vec::new();
        let got = select_vgpu_adapter(
            [AdapterHandle(8), AdapterHandle(9)],
            |_| false,
            |_| Some(DeviceHandle(1)),
            |h| closed.push(h),
        );
        assert_eq!(got, None);
        assert_eq!(closed, vec![AdapterHandle(8), AdapterHandle(9)]);
    }

    #[test]
    fn transient_resource_destroy_is_unconditional() {
        let procs = KmtProcs {
            destroy_allocation: Some(fake_destroy_allocation),
            ..KmtProcs::default()
        };

        DESTROY_CALLS.store(0, Ordering::SeqCst);
        {
            let _g = TransientResource::new(&procs, DeviceHandle(0x11), ResourceHandle(0x22));
        }
        assert_eq!(DESTROY_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(DESTROY_DEVICE.load(Ordering::SeqCst), 0x11);
        assert_eq!(DESTROY_RESOURCE.load(Ordering::SeqCst), 0x22);

        // Zero resource handle: nothing to destroy.
        {
            let _g = TransientResource::new(&procs, DeviceHandle(0x11), ResourceHandle::ZERO);
        }
        assert_eq!(DESTROY_CALLS.load(Ordering::SeqCst), 1);

        // Missing entry point: silently skipped (no crash, no call).
        let empty = KmtProcs::default();
        {
            let _g = TransientResource::new(&empty, DeviceHandle(0x11), ResourceHandle(0x22));
        }
        assert_eq!(DESTROY_CALLS.load(Ordering::SeqCst), 1);
    }
}
