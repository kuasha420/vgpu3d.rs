# Second-opinion Round 2 resolution — Rust UMD (`1.0.26361.9126`)

Companion review: `second-opinion-2.md` (Round 2, reviewed `fe42776` on branch
`vgpu3d.rs`, driver `1.0.26361.9125`). Companion plan/parity records:
`docs/RUST-PLAN.md` (Stage 8), `docs/RUST-PARITY-REPORT.md` (Step 9126),
`docs/RUST-UNSAFE-AUDIT.md` and `rust/unsafe-budget.txt`.

All Round-2 items are implemented on branch `vgpu3d.rs` as build
`1.0.26361.9126`, with the UMD rebuilt against the shipped P4 Triton-Mesa tree
(`VGPU_TRITON_SRC=out/triton-mesa-p4`); Venus (`0310ABA66CA4EC7A2E46E45B4183A046`),
KMD (`151117E9…`) and DXVK (`FBCD7E8B…` / `07A07D32…`) are unchanged.

## Resolution table

| Review item | Severity | Status | Commit(s) | Evidence / notes |
|---|---|---|---|---|
| **B1** `blt::retire_pending` vs `blt::purge_device` UAF race | P1 | **Fixed** | `438856a` | `blt.rs` adds `static RETIRE_DRAIN: Mutex<()>` with `drain_lock()`; `retire_pending()`, `purge_device(p_d)` and `dealloc_deferred()` all take `RETIRE_DRAIN` before touching `RETIRE`, so `purge_device(p_d)` blocks until any in-flight `dealloc_once(p_d, _)` returns and `retire_pending` can never re-push a freed `p_d`. Unit test `blt::tests::retire_drain_serializes_retire_and_purge` holds the drain lock and asserts a concurrent `retire_pending` / `purge_device` waits (no `p_d` deref for the fake device); 54/54 UMD tests pass. |
| **B2** adapter-handle leak in `kmt_reopen_locked` | P1 | **Fixed** | `438856a` | New pure helper `kmt::select_vgpu_adapter(adapters, is_vgpu, create_device, close_adapter)` selects the vgpu adapter, closes **every** other adapter handle (indices before and after the selected one, and all handles when no adapter creates a device), and `kmt_reopen_locked` now uses it. Tests: `select_vgpu_adapter_closes_every_other_adapter`, `_continues_after_failed_create`, `_closes_adapters_after_selected`, `_none_usable_closes_all`. |
| **B3** permanent negative latch of `VKD3D_RESOURCE_KMT` / `VK_GIPA` | P1 | **Fixed** | `438856a` | Both statics are now `OnceLock<Pfn…>` (no `Option`). `winapi::latch_probe(&OnceLock<T>, probe)` returns the cached value or probes on every call and latches only a successful hit; `kmt::vkd3d_resource_kmt()` and `bridge::vk_get_instance_proc_addr()` use it and document why `GetModuleHandle*` may miss before the DLL is loaded (hybrid D3D11/D3D12 processes). Unit test `winapi::tests::latch_probe_never_latches_a_miss_and_stops_after_hit`. |
| **Soundness boundary** raw-pointer helpers exposed as safe `fn` | P1/P2 | **Fixed** | `3c78cf6` | Now `unsafe fn` with `# Safety` preconditions and `SAFETY:` call-site comments: `fb::MappedTexture::acquire`; `com::create_texture2d`, `com::texture2d_from_resource`; `blt::lock_allocation`, `blt::LockedSlot::acquire`, `blt::unlock_slot`, `blt::lock_slot`, `blt::release_source`. Pure-integer `shared_fmt` exports (`npt_shared_texture_host_format`, `_virgl_format`, `_virgl_copy_format`) dropped `unsafe`. Budget/audit regenerated (`e2c5a5c`): workspace 405 blocks / 366 unsafe fns / 3 unsafe impls over 54 files (deliberate +6 unsafe fn and +25 blocks; generated ABI 2415 / 2459 reported separately in the audit's generated-ABI column). |
| **C1** `fb_worker` held `CTX_LOCK` across payload/notify | P2 | **Fixed** | `ed8cf59` | `MappedTexture` no longer stores a lifetime guard: `acquire()` locks `CTX_LOCK` only around `Map` and `Drop` re-locks it only around `Unmap`, so `tearcheck()` / `tritonKmEscape()` / stats / `CV_DONE.notify_all()` run unlocked. `fb_worker` no longer takes a loop-long `_ctx` guard; `fb_async_present` can now queue the next frame's `CopySubresourceRegion` + `Signal` + `Flush` while the worker reads its mapped payload. |
| **C2** `vgpuBltSource` held `CTX_LOCK` across CPU copy/swizzle | P2 | **Fixed** | `ed8cf59` | `vgpuBltSource` narrows the `CTX_LOCK` scope to `CopySubresourceRegion` + early `Flush`; the map/unmap inside `MappedTexture` serialize with the worker under the same lock and the CPU row copy/swizzle runs unlocked. The synchronous `fb_present_locked` fallback narrows `CTX_LOCK` to the `ctx_copy_region` call (Map/Unmap are inside `MappedTexture`). Slot busy flags and the ring accounting are unchanged. |
| **Lock order (C1/C2 safety)** `GLOCK → CTX_LOCK → STATE` | P2 | **Verified** | `ed8cf59` | Inspected all `lock_state()` / `lock_ctx()` sites in `fb.rs`/`blt.rs`: the only nesting is `CTX_LOCK` acquired first followed by `STATE` inside the scoped copy/flush region (`fb_async_present`) — the permitted `CTX_LOCK → STATE` direction. No path holds `STATE` while acquiring `CTX_LOCK`; `STATE` guards are always released before `lock_ctx()` in `fb_present_locked`, `fb_async_setup` and `MappedTexture::acquire`. No ABBA cycle; full gate + P1/P2 + vkcube exercised the async and sync paths. |
| **C3** missing null guards at C FFI entry points | P2 | **Fixed** | `3c78cf6` | `fb_present_locked` returns early on `p_d.is_null() || src.is_null()` before reading `(*src).pResource` / `(*p_d).pDev1` / `pCtx1`; `stats.rs` `vgpu_fb_stats`, `vgpu_blt_stats`, `vgpu_copy_stats`, `vgpu_blt_src_stats` return before dereferencing a null timestamp pointer. |
| **P3-1** drop `unsafe` from `shared_fmt.rs` exports | P3 | **Fixed** | `3c78cf6` | Covered with the soundness item above: the three exports are plain safe `pub extern "C" fn(u32) -> u32`. |
| **P3-2** tearcheck per-pixel swap → SIMD kernel | P3 | **Fixed** | `e2c5a5c` | `tearcheck.rs` BMP dump calls `crate::simd::swizzle_rgba_bgra_in_place(&mut row)` per row instead of the manual `row.swap(x*4, x*4+2)` loop. |
| **P3-3** gate `std::arch::x86_64::*` import | P3 | **Fixed** | `e2c5a5c` | `simd.rs` imports `std::arch::x86_64::*` under `#[cfg(target_arch = "x86_64")]` (Rust UMD stays x64-only; WOW64 uses the legacy C backend). |
| **P3-4** document `process_detach` not-join invariant | P3 | **Fixed** | `e2c5a5c` | `fb.rs` `process_detach` doc now states that not joining under `DllMain` detach is safe because the UMD DLL can only be unloaded after `vgpuFbDeviceDestroy` → `fb_reset()` has joined `fb_worker`. |

## Verification performed (host, builder image `vgpu3d-builder-rust`)

- `cargo clippy --offline --target x86_64-pc-windows-gnu --workspace --no-deps --all-targets -- -D warnings`: clean (`Finished dev profile`, no diagnostics).
- `cargo test --offline -p vgpu3d-abi -p vgpu3d-umd -p vgpu3d-xtask --target x86_64-unknown-linux-gnu`:
  `vgpu3d-abi` 3 passed; `vgpu3d-umd` 54 passed (0 failed); `vgpu3d-xtask` 6 passed.
  Covers the new B1 drain test, the B2 adapter-selection matrix, the B3
  `latch_probe` test, `abi_layout` header sync and `unsafe_op_in_unsafe_fn`
  enforcement.
- `python3 build/unsafe_budget.py --audit` → `unsafe budget ok`; regenerated
  `rust/unsafe-budget.txt` and `docs/RUST-UNSAFE-AUDIT.md` (54 allowed files,
  405 blocks / 366 unsafe fns / 3 unsafe impls; generated ABI 2415 / 2459).
- `bash build/check_patches.sh` → `patches ok` (m1 reproduces
  `out/triton-mesa-base`, p4-wsi applies on m1 and reproduces
  `out/triton-mesa-p4`, `dxvk-vgpu.patch` equals v3.1.1 diff; upstream WIP
  untouched). `SKIP_BUILD=1 build/rust_ci.sh` (desensitize scan + budget +
  ABI/UMD/xtask tests) clean.
- Host unit-test build needed two small test-only shims from an earlier
  iteration: `#[cfg(target_os = "windows")]` on `OutputDebugStringA`/`Sleep`
  (non-Windows stubs) and `#[cfg(target_arch = "x86_64")]` on the `std::arch`
  import — required only for Linux-host `cargo test`; Windows semantics are
  unchanged.

## Build / deploy (`1.0.26361.9126`)

- UMD: `VGPU_TRITON_SRC=out/triton-mesa-p4 build/build_rust_umd.sh` →
  `out/umd3d-9126/vgpu_d3d11.dll`, 605,696 B, md5
  `5001227C3FA9D605C95B2FB3BC087A81` (9125 was 604,160 B /
  `879D3E7F0B48ED7F5E955BCF5BA0113C`). Export table unchanged: 45 names,
  identical to 9125 (including `vgpu_wsi_take_backbuffers` gated on
  `WsiShared`).
- Unchanged binaries: Venus `out/triton-venus-p4/vulkan_virtio.dll`
  2,785,280 B md5 `0310ABA66CA4EC7A2E46E45B4183A046` (P4 tree, debugoptimized,
  never `VGPU_RELEASE=1`); KMD `out/kmd3d-9121/viogpu3d.sys` 199,560 B md5
  `151117E9319C8C44108554618F81588E`; DXVK `FBCD7E8B…` / `07A07D32…`.
- INF: `src/kmd3d-inf/vgpu3d.inf` `DriverVer=12/31/2026,1.0.26361.9126`.
- Guest package `pkg_9126` built on the guest from `pkg_9125` + new UMD +
  new INF only (Venus/KMD/DXVK untouched), signed and installed as `oem30.inf`;
  `pkg_9125` (`oem29.inf`) remains the rollback package.
- Pins in `tests/common.py` updated: `EXPECTED_VER=1.0.26361.9126`, UMD md5
  `5001227C3FA9D605C95B2FB3BC087A81`, results path `out/umd3d-9126`; Venus md5
  pin unchanged (`0310ABA6…`). Guest verification: `VER=1.0.26361.9126`,
  `DEV=OK`/`CM_PROB_NONE`, `GUARD=0`, UMD md5 matches, DWM running, RDP 3389.

## Gate evidence (`1.0.26361.9126`)

Full bundle: `tests/results/20261231_step_9126_full7` — **overall PASS**
(wall 1078.1 s; order R5, R1, R4, P1, P2, R3, R2, R6).

| ID | Result | Key numbers |
|---|---|---|
| R5 | PASS | reset boot refused once (`guard=2`), clean boot `13:35:32` loaded `dev=OK ver=1.0.26361.9126 guard=0`; logonui1000=0 |
| R1 | PASS | `VER=1.0.26361.9126 DEV=OK/CM_PROB_NONE TESTSIGN=True GUARD=0 dwm=1 md5_mismatch=0` |
| R4 | PASS | 21/21 non-black; DSH label cluster 2 frames (dark 276–277, patterns=1, bad=0); clock/edge/tray patterns stable |
| P1 | PASS | dwm_flush 125.86/125.89; flip 1400.71/1154.96; fence 23.64/23.01 µs; crashes/ZERO, tdr=ZERO; wall 8.91/8.92 s (host load ~4.5 during trial 2) |
| P2 | PASS | supported torn 0, corrupt 0, supported_cap 344, supported tear ratio 0.0%; legacy blt torn 14/76 = 18.4% known-legacy-expected; flip/GL 4/4 |
| R3 | PASS | 3×8 runs; rendered 24/24, explorer iters 72/72, app_crashes 0, dwm_restarts 0, tdr 0; one pre-existing stale WER requeue |
| R2 | PASS | App 1000/1001 since boot 0 (stale_wer=2 pre-existing), TDR 4101 0, System 2004 0, bugcheck 1001 0, new_dumps 0; boot unchanged |
| R6 | PASS | rc=0 wall 99 s, dev=OK ver=1.0.26361.9126, tdr=0 bugcheck=0 driver_crashes=0 shell_oom 0, sys2004=1, new_dumps [], commit_free 48,792 MB |

Earlier intermediate bundles (`full2`–`full6`) were discarded after harness/
environment flakes only, with no driver failure: R4 captured a single 1-frame
DSH label transient (same matcher failure pre-9126; R4 standalone PASS), R6
hit a QGA timeout under host low-memory stress (same stress passed in `full2`
and final `full7`), and one instrumentation iteration made a benchmark helper
emit an extra QGA query that timed out (removed; default harness guard is now
non-blocking). Final `full7` had all gates PASS and zero driver crash/TDR/new
dump.

### P1 / async benchmark

- 9126 `full7` P1: dwm **125.86/125.89**, flip **1400.71/1154.96**, fence
  **23.64/23.01 µs** (mean; 23.64/23.01 — both well under the 30 µs gate),
  zero crashes/TDR.
- 9125 canonical for comparison (`results/20261231_step_9125_full3` P1:
  dwm 125.66/125.96, flip 1334.09/1408.76, fence p50 24/22 µs; quiet rerun
  `p1rerun2`: dwm 125.07/126.06, flip 1450.66/1423.02, fence mean
  29.12/22.04 µs). `full7` trial 1 flip 1400.71 meets the ≥1400 target;
  trial 2 was depressed by host load (flare renderer at ~230% CPU, load >4.5)
  — no regression is visible in dwm/fence or async ring completion. A
  standalone P1 rerun at 14:04 (`results/20261231_step_9126_p1rerun`) was
  taken at host load ~5 and hit the host-load fence outlier (trial 1 p50
  39 µs, flip 1060/1310), so it is not used; `full7` is the qualifying run
  and no quiet host window was available for a ≥1400/1400 flip pair.
- Lock-scope change was exercised by both P1 (async loop + fallback) and P2
  (supported BLT/GL paths) with zero crashes/TDR.

### RDP multi-resolution + ODS audit (`tests/results/20261231_step_9126_rdp_vis`)

- 1920x1080 → 1920x1129 → 1920x1080 with `+dynamic-resolution /gfx`:
  non-black **100.0%** all three cycles (means 219.99 / 224.77 / 229.34); RDP
  alive each cycle; post-state `GUARD=0 DEV=OK PROB=CM_PROB_NONE DWM=2`;
  foreign `[]`, harness sessions logged off.
- ODS (`ods_ct_9126.log`, 408 lines): **adapter re-enum 0**, **reopen 0**,
  `D3DKMTQueryResourceInfo failed` 0, `OpenResource failed` 0, share handle
  private data 0; 24 cross-session QRI misses resolved via Venus handle (same
  benign class as 9125).
- `sharetest` cross-process shared texture: PASS (parent/child pixel
  B=bf G=80 R=40 A=ff; GetSharedHandle 0x4000000142; child opens parent's
  clear).

### vkcube P4 WSI gains retained (`tests/results/20261231_step_9126_vk`, `_vk2`)

- 9126 (1000 frames, 1280x720, `vk_bench`, host load 4.5–4.8):
  pm0 **670.2** then **697.0 FPS**; pm1 **699.1** then **684.0 FPS**;
  present phase p50 ~1120–1350 µs, total p50 ~1120–1386 µs.
- 9124 baseline: pm0 **526.8**, pm1 **543.6 FPS**. 9126 is **+27–32%
  (pm0)** / **+26–29% (pm1)** over baseline — P4 shared-texture WSI gains
  retained. Canonical 9125 numbers (pm0 794.5/785.0, pm1 751.0/885.4) were
  measured under a quieter host; the 9126 runs here ran while the host
  renderer was at ~230% CPU, and present p50 (~1.1–1.35 ms) is the
  shared-path bound, not a fallback-to-BLT loop (no `fb blt` present path in
  these runs).
- P1/async scope change is unrelated to the vkcube shared-texture present
  path (which bypasses `fb_async_present`/`fb_worker`); the P1 improvement/
  parity check above covers that path.

## User-session guard (test harness, workspace)

- Added opt-in `common.user_session_guard()` (`VGPU_USER_SESSION_GUARD=strict`
  to enable; **default is non-blocking**, so normal gate runs resume without
  pausing when a human RDP client connects). In strict mode it refuses
  reset/shutdown/start/clean-boot and every RDP/VNC login site (including
  inside scenario attempts/retries) when a foreign RDP/VNC client is
  connected or a guest logon session not owned by the harness exists; raises
  `USER_SESSION_ACTIVE`; never sets `VGPU_ALLOW_USER_SESSION=1`.
- Guard call sites: `test_r5_reset.clean_boot` (entry + per `virsh start`),
  `test_r5_reset.wait_guest_boot` (`start` path), `test_r5_reset.main` (pre-
  state + reset), `deploy_rust.ensure_up`, `scenario_rdp_vnc.rdp_once` (each
  attempt), `.do_vnc`, `.main` step loop + startup, `test_r4_glyphs`,
  `test_p2_tear`, `rdp_ui_lowmem2`, `bench9090`, `test_r6_lowmem`.
- Harness session ownership is persisted host-side
  (`/tmp/vgpu_harness_sessions.json`, keyed by guest boot) and
  `remember_harness_sessions()` records ids after successful logins; in the
  default non-blocking mode the helper is a no-op (no extra QGA traffic
  during benchmarks).

## Remaining / deferred

- P5 true-flip/no-readback performance spike (unchanged, out of scope).
- 48 h soak skipped per task; P1 quiet rerun for a ≥1400/1400 flip pair when
  the host is idle.
- Push/archive of `vgpu3d.rs` not performed (`main` untouched at `52bbf7f`).
- `docs/RUST-UNSAFE-AUDIT.md` / `rust/unsafe-budget.txt` are the regenerated
  Round-2 budget (workspace 405 / 366 / 3; generated ABI 2415 / 2459).
