# Rust UMD / tools hardening report (Phase 6)

Date: 2026-12-30 · branch `vgpu3d.rs` · final guest build `1.0.26361.9110`
(UMD md5 `A66B24664FEA5EC98A93FD51DD5E41A1`).

## 1. Static gates (host + builder image)

| Gate | Command | Result |
|---|---|---|
| clippy | `cargo clippy --offline --target x86_64-pc-windows-gnu --workspace --no-deps -- -D warnings` (inside `vgpu3d-builder-rust:latest`) | **PASS** — 0 warnings/errors across all seven workspace crates (the five Phase-6 crates + `vgpu3d-vk`/`vgpu3d-tools` from the Phase-5 scaffold) |
| cargo audit | `cargo audit` (cargo-audit 0.23.0, RustSec advisory-db 1712 advisories) | **PASS** — 22 crate dependencies scanned, 0 vulnerabilities |
| host unit tests | `cargo test --offline -p vgpu3d-abi -p vgpu3d-umd -p vgpu3d-xtask --target x86_64-unknown-linux-gnu` | **PASS** — abi layout 2/2, umd SIMD 5/5, xtask parser/compare 4/4 |
| Windows test targets | `cargo test --offline --no-run --target x86_64-pc-windows-gnu --workspace` | **PASS** — all test executables compile (bench/tear/tools are Windows-only binaries; their test harnesses are empty) |
| desensitize scan | `build/rust_ci.sh` step 1 | **PASS** — 0 hits |
| unsafe budget | `python3 build/unsafe_budget.py` (`cargo xtask unsafe`) | **PASS** — see §2 |

Clippy fixes: generated `vgpu3d-abi` modules now carry `#![allow(clippy::all)]`
(they are rlib bindgen output, checked in and regenerated, not hand-edited);
`vgpu3d-umd` allows `static_mut_refs` for the C-port statics (same mutable
globals as the C backend, serialized by the same locks); the remaining fixes are
behaviour-preserving (`b"..\0"` → `c".."`, `x.fetch_add(1)+1 <= n` →
`x.fetch_add(1) < n`, iterator loops, collapsed `if`, `div_ceil`, needless
bool/unsafe, `writeln!`, `let _ =` on must-use Win32 returns, xtask `pct`/`help`
cleanup). Commit `f09177e`. The UMD was rebuilt and deployed as `9110`.

## 2. Unsafe-code budget and audit

`build/unsafe_budget.py` (wired into `build/rust_ci.sh` and
`cargo xtask unsafe`) enforces:

- allow-list: `vgpu3d-abi/src/` (generated bindings, excluded from the count),
  `vgpu3d-umd/src/`, `vgpu3d-bench/src/`, `vgpu3d-tear/src/`, `vgpu3d-tools/src/`;
  `vgpu3d-xtask` has zero unsafe;
- every `unsafe { ... }` block has a `// SAFETY:` invariant on the block line or
  one of the four lines above it;
- per-file counts are checked against `rust/unsafe-budget.txt` and fail if they
  grow or a new file with unsafe appears.

Current budget (non-generated): **126 unsafe blocks, 312 unsafe fns, 1 unsafe
impl across 41 files** (the Phase-6 five crates plus the Phase-5 `vgpu3d-tools`
bins/lib); generated bindgen output (excluded, `vgpu3d-abi` + `vgpu3d-vk`):
2440 blocks / 2471 unsafe fns. Every block is listed with its justification in
`docs/RUST-UNSAFE-AUDIT.md` (regenerate with `python3 build/unsafe_budget.py
--audit`). The unsafe fns are the FFI surface itself (`#[no_mangle] pub unsafe
extern "C"` Triton/Neptune trampolines, Win32/COM/Vulkan/OpenCL function-pointer
aliases); no safe API is marked unsafe.

## 3. Guest verifier soak (Application Verifier, UMD scope)

