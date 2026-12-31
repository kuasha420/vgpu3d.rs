# Second-opinion review resolution

Companion docs: `docs/second-opinion` findings (`second-opinion.md`, 2026-12-30)
and the staged plan `rust-idiomatic-plan.md`. This table maps every item in the
review to its resolution on branch `vgpu3d.rs`.

Stage 1 (soundness floor & compiler guardrails) is complete as build
`1.0.26361.9120`; Stage 2 (safe OS, COM & config primitives) is complete as
build `1.0.26361.9121`; Stage 3 (typed D3DKMT, shared bridge & device factories)
is complete as build `1.0.26361.9122`; Stage 4 (Present state machines, RAII,
safe SIMD slices and stats cleanup) is complete as build `1.0.26361.9123`;
Stage 5 (ABI hygiene, build hardening, lint enforcement and the WOW64 decision)
is complete as build `1.0.26361.9124`, and the Stage 6 final regression matrix
is complete on that build (full bundle overall PASS). The follow-on P4
shared-texture WSI qualification (Stage 7 below) is complete and shipped as
build `1.0.26361.9125` (full bundle overall PASS). Verification and the
deferred-items table are at the end of this file. Remaining work outside this
plan: the parked P4 WSI dirty working tree in `upstream/triton/mesa` (still
untouched; the shipped 9125 tree is the separate private `out/triton-mesa-p4`),
a true-flip performance spike (P5), pushing/archiving the branch, and a
deferred 48 h soak.

## Stage 1 commits

| Commit | Scope |
|---|---|
| `0510867` | P0 fixes: `RETIRE` UAF purge on device destroy, `CTX_LOCK` on the fb synchronous fallback, `staging::CAN` `OnceLock` probe race; unit tests for `RetireQueue::take_for_device` / push cap, host-linear predicate and `OnceLock` blocking |
| `860137c` | P0: all 49 `static mut` globals replaced with `OnceLock` / `AtomicPtr` / `Mutex`; `#![allow(static_mut_refs)]` removed from `lib.rs` |
| `8f7d9a8` | P1: zero-allocation stack `tr_log!` (`StackBuf<512>`, truncate 510, `\n\0`, `OutputDebugStringA`) and stack `reg_dword` / `getenv_a`; `DllMain` is heap-free under the loader lock; unit tests for stack formatting and C-string bounds |
| `0383f3d` | P1: `#![deny(unsafe_op_in_unsafe_fn)]`, narrow `unsafe {}` blocks with `SAFETY` invariants around FFI/raw-pointer operations, internal `unsafe fn` demoted to safe `fn` where there is no pointer precondition; `rust/unsafe-budget.txt` and `docs/RUST-UNSAFE-AUDIT.md` regenerated |

## Stage 2 commits

| Commit | Scope |
|---|---|
| `46dbf36` | `umd: Hr/NtStatus error types`: `src/error.rs` transparent `Hr(i32)` (OK/S_OK/S_FALSE/E_* constants, `check -> Result<(), Hr>`, `from_win32`) and `NtStatus`; used in the DXVK create-device retry path and unit-tested |
| `5c15503` | `umd: RAII handles and stack buffers`: `src/os.rs` `OwnedHandle` (Drop -> `CloseHandle`), `WaitableTimer` with `wait_us`, `ThreadHandle` with `join`, stack `reg_dword`/`reg_dword_opt`/`reg_sz<const N>`/`getenv_a<const N>` returning `FixedStr<N>` (zero `Vec` allocations); `winapi::reg_dword` delegates to `os::reg_dword`, unused `winapi::getenv_a` removed |
| `bfaaf02` | `umd: VgpuConfig single config loader`: `src/config.rs` `OnceLock<VgpuConfig>` for Scanout, BltPipeline, BltEarlyFlush, BltPersistentMap, BltAvx2, FbAsync, LinearBackbuffer, TearCheck, `VGPU_STATS_EVERY` (same names/defaults/clamps/log lines); scanout/stats/simd/tearcheck/blt migrated; tearcheck BMP dump uses `OwnedHandle` |
| `d2bccda` | `umd: ComPtr and unified COM vtables`: `src/com.rs` single `UnknownVtbl`/`ComVtbl`, reconciled `InteropDeviceVtbl`, `InteropSurfaceVtbl`, `DeviceFactoryVtbl`, `ComInterface` trait with interface markers, RAII `ComPtr<T>` (`from_raw`, `query_interface`, `into_raw`, Drop -> Release); bridge/staging/kmt/fb/device12 migrated; fb uses `ThreadHandle`/`WaitableTimer`/config |
| `33ada10` | `build: regen unsafe budget and audit for Stage 2`: `rust/unsafe-budget.txt` + `docs/RUST-UNSAFE-AUDIT.md` |

## Stage 3 commits

| Commit | Scope |
|---|---|
| `d5adbfc` | `umd: typed D3DKMT handles, cached procs, TransientResource RAII`: `AdapterHandle`/`DeviceHandle`/`ResourceHandle`/`AllocHandle` u32 newtypes; D3DKMT entry points loaded once into `OnceLock<KmtProcs>` (no `GetProcAddress` in `kmt_reopen_locked`); `TransientResource<'a>` guard whose `Drop` unconditionally calls `D3DKMTDestroyAllocation` (fixes `o.hResource` leak on early return); cross-session lookup order QRI on existing device → Venus export table → `VIOGPU_RES_RESOLVE_SHARED` escape → reopen only when escape fails or status is device-lost, at most once per cooldown; `winapi::wide`/`pfn_from_addr`/`get_proc_typed`, `NtStatus::is_device_lost`; unit tests for handle newtypes, drop logic and device-lost classification |
| `66b71b3` | `umd: ComPtr/Hr bridge, null-checked shims, cached Vulkan proc lookup`: `linear_layout`, `tritonSharedBridgeExportBlob`, `tritonSharedBridgeOpenRes` rewritten on `ComPtr<T>` + `Hr`/`?`; every FFI pointer parameter null-checked at the shim boundary, `inst`/`vkdev` null-checked before Vulkan dispatch; `vkGetInstanceProcAddr` resolved once into `OnceLock` and shared with `staging.rs` |
| `0116b1a` | `umd: ComPtr D3D12 factory, typed proc latches, gate 32-bit DLL names`: `device12.rs` returns `E_FAIL` when the `create_device` slot is `None` instead of `S_OK`; `IDXGIFactory1`/`IDXGIAdapter`/`ID3D12DeviceFactory` owned via `ComPtr`; typed `OnceLock<Option<Pfn>>` in `device.rs`, `device12.rs`, `dx12_stubs.rs` (no `transmute::<usize, Pfn>`); `#[cfg(target_pointer_width)]` sibling DLL names (x64 `dxvk_d3d11.dll`/`vkd3d_d3d12core.dll`/`dxvk_dxgi.dll`, 32-bit `dxvk32_*`/`vkd3d32_*`) with the x64-only Rust UMD / WOW64 C-backend split documented in `device.rs` |
| `fe66630` | `umd: unaligned pixel reads, tearcheck geometry guards, host-memory latch`: `read_unaligned`/`write_unaligned` in `blt.rs`/`fb.rs` probes and `simd.rs` swizzle scalar/SIMD tails; `tearcheck` `dump_geometry_ok` (null pointer, `w <= 0 || h <= 0`, zero pitch or pitch < `w*4`) plus `checked_mul` BMP size and sampling offsets; `gpu_memory_uncached` `AtomicU8` tri-state latch (unknown/cached/uncached) that never caches an unset `VGPU_HOST_MEMORY` as cached; unit tests |
| `2564f75` | `umd: DllMain detach worker stop, per-object rebuild deps, clippy hygiene`: `DllMain(DLL_PROCESS_DETACH)` → `fb::process_detach` (atomic flag + `try_lock` + condvar notify; worker waits with a 100 ms timeout so a lost wakeup still exits; no blocking or join under the loader lock); `build.rs` emits `rerun-if-changed` per linked `.o`; `KmtProcs::default` for tests, `TransientResource` crate-private, `?` path lookup in `device.rs` |

