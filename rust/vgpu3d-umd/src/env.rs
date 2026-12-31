//! `npt_env` process-global and the host-workaround policy.
//!
//! Port of `vgpu_triton_backend.c` `npt_env_init` / `npt_host_workaround_flags`
//! and the `struct npt_env npt_env` data symbol Triton's C objects read.

use vgpu3d_abi::triton::npt_env as NptEnv;

/// `struct npt_env npt_env` — zero-initialised, immutable: the C `npt_env_init`
/// is a no-op here, and Triton C only reads these fields through the
/// `NPT_PERF`/`NPT_DEBUG` macros and scalar knobs.
#[no_mangle]
pub static npt_env: NptEnv = NptEnv {
    perf: 0,
    debug: 0,
    profile_period_ms: 0,
    stutter_threshold_ms: 0,
    present_gate_trace_ms: 0,
    event_waiter_trace_ms: 0,
};

#[no_mangle]
pub extern "C" fn npt_env_init() {}

/// DXVK on Venus needs none of Neptune's per-host-backend shader rewrites.
#[no_mangle]
pub extern "C" fn npt_host_workaround_flags() -> u32 {
    0
}
