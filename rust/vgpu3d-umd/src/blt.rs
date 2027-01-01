//! Blt-model windowed presents: coherent virgl 3D source staging, readback
//! copy, RGBA->BGRA swizzle, pipelining gates and deferred deallocation.
//!
//! Port of `vgpuBltSource`, `vgpuBltSourceRelease`, `vgpuBltDeallocDeferred`,
//! `vgpuBltRetirePending`, `vgpu_blt_coherent_alloc`, `vgpu_blt_pipeline`,
//! `vgpu_blt_early_flush`, `vgpu_blt_persistent_map`, `vgpu_blt_lock_slot`,
//! `vgpu_blt_unlock_slot` and `vgpu_is_rgba8`/`vgpu_is_bgra8` from
//! `vgpu_triton_backend.c`.

use core::ffi::c_void;
use core::mem::{size_of, zeroed};
use core::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

use vgpu3d_abi::triton as tr;
use vgpu3d_abi::wddm_hw as wh;

use crate::com::ComPtr;
use crate::fb::MappedTexture;
use crate::pixel_format::PixelFormat;
use crate::tr_log;
use crate::winapi::{self, failed, succeeded, HANDLE, HRESULT};

const VGPU_BLT_SOURCE_RING: usize = 3;
const VGPU_BLT_STAGING_RING: usize = 3;

const VIRGL_FORMAT_B8G8R8X8_UNORM: u32 = 2;

extern "C" {
    fn tritonKmRequestResidency(km: *mut tr::TRITON_KM, h_allocation: tr::D3DKMT_HANDLE) -> HRESULT;
    fn tritonKmWaitPaging(km: *mut tr::TRITON_KM, hr: HRESULT, value: u64) -> HRESULT;
}

/// Cap on parked `pfnDeallocateCb` retries; past this a handle is leaked.
const RETIRE_CAP: usize = 512;

/// Pending `pfnDeallocateCb` retries: (device pointer as usize, handle).
struct RetireQueue {
    entries: Vec<(usize, tr::D3DKMT_HANDLE)>,
}

impl RetireQueue {
    const fn new() -> Self {
        Self { entries: Vec::new() }
    }

    /// Park `(dev, h)` unless the queue is full; returns false when full.
    fn push(&mut self, dev: usize, h: tr::D3DKMT_HANDLE) -> bool {
        if self.entries.len() >= RETIRE_CAP {
            return false;
        }
        self.entries.push((dev, h));
        true
    }

    /// Remove and return every entry belonging to `dev`, preserving order.
    fn take_for_device(&mut self, dev: usize) -> Vec<(usize, tr::D3DKMT_HANDLE)> {
        let mut mine = Vec::new();
        self.entries.retain(|&(p, h)| {
            if p == dev {
                mine.push((p, h));
                false
            } else {
                true
            }
        });
        mine
    }

    /// Remove and return every pending entry.
    fn take_all(&mut self) -> Vec<(usize, tr::D3DKMT_HANDLE)> {
        core::mem::take(&mut self.entries)
    }
}

static RETIRE: Mutex<RetireQueue> = Mutex::new(RetireQueue::new());

/// Serializes every `dealloc_once`/`RETIRE` sequence against device teardown:
/// `retire_pending` and `purge_device` both hold this guard across their
/// `dealloc_once` calls and `RETIRE` mutations, so `purge_device(p_d)` cannot
/// return while an in-flight `dealloc_once(p_d, _)` is still running and a
/// `retire_pending` cannot re-push a freed `(p_d, h)` after the purge.
/// Lock order: `RETIRE_DRAIN` → `RETIRE`.
static RETIRE_DRAIN: Mutex<()> = Mutex::new(());

fn drain_lock() -> std::sync::MutexGuard<'static, ()> {
    match RETIRE_DRAIN.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    }
}

fn inc_guarded(counter: &AtomicI32, limit: i32) -> bool {
    counter.fetch_add(1, Ordering::SeqCst) < limit
}