## Stage 4 commits

| Commit | Scope |
|---|---|
| `18481a5` | `umd: safe-slice SIMD kernels`: `simd.rs` replaces the raw pointer-arithmetic API with safe `&[u8]`/`&mut [u8]` row kernels (`swizzle_rows`, `swizzle_rows_in_place`, `copy_rows`, `rows_fit`, `read_pixel`) with per-row strides; unaligned loads/stores and safe copies; AVX2/SSE4.1/SSSE3 dispatch and runtime feature detect kept; C shim wrappers in `lib.rs` keep pointer-shaped exports; unit tests cover all alignments, odd strides, zero-width and in-place aliasing |
| `f0c74e7` | `umd: blt LockedSlot RAII, pixel-format lookup and safe copies`: `LockedSlot` guard maps/unmaps once (Drop calls `pfnUnlockCb` exactly once); `release_source`/`vgpuBltSourceRelease`/`vgpuBltSource` cleanups; `PixelFormat` classify/support/swizzle per resource; checked remaining-length slice arithmetic; `RetireQueue` capacity and purge-device semantics kept; AVX2 path and pipeline gating retained |
| `a43d578` | `umd: fb PresenterMode state machine, MappedTexture RAII and COM texture helpers`: `PresenterMode { Unknown, RdpBlt, RdpGetFrameBuffer, NormalFlip }` derived once via `base_mode()` `OnceLock` latch; owned `FbState` (`ComPtr` textures + worker `ThreadHandle`); `MappedTexture<'a>` acquire/unmap-on-drop; `PresentRegion` top-down bbox/full-subrect clipping; `fb_async_setup` via `ComPtr<D3d11Device5>` QI + `CreateFence`; `com::create_texture2d`/`texture2d_from_resource`/`texture2d_desc`; orientation helper unit-tested with synthetic buffers |
| `edfa06c` | `umd: stats single Mutex<Stats>`: replaces the 25 statics with one `Mutex<Stats>` (zero hot-path allocation, no lock held across D3DKMT/Vulkan calls) plus `OnceLock` QPF latch; dead-code suppressions removed where they hid real issues |
| `f5d0d70` | `umd: exercise RAII handle fields on non-windows test builds`: `os.rs` dead-code suppression removed; handle tests run on host builds |
| `11f4cd5` | `release: 1.0.26361.9123`: `DriverVer 12/30/2026,1.0.26361.9123` in `src/kmd3d-inf/vgpu3d.inf` |
| `a75eafd` | `com: fix ID3D11Texture2D IID and pin D3D11 interface GUIDs`: corrected `D3d11Texture2D::IID` to `6f15aaf2-d208-4e89-9ab4-489535d34f9c` (the earlier 9123 build had a wrong GUID so every presenter surface QI failed, `vgpuBltSource` returned 0, and P2 reported corrupt=135 / supported_cap collapsed); unit test pins Texture2D/Device5/Fence GUIDs |

## Stage 5 commits

| Commit | Scope |
|---|---|
| `88d349b` | `abi: dedupe viogpum/wddm_hw, header drift test, patch check script`: single generated `wddm_hw.rs` bound from `wddm_hw.h`; `viogpum` is a re-export alias for the same module and `viogpum.rs` is deleted; `build/bindgen_abi.sh` binds both headers into a temp dir, diffs the outputs and fails on drift instead of writing two copies; `tests/abi_layout.rs` normalizes and compares `viogpum.h` against `wddm_hw.h` (`kmd_and_mesa_headers_are_in_sync`); `build/check_patches.sh` verifies both external-tree patches apply cleanly and match the UMD baseline / dxvk tree diff |
| `f8ff099` | `umd: enable unwrap/indexing/undocumented-unsafe clippy lints, fix all`: crate-level `warn(clippy::undocumented_unsafe_blocks, unwrap_used, expect_used, indexing_slicing)` in `lib.rs` (tests allowed via `cfg_attr(test, allow(...))`); FFI-path dynamic indexing replaced with `get`/`get_mut`, `SAFETY:` comments placed directly above their `unsafe` blocks, fixed-array loops unrolled with constant indices, `sibling_wide_path` bounds-check before the `MAX_PATH` NUL write, `kmt.rs` open-allocation loop rejects `NumAllocations > 4`; behaviour unchanged; clippy clean incl. `--all-targets` |
| `df2cb00` | docs: Stage 5 WOW64 decision, budget/audit regen, plan and resolution status: `rust/unsafe-budget.txt`, `docs/RUST-UNSAFE-AUDIT.md` (scope/WOW64 overview), `docs/RUST-PLAN.md`, `docs/RUST-REVIEW-RESOLUTION.md`, `build/unsafe_budget.py` generated-file list |
| `48b4a96` | `release: 1.0.26361.9124`: `DriverVer=12/31/2026,1.0.26361.9124` in `src/kmd3d-inf/vgpu3d.inf`; UMD rebuilt via `VGPU_TRITON_SRC=out/triton-mesa-base` to `out/umd3d-9124/` (44 exports identical to 9123) |
| `d010157` | `xtask: resolve repo root so all wrappers work from rust/ cwd`: `repo_root()`/`cargo()` in `vgpu3d-xtask/src/main.rs`; `abi`, `test-umd`, `test`, `clippy` wrappers; test `repo_root_contains_build_scripts` (xtask 6/6) |

## Stage 2 added primitive status (rust-idiomatic-plan.md §2)

| Plan item | Status | Resolution |
|---|---|---|
| §2.1 `src/error.rs` typed `Hr` + `NtStatus` | **Done** — `46dbf36` | `Hr::check`/`is_ok`/`is_err`, constants, `from_win32`, `Display`; `NtStatus` used for every D3DKMT status in `kmt.rs`; `Hr::check` used in `bridge.rs`, `staging.rs`, `device.rs`, `device12.rs` (full `?` adoption stays Stage 3–4) |
| §2.2 `src/os.rs` RAII handles + stack registry/env | **Done** — `5c15503`, `bfaaf02` | `OwnedHandle` replaces manual `CloseHandle` in `tearcheck.rs`; `ThreadHandle::join` + `WaitableTimer::wait_us` replace raw `WaitForSingleObject`/`CloseHandle`/timer setup in `fb.rs`; `reg_dword`/`reg_sz`/`getenv_a<const N>` stack-only, used by `config.rs` |
| §2.3 `src/com.rs` unified vtables + RAII `ComPtr<T>` | **Done (primitives + clean migrations)** — `d2bccda` | One definition each of `UnknownVtbl`/`ComVtbl`, `InteropDeviceVtbl` (bridge `Option<fn>` shape now used by both bridge and staging), `InteropSurfaceVtbl`, `DeviceFactoryVtbl`; `ComInterface` + `ComPtr<T>`; ownership in bridge (`IDXGIResource`, `IDXGIVkInteropSurface/Device1`), staging (interop probe), kmt (`ID3D12Resource`), fb (device5 QI, texture/fence release), device12 (DXGI factory/adapter, D3D12 device factory) — early returns drop instead of leaking. Deeper factory/`?` rewrites stay Stage 3 |
| §2.4 `src/config.rs` single `VgpuConfig` | **Done** — `bfaaf02` | One `OnceLock<VgpuConfig>`, same 9 knobs/env names/defaults, clamps preserved (`BltPipeline` 0..=2, `VGPU_STATS_EVERY` >1 else 600), active overrides logged once in `load()`; scattered per-module `OnceLock`/registry/env reads removed |
| §2.5 unit tests + lint/unsafe budget | **Done** — all Stage 2 commits | Host tests: `StackBuf` 2, `Hr`/`NtStatus` 4, `OwnedHandle`/`FixedStr` 2, `VgpuConfig` 5, fake-COM `ComPtr` drop/into_raw/query_interface 4 (umd 29/29 total); clippy `--workspace --no-deps -D warnings` clean; `#![deny(unsafe_op_in_unsafe_fn)]` kept; UMD budget 371 blocks / 118 unsafe fns / 3 unsafe impls (vs 375 / 124 / 0 after Stage 1), workspace 444 / 365 / 3 |

