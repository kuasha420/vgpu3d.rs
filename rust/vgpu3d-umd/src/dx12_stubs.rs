//! In-process answers for the pieces of Triton's D3D12 DDI layer that the
//! upstream Neptune build gets from its wire protocol (host rings, the host's
//! root-signature serializer, the kernel gate token) — see
//! `vgpu_d3d12_backend.c`.
//!
//! Port of `npt_com_object_ring_seqno`, `npt_ring_order_after_ring`,
//! `npt_d3d12_ecl_gate_arm`, `npt_d3d12_host_takes_row_major_texture` and
//! `npt_D3D12SerializeVersionedRootSignature`.

use core::ffi::c_void;
use std::sync::OnceLock;

use crate::tr_log;
use crate::winapi::{self, HRESULT};

/// `D3D12_VERSIONED_ROOT_SIGNATURE_DESC` / `ID3DBlob`: opaque pointers at the
/// FFI boundary, forwarded untouched to the runtime's serializer.
type PfnSerializeVersioned = unsafe extern "system" fn(
    *const c_void,
    *mut *mut c_void,
    *mut *mut c_void,
) -> HRESULT;

/// `L"d3d12.dll"` (same name on x64 and WOW64).
const D3D12_DLL: &[u16] = &winapi::wide(b"d3d12.dll\0");

/// Latch the runtime's serializer once per process (typed; `None` = unavailable).
static SERIALIZE: OnceLock<Option<PfnSerializeVersioned>> = OnceLock::new();

fn load_serializer() -> Option<PfnSerializeVersioned> {
    // SAFETY: loads d3d12.dll (already loaded in a D3D12 process) and resolves
    // the named runtime export; get_proc_typed rejects a null module handle.
    unsafe {
        let mut d3d12 = winapi::GetModuleHandleW(D3D12_DLL.as_ptr());
        if d3d12.is_null() {
            d3d12 = winapi::LoadLibraryW(D3D12_DLL.as_ptr());
        }
        winapi::get_proc_typed(d3d12, c"D3D12SerializeVersionedRootSignature")
    }
}

/// No wire rings in-process: vkd3d-proton orders its own queues, so the
/// tile-mapping edges Triton keeps across rings have nothing to name.
#[no_mangle]
pub unsafe extern "C" fn npt_com_object_ring_seqno(
    _self_: *mut c_void,
    out_seqno: *mut u32,
) -> *mut c_void {
    if !out_seqno.is_null() {
        // SAFETY: caller supplied a writable seqno out-pointer.
        unsafe { *out_seqno = 0 };
    }
    core::ptr::null_mut()
}

#[no_mangle]
pub unsafe extern "C" fn npt_ring_order_after_ring(
    _ring: *mut c_void,
    _target: *const c_void,
    _seqno: u32,
) {
}

/// Kernel gate tokens are retired by the Neptune host; the in-process queue
/// gate waits on the drain fence instead (triton12QueueGate).
#[no_mangle]
pub unsafe extern "C" fn npt_d3d12_ecl_gate_arm(
    _fence_wrapper: *mut c_void,
    _value: u64,
    kmd_token_out: *mut u64,
) -> i32 {
    if !kmd_token_out.is_null() {
        // SAFETY: caller supplied a writable token out-pointer.
        unsafe { *kmd_token_out = 0 };
    }
    0
}

/// vkd3d-proton creates row-major (linear) textures only as buffers.
#[no_mangle]
pub unsafe extern "C" fn npt_d3d12_host_takes_row_major_texture(
    _device_wrapper: *mut c_void,
) -> i32 {
    0
}

/// The runtime's own serializer: this UMD always runs inside a process that
/// loaded d3d12.dll.
#[no_mangle]
pub unsafe extern "system" fn npt_D3D12SerializeVersionedRootSignature(
    root_signature: *const c_void,
    blob: *mut *mut c_void,
    error_blob: *mut *mut c_void,
) -> HRESULT {
    let Some(serialize) = *SERIALIZE.get_or_init(load_serializer) else {
        tr_log!("vgpu: D3D12SerializeVersionedRootSignature unavailable");
        return winapi::E_NOTIMPL;
    };
    // SAFETY: serialize is the resolved D3D12SerializeVersionedRootSignature
    // entry point and the caller's descriptor/blob out-pointers are forwarded.
    unsafe { serialize(root_signature, blob, error_blob) }
}