Application Verifier 10.0.22621 (x64) was installed on the guest from the
Microsoft Visual Studio external packages
(`Application Verifier x64 External Package (OnecoreUAP)` and
`(DesktopEditions)`, sha256 `d700b203…` and `fb49b24e…`). Settings were applied
with `appverif.exe -enable/-disable/-for` to the UMD-loaded test binaries only
(`vgpu_bench.exe`, `vgpu_tear_check.exe`).

Final soak configuration (both binaries unless noted):

| Check | vgpu_bench.exe | vgpu_tear_check.exe |
|---|---|---|
| Heaps (normal pageheap, `full=false`) | enabled | enabled |
| Handles | enabled | enabled |
| Locks | enabled | disabled (external finding, see 3.2) |
| Memory | enabled | enabled |
| TLS | enabled | enabled |
| SRWLock | enabled | enabled |
| Exceptions | disabled (see 3.1) | disabled (see 3.1) |

Soak runs (all under the configuration above, active RDP session via the
existing P1/P2 harness):

| Run | Result | Key numbers | Evidence dir |
|---|---|---|---|
| P1 trial set 1 (2 bench trials) | **PASS** | dwm 126.06/125.95 FPS, flip 1376.69/1327.26, fence 28.78/23.45 µs (p50 21/22), zero crashes/TDR | `rust_parity/phase6_soak_av/p1_t1` |
| P1 trial set 2 (2 bench trials) | **PASS** | dwm 124.05/125.02 FPS, flip 1305.43/1272.70, fence 22.11/23.11 µs, zero crashes/TDR | `rust_parity/phase6_soak_av/p1_t2` |
| P2 trial 1 | **PASS** | 5 modes, supported cap 316, torn 0, corrupt 0, legacy Blt 8/80 known-expected | `rust_parity/phase6_soak_av/p2_t2` |
| P2 trial 2 | **PASS** | 5 modes, supported cap 329, torn 0, corrupt 0, legacy Blt 7/84 known-expected | `rust_parity/phase6_soak_av/p2_t3` |

An earlier P2 attempt (`phase6_soak_av/p2_t1`) captured no tear output because the
xfreerdp client was terminated before the scheduled task wrote its result; it is
excluded from the soak totals (no verifier stop or crash was logged).

Totals: 4 `vgpu_bench` trials + 2 `vgpu_tear_check` runs, no verifier stops, no
Application 1000/1001, no TDR. Driver version `1.0.26361.9110`, MD5s matched.

### 3.1 Findings from the stricter (not enabled in the soak) checks

1. **Exceptions check** — `vgpu_bench.exe` is stopped on a first-chance access
   violation at `d3d11.dll+0x5edcc` (`cmpl $0, 4(%r14)` with `r14` invalid)
   during the Direct2D hardware-render-target stage (after OpenGL metrics, before
   the DirectX metrics). AppVerifier breakpoint stop `VERIFIER STOP …: First
   chance access violation for current stack trace`; WER dumps
   `vgpu_bench.exe.1320.dmp` / `vgpu_bench.exe(1).1320.dmp` show the fault site
   in the system D3D11 runtime and a stack reference to
   `vgpu_d3d11.dll+0x5a4ca` (`tritonDestroyResource`, C Triton DDI,
   `upstream/triton/mesa/src/virtio/neptune/triton/tritonResource.c:706`
   `pfnDeallocateCb` call). Same stop with Exceptions disabled? No — with
   Exceptions disabled the bench proceeds until the full-pageheap case below.
2. **Heaps with `full=true` (full pageheap)** — `vgpu_bench.exe` crashes at the
   same `d3d11.dll+0x5edcc` site (`0xc0000005` AV, then `0xc000041d` fatal user
   callback exception; both trials, also when pageheap is restricted with
   `dlls=vgpu_d3d11.dll`). Reproduces only with full pageheap; `full=false`
   passes all four bench trials. Fault site is the system D3D11 runtime's
   deallocation callback invoked from Triton C `tritonDestroyResource`; the C
   file is unchanged since the 9095 C-backend build and is outside the Rust
   port. Open finding, to be triaged against the runtime/Triton C (keep as
   rollback evidence; not a Rust backend regression).