## Review item status

| Review item (second-opinion) | Priority | Status | Resolution / owner |
|---|---|---|---|
| §1.1 `TRITON_DEVICE` UAF in `blt::RETIRE` | P0 | **Fixed** — `0510867` | `RetireQueue` encapsulates the list; `blt::purge_device(p_d)` is called from `vgpuFbDeviceDestroy` before `DestroyDevice` returns, retries each matching dealloc a bounded 3 attempts, then unconditionally drops all `p_d` entries (leak instead of UAF); unit tests `retire_queue_take_for_device_splits_entries`, `retire_queue_push_caps_at_limit` |
| §1.2 unlocked `ID3D11DeviceContext1` async fallback in `fb.rs` | P0 | **Fixed** — `0510867` | `let _ctx = lock_ctx()` now covers `ctx_copy_region` / `ctx_map` / `ctx_unmap` on the synchronous fallback after an async timeout, serializing it against the still-running `fb_worker` |
| §1.3 unsynchronized `static mut`s (logic race + UB) + `static_mut_refs` allow | P0 | **Fixed** — `0510867`, `860137c` | All 49 declarations replaced: `winapi::SELF_MODULE` → `AtomicPtr`; one-shot config/QPF/env caches → `OnceLock` (including `staging::CAN` so concurrent callers block on the probe instead of reading an interim `0`); stats/tearcheck accumulators → `Mutex<...>`; `env::npt_env` → immutable `static` (Triton C only reads it); `#![allow(static_mut_refs)]` deleted |
| §1.4 unaligned `*const u32` / `*mut u32` row casts | Medium | **Fixed** — `fe66630` | `read_unaligned`/`write_unaligned` in `blt.rs`/`fb.rs` centre/corner probes and `simd.rs` swizzle scalar + SSE3 tails; swizzle kernels accept any row alignment |
| §2.1 `S_OK` with NULL device in `device12.rs` | P2 | **Fixed** — `0116b1a` | Device-factory rewrite sets `E_FAIL` when the `create_device` vtable slot is `None` |
| §2.2 `o.hResource` leak on early return in `kmt.rs` | P2 | **Fixed** — `d5adbfc` | `TransientResource<'a>` RAII guard around `D3DKMTOpenResource`; `Drop` unconditionally calls `D3DKMTDestroyAllocation` (unit-tested) |
| §2.3 missing null checks before Vulkan dispatch in `bridge.rs` | P2 | **Fixed** — `66b71b3`, `0116b1a` | All FFI pointer parameters null-checked at the shim boundary; `inst`/`vkdev` null-checked before Vulkan dispatch; D3D12 factory/interop pointer checks kept |
| §2.4 signed/unsigned overflow in `tearcheck.rs` | Medium | **Fixed (guards)** — `fe66630` | `dump_geometry_ok` rejects null/`w <= 0`/`h <= 0`/zero-pitch/pitch < `w*4`; BMP pixel and `off_bits` size plus sampling offsets use `checked_mul`; BMP writer factoring stays Stage 4/5 |
| §2.5 heap allocation under Windows loader lock in `DllMain` | P1 | **Fixed** — `8f7d9a8` | `tr_log!` formats into a stack `[u8; 512]` via `core::fmt::Write`, truncates at 510, appends `\n\0` and calls `OutputDebugStringA`; `reg_dword` / `getenv_a` are stack-buffered too. `DllMain` now only does an atomic store, `DisableThreadLibraryCalls` and the stack log |
| §2.6 `simd::gpu_memory_uncached()` `OnceLock` latching `false` early | Medium | **Fixed** — `fe66630` | `AtomicU8` tri-state latch (unknown/cached/uncached) reads `VGPU_HOST_MEMORY` via stack `os::getenv_a`; an unset variable stays unknown and is rechecked after Venus publishes it |
| §2.7 `DLL_PROCESS_DETACH` ignored while `fb_worker` may run | Medium | **Fixed** — `2564f75` | Best-effort stop flag + `try_lock` + notify in `fb::process_detach`; worker uses a 100 ms `wait_timeout` and exits on the detach flag; no blocking or join under the loader lock |
| §3.1 adapter re-enum storm on cross-session RDP handles (`kmt.rs`) | P1 | **Fixed** — `d5adbfc`, verified on 9122 | Lookup order: QRI on existing device → `vgpu_venus_export_info` → `VIOGPU_RES_RESOLVE_SHARED` escape → `kmt_reopen_locked` only when escape fails or status is device-lost, at most once per cooldown. Guest ODS audit on 9122: 27 cross-session QRI failures all resolved via the Venus export table, 0 `adapter re-enum` / `reopen` lines |
| §3.2 uncached Vulkan function-pointer resolution per export (`bridge.rs`) | P2 | **Fixed** — `66b71b3` | `vkGetInstanceProcAddr` cached in `OnceLock` (`VK_GIPA`) and shared by the staging linear probe |
| §3.3 `tr_log!` / `reg_dword` / `getenv_a` heap allocations | P1 | **Fixed** — `8f7d9a8` | Zero-allocation stack buffers; no `format!` string or `Vec` per call |
| §4.1 `unsafe-budget.txt` blind spot inside `unsafe fn` (`edition = 2021`) | Major | **Fixed** — `0383f3d` | `#![deny(unsafe_op_in_unsafe_fn)]`; every FFI call/raw deref/union read is an explicit audited `unsafe {}` block with a `SAFETY:` invariant; internal helpers with no preconditions demoted to safe `fn`; budget and audit regenerated (UMD blocks now 375 honest blocks vs 83 before; UMD unsafe fns 124, down from 141) |
| §4.2 duplicated COM vtables + missing `ComPtr` | Major | **Fixed** — `d2bccda` (primitives) + `66b71b3`, `0116b1a` (factory/`?` rewrite) | Single `com.rs` definitions (`UnknownVtbl`/`ComVtbl`, `InteropDeviceVtbl`, `InteropSurfaceVtbl`, `DeviceFactoryVtbl`) + `ComInterface`/`ComPtr<T>`; Stage 3 landed the D3D12 factory/adapter/device-factory ownership and bridge `?`/`Hr` rewrite |
| §4.3 64-bit-only Rust UMD / WOW64 split | Architecture | **Decided — x64-only, 32-bit frozen on C** — `0116b1a`; documented Stage 5 | Rust UMD is x64-only; WOW64 `vgpu_d3d11_32.dll` stays on the legacy C backend (`build_umd_legacy.sh`). Sibling DLL names gated by `#[cfg(target_pointer_width)]` (`dxvk32_*`/`vkd3d32_*`); rationale in `docs/RUST-PLAN.md` Stage 5 and `docs/RUST-UNSAFE-AUDIT.md` overview |
| §4.4 duplicate `viogpum.rs` / `wddm_hw.rs` in `vgpu3d-abi` | Architecture | **Fixed** — `88d349b` | One generated `wddm_hw.rs` + `viogpum` re-export alias; `viogpum.rs` deleted; `bindgen_abi.sh` diffs both headers' bindgen output and fails on drift; `abi_layout.rs` compares the headers directly |
| §4.5 panic-to-abort blast radius (`.unwrap()`, indexing, overflow) | Architecture | **Fixed (lint-enforced)** — Stages 1–4 + `f8ff099` | `unsafe fn` body audit with narrow blocks; crate-level `unwrap_used` / `expect_used` / `indexing_slicing` / `undocumented_unsafe_blocks` warns in `lib.rs`; all 57 production warnings fixed (dynamic indexing → `get`/`get_mut`, `kmt.rs` `NumAllocations > 4` guard, `sibling_wide_path` `MAX_PATH` guard); clippy clean incl. `--all-targets` |
| §4.6 `build.rs` only watches `VGPU_C_OBJ_DIR` mtime | Hygiene | **Fixed** — `2564f75` | `cargo:rerun-if-changed` emitted for every linked `.o` file |