unsafe fn dealloc_once(p_d: *mut tr::TRITON_DEVICE, h: tr::D3DKMT_HANDLE) -> bool {
    if p_d.is_null() || h == 0 {
        return false;
    }
    // SAFETY: p_d is non-null and the caller guarantees a live TRITON_DEVICE.
    let (f, h_rt) = unsafe {
        (
            (*p_d).KTCallbacks.pfnDeallocateCb,
            (*p_d).hRTDevice.handle,
        )
    };
    let Some(f) = f else {
        return false;
    };
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut da: tr::D3DDDICB_DEALLOCATE = unsafe { zeroed() };
    da.NumAllocations = 1;
    da.HandleList = &h as *const tr::D3DKMT_HANDLE;
    // SAFETY: f is the runtime's pfnDeallocateCb and da is a valid
    // single-allocation deallocate request.
    let hr = unsafe { f(h_rt, &da) };
    if failed(hr) {
        static LOGGED: AtomicI32 = AtomicI32::new(0);
        if inc_guarded(&LOGGED, 6) {
            tr_log!(
                "vgpu: blt source: dealloc 0x{:x} failed 0x{:08x} (present pending?), deferring",
                h,
                hr as u32
            );
        }
        return false;
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn vgpuBltRetirePending() {
    // SAFETY: retires parked handles; all queued devices are live at this point.
    unsafe { retire_pending() };
}

pub(crate) unsafe fn retire_pending() {
    let _drain = drain_lock();
    let pending = {
        let mut q = RETIRE.lock().unwrap_or_else(|e| e.into_inner());
        q.take_all()
    };
    let mut kept: Vec<(usize, tr::D3DKMT_HANDLE)> = Vec::with_capacity(pending.len());
    for &(p, h) in pending.iter() {
        // SAFETY: the entry was queued with a device pointer that stays alive
        // until vgpuFbDeviceDestroy purges its entries; RETIRE_DRAIN is held
        // so teardown waits for this dealloc before freeing p.
        let ok = unsafe { dealloc_once(p as *mut tr::TRITON_DEVICE, h) };
        if !ok {
            kept.push((p, h));
        }
    }
    if !kept.is_empty() {
        let mut q = RETIRE.lock().unwrap_or_else(|e| e.into_inner());
        for (p, h) in kept {
            let _ = q.push(p, h);
        }
    }
}

/// Called from `vgpuFbDeviceDestroy(p_d)` before `DestroyDevice` frees the
/// device: retry each pending dealloc for `p_d` a bounded number of times,
/// then unconditionally drop every entry for `p_d`. Leaking a KMT handle at
/// device teardown is far safer than a later `retire_pending` dereferencing
/// the freed `TRITON_DEVICE`.
pub(crate) unsafe fn purge_device(p_d: *mut tr::TRITON_DEVICE) {
    if p_d.is_null() {
        return;
    }
    let _drain = drain_lock();
    let dev = p_d as usize;
    let mine = {
        let mut q = RETIRE.lock().unwrap_or_else(|e| e.into_inner());
        q.take_for_device(dev)
    };
    for &(_, h) in mine.iter() {
        if h == 0 {
            continue;
        }
        for _ in 0..3 {
            // SAFETY: `p_d` is still live in vgpuFbDeviceDestroy, RETIRE_DRAIN
            // keeps retire_pending from touching its entries and the result is
            // dropped either way.
            if unsafe { dealloc_once(p_d, h) } {
                break;
            }
            // SAFETY: Win32 Sleep has no pointer preconditions.
            unsafe { winapi::Sleep(1) };
        }
    }
}

unsafe fn dealloc_deferred(p_d: *mut tr::TRITON_DEVICE, h: tr::D3DKMT_HANDLE) {
    if h == 0 {
        return;
    }
    // SAFETY: p_d is the caller's live device and h is its allocation handle.
    if unsafe { dealloc_once(p_d, h) } {
        return;
    }
    // a queued blt present retires at DWM's next frame boundary; give it a
    // few milliseconds before parking the handle
    for _ in 0..8 {
        // SAFETY: Win32 Sleep has no pointer preconditions.
        unsafe { winapi::Sleep(2) };
        // SAFETY: p_d is the caller's live device and h is its allocation handle.
        if unsafe { dealloc_once(p_d, h) } {
            return;
        }
    }
    let _drain = drain_lock();
    let mut q = RETIRE.lock().unwrap_or_else(|e| e.into_inner());
    if !q.push(p_d as usize, h) {
        static FULL: AtomicI32 = AtomicI32::new(0);
        if inc_guarded(&FULL, 3) {
            tr_log!("vgpu: blt retire list full; handle 0x{:x} leaked", h);
        }
    }
}

/// Result of a single `pfnLockCb` call, before deciding how to own it.
struct RawLock {
    hr: HRESULT,
    data: *mut c_void,
    unlock: tr::PFND3DDDI_UNLOCKCB,
    h_rt: HANDLE,
}

/// Builds and issues a write-only KMD lock for `h`; the caller owns the
/// returned mapping until `pfnUnlockCb` is called (see `LockedSlot`).
///
/// # Safety
/// `p_d` must be `NULL` or point to a live `TRITON_DEVICE`; `h` must be an
/// allocation handle belonging to that device (0 is rejected).
unsafe fn lock_allocation(p_d: *mut tr::TRITON_DEVICE, h: tr::D3DKMT_HANDLE) -> RawLock {
    if p_d.is_null() || h == 0 {
        return RawLock {
            hr: winapi::E_INVALIDARG,
            data: core::ptr::null_mut(),
            unlock: None,
            h_rt: core::ptr::null_mut(),
        };
    }
    // SAFETY: p_d is non-null and the caller guarantees a live TRITON_DEVICE.
    let (lock_cb, unlock_cb, h_rt) = unsafe {
        (
            (*p_d).KTCallbacks.pfnLockCb,
            (*p_d).KTCallbacks.pfnUnlockCb,
            (*p_d).hRTDevice.handle,
        )
    };
    let Some(lock_cb) = lock_cb else {
        return RawLock {
            hr: winapi::E_FAIL,
            data: core::ptr::null_mut(),
            unlock: unlock_cb,
            h_rt,
        };
    };
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut lock: tr::D3DDDICB_LOCK = unsafe { zeroed() };
    lock.hAllocation = h;
    // SAFETY: Fills a zeroed ioctl union flag bitfield; POD write into the local request.
    unsafe {
        lock.Flags
            .__bindgen_anon_1
            .__bindgen_anon_1
            .set_WriteOnly(1);
    }
    // SAFETY: lock_cb is pfnLockCb and lock is a valid allocation-lock request.
    let hr = unsafe { lock_cb(h_rt, &mut lock) };
    RawLock {
        hr,
        data: lock.pData,
        unlock: unlock_cb,
        h_rt,
    }
}

/// Builds the single-allocation unlock request for `h`.
fn unlock_request(h: &tr::D3DKMT_HANDLE) -> tr::D3DDDICB_UNLOCK {
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut unlock: tr::D3DDDICB_UNLOCK = unsafe { zeroed() };
    unlock.NumAllocations = 1;
    unlock.phAllocations = h as *const tr::D3DKMT_HANDLE;
    unlock
}

/// RAII lock of one coherent allocation: `Drop` calls `pfnUnlockCb` exactly
/// once, so early returns cannot leave the slot locked.
struct LockedSlot {
    unlock: tr::PFND3DDDI_UNLOCKCB,
    h_rt: HANDLE,
    h: tr::D3DKMT_HANDLE,
    data: *mut c_void,
}

impl LockedSlot {
    /// Locks `h`; returns the raw HRESULT alongside `None` when the runtime
    /// refused the lock or returned a null mapping, so the caller can log the
    /// same diagnostic as before.
    ///
    /// # Safety
    /// `p_d` must be `NULL` or point to a live `TRITON_DEVICE` that owns
    /// allocation handle `h`.
    unsafe fn acquire(
        p_d: *mut tr::TRITON_DEVICE,
        h: tr::D3DKMT_HANDLE,
    ) -> (HRESULT, Option<Self>) {
        // SAFETY: p_d is the caller's live device and h is its allocation handle.
        let raw = unsafe { lock_allocation(p_d, h) };
        if failed(raw.hr) || raw.data.is_null() {
            (raw.hr, None)
        } else {
            (
                raw.hr,
                Some(Self {
                    unlock: raw.unlock,
                    h_rt: raw.h_rt,
                    h,
                    data: raw.data,
                }),
            )
        }
    }

    fn data(&self) -> *mut c_void {
        self.data
    }
}

impl Drop for LockedSlot {
    fn drop(&mut self) {
        if let Some(unlock) = self.unlock {
            let req = unlock_request(&self.h);
            // SAFETY: unlock is the device's pfnUnlockCb, h_rt its RT device
            // handle and req names the handle locked in `acquire`.
            unsafe { unlock(self.h_rt, &req) };
        }
    }
}

/// # Safety
/// `p_d` must be `NULL` or point to a live `TRITON_DEVICE`; `h` must be its
/// allocation handle (0 is rejected).
unsafe fn unlock_slot(p_d: *mut tr::TRITON_DEVICE, h: tr::D3DKMT_HANDLE) {
    if p_d.is_null() || h == 0 {
        return;
    }
    // SAFETY: p_d is non-null and the caller guarantees a live TRITON_DEVICE.
    let (f, h_rt) = unsafe {
        (
            (*p_d).KTCallbacks.pfnUnlockCb,
            (*p_d).hRTDevice.handle,
        )
    };
    let Some(f) = f else {
        return;
    };
    let unlock = unlock_request(&h);
    // SAFETY: f is pfnUnlockCb and unlock is a valid single-allocation request.
    unsafe { f(h_rt, &unlock) };
}

/// # Safety
/// `p_d` must be `NULL` or point to a live `TRITON_DEVICE`; `h` must be its
/// allocation handle (0 is rejected).
unsafe fn lock_slot(p_d: *mut tr::TRITON_DEVICE, h: tr::D3DKMT_HANDLE) -> *mut c_void {
    // SAFETY: p_d is the caller's live device and h is its allocation handle.
    let raw = unsafe { lock_allocation(p_d, h) };
    if failed(raw.hr) || raw.data.is_null() {
        static N: AtomicI32 = AtomicI32::new(0);
        if inc_guarded(&N, 5) {
            tr_log!(
                "vgpu: blt source: persistent Lock(0x{:x}) failed 0x{:08x}",
                h,
                raw.hr as u32
            );
        }
        return core::ptr::null_mut();
    }
    raw.data
}

/// Pipelined synchronous blt presents: on unless `HKLM\SOFTWARE\vgpu
/// BltPipeline` (REG_DWORD) = 0. Value 1 ships the frame written one present
/// ago, 2 (default) ships the frame written two presents ago (the 3-slot
/// staging ring); 0 disables pipelining. Loaded once through `crate::config`.
fn blt_pipeline() -> u32 {
    crate::config::config().blt_pipeline
}

/// P1: submit the frame's D3D11 batch before the blocking Map in
/// `vgpuBltSource`. On unless `HKLM\SOFTWARE\vgpu BltEarlyFlush` = 0.
fn blt_early_flush() -> bool {
    crate::config::config().blt_early_flush
}

/// `BltHysteresis` (default on): decays the fast-frame run on a slow frame,
/// uses a 3-frame warmup and gates the early flush on `pipelined`. Off restores
/// the pre-9128 hard reset (warmup 8, unconditional early flush).
fn blt_hysteresis() -> bool {
    crate::config::config().blt_hysteresis
}

/// #5 blt pipelining hysteresis: decay the fast-frame run by this much on a
/// single slow frame instead of resetting to zero.
const BLT_FAST_DECAY: u32 = 2;
/// Frames less than 50 ms apart (QPF/20) count as a fast run.
const BLT_FAST_DIV: i64 = 20;
/// An idle gap over 250 ms (QPF/4) hard-resets the fast run.
const BLT_IDLE_RESET_DIV: i64 = 4;
/// Warmup frames before pipelining resumes: 3 with hysteresis, 8 legacy.
const BLT_FAST_WARMUP: u32 = 3;
const BLT_FAST_WARMUP_LEGACY: u32 = 8;

/// Next fast-frame run counter for a present at `now_qpc` following
/// `last_qpc`. With hysteresis, one slow frame decays the run by
/// `BLT_FAST_DECAY` and only an idle gap over 250 ms resets it; without, any
/// slow frame resets it to zero (pre-9128).
fn next_blt_fast_run(
    fast_run: u32,
    last_qpc: i64,
    now_qpc: i64,
    qpf: i64,
    hysteresis: bool,
) -> u32 {
    if last_qpc == 0 {
        return 0;
    }
    let gap = now_qpc.saturating_sub(last_qpc);
    let fast = gap < qpf / BLT_FAST_DIV;
    if fast {
        return (fast_run + 1).min(1000);
    }
    if !hysteresis {
        return 0;
    }
    if gap > qpf / BLT_IDLE_RESET_DIV {
        0
    } else {
        fast_run.saturating_sub(BLT_FAST_DECAY)
    }
}

/// Warmup frames required before the pipeline ships an older frame.
fn blt_fast_warmup(hysteresis: bool) -> u32 {
    if hysteresis {
        BLT_FAST_WARMUP
    } else {
        BLT_FAST_WARMUP_LEGACY
    }
}

/// Whether this present ships the earlier pipeline frame: pipeline depth and
/// staging ring primed and the fast run past the warmup.
fn blt_pipelined(eff_depth: u32, blt_frames: u32, fast_run: u32, hysteresis: bool) -> bool {
    eff_depth >= 1 && blt_frames >= eff_depth && fast_run >= blt_fast_warmup(hysteresis)
}

/// Early flush (P1) decision: with hysteresis it only runs while the pipeline
/// is active (an unpipelined present is about to wait for its own copy
/// anyway); without, it stays unconditional (pre-9128).
fn blt_should_early_flush(pipelined: bool, early_flush: bool, hysteresis: bool) -> bool {
    early_flush && (pipelined || !hysteresis)
}

/// P2: keep the blt-source ring slots mapped for the resource lifetime
/// instead of pfnLockCb/pfnUnlockCb every present. On unless
/// `HKLM\SOFTWARE\vgpu BltPersistentMap` = 0.
fn blt_persistent_map() -> bool {
    crate::config::config().blt_persistent_map
}

/// One coherent virgl 3D allocation for blt sources (see `vgpuBltSource`); 0 on
/// failure.
unsafe fn blt_coherent_alloc(
    p_d: *mut tr::TRITON_DEVICE,
    width: u32,
    height: u32,
) -> tr::D3DKMT_HANDLE {
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut axe: wh::VIOGPU_CREATE_ALLOCATION_EXCHANGE_EX = unsafe { zeroed() };
    axe.LookupCookie = crate::kmt::vgpuMintAllocCookie();
    axe.Base.Type = wh::VIOGPU_RESOURCE_TYPE_3D;
    {
        let ax = &mut axe.Base;
        // Initialises the POD VIOGPU_RESOURCE_3D option union fields in the
        // local allocation request (union field writes are safe).
        ax.__bindgen_anon_1.Options3D.target = 2; // PIPE_TEXTURE_2D
        ax.__bindgen_anon_1.Options3D.format = VIRGL_FORMAT_B8G8R8X8_UNORM;
        ax.__bindgen_anon_1.Options3D.bind = tr::VIRGL_BIND_RENDER_TARGET
            | tr::VIRGL_BIND_SAMPLER_VIEW
            | tr::VIRGL_BIND_DISPLAY_TARGET
            | tr::VIRGL_BIND_SCANOUT;
        ax.__bindgen_anon_1.Options3D.width = width;
        ax.__bindgen_anon_1.Options3D.height = height;
        ax.__bindgen_anon_1.Options3D.depth = 1;
        ax.__bindgen_anon_1.Options3D.array_size = 1;
        ax.__bindgen_anon_1.Options3D.flags = tr::VIRGL_RESOURCE_FLAG_MAP_COHERENT;
        ax.Size = (width as u64) * (height as u64) * 4;
    }

    // SAFETY: p_d is the caller's live device.
    let (alloc_cb, h_rt) = unsafe {
        (
            (*p_d).KTCallbacks.pfnAllocateCb,
            (*p_d).hRTDevice.handle,
        )
    };
    let Some(alloc_cb) = alloc_cb else {
        return 0;
    };
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut ai: tr::D3DDDI_ALLOCATIONINFO2 = unsafe { zeroed() };
    ai.pPrivateDriverData = &mut axe as *mut wh::VIOGPU_CREATE_ALLOCATION_EXCHANGE_EX as *mut c_void;
    ai.PrivateDriverDataSize = size_of::<wh::VIOGPU_CREATE_ALLOCATION_EXCHANGE_EX>() as u32;
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut cb: tr::D3DDDICB_ALLOCATE = unsafe { zeroed() };
    cb.NumAllocations = 1;
    // Writes the allocation-info pointer into the POD request union.
    cb.__bindgen_anon_1.pAllocationInfo2 = &mut ai;
    // SAFETY: alloc_cb is pfnAllocateCb, cb is a valid allocation request and
    // ai points at the private data above.
    let hr = unsafe { alloc_cb(h_rt, &mut cb) };
    if failed(hr) || ai.hAllocation == 0 {
        static N: AtomicI32 = AtomicI32::new(0);
        if inc_guarded(&N, 3) {
            tr_log!(
                "vgpu: blt source: coherent {}x{} allocation failed 0x{:08x}",
                width,
                height,
                hr as u32
            );
        }
        return 0;
    }
    // SAFETY: tritonKmRequestResidency is the Triton paging helper and p_d's
    // KM object is live for this device.
    unsafe { tritonKmRequestResidency(&mut (*p_d).Km, ai.hAllocation) };
    // GpuMmu: the KMD attaches a TYPE_3D allocation's guest pages to the host
    // resource only from UPDATE_PAGE_TABLE, i.e. once it has a GPU VA.
    // SAFETY: p_d is the caller's live device; read the map callback, RT
    // handle and paging queue.
    let (map_cb, h_rt, h_paging) = unsafe {
        (
            (*p_d).KTCallbacks.pfnMapGpuVirtualAddressCb,
            (*p_d).hRTDevice.handle,
            (*p_d).Km.hPagingQueue,
        )
    };
    if let (Some(map_cb), true) = (map_cb, h_paging != 0) {
        // SAFETY: zero-initialises this POD C struct/stack buffer.
        let mut mv: tr::D3DDDI_MAPGPUVIRTUALADDRESS = unsafe { zeroed() };
        mv.hPagingQueue = h_paging;
        mv.hAllocation = ai.hAllocation;
        // SAFETY: Fills POD fields in the local mmap request from the validated allocation.
        unsafe {
            mv.SizeInPages = axe.Base.Size.div_ceil(4096);
            mv.Protection
                .__bindgen_anon_1
                .__bindgen_anon_1
                .set_Write(1);
        }
        // SAFETY: map_cb is pfnMapGpuVirtualAddressCb and mv is a valid mmap
        // request referring to the new allocation.
        let mhr = unsafe { map_cb(h_rt, &mut mv) };
        // SAFETY: tritonKmWaitPaging is the Triton paging helper and p_d's KM
        // object is live for this device.
        unsafe { tritonKmWaitPaging(&mut (*p_d).Km, mhr, mv.PagingFenceValue) };
        tr_log!(
            "vgpu: blt source: alloc=0x{:x} {}x{} map hr=0x{:08x} va=0x{:x}",
            ai.hAllocation,
            width,
            height,
            mhr as u32,
            mv.VirtualAddress
        );
    } else {
        let cb_ptr = map_cb.map(|f| f as usize).unwrap_or(0);
        tr_log!(
            "vgpu: blt source: no GPU VA map (cb={:p} queue=0x{:x})",
            cb_ptr as *const c_void,
            h_paging
        );
    }
    ai.hAllocation
}

/// Releases per-resource blt staging: staging-ring textures, coherent slots
/// and timing state. `r` is borrowed exclusively for the call.
///
/// # Safety
/// `p_d` must point to a live `TRITON_DEVICE` (the device that created `r`'s
/// coherent allocations); `r` must be exclusively borrowed for the call.
pub(crate) unsafe fn release_source(
    p_d: *mut tr::TRITON_DEVICE,
    r: &mut tr::TRITON_RESOURCE,
) {
    for slot in r.pVgpuStagingRing.iter_mut() {
        let tex = *slot;
        *slot = core::ptr::null_mut();
        if !tex.is_null() {
            // SAFETY: tex is a live COM texture reference handed to ComPtr.
            let _ = unsafe { ComPtr::<crate::com::D3d11Texture2D>::from_raw(tex as *mut c_void) };
        }
    }
    r.vgpuStagingNext = 0;
    r.vgpuBltFrames = 0;
    r.vgpuFastRun = 0;
    r.vgpuLastBltQpc = 0;
    // SAFETY: retires parked handles; all queued devices are live at this point.
    unsafe { retire_pending() };
    for i in 0..VGPU_BLT_SOURCE_RING {
        let (Some(h_slot), Some(va_slot)) =
            (r.hVgpuCoherent.get_mut(i), r.pVgpuCoherentVa.get_mut(i))
        else {
            continue;
        };
        let h = *h_slot;
        let va = *va_slot;
        *va_slot = core::ptr::null_mut();
        *h_slot = 0;
        if !va.is_null() && h != 0 {
            // SAFETY: p_d is the caller's live device and h is its coherent
            // handle (the mapping for h existed, so h is live).
            unsafe { unlock_slot(p_d, h) };
        }
        // SAFETY: p_d is the caller's live device and h is its coherent handle.
        unsafe { dealloc_deferred(p_d, h) };
    }
    r.vgpuCoherentNext = 0;
    r.vgpuCoherentW = 0;
    r.vgpuCoherentH = 0;
}

#[no_mangle]
pub unsafe extern "C" fn vgpuBltSourceRelease(p_d: *mut tr::TRITON_DEVICE, r: *mut tr::TRITON_RESOURCE) {
    if r.is_null() {
        return;
    }
    // SAFETY: r is non-null and the caller owns a live TRITON_RESOURCE.
    let r = unsafe { &mut *r };
    // SAFETY: p_d is the caller's live device and r is the resource's
    // TRITON_RESOURCE, borrowed for the release call.
    unsafe { release_source(p_d, r) };
}

#[no_mangle]
pub unsafe extern "C" fn vgpuBltSource(
    p_d: *mut tr::TRITON_DEVICE,
    src: *mut tr::TRITON_RESOURCE,
    p_async: *mut winapi::BOOL,
    allow_pipeline: winapi::BOOL,
) -> tr::D3DKMT_HANDLE {
    if !p_async.is_null() {
        // SAFETY: p_async is a caller-provided out-pointer checked non-null.
        unsafe { *p_async = 0 };
    }
    // SAFETY: retires parked handles; all queued devices are live at this point.
    unsafe { retire_pending() };
    if p_d.is_null() || src.is_null() {
        return 0;
    }
    // SAFETY: src is non-null and the caller owns a live TRITON_RESOURCE.
    let src = unsafe { &mut *src };
    // the companion holds the resolved / single-subresource copy of the frame
    let copy_src = if !src.pPresentCompanion.is_null() {
        src.pPresentCompanion
    } else {
        src.pResource
    };
    // SAFETY: p_d is non-null and the caller owns a live TRITON_DEVICE; read
    // the device pointers and callback presence for the present path.
    let (p_dev1, p_ctx1, has_cbs) = unsafe {
        (
            (*p_d).pDev1,
            (*p_d).pCtx1,
            (*p_d).KTCallbacks.pfnAllocateCb.is_some()
                && (*p_d).KTCallbacks.pfnLockCb.is_some()
                && (*p_d).KTCallbacks.pfnUnlockCb.is_some(),
        )
    };
    if copy_src.is_null() || p_dev1.is_null() || p_ctx1.is_null() || !has_cbs {
        return 0;
    }

    // Query the texture interface first: a non-texture resource fails the QI,
    // leaving the descriptor zeroed like the old GetDesc fallback.
    // SAFETY: zero-initialises this POD C struct/stack buffer.
    let mut d: tr::D3D11_TEXTURE2D_DESC = unsafe { zeroed() };
    // SAFETY: copy_src is the resource's live pResource pointer (checked
    // non-null above) / its live companion.
    if let Ok(tex) = unsafe { crate::com::texture2d_from_resource(copy_src) } {
        if let Some(desc) = crate::com::texture2d_desc(&tex) {
            d = desc;
        }
        // `tex` drops here, balancing the QueryInterface reference.
    }
    let format = PixelFormat::classify(d.Format);
    let swizzle = format.needs_swizzle();
    if d.SampleDesc.Count != 1 || !format.is_supported() {
        static N: AtomicI32 = AtomicI32::new(0);
        if inc_guarded(&N, 3) {
            tr_log!(
                "vgpu: blt source: unsupported fmt={} samples={}",
                d.Format,
                d.SampleDesc.Count
            );
        }
        return 0;
    }

    if src.vgpuCoherentW != d.Width || src.vgpuCoherentH != d.Height || src.hVgpuCoherent[0] == 0 {
        // SAFETY: p_d is the live device and src is the borrowed resource.
        unsafe { release_source(p_d, src) };
        for k in 0..VGPU_BLT_SOURCE_RING {
            // SAFETY: p_d is the live device; allocates one coherent allocation.
            let alloc = unsafe { blt_coherent_alloc(p_d, d.Width, d.Height) };
            let Some(h_slot) = src.hVgpuCoherent.get_mut(k) else {
                // SAFETY: p_d is the live device and src is the borrowed resource.
                unsafe { release_source(p_d, src) };
                return 0;
            };
            *h_slot = alloc;
            if alloc == 0 {
                // SAFETY: p_d is the live device and src is the borrowed resource.
                unsafe { release_source(p_d, src) };
                return 0;
            }
            if blt_persistent_map() {
                // SAFETY: p_d is the live device and alloc is its new coherent
                // allocation handle.
                let va = unsafe { lock_slot(p_d, alloc) };
                let Some(va_slot) = src.pVgpuCoherentVa.get_mut(k) else {
                    // SAFETY: p_d is the live device and src is the borrowed resource.
                    unsafe { release_source(p_d, src) };
                    return 0;
                };
                *va_slot = va;
                if va.is_null() {
                    // SAFETY: p_d is the live device and src is the borrowed resource.
                    unsafe { release_source(p_d, src) };
                    return 0;
                }
            }
        }
        let mut sd = d;
        sd.MipLevels = 1;
        sd.ArraySize = 1;
        sd.Usage = winapi::D3D11_USAGE_STAGING;
        sd.BindFlags = 0;
        sd.CPUAccessFlags = winapi::D3D11_CPU_ACCESS_READ;
        sd.MiscFlags = 0;
        for k in 0..VGPU_BLT_STAGING_RING {
            // SAFETY: p_dev1 is p_d's live ID3D11Device1 and sd is a valid
            // staging-texture descriptor.
            match unsafe { crate::com::create_texture2d(p_dev1, &sd) } {
                Ok(tx) => {
                    let Some(slot) = src.pVgpuStagingRing.get_mut(k) else {
                        // SAFETY: p_d is the live device and src is the borrowed resource.
                        unsafe { release_source(p_d, src) };
                        return 0;
                    };
                    *slot = tx.into_raw() as *mut tr::ID3D11Texture2D;
                }
                Err(_) => {
                    // SAFETY: p_d is the live device and src is the borrowed resource.
                    unsafe { release_source(p_d, src) };
                    return 0;
                }
            }
        }
        src.vgpuCoherentW = d.Width;
        src.vgpuCoherentH = d.Height;
    }

    let mut bt = [0i64; 5];
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe { winapi::QueryPerformanceCounter(&mut bt[0]) };
    // Pipelining: after a short run of presents less than 50 ms apart
    // (sustained animation, not a startup/recovery burst), ship a frame whose
    // staging copy was queued (and flushed early, see P1) one or two presents
    // ago and has finished, instead of waiting for this one. With hysteresis
    // (#5) a single slow frame decays the run instead of resetting it, and
    // only an idle gap over 250 ms hard-resets it.
    let qpf = crate::stats::qpf();
    let hysteresis = blt_hysteresis();
    let new_fast = next_blt_fast_run(
        src.vgpuFastRun,
        src.vgpuLastBltQpc,
        bt[0],
        qpf,
        hysteresis,
    );
    src.vgpuFastRun = new_fast;
    src.vgpuLastBltQpc = bt[0];
    let depth = blt_pipeline();
    // Flip-model windowed swapchains can ship the frame written `depth`
    // presents ago. A blt-model swapchain has a single back buffer the app
    // redraws as soon as Present returns, so only the one-present pipeline is
    // used there.
    let eff_depth = if allow_pipeline != 0 {
        depth
    } else if depth > 1 {
        1
    } else {
        depth
    };
    let blt_frames = src.vgpuBltFrames;
    let stg_slot = (src.vgpuStagingNext as usize) % VGPU_BLT_STAGING_RING;
    let cur = src
        .pVgpuStagingRing
        .get(stg_slot)
        .copied()
        .unwrap_or(core::ptr::null_mut());
    let pipelined = blt_pipelined(eff_depth, blt_frames, new_fast, hysteresis);
    let readback = if pipelined {
        let offset = (eff_depth as usize) % VGPU_BLT_STAGING_RING;
        src.pVgpuStagingRing
            .get((stg_slot + VGPU_BLT_STAGING_RING - offset) % VGPU_BLT_STAGING_RING)
            .copied()
            .unwrap_or(cur)
    } else {
        cur
    };
    let ctx = p_ctx1;
    // Serialize only the context calls (copy + early flush) with the async
    // worker's Map/Unmap; the lock is released before the CPU copy/swizzle so
    // the worker and a concurrent present are not stalled by the memcpy.
    {
        let _ctx = crate::fb::lock_ctx();
        // SAFETY: ctx is the live ID3D11DeviceContext1; read vtable slot.
        let copy_sub = unsafe { (*(*ctx).lpVtbl).CopySubresourceRegion };
        if let Some(copy) = copy_sub {
            // SAFETY: copy is the context's CopySubresourceRegion, both resources
            // are live and a null box means the whole subresource.
            unsafe {
                copy(
                    ctx,
                    cur as *mut tr::ID3D11Resource,
                    0,
                    0,
                    0,
                    0,
                    copy_src,
                    0,
                    core::ptr::null(),
                );
            }
        }
        // P1: submit the batch now so the GPU executes the copy while this
        // thread's previous frame memcpy / KMD blt present is still running.
        // With hysteresis (#5) only a pipelined present pays for the flush.
        if blt_should_early_flush(pipelined, blt_early_flush(), hysteresis) {
            // SAFETY: ctx is the live device context; read vtable slot.
            let flush = unsafe { (*(*ctx).lpVtbl).Flush };
            if let Some(flush) = flush {
                // SAFETY: flush is the context's Flush and ctx is live.
                unsafe { flush(ctx) };
            }
        }
    }
    src.vgpuStagingNext = ((stg_slot + 1) % VGPU_BLT_STAGING_RING) as u32;
    src.vgpuBltFrames += 1;
    // RAII Map/Unmap: acquire takes CTX_LOCK only around Map and releases it
    // while the readback is read; Drop re-acquires CTX_LOCK for Unmap.
    // SAFETY: ctx is the live ID3D11DeviceContext1, readback is the live
    // staging texture from the resource ring and no CTX_LOCK is held here.
    let mapped = match unsafe {
        MappedTexture::acquire(
            ctx,
            readback as *mut tr::ID3D11Resource,
            d.Width,
            d.Height,
        )
    } {
        Ok(m) => m,
        Err(_) => return 0,
    };
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe { winapi::QueryPerformanceCounter(&mut bt[1]) };

    // next ring slot: the previous presents' slots may still be waiting in the
    // KMD for DWM's next frame boundary
    let slot = (src.vgpuCoherentNext as usize) % VGPU_BLT_SOURCE_RING;
    let coherent = src.hVgpuCoherent.get(slot).copied().unwrap_or(0);
    let persistent_va = src
        .pVgpuCoherentVa
        .get(slot)
        .copied()
        .unwrap_or(core::ptr::null_mut());
    src.vgpuCoherentNext = ((slot + 1) % VGPU_BLT_SOURCE_RING) as u32;
    // P2: slots mapped for the resource lifetime skip the per-present
    // pfnLockCb/pfnUnlockCb; a slot whose persistent lock failed falls back to
    // the per-present LockedSlot below.
    let mut locked: Option<LockedSlot> = None;
    let mut dst_ptr = persistent_va;
    let mut hr: HRESULT = winapi::S_OK;
    if dst_ptr.is_null() {
        // SAFETY: p_d is the live device that allocated the coherent handle.
        let (lock_hr, slot_lock) = unsafe { LockedSlot::acquire(p_d, coherent) };
        hr = lock_hr;
        if let Some(slot_lock) = slot_lock {
            dst_ptr = slot_lock.data();
            locked = Some(slot_lock);
        } else {
            dst_ptr = core::ptr::null_mut();
        }
    }
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe { winapi::QueryPerformanceCounter(&mut bt[2]) };
    bt[3] = bt[2];
    let mut ret: tr::D3DKMT_HANDLE = 0;
    if failed(hr) || dst_ptr.is_null() {
        static N: AtomicI32 = AtomicI32::new(0);
        if inc_guarded(&N, 5) {
            tr_log!(
                "vgpu: blt source: Lock(0x{:x}) failed 0x{:08x}",
                coherent,
                hr as u32
            );
        }
    }
    if succeeded(hr) && !dst_ptr.is_null() {
        if crate::tearcheck::tearcheck_enabled() {
            if let Some(src_bytes) = mapped.as_bytes() {
                // SAFETY: src_bytes is the mapped readback frame; tearcheck
                // only reads inside the width*height box with this pitch.
                unsafe {
                    crate::tearcheck::tearcheck(
                        src_bytes.as_ptr(),
                        mapped.row_pitch(),
                        d.Width as i32,
                        d.Height as i32,
                        d.Format,
                    );
                }
            }
        }
        let height = d.Height as usize;
        let pitch = mapped.row_pitch() as usize;
        // The mapped host texture is uncached on Intel hosts, so read it once
        // with the streaming copy and swizzle in the (cached) destination; one
        // pass everywhere else.
        let two_pass = swizzle && crate::simd::gpu_memory_uncached();
        if let Some(row_bytes) = (d.Width as usize).checked_mul(4) {
            if let (Some(total), Some(src_bytes)) =
                (row_bytes.checked_mul(height), mapped.as_bytes())
            {
                // SAFETY: dst_ptr is the coherent slot mapping (persistent or
                // held by `locked`) sized Width*Height*4 bytes by
                // blt_coherent_alloc; `locked` is dropped after this use.
                let dst_bytes = unsafe {
                    core::slice::from_raw_parts_mut(dst_ptr as *mut u8, total)
                };
                if swizzle {
                    if two_pass {
                        // Fused one-pass streaming copy + swizzle on
                        // write-combined sources (falls back to copy then
                        // in-place swizzle when the CPU lacks SSE4.1/AVX2).
                        crate::simd::copy_swizzle_rows(
                            dst_bytes,
                            row_bytes,
                            src_bytes,
                            pitch,
                            row_bytes,
                            height,
                        );
                    } else {
                        crate::simd::swizzle_rows(
                            dst_bytes,
                            row_bytes,
                            src_bytes,
                            pitch,
                            row_bytes,
                            height,
                        );
                    }
                } else {
                    crate::simd::copy_rows(
                        dst_bytes,
                        row_bytes,
                        src_bytes,
                        pitch,
                        row_bytes,
                        height,
                    );
                }
            }
        }
        {
            static N: AtomicI32 = AtomicI32::new(0);
            if d.Width >= 2000 && inc_guarded(&N, 6) {
                let c = mapped.pixel_rgba(d.Width / 2, d.Height / 2).unwrap_or(0);
                let corner = mapped.pixel_rgba(0, 0).unwrap_or(0);
                tr_log!(
                    "vgpu: blt source {}x{} fmt={} center=0x{:08x} corner=0x{:08x} alloc=0x{:x}",
                    d.Width,
                    d.Height,
                    d.Format,
                    c,
                    corner,
                    coherent
                );
            }
        }
        // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
        unsafe { winapi::QueryPerformanceCounter(&mut bt[3]) };
        // Unlocks the per-present slot (no-op for persistent mappings) before
        // the readback texture is unmapped, matching the old unlock order.
        drop(locked);
        ret = coherent;
    } else {
        static N: AtomicI32 = AtomicI32::new(0);
        if inc_guarded(&N, 3) {
            tr_log!("vgpu: blt source: lock failed 0x{:08x}", hr as u32);
        }
    }
    // `MappedTexture` re-acquires CTX_LOCK and unmaps the readback texture in
    // Drop before the final timestamp/stats.
    drop(mapped);
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe { winapi::QueryPerformanceCounter(&mut bt[4]) };
    // SAFETY: bt is a valid 5-element QPC timestamp array.
    unsafe { crate::stats::vgpu_blt_stats(d.Width, d.Height, bt.as_ptr()) };
    ret
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::AtomicU32;

    #[test]
    fn locked_slot_drop_unlocks_exactly_once() {
        static UNLOCKS: AtomicU32 = AtomicU32::new(0);
        unsafe extern "C" fn fake_unlock(h: HANDLE, req: *const tr::D3DDDICB_UNLOCK) -> HRESULT {
            assert!(!h.is_null());
            // SAFETY: the test passes a valid single-allocation unlock request.
            let req = unsafe { &*req };
            assert_eq!(req.NumAllocations, 1);
            // SAFETY: phAllocations points at the slot's handle when built by
            // unlock_request, and the test constructs the slot with handle 7.
            assert_eq!(unsafe { *req.phAllocations }, 7);
            UNLOCKS.fetch_add(1, Ordering::SeqCst);
            winapi::S_OK
        }
        let slot = LockedSlot {
            unlock: Some(fake_unlock),
            h_rt: 0x1234usize as HANDLE,
            h: 7,
            data: core::ptr::null_mut(),
        };
        assert_eq!(UNLOCKS.load(Ordering::SeqCst), 0);
        drop(slot);
        assert_eq!(UNLOCKS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn locked_slot_without_unlock_callback_drops_clean() {
        let slot = LockedSlot {
            unlock: None,
            h_rt: core::ptr::null_mut(),
            h: 9,
            data: core::ptr::null_mut(),
        };
        drop(slot);
    }

    #[test]
    fn locked_slot_acquire_rejects_null_device() {
        // SAFETY: null device is rejected before any dereference.
        let (hr, slot) = unsafe { LockedSlot::acquire(core::ptr::null_mut(), 5) };
        assert!(failed(hr));
        assert!(slot.is_none());
    }

    #[test]
    fn retire_drain_serializes_retire_and_purge() {
        use std::sync::mpsc;
        use std::thread;
        use std::time::Duration;

        // Holding RETIRE_DRAIN blocks a concurrent retire_pending().
        let (tx, rx) = mpsc::channel();
        let guard = drain_lock();
        let handle = thread::spawn(move || {
            // SAFETY: no device entries are queued in the test process, so
            // retire_pending only takes the drain and RETIRE locks.
            unsafe { retire_pending() };
            let _ = tx.send(());
        });
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        drop(guard);
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
        handle.join().unwrap();

        // Holding RETIRE_DRAIN also blocks purge_device(); the fake device has
        // no queued entries so it is never dereferenced.
        let (tx, rx) = mpsc::channel();
        let guard = drain_lock();
        let handle = thread::spawn(move || {
            // SAFETY: purge_device only takes the drain lock for a non-null
            // device with no queued RETIRE entries and never dereferences it.
            unsafe { purge_device(core::ptr::dangling_mut::<tr::TRITON_DEVICE>()) };
            let _ = tx.send(());
        });
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        drop(guard);
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
        handle.join().unwrap();
    }

    #[test]
    fn retire_queue_take_for_device_splits_entries() {
        let mut q = RetireQueue::new();
        assert!(q.push(0x1000, 11));
        assert!(q.push(0x2000, 22));
        assert!(q.push(0x1000, 33));
        assert!(q.push(0x3000, 44));
        let mine = q.take_for_device(0x1000);
        assert_eq!(mine, vec![(0x1000, 11), (0x1000, 33)]);
        assert_eq!(q.entries, vec![(0x2000, 22), (0x3000, 44)]);
        assert!(q.take_for_device(0x4000).is_empty());
        assert_eq!(q.entries.len(), 2);
        let all = q.take_all();
        assert_eq!(all, vec![(0x2000, 22), (0x3000, 44)]);
        assert!(q.entries.is_empty());
    }

    #[test]
    fn blt_hysteresis_decays_instead_of_resetting() {
        // QPF 10 MHz -> 50 ms = 500_000 ticks, 250 ms = 2_500_000 ticks.
        let qpf = 10_000_000i64;
        let fast = 100_000; // 10 ms
        let slow = 600_000; // 60 ms: past the 50 ms fast threshold, under idle
        let idle = 2_600_000; // 260 ms: idle reset
        // No previous present (last_qpc == 0) never counts as fast.
        assert_eq!(next_blt_fast_run(8, 0, fast, qpf, true), 0);
        // A run of 8 fast presents stays 8; one slow frame decays it to 6 with
        // hysteresis, while the legacy mode hard-resets it to 0.
        assert_eq!(next_blt_fast_run(8, 1_000_000, 1_000_000 + fast, qpf, true), 9);
        assert_eq!(next_blt_fast_run(8, 1_000_000, 1_000_000 + slow, qpf, true), 6);
        assert_eq!(next_blt_fast_run(8, 1_000_000, 1_000_000 + slow, qpf, false), 0);
        // Decay saturates at zero; an idle gap over 250 ms hard-resets.
        assert_eq!(next_blt_fast_run(1, 1_000_000, 1_000_000 + slow, qpf, true), 0);
        assert_eq!(next_blt_fast_run(8, 1_000_000, 1_000_000 + idle, qpf, true), 0);
        // Exactly 250 ms is not idle yet (only > 250 ms resets).
        assert_eq!(next_blt_fast_run(8, 1_000_000, 1_000_000 + 2_500_000, qpf, true), 6);
        // The 50 ms boundary: 49 ms is fast, 50 ms is slow.
        assert_eq!(next_blt_fast_run(2, 100_000, 100_000 + 490_000, qpf, true), 3);
        assert_eq!(next_blt_fast_run(2, 100_000, 100_000 + 500_000, qpf, true), 0);
        // No previous present: never counts as fast.
        assert_eq!(next_blt_fast_run(5, 0, 100_000, qpf, true), 0);
        // Saturated clock skew is treated as fast, capped at 1000.
        assert_eq!(next_blt_fast_run(1000, 5_000_000, 4_000_000, qpf, true), 1000);
    }

    #[test]
    fn blt_hysteresis_warmup_and_flush_gating() {
        // Warmup is 3 with hysteresis, 8 legacy.
        assert_eq!(blt_fast_warmup(true), 3);
        assert_eq!(blt_fast_warmup(false), 8);
        assert!(!blt_pipelined(2, 10, 2, true));
        assert!(blt_pipelined(2, 10, 3, true));
        assert!(!blt_pipelined(2, 10, 7, false));
        assert!(blt_pipelined(2, 10, 8, false));
        // Depth and staging ring must be primed.
        assert!(!blt_pipelined(0, 10, 100, true));
        assert!(!blt_pipelined(2, 1, 100, true));
        // Early flush runs only when pipelined under hysteresis; legacy keeps
        // the unconditional flush.
        assert!(blt_should_early_flush(true, true, true));
        assert!(!blt_should_early_flush(false, true, true));
        assert!(blt_should_early_flush(false, true, false));
        assert!(!blt_should_early_flush(true, false, true));
        // Recovery after one slow frame: pipeline stays active with
        // hysteresis (run 8 -> 6 -> 7) and would drop for legacy (8 -> 0).
        let qpf = 10_000_000i64;
        let mut run = 8u32;
        run = next_blt_fast_run(run, 1_000_000, 1_000_000 + 600_000, qpf, true);
        assert!(blt_pipelined(2, 10, run, true));
        run = next_blt_fast_run(run, 1_600_000, 1_600_000 + 10_000, qpf, true);
        assert!(blt_pipelined(2, 10, run, true));
        assert!(!blt_pipelined(2, 10, next_blt_fast_run(8, 1_000_000, 1_600_000, qpf, false), false));
    }

    #[test]
    fn retire_queue_push_caps_at_limit() {
        let mut q = RetireQueue::new();
        for i in 0..RETIRE_CAP {
            assert!(q.push(0x1000, i as tr::D3DKMT_HANDLE + 1));
        }
        assert_eq!(q.entries.len(), RETIRE_CAP);
        assert!(!q.push(0x1000, 1));
        assert_eq!(q.entries.len(), RETIRE_CAP);
    }
}