3. **Locks check** — `vgpu_tear_check.exe` (OpenGL/Zink mode) stops with
   `VERIFIER STOP 0000000000000210: Critical section not initialized` at
   `libgallium_wgl.dll+0xd7e420` (external Mesa/Zink WGL build, not vgpu3d code;
   dump `vgpu_tear_check.exe.11236.dmp`). Locks was therefore disabled for
   `vgpu_tear_check.exe` only; all other tear checks pass.

All dumps/evidence are under `rust_parity/phase6_appverif*` and the guest
`%LOCALAPPDATA%\CrashDumps` (pre-reboot).

### 3.2 Driver Verifier

`verifier.exe /query` on the guest reported `No drivers are currently
verified.` Driver Verifier was intentionally **not** enabled: its targets are
kernel drivers, the UMD is user-mode, and enabling it on the display KMD
(`VioGpu3D`) is the known-bugcheck/RDP-breaking case excluded by the Phase 6
UMD-only constraint. The user-mode verifier equivalent (Application Verifier on
the UMD-loaded test processes above) is what ran.

### 3.3 Cleanup and restore

- `appverif -disable * -for *`, `-delete settings -for *`, `-delete logs -for *`,
  `-logtofile disable`.
- Removed both IFEO keys (64-bit and `WOW6432Node`) for `vgpu_bench.exe` and
  `vgpu_tear_check.exe`; verified absent.
- Uninstalled both Application Verifier MSI products (`msiexec /x … /qn`,
  rc=0); removed `appverif.exe`/verifier DLLs and MSI/log files from the guest.
  Windows built-in `vfuprov.dll`/`vfwwdm32.dll` remain.
- Rebooted the guest (`virsh reset` → WinRE Enter → `virsh start`), verified
  `VER=1.0.26361.9110`, `DEV=OK`, `PROB=CM_PROB_NONE`, `testsigning Yes`, RDP
  port 3389 open, and no IFEO/AppVerifier state remains.

### 3.4 Post-cleanup regression gate

`tests/run_all.py` on `1.0.26361.9110` after cleanup and a clean
shutdown/start boot (order R5 → R1 → R4 → P1 → P2 → R3 → R2, no lowmem),
results dir `tests/results/20261230_phase6_clean` (total wall 1029.5 s):

| Test | Result | Key numbers |
|---|---|---|
| R5 | **PASS** | reset boot shows the documented single refusal (`guard=2`), clean boot loads with `guard=0`; LogonUI 1000 = 0 |
| R1 | **PASS** | VER=1.0.26361.9110, DEV=OK/CM_PROB_NONE, TESTSIGN=True, GUARD=0, dwm=1, md5_mismatch=0 |
| R4 | **FAIL (environment)** | 21/21 frames nonblack, clock/date/tray/edge-label/glyph checks pass; only `dsh_label_clean_when_shown` fails because the DSH taskbar button shows the user's chat title instead of the harness label template |
| P1 | **PASS** | dwm_flush 125.13/125.98 FPS, flip 1339.44/1130.29 FPS, fence p50 23/23 µs, zero crashes/TDR |
| P2 | **PASS** | 5 modes, supported cap 338, torn 0, corrupt 0, legacy Blt 22/77 known-expected, flip/GL pass 4/4 |
| R3 | **PASS** | 3×8: rendered 24/24, explorer 72/72, app_crashes 0, dwm_restarts 0, TDR 0 (1 stale WER re-queue) |
| R2 | **PASS** | app1000/1001 boot=0, tdr4101=0, sys2004=0, new_dumps=0, boot unchanged |

Overall suite verdict is **FAIL** solely because of the R4 DSH-label
environment check; every driver, rendering, scenario, tear and performance gate
passed. All four IFEO AppVerifier keys (`vgpu_bench.exe`, `vgpu_tear_check.exe`
under both 64-bit and `WOW6432Node`) were confirmed absent immediately before the
run, so P1/P2 executed the real binaries (no verifier shim interference).