## Stage 1 verification (build 1.0.26361.9120)

- Host (in `vgpu3d-builder-rust`): `cargo clippy --offline --target x86_64-pc-windows-gnu
  --workspace --no-deps -- -D warnings` clean; `cargo test` host `vgpu3d-abi` 2/2,
  `vgpu3d-umd` 14/14, `vgpu3d-xtask` 5/5; Windows `cargo test --no-run --workspace` pass;
  `python3 build/unsafe_budget.py` ok; desensitize scan ok.
- Guest (`win11-guest`): `1.0.26361.9120`, `DEV=OK`/`CM_PROB_NONE`, `VgpuBootGuard=0`,
  UMD md5 `D19B8371FF490E590F47933F7A5AFD71`, full gate bundle
  `tests/results/20261231_step_9120_full` — see `RUST-PROGRESS.md` and
  `docs/RUST-PARITY-REPORT.md`.
- Build note: the UMD C DDI objects were compiled against the pre-P4 Triton
  baseline (HEAD + `patches/triton-mesa-vgpu-m1.patch` in a scratch path) via
  `VGPU_TRITON_SRC`; the first 9120 build picked up the parked P4 WIP
  `TRITON_RESOURCE` layout and crashed LogonUI/DWM, caught by R5 before any
  gate was recorded. The shipped DLL matches the checked-in Rust ABI.

## Stage 2 verification (build 1.0.26361.9121)

- Host (in `vgpu3d-builder-rust`): `cargo clippy --offline --target
  x86_64-pc-windows-gnu --workspace --no-deps -- -D warnings` clean; host
  `cargo test` `vgpu3d-abi` 2/2, `vgpu3d-umd` 29/29 (new `Hr`/`NtStatus` 4,
  `OwnedHandle`/`FixedStr` 2, `VgpuConfig` 5, fake-COM `ComPtr` 4), `vgpu3d-xtask`
  5/5; Windows `cargo test --no-run --workspace` pass; `python3
  build/unsafe_budget.py` ok (workspace 444 blocks / 365 unsafe fns / 3 unsafe
  impls; UMD 371 / 118 / 3); desensitize scan ok on every commit.
- Build: `build/build_rust_umd.sh` in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-base` (pre-P4 baseline, upstream tree
  untouched) -> UMD md5 `99EB7A18C261B18149B6B34B9C8F3117` (599,040 B), export
  table identical to 9120 (44 exports, same names). `out/umd3d-9121/`.
- Package/deploy: `pkg_9121` on guest cloned from `pkg_9120` + new UMD and
  `DriverVer 12/30/2026,1.0.26361.9121` INF, signed in guest, installed as
  `oem25.inf`; `VER=1.0.26361.9121`, `DEV=OK`/`CM_PROB_NONE`, `TESTSIGN=True`,
  `GUARD=0`, DWM loaded UMD md5 `99EB7A18...` (R1 md5 mismatch 0); KMD
  `151117E9319C8C44108554618F81588E`, Venus
  `B7742FBF739551F1CBB3FC4FD295FA75`, DXVK
  `FBCD7E8B48078751357F0DF4E682BEA4` / `07A07D328ACC7063C79732A6733FB1FB`
  unchanged from 9120. `tests/common.py` pins updated to 9121.
- Gate bundle `tests/results/20261231_step_9121_full` (`run_all --with-lowmem`,
  wall 1050.5 s): **overall PASS**, all 8 tests PASS — R5 refused-once
  `guard=2` then clean boot loaded `ver=1.0.26361.9121 guard=0`,
  `logonui1000=0`; R1 PASS; R4 PASS (21/21 nonblack, 11 label frames dark
  230–337 patterns=2 bad=0, 10 icon-only); P1 PASS (dwm 125.97/126.10 FPS, flip
  1418.13/1164.85 FPS, fence 23.48/28.63 µs, ZERO_CRASHES/TDR); P2 PASS (5
  modes, supported cap 338, torn 0, corrupt 0, flip/GL 4/4, legacy blt
  20/76 = 26.3% known-expected); R3 PASS (3×8, rendered 24/24, explorer 72/72,
  app_crashes 0, dwm_restarts 0, tdr 0); R2 PASS (App 1000/1001 since boot 0,
  TDR 4101 0, sys2004 0, new dumps 0); R6 PASS (rc=0 wall 74 s, dev=OK,
  tdr=0, bugcheck=0, driver_crashes=0, shell OOM events 2, new_dumps [],
  48,395 MB commit free).
- P1 parity: standalone rerun `tests/results/20261231_step_9121_p1rerun` (after
  logging off the leftover R6 RDP session so the fresh RDP session had DWM):
  dwm 126.25/125.96 FPS, flip 1402.60/1443.52 FPS, fence 23.95/25.50 µs —
  matches the 9121 bundle and the 9120 rerun (125.89/125.16, 1423.50/1466.87,
  26.28/25.57) within host run-to-run noise (bundle trial-2 flip 1164.85 was
  host contention, as on 9120; both trials above the 1400 parity floor on the
  quiet rerun).
- Guest end state: `win11-guest` on green `1.0.26361.9121` (`oem25.inf`), no
  leftover user sessions, RDP 3389 listening with no foreign clients, DWM
  healthy; rollback package `pkg_9120` / host `out/umd3d-9120/`.

## Stage 3 verification (build 1.0.26361.9122)

- Host (in `vgpu3d-builder-rust`): `cargo clippy --offline --target
  x86_64-pc-windows-gnu --workspace --no-deps -- -D warnings` clean; host
  `cargo test` `vgpu3d-abi` 2/2, `vgpu3d-umd` 35/35 (new KMT handle/drop tests,
  `NtStatus::is_device_lost`, tearcheck geometry guard, host-memory latch,
  unaligned swizzle), `vgpu3d-xtask` 5/5; Windows `cargo test --no-run
  --workspace --target x86_64-pc-windows-gnu` pass; `python3
  build/unsafe_budget.py` ok (workspace 441 blocks / 365 unsafe fns / 3 unsafe
  impls; UMD 368 / 118 / 3, down from 371 / 118 / 3); desensitize scan ok on
  every commit.
- Build: `build/build_rust_umd.sh` in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-base` (pre-P4 baseline, upstream tree
  untouched) -> UMD md5 `E7D7D543F5F9278B76B3712592308C53` (601,088 B), 44 exports
  identical to 9121 (same names). `out/umd3d-9122/`.
- Package/deploy: `pkg_9122` on guest cloned from `pkg_9121` + new UMD and
  `DriverVer 12/30/2026,1.0.26361.9122` INF, signed in guest, installed as
  `oem26.inf`; `VER=1.0.26361.9122`, `DEV=OK`/`CM_PROB_NONE`, `TESTSIGN=True`,
  `GUARD=0`, DWM loaded UMD md5 `E7D7D543...` (R1 md5 mismatch 0); KMD
  `151117E9319C8C44108554618F81588E`, Venus
  `B7742FBF739551F1CBB3FC4FD295FA75`, DXVK
  `FBCD7E8B48078751357F0DF4E682BEA4` / `07A07D328ACC7063C79732A6733FB1FB`
  unchanged from 9121. `tests/common.py` pins updated to 9122.
- Gate bundle `tests/results/20261231_step_9122_full` (`run_all --with-lowmem`,
  wall 1165.6 s): **overall PASS**, all 8 tests PASS — R5 reset boot loaded
  directly (`ver=1.0.26361.9122 guard=0`), clean boot loaded `guard=0`,
  `logonui1000=0`; R1 PASS; R4 PASS (21/21 nonblack, 12 label frames dark
  276–337, patterns=2, bad=0); P1 PASS (dwm 125.77/126.13 FPS, flip
  1326.29/945.17 FPS, fence 22.0/26.0 µs p50, ZERO_CRASHES/TDR); P2 PASS (5
  modes, supported cap 333, torn 0, corrupt 0, flip/GL 4/4, legacy blt
  16/76 = 21.1% known-expected); R3 PASS (3×8, rendered 24/24, explorer 72/72,
  app_crashes 0, dwm_restarts 0, tdr 0); R2 PASS (App 1000/1001 since boot 0,
  TDR 4101 0, sys2004 0, bugcheck 1001 0, new dumps 0); R6 PASS (rc=0 wall 74
  s, dev=OK, tdr=0, bugcheck=0, driver_crashes=0, new_dumps [],
  48,704 MB commit free).
- P1 parity: standalone quiet reruns
  `tests/results/20261231_step_9122_p1rerun` (dwm 126.15/126.36, flip
  1306.21/1439.97, fence p50 21/25 µs) and
  `tests/results/20261231_step_9122_p1rerun2` (dwm 125.55/125.96, flip
  1301.67/1338.45, fence 25/25 µs) — dwm and fence match 9121, flip is within
  the noisy host-load band (host sglang schedulers at ~160% CPU during the
  reruns; 9121 saw the same trial-2 dips at 1164.85). Both trials stay far
  above the 60 FPS gate and one quiet trial reaches 1439.97 FPS.
- RDP multi-resolution visual check
  (`tests/results/20261231_step_9122_rdp_vis`): 1920x1080 → 1920x1129 →
  1920x1080, xfreerdp3 `+dynamic-resolution /gfx`, screenshots 100% non-black
  on all three cycles, client alive each time.
- KMT re-enum ODS audit (same bundle, RDP dynamic-res cycles + `sharetest.exe`
  cross-process shared texture): 508 DBWIN lines captured, 27 cross-session
  `QRI(...)` failures all resolved through the Venus export table (`venus
  handle res_id=...`), **0** `adapter re-enum` / `reopen` lines, 0
  `D3DKMTQueryResourceInfo` / `D3DKMTOpenResource` failure lines; `sharetest`
  PASS (child exit 0, shared-handle open + pixel match). Historical
  `dwmct_9061/ods_ct.log` shows the old repeated `device reopen ok` lines per
  handle for comparison.
- Guest end state: `win11-guest` on green `1.0.26361.9122` (`oem26.inf`), no
  leftover user sessions, RDP 3389 listening with no foreign clients, DWM
  healthy, `GUARD=0`; rollback package `pkg_9121` / host `out/umd3d-9121/`.

## Stage 4 verification (build 1.0.26361.9123)

- Host (in `vgpu3d-builder-rust`): `cargo clippy --offline --target
  x86_64-pc-windows-gnu --workspace --no-deps -- -D warnings` clean; host
  `cargo test --offline -p vgpu3d-umd -p vgpu3d-abi -p vgpu3d-xtask`
  `vgpu3d-umd` 48/48 (new PresenterMode/PresentRegion/orientation, MappedTexture,
  LockedSlot drop, RetireQueue cap/purge, SIMD alignments/odd-stride/zero-width
  and D3D11 interface-GUID tests), `vgpu3d-xtask` 5/5; Windows target
  `cargo test --no-run --target x86_64-pc-windows-gnu -p vgpu3d-umd -p
  vgpu3d-abi -p vgpu3d-xtask` pass; `python3 build/unsafe_budget.py` ok — workspace 380
  blocks / 360 unsafe fns / 3 unsafe impls over 55 files (generated ABI 2440 /
  2471), down from 441 / 365 / 3 at Stage 3; UMD hotspots `blt.rs` 53/9/0,
  `fb.rs` 66/13/1, `simd.rs` 11/4/0; desensitize scan ok on every commit.
- Build: `build/build_rust_umd.sh` in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-base` (pre-P4 baseline, upstream tree
  untouched) -> UMD md5 `12262757E3E4CE5A3A2766554E35DB5D` (602,624 B, 44
  exports same names), `out/umd3d-9123/`.
- Package/deploy: `pkg_9123` cloned from `pkg_9122` + rebuilt UMD + INF
  `DriverVer 12/30/2026,1.0.26361.9123`, signed in guest, installed as
  `oem27.inf` (stale oem27 from the pre-IID-fix build deleted first); R1 PASS
  with `VER=1.0.26361.9123`, `DEV=OK`/`CM_PROB_NONE`, `TESTSIGN=True`,
  `GUARD=0`, DWM loaded md5 `12262757...`, md5_mismatch=0. KMD/Venus/DXVK md5s
  unchanged from 9122 (`151117E9...`, `B7742FBF...`, `FBCD7E8B...`,
  `07A07D32...`). `tests/common.py` pins updated to 9123 / `12262757...`.
- Gate bundle `tests/results/20261231_step_9123_full5` (`run_all --with-lowmem`,
  wall 1064.7 s): **overall PASS**, all 8 tests PASS — R5 reset boot loaded
  directly, clean boot loaded `dev=OK ver=1.0.26361.9123 guard=0`,
  `logonui1000=0`; R1 PASS; R4 PASS (21/21 nonblack, 10 label frames, bad=0);
  P1 PASS (dwm 126.08/126.22 FPS, flip 1408.90/1379.46 FPS, fence mean
  22.46/25.93 µs / p50 21/24 µs, ZERO_CRASHES/TDR); P2 PASS (5 modes,
  supported cap 327, torn 0, corrupt 0, flip/GL 4/4, legacy blt 25/76 = 32.9%
  known-expected); R3 PASS (rendered 24/24, explorer 72/72, app_crashes 0,
  dwm_restarts 0, tdr 0); R2 PASS (App 1000/1001 since boot 0, TDR 4101 0,
  sys2004 0, new dumps 0); R6 PASS (rc=0 wall 85 s, dev=OK, tdr=0,
  bugcheck=0, driver_crashes=0, shell_oom_events=0, new_dumps [],
  commit_free_mb 48490).
- P1 parity / AVX2: full5 flip 1408.90/1379.46 (mean 1394.2), dwm
  126.08/126.22, fence p50 21/24 µs; standalone quiet rerun
  `tests/results/20261231_step_9123_p1rerun` flip 1367.49/1737.83, blt
  945.77/974.70 FPS, staging readback 17454.49/16639.91 MB/s, drawcalls
  1286.43/1715.73 k/s, fence p50 22/24 µs (this rerun omitted the
  `win32_dwm_flush` line — 26 metrics — after R6 lowmem left the harness
  session in a non-composited state; DWM is measured in full5). Against the
  9114 AVX2 baseline (blt 778.84/640.13, staging 16926.05/14977.21 MB/s in
  `step_9114_full`; blt 719.05/694.84, staging 16085.15/17532.54 in
  `step_9114_green`) the safe-slice AVX2 path is at parity or faster
  (blt +31%/+52% vs full baseline; staging +3%/+11%).
- RDP multi-resolution visual check
  (`tests/results/20261231_step_9123_rdp_vis`): 1920x1080 → 1920x1129 →
  1920x1080 with `+dynamic-resolution /gfx`, 100% non-black on all three
  cycles, client alive each time; ODS KMT audit on the same cycles +
  `sharetest.exe`: 579 DBWIN lines, 25 cross-session `QRI` failures all
  resolved via the Venus export table, **0** `adapter re-enum` / `reopen`
  lines, 0 `D3DKMTQueryResourceInfo` / `D3DKMTOpenResource` failures,
  `sharetest` PASS (child exit 0, pixel match); post-check `GUARD=0`,
  `DEV=OK CM_PROB_NONE`, DWM running.
- Environmental noise seen on earlier 9123 bundles (not driver faults):
  full2 R3/R2 counted a Windows `ShellHost.exe`/`ucrtbase.dll` `0xc0000409`
  App 1000/1001; full3 host QEMU aborted during a reset boot with a duplicate
  `blob[49]` virtio-gpu property; full4 P1 hit a QGA 5 s timeout plus a
  guest PowerShell `System.OutOfMemoryException` that R2 counted. The clean
  full5 run had zero App 1000/1001, zero TDR, zero host QEMU crash, zero
  PowerShell OOM.
- Guest end state: `win11-guest` on green `1.0.26361.9123` (`oem27.inf`),
  no leftover harness user sessions, RDP 3389 listening with no foreign
  clients, DWM healthy, `GUARD=0`; rollback package `pkg_9122` / host
  `out/umd3d-9122/`. Tree clean on `vgpu3d.rs`; `main` untouched at
  `52bbf7f`; not pushed.

## Stage 5 verification (build 1.0.26361.9124)

- Host (in `vgpu3d-builder-rust`, final HEAD `d010157`): `cargo clippy
  --offline --target x86_64-pc-windows-gnu --workspace --no-deps -- -D
  warnings` and `--all-targets` both clean; host tests `vgpu3d-abi` 3/3
  (incl. `kmd_and_mesa_headers_are_in_sync`), `vgpu3d-umd` 48/48,
  `vgpu3d-xtask` 6/6; Windows target `cargo test --no-run` pass; `python3
  build/unsafe_budget.py` ok — workspace 380 blocks / 360 unsafe fns / 3
  unsafe impls over 55 files (generated ABI 2415 / 2459), unchanged after
  dropping the duplicate `viogpum.rs`; desensitize scan ok; `SKIP_BUILD=1
  bash build/rust_ci.sh` exit 0.
- ABI/build checks: `build/bindgen_abi.sh` binds `viogpum.h` and
  `wddm_hw.h` into a temp dir, diffs the outputs and reports them equal
  before installing the single `wddm_hw.rs`; `build/check_patches.sh`
  reports `patches ok` (triton patch applies to upstream HEAD and equals
  `out/triton-mesa-base`; dxvk patch equals the `v3.1.1` worktree diff;
  parked dirty P4 triton tree reported read-only and untouched); `build.rs`
  per-`.o` rerun verified by touching `out/rust-umd-c/tritonDDI.o` (cargo
  rebuilt in 2.01 s, clean rerun 0.00 s); `xtask abi` 3/3, `xtask unsafe`
  `unsafe budget ok`.
- Build: `build/build_rust_umd.sh` in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-base` (pre-P4 baseline; `upstream/`
  untouched) -> UMD md5 `B7A89F7124BF0DCEC41E2644023860EB` (603,136 B, 44
  exports same names as 9123), `out/umd3d-9124/vgpu_d3d11.dll`.
- Package/deploy: `pkg_9124` cloned on guest from `pkg_9123` + new UMD + INF
  `DriverVer 12/31/2026,1.0.26361.9124`, signed, installed as `oem28.inf`;
  `VER=1.0.26361.9124`, `DEV=OK`/`CM_PROB_NONE`, `TESTSIGN=True`, `GUARD=0`,
  DWM loaded md5 `B7A89F...`, R1 md5 mismatch 0; KMD
  `151117E9319C8C44108554618F81588E`, Venus
  `B7742FBF739551F1CBB3FC4FD295FA75`, DXVK
  `FBCD7E8B48078751357F0DF4E682BEA4` / `07A07D328ACC7063C79732A6733FB1FB`
  unchanged from 9123. `tests/common.py` pins updated to 9124 /
  `B7A89F7124BF0DCEC41E2644023860EB`. Guest `pkg_9124/virtio_icd.json`
  validates (`file_format_version 1.0.1`, `library_path
  .\vulkan_virtio.dll`, `library_arch 64`, `api_version 1.4.340`).

## Stage 6 final regression matrix (build 1.0.26361.9124)

1. **Clean boot state (a):** R5 clean boot at `2026-12-31T07:19:55-08:00`
   loaded `dev=OK ver=1.0.26361.9124 guard=0`; R1 PASS
   (`VER=1.0.26361.9124 DEV=OK/CM_PROB_NONE TESTSIGN=True GUARD=0 dwm=1
   md5_mismatch=0`); DWM running, RDP 3389 listening, no foreign clients;
   `virtio_icd.json` present and valid as above. A final standalone R5
   reset/clean-boot check after the matrix (`results/20261231_step_9124_r5final`)
   passed again at `2026-12-31T08:03:08-08:00` (`VER=1.0.26361.9124 DEV=OK
   CM_PROB_NONE TESTSIGN=True GUARD=0 DWM=1`, LogonUI 1000=0), followed by
   `results/20261231_step_9124_r1final` PASS (md5 mismatch 0).
2. **Full bundle (b):** `tests/results/20261231_step_9124_full7`
   (`run_all.py --with-lowmem`, wall 1077.1 s) **overall PASS**, all eight
   tests PASS:
   - R5 PASS (reset boot loaded; clean boot `guard=0`; LogonUI 1000=0),
     R1 PASS as above.
   - R4 PASS: 21/21 nonblack, 10 DSH label frames (dark 270–337, patterns=2,
     bad=0), 11 icon-only, edge/clock/tray patterns clean.
   - P1 PASS: dwm 125.14/126.06 FPS, 3D flip 1296.75/962.34 FPS, fence p50
     21/22 µs (mean 23.28/32.45 µs), ZERO_CRASHES/TDR. Host was busy during
     the bundle (LLM needle ladder + sglang schedulers ~2–7 CPU cores); see
     quiet rerun below.
   - P2 PASS: 5 modes parsed; supported cap 324, supported torn 0,
     corrupt 0, flip/GL 4/4; legacy `DISCARD(Blt) 1buf` 14/75 = 18.7%
     known-expected.
   - R3 PASS: 3×8 scenario, rendered 24/24, explorer iterations 72/72, app
     crashes 0, dwm restarts 0, TDR 0.
   - R2 PASS: App 1000/1001 since boot 0, TDR 4101 0, sys2004 0, bugcheck
     0, new dumps 0.
   - R6 PASS: lowmem rc=0 wall 85 s, dev=OK, tdr=0, bugcheck=0,
     driver_crashes=0, new_dumps [], commit_free 48268 MB. As in prior
     low-memory runs, the guest shell stress produced 2 shell OOM events
     and a non-driver `gspawn-win64-helper.exe` App 1000 during R6 (after
     R2's since-boot check); no DWM/Explorer/driver crash, no dump, and the
     driver stayed loaded.
3. **RDP multi-resolution visual check (c):**
   `tests/results/20261231_step_9124_rdp_vis` (copy under
   `results/20261231_step_9124_rdp_vis`): cycles 1920x1080 → 1920x1129 →
   1920x1080 with `xfreerdp3 +dynamic-resolution /gfx` + Xvfb + ffmpeg,
   Explorer + Task Manager confirmed running in session 2 each cycle
   (`explorer=6472/s2 taskmgr=10096/s2`), non-black 99.8% each (means
   223.78 / 220.45 / 224.05), client alive each cycle, post-state
   `GUARD=0; DEV=OK PROB=CM_PROB_NONE; DWM=2`, no foreign clients; session
   logged off.
4. **Guest event-log audit (d):** `results/20261231_step_9124_eventlog_audit.txt`
   since boot `2026-12-31T07:19:55`: zero Explorer / dwm /
   virgl_render_server errors (`app_matched_errors=0`,
   `sys_scm_matched=0`). Application errors present were Windows license
   SPP 8198 (4) and the R6 low-memory helper `gspawn-win64-helper.exe`
   App 1000; System errors were WER service timeouts/terminations and
   firewall config reads — none graphics/driver. The fresh audit after the
   final R5 clean boot (`results/20261231_step_9124_eventlog_audit_final.txt`,
   boot `2026-12-31T08:03:08`) is cleaner still: `app_error_critical_total=2`
   (SPP 8198 only), `sys_error_critical_total=2` (firewall config read),
   `app_matched_errors=0`, `sys_scm_matched=0`, `RDP_LISTEN` present,
   `DEV=OK PROB=CM_PROB_NONE`, `GUARD=0`, `DWM=1`, no foreign clients.
5. **Tear check (e):** P2 PASS as above. Raw `vgpu_tear_check.exe` runs its
   five hard-coded modes and prints `TEARING DETECTED (1 failures)` solely
   because the documented legacy `DISCARD(Blt) 1buf sync=0` mode shows
   14/75 = 18.7% tearing (known-expected 1-buffer Blt model). All four
   supported modes are `PASS` with 0 torn / 0 corrupt:
   `FLIP_DISCARD 2buf sync=0` cap 75, `FLIP_DISCARD 3buf sync=0` cap 72,
   `FLIP_DISCARD 2buf sync=1` cap 85 (126.2 FPS), `OpenGL double-buffered`
   cap 92 (63.4 FPS). The literal `ALL TEAR-FREE` line is therefore not
   achievable with the legacy mode in the binary; the supported-path gate
   (P2) is tear-free.
6. **vgpu_bench parity vs 9114 AVX2 baseline (f):** baseline
   `rust_parity/step_9114_full` (dwm 126.17/125.98, flip 1496.76/1405.48,
   blt 778.84/640.13, staging 16926.05/14977.21 MB/s, fence 22.25/24.51 µs
   mean, p50 22/21 µs) and `step_9114_green` (flip 1462.61/1449.76, blt
   719.05/694.84, staging 16085.15/17532.54). Quiet rerun
   `results/20261231_step_9124_p1rerun4` (host still running an LLM needle
   ladder, ~185% sglang CPU): dwm **126.30/125.64**, flip
   **1467.63/1420.92 FPS**, blt **758.74/752.76 FPS**, fence mean
   **23.41/22.28 µs** (p50 22/21 µs), staging readback
   **18057.4** / **7021.6** MB/s mean (trial 2 mean depressed by a
   host-contention tail, p99 5.38 ms while p50 0.184 ms ≈ 20 GB/s; trial 1
   is +6.7% vs 9114 full). Flip is within 2% of both 9114 runs, blt is
   within 3% of full / ahead of green, staging trial 1 is ahead of full,
   fence/dwm match. Full7 staging 17522/14689 MB/s is also at parity with
   the 9114 full baseline (+3.5%/-1.9%). No crashes/TDR in any P1 run.
   A supplemental rerun (`p1rerun`) also passed with flip 1279.9/1280.8
   under the same host workload; `p1rerun2` was invalidated by an
   environmental Explorer `Microsoft.UI.Xaml.dll` App 1000 during RDP
   session startup (no DWM/driver crash, observed after the low-memory
   run), and `p1rerun3`/`p1rerun5` show the same noisy host band (flip
   1236/1385 and 1277/1402). The clean-host full5 9123 numbers were flip
   1408.90/1379.46, blt 691.48/662.44, staging 15389.15/16685.85, fence
   mean 22.46/25.93 µs; 9124 is within run-to-run host noise.
7. **Altium 3D smoke (g):** Altium Designer 26.11.0 is installed
   (`C:\Program Files\Altium\AD26`, X2.EXE 26.11.0). On the guest,
   `WiFi.PcbDoc` (`C:\Users\Public\Documents\Altium\AD26\Examples\Mini PC\
   Mini PC - WiFi\WiFi.PcbDoc`) was opened, the main window focused,
   canvas clicked, key `3` toggled 3D Layout Mode; final evidence
   `results/20261231_step_9124_altium_3d` (v3; earlier attempts kept as
   `..._attempt1`/`..._attempt2`). Three screenshots 100% nonblack, mean
   125.96; vision confirms a rotated 3D PCB with board thickness, layer
   shading, large opaque 3D bodies and occlusion (not flat 2D). X2.EXE
   health: App 1000/1001 = 0, `GUARD=0; DEV=OK PROB=CM_PROB_NONE`, no
   foreign clients, session logged off. (Altium was not installed by this
   run; it pre-existed.)
8. **48 h soak:** skipped per the Stage 6 instruction (documented as
   deferred below).

## Stage 7 (follow-on) — P4 shared-texture WSI (1.0.26361.9125)

Status: **shipped and gate-qualified** on `vgpu3d.rs` (commits `6cd86d0` UMD
handoff/kill-switch + `2b10fe0` Triton-Mesa patch series). `main` untouched
(`52bbf7f`), nothing pushed, `upstream/` untouched.

- **Design:** Vulkan WSI imports the DXGI flip-model back buffer as a shared
  KMT texture. `TRITON_RESOURCE` gains `hVgpuSharedHandle` (ABI regenerated;
  `TRITON_RESOURCE` 224 → 232 B, offset 88); UMD exports
  `vgpu_wsi_take_backbuffers(w,h,format,count,handles)` forwarding to
  `tritonVgpuTakeBackbuffers` (ring 32). The shared path presents the image's
  D3D11 swapchain buffer directly (no `UpdateSubresource`, no fb blt copy).
- **Kill switch (default ON):** `HKLM\SOFTWARE\vgpu` DWORD `WsiShared=0` or env
  `VGPU_WSI_SHARED=0` disables shared WSI in the UMD (`VgpuConfig.wsi_shared`);
  `vgpu_wsi_take_backbuffers` returns 0 and Venus falls back to the pre-P4 CPU
  upload path. Registry off verified on 9125 (`WsiShared=0` → P2 GL PASS same
  as baseline). Rollback package: `pkg_9124` (`oem28.inf`).
- **P2 Zink/OpenGL tear root cause (fixed):** Zink/OpenGL asks for
  `minImageCount=1`; the D3D11 flip-chain init refused a 1-buffer chain and
  fell back to GDI `StretchBlt` present (`create_done d3d11_sc=0`,
  `path=gdi`), which DWM can sample mid-blit; observed
  `TEAR:COLOR ... TEARING DETECTED (2 failures)` on the pre-fix diag build.
  Fix: clamp `buffer_count = max(2, minImageCount)` (≤16) in
  `wsi_common_win32.cpp`, giving the 1-image chain a 2-buffer flip chain
  (`d3d11_sc=1`, `path=d3d11_cpu`); P2 supported torn 0 / corrupt 0 across
  repeated diag runs and the full gate. Shared-WSI path (`minImageCount=3`,
  vkcube) traced 2000 presents `path=shared`, idx 0/1/2, `hr=0x0`.
- **vkcube (canonical 9125, `vk_bench`):** baseline 9124 pm0 **526.8** /
  pm1 **543.6 FPS** → 9125 pm0 **785–795** / pm1 **751–885 FPS**
  (+49–51% / +38–63%; matches parked 9119 ~837 vs 552). Diag-build trace
  (file logging on) ran 433.8/686.6 FPS and is not a perf number.
- **Artifacts:** UMD `out/umd3d-9125/vgpu_d3d11.dll` 604,160 B md5
  `879D3E7F0B48ED7F5E955BCF5BA0113C`; Venus
  `out/triton-venus-p4/vulkan_virtio.dll` 2,785,280 B md5
  `0310ABA66CA4EC7A2E46E45B4183A046` (P4 tree, debugoptimized, never release);
  KMD `out/kmd3d-9121/viogpu3d.sys` `151117E9…` and DXVK
  `FBCD7E8B…`/`07A07D32…` unchanged; INF `DriverVer=12/31/2026,1.0.26361.9125`.
- **Patch series:** `patches/triton-mesa-vgpu-p4-wsi.patch` (m1 →
  `out/triton-mesa-p4`); `build/check_patches.sh` verifies m1 and p4-wsi
  reproduce both trees plus dxvk; `patches ok`.
- **Gates (`results/20261231_step_9125_full3`, overall PASS):** R5 PASS
  (reset/clean boot, 10:24:34, VER=1.0.26361.9125 DEV=OK GUARD=0, LogonUI
  1000=0); R1 PASS (md5_mismatch 0); R4 PASS (21/21); P1 PASS (dwm
  125.66/125.96, flip 1334.09/1408.76, fence p50 24/22 µs); quiet P1 rerun
  `results/20261231_step_9125_p1rerun2`: dwm **125.07/126.06**, flip
  **1450.66/1423.02**, fence mean 29.12/22.04 µs (p50 22/21); P2 PASS
  (supported torn 0, supported_cap 345, corrupt 0, GL 63.8 FPS cap 99, legacy
  1-buf Blt 24/77=31.2% known-expected recorded); R3 PASS (3×8, rendered
  24/24, explorer 72/72, app_crashes 0, dwm_restarts 0, tdr 0; stale_wer=1 is
  a pre-existing WATCHDOG LiveKernelEvent 193 WER re-queue from the
  2026-12-29 dump, not a new event); R2 PASS (App 1000/1001 since boot 0, TDR
  0, System2004 0, bugcheck 0, new_dumps 0, newest dump explorer.exe.3552.dmp
  @ 07:42; stale_wer=2 same pre-existing re-queue); R6 PASS (rc=0 wall 81 s,
  dev=OK ver=1.0.26361.9125, tdr=0 bugcheck=0 driver_crashes=0, new_dumps [],
  shell_oom 5, sys2004 1, commit_free 48412 MB).
- **RDP multi-resolution + ODS audit (`results/20261231_step_9125_rdp_vis`):**
  1920x1080 → 1920x1129 → 1920x1080, non-black 99.99 / 100.0 / 100.0% (means
  189.87 / 213.89 / 217.42), RDP alive each cycle; `sharetest` PASS
  cross-process shared texture; 509 ODS lines, **0** `adapter re-enum`, **0**
  `reopen`, 0 `D3DKMTQueryResourceInfo failed`, 0 `OpenResource failed`, 26
  cross-session QRI failures resolved via Venus handle; post-state `GUARD=0
  DEV=OK PROB=CM_PROB_NONE DWM=2`, foreign `[]`. No recursion: shared present
  trace has one present per vkcube frame with no fb blt loop; DXVK D3D11 has no
  SHARED flag and falls back to the safe path (unchanged binaries); RDP
  unaffected.
- **Post-gate clean boot:** after R6, clean shutdown/start at `2026-12-31T10:47:35`;
  standalone R1 `results/20261231_step_9125_r1final` PASS (`VER=1.0.26361.9125
  DEV=OK PROB=CM_PROB_NONE TESTSIGN=True GUARD=0 dwm=1 md5_mismatch=0`); since-boot
  App 1000/1001 = 1 (same pre-existing WATCHDOG LiveKernelEvent 193 WER re-queue),
  TDR 4101 = 0, foreign `[]`, RDP 3389 open.
- **Build note:** 9125 UMD built with `VGPU_TRITON_SRC=out/triton-mesa-p4`
  (private P4 tree); Venus built with the same tree in `vgpu3d-builder-rust`
  (debugoptimized, stripped, 2.78 MB, never `VGPU_RELEASE=1`). Upstream
  `upstream/triton/mesa` WIP remains untouched (reported only by
  `check_patches.sh`).

## Deferred / outside this plan

| Item | Status | Reason |
|---|---|---|
| P4 WSI experiments in `upstream/triton/mesa` | **Shipped** as `1.0.26361.9125` | Private `out/triton-mesa-p4` (m1 + `patches/triton-mesa-vgpu-p4-wsi.patch`); upstream dirty WIP still untouched; GL tear root cause fixed with 2-buffer flip-chain clamp |
| P5 true-flip / no-readback perf spike | Deferred | Estimated 2.5–6 kFPS but requires WSI/readback design changes outside ABI/lint hardening; no behaviour change allowed in this plan |
| Push / archive `vgpu3d.rs` | Deferred | Task requires never push; branch left clean for review/archive later |
| 48 h desktop soak | Deferred | Explicitly skipped for Stage 6; R3 (24 logins/72 explorer iterations), R5 reset, R6 lowmem and P1/P2 cover the short matrix |
| WOW64 port of `vgpu_d3d11_32.dll` | Decided — not ported | x64-only Rust UMD; 32-bit legacy C backend frozen (`build/build_umd_legacy.sh`); revisit if C backend retired or a 32-bit regression appears (`0116b1a`, Stage 5 docs) |
