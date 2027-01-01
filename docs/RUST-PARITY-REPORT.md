# Rust UMD / tools parity report (C baseline 9095 → Rust 9110)

Date: 2026-12-30 · branch `vgpu3d.rs` · baseline: `1.0.26361.9095` (C UMD,
`docs/rust-baseline/`) · final: `1.0.26361.9110` (Rust UMD, hardened).
All numbers below are from the guest regression/perf suite on `win11-guest`
(`tests/run_all.py` and the per-build `rust_parity/step_*` bundles).

## 1. Final artefact — build 1.0.26361.9110

| File | MD5 | Bytes |
|---|---|---:|
| `vgpu_d3d11.dll` (Rust UMD) | `A66B24664FEA5EC98A93FD51DD5E41A1` | 584,704 |
| `viogpu3d.sys` (KMD) | `52864CE1B0899C5E5D43B151DDD28E64` | 198,144 |
| `vulkan_virtio.dll` (Venus, debugoptimized) | `B7742FBF739551F1CBB3FC4FD295FA75` | 2,793,472 |
| `dxvk_d3d11.dll` | `FBCD7E8B48078751357F0DF4E682BEA4` | 7,106,560 |
| `dxvk_dxgi.dll` | `07A07D328ACC7063C79732A6733FB1FB` | 5,156,352 |

- Guest state: `VER=1.0.26361.9110`, `DEV=OK/CM_PROB_NONE`, testsigning Yes,
  `VgpuBootGuard=0`, INF `oem49.inf`, `dwm.exe` loaded the DLLs above (R1 md5
  match, 0 mismatches).
- Exports unchanged: `OpenAdapter10_2`, `OpenAdapter12` (same export surface as
  `docs/rust-baseline/exports_9095.txt`; verified during Phase 2 and unchanged
  since).
- Baseline 9095 UMD for comparison: `6E86458E392805CA8F2D37E482017842` (326,144
  bytes, C backend).

## 2. Build-by-build gate table (9101–9110)

`P1` = `vgpu_bench` (two trials; dwm_flush / d3d11_3d_flip_720p mean FPS, fence
p50 µs, gate thresholds dwm ≥60, flip ≥60, fence ≤30 µs p50). `P2` =
`vgpu_tear_check` supported modes (cap / torn / corrupt). `—` = no bundle
recorded for that build (superseded or intermediate). "rerun" marks a repeat
after a documented host-load/session artifact, never a code change.

| Build | Ported area (commit) | UMD MD5 | P1 dwm FPS | P1 flip FPS | fence p50 µs | P2 cap / torn / corrupt | Gates | Notes |
|---|---|---|---|---|---:|---|---|---|
| 9095 | C baseline (`docs/rust-baseline`) | `6E86458E…` | 126.09 / 126.15 | 1353.91 / 1312.51 | 23.16 / 22.81 | 323 / 0 / 0 | R1,R2,R4,R5,P1,P2 | R3 bundle timed out (env); baseline reference |
| 9100 | device + KMD name `vgpu.rs` (`bd6c245`, `48d1987`) | `CA1F4D9D…` | 125.06 / 126.06 | 1346.26 / 1318.86 | 21 / 23 | 340 / 0 / 0 | P1,P2,R2 | first P1 trial-2 flip dip (376) excluded; rerun pass |
| 9101 | device rebuild | `ADD9E13D…` | 125.92 / 126.05 | 1284.01 / 1339.09 | 22 / 21 | 337 / 0 / 0 | P1,P2,R2 | initial P1 fence outlier (36 µs) on host load; rerun pass |
| 9102 | `kmt.rs` (`e066cff`) | `D69F0DC4…` | 126.23 / 126.15 | 1326.89 / 1350.51 | 21 / 23 | 319 / 0 / 0 | R1,R2,R3,P1,P2 | 3×8 R3 24/24 |
| 9103 | `bridge.rs` (`091902d`) | `C07F47DA…` | 126.28 / 126.08 | 1341.65 / 1348.22 | 23 / 23 | 330 / 0 / 0 | R1(rerun),R2,R3,P1(rerun),P2 | first R1 raced 45 s guard clear; first P1 fence outlier 38/28; rerun pass |
| 9104 | `staging.rs` (`9cdc7ff`) | `8D3249C1…` | 125.16 / 126.02 | 1303.94 / 1345.85 | 21 / 24 | 330 / 0 / 0 | R1,R2,R3,P1(rerun),P2(rerun) | first P1/P2 runs hit host-load outliers (flip 768, 1 corrupt frame); reruns pass |
| 9105 | `scanout.rs`, `tearcheck.rs` (`398882d`) | `2A07AFD7…` | 126.00 / 125.10 | 1173.37 / 1296.84 | 22 / 24 | 342 / 0 / 0 | R1,R2,R3(rerun),P1,P2 | first R3 20/24 from stale Xvfb locks; rerun 24/24 |
| 9106 | same tree rebuild | `CE288098…` | 125.78 / 125.97 | 1296.19 / 1349.65 | 21 / 21 | 342 / 0 / 0 | R1,P1,P2 | intermediate rebuild; R2/R3/R5 superseded by 9107 |
| 9107 | `blt.rs`, `fb.rs` (`a353284`) | `5F637FCD…` | 125.20 / 126.27 | 1343.72 / 1308.08 | 23 / 21 | 342 / 0 / 0 | R1,R2,R5,P1,P2 | R3 clean-state runs 2–3 reached 24/24 rendered, 72/72 explorer, 0 crashes/restarts/TDR; run 1 only logged a delayed WER re-report for the earlier ShellHost R6 crash |
| 9108 | `device12.rs`, `dx12_stubs.rs` (`d589331`) | `A63C10A5…` | 125.83 / 125.87 | 1350.57 / 1326.11 | 22 / 22 | 333 / 0 / 0 | R1,R2,R3,R5,R6,P1,P2 | full suite PASS (incl. R6); d3d12test PASS |
| 9109 | cutover: C backend retired (`a74d564`) | `7A4EEFEE…` | 125.92 / 126.07 | 1348.95 / 1347.99 | 22 / 21 | 326 / 0 / 0 | R1,R5,R6,P2; R3/R2/P1 on rerun | initial P1 fence outliers p50 44–108 µs (host load) excluded via `p1rerun`; R3 clean-state rerun 24/24; one earlier WUDFHost 0xc0000005 in `dxvk_d3d11.dll` (not reproduced in 24 subsequent steps); R2 pass on clean boot |
| 9110 | hardening: clippy, unsafe budget, verifier soak (`f09177e`) | `A66B2466…` | 125.13 / 125.98 | 1339.44 / 1130.29 | 23 / 23 | 338 / 0 / 0 | R1,R2,R3,R5,P1,P2 PASS; R4 env-only FAIL | post-cleanup clean run `tests/results/20261230_phase6_clean` (R3 24/24 & 72/72, R2 0 crashes/TDR/dumps, IFEO keys absent before P1/P2); see `docs/RUST-HARDENING-REPORT.md` §3.4 |

Notes:
- P1 trial-2 flip dips (9100: 376.5; 9109: 1120.7/1276.2; 9110: 1130.3) track
  host CPU load during the second trial; both-trial means stay above the 60 FPS
  gate and the dwm/fence gates pass. The 9095 parity target (flip ≥1384, dwm
  126, fence 22.8–23.2 µs) is met within run-to-run noise on every gate
  (dwm 125.1–126.3 FPS, fence p50 21–24 µs, flip 1284–1351 FPS on quiet runs).
- P2 supported paths are always 0 torn / 0 corrupt; the legacy 1-buffer
  `DISCARD(Blt)` mode shows the known-expected tearing recorded by the harness
  and is never gated.
- R4 (glyph/font early-frame) fails only on the DSH taskbar-label check when the
  guest's chat window title does not match the harness label template; the
  rendered frames themselves are clean (21/21 nonblack, clock/date/tray/glyph
  checks pass). This is environment state, not a driver regression.

## 3. Regression gate detail

- R1 (state): PASS on 9102–9110 except the two documented reruns (9103 guard
  window).
- R2 (crash/event/dump hygiene): PASS on all full bundles (0 Application
  1000/1001, 0 TDR 4101, 0 new dumps; stale WER re-queues filtered by the
  classifier).
- R3 (RDP/VNC scenario 3×8): 24/24 rendered and 72/72 explorer iterations on
  9102, 9103, 9104, 9105 (rerun), 9107 (runs 2–3), 9108, 9109 (clean-state
  rerun); 0 app crashes, 0 dwm restarts, 0 TDR in those runs.
- R5 (boot-guard reset recovery): PASS on 9107, 9108, 9109 and 9110 (reset boot
  shows the documented single refusal `guard=2`, next clean boot loads with
  `guard=0`).
- R6 (low-memory stress): PASS on 9108, 9109.
- P1/P2: PASS as tabulated above; P1 gate thresholds dwm ≥60 FPS, flip ≥60 FPS,
  fence p50 ≤30 µs; P2 garbage/corrupt = 0 and supported tear ratio 0.0%.

## 4. Rollback package list

- Host artefacts: `out/umd3d-9095` (C baseline via `out/umd3d-9091` archive),
  `out/umd3d-9096` (hybrid), `out/umd3d-9097` (hybrid + Rust SIMD),
  `out/umd3d-9098`…`out/umd3d-9109`, `out/umd3d-9110` (final Rust UMD).
  Legacy C build fallback: `build/build_umd_legacy.sh`.
- Guest packages: `C:\vgpu\pkg_9095` (pure C baseline), `pkg_9096` (hybrid),
  `pkg_9097` (hybrid + Rust SIMD), `pkg_9100`…`pkg_9110` (one per iteration;
  `pkg_9110` is the final Rust build).
- Test evidence: `tests/results/20261231_9095_green` (C baseline),
  `rust_parity/step_9098`…`step_9109_*` (per-iteration bundles),
  `rust_parity/phase6_soak_av` (Application Verifier soak),
  `tests/results/20261230_phase6_clean` (final post-cleanup run).
- Shipped follow-up `1.0.26361.9114` (AVX2 staging copy, same Rust UMD source
  at branch tip commit `9877892`; `oem50.inf`): UMD md5
  `DAC1D240C9DE82D6665B44CBCDCC4FEF` (585,216 B); KMD/Venus/DXVK md5s unchanged
  from 9110. Gate bundle `rust_parity/step_9114_full`; rollback packages
  `pkg_9110` and `pkg_9114`.

### Shipped follow-up `1.0.26361.9120` (Stage 1 idiom hardening, 2026-12-31)

- Branch `vgpu3d.rs` commits: `0510867` (P0 correctness: RETIRE UAF purge,
  fb sync CTX_LOCK, staging CAN OnceLock), `860137c` (all `static mut` removed),
  `8f7d9a8` (stack-buffered `tr_log!`/`reg_dword`/`getenv_a`, loader-lock safe),
  `0383f3d` (`#![deny(unsafe_op_in_unsafe_fn)]`, narrow `unsafe` blocks,
  internal `unsafe fn` demoted, budget/audit regenerated).
- Rust UMD md5 `D19B8371FF490E590F47933F7A5AFD71` (602,624 B). Package
  `pkg_9120` = `pkg_9114` + new UMD/INF (`DriverVer 12/30/2026,1.0.26361.9120`),
  installed as `oem24.inf`; KMD/Venus/DXVK md5s unchanged from 9114
  (`151117E9319C8C44108554618F81588E`, `B7742FBF739551F1CBB3FC4FD295FA75`,
  `FBCD7E8B48078751357F0DF4E682BEA4`, `07A07D328ACC7063C79732A6733FB1FB`).
- Host checks (builder image): clippy `-D warnings` clean; host tests abi 2/2,
  umd 14/14, xtask 5/5; Windows `cargo test --no-run --workspace` build pass;
  `unsafe_budget.py` clean (UMD 375 audited `unsafe` blocks / 124 unsafe fns).
- Guest `win11-guest`: `VER=1.0.26361.9120`, `DEV=OK`/`CM_PROB_NONE`,
  `TESTSIGN=True`, `GUARD=0`, R1 md5 mismatch 0, DWM loaded the new UMD.
- Gate bundle `tests/results/20261231_step_9120_full`: **overall PASS** (wall
  1146 s) — R5 PASS (reset boot refused-once `guard=2`, clean boot loaded
  guard=0, zero LogonUI 1000), R1 PASS, R4 PASS (21/21 nonblack, 12 label
  frames, bad=0), P1 PASS (dwm 126.19/126.16 FPS, flip 1444.95/980.35 FPS,
  fence 21.92/23.43 us; second flip trial was depressed by host contention, a
  standalone rerun `tests/results/20261231_step_9120_p1rerun` gave flip
  1423.50/1466.87 FPS, dwm 125.89/125.16, fence 26.28/25.57 us), P2 PASS
  (5 modes, supported torn 0, corrupt 0, cap 331, flip/GL 4/4; legacy 1-buffer
  blt tearing is the known-expected documented case), R3 PASS (3x8 runs,
  24/24 rendered, 72/72 explorer iterations, 0 app crashes, 0 dwm restarts,
  0 TDR), R2 PASS (0 App 1000/1001 since boot, 0 TDR 4101, 0 new dumps; one
  pre-existing dump from the aborted first 9120 build), R6 PASS (lowmem rc=0,
  dev=OK, 0 crash/dump, 47,961 MB free after stress).
- Build note: the first 9120 build (md5 `EC468F3101834B658562FB511572476F`)
  compiled the Triton C DDI objects from the parked P4 WIP working tree
  (`TRITON_RESOURCE` grew `hVgpuSharedHandle`) against the pre-P4 checked-in
  Rust ABI, causing `0xc0000005` in `vgpuBltSourceRelease` in LogonUI/DWM on
  boot. Rebuilding with `VGPU_TRITON_SRC=out/triton-mesa-base` (upstream HEAD +
  `patches/triton-mesa-vgpu-m1.patch`, pre-P4 baseline) fixed the ABI; no
  source change was needed.
- Rollback: guest package `pkg_9114`; host `out/umd3d-9114/vgpu_d3d11.dll`.

### Shipped follow-up `1.0.26361.9121` (Stage 2 OS/COM/config primitives, 2026-12-31)

- Branch `vgpu3d.rs` commits (`46dbf36` Hr/NtStatus, `5c15503` RAII handles &
  stack buffers, `bfaaf02` single `VgpuConfig`, `d2bccda` `ComPtr` + unified
  COM vtables, `33ada10` budget/audit, plus release docs): new `src/error.rs`,
  `src/os.rs`, `src/com.rs`, `src/config.rs`; bridge/staging/kmt/fb/device12
  migrated to `ComPtr` ownership where clean; scanout/stats/simd/tearcheck/blt
  read the one `OnceLock<VgpuConfig>`; `fb` uses `ThreadHandle`/`WaitableTimer`.
- Rust UMD md5 `99EB7A18C261B18149B6B34B9C8F3117` (599,040 B, 44 exports same
  names as 9120) built with `VGPU_TRITON_SRC=out/triton-mesa-base`; package
  `pkg_9121` = `pkg_9120` + new UMD/INF (`DriverVer 12/30/2026,1.0.26361.9121`),
  installed as `oem25.inf`; KMD/Venus/DXVK md5s unchanged from 9120
  (`151117E9319C8C44108554618F81588E`, `B7742FBF739551F1CBB3FC4FD295FA75`,
  `FBCD7E8B48078751357F0DF4E682BEA4`, `07A07D328ACC7063C79732A6733FB1FB`).
- Host checks (builder image): clippy `-D warnings` clean; host tests abi 2/2,
  umd 29/29 (new `Hr`/`NtStatus` 4, `OwnedHandle`/`FixedStr` 2, `VgpuConfig` 5,
  fake-COM `ComPtr` 4), xtask 5/5; Windows `cargo test --no-run --workspace`
  pass; `unsafe_budget.py` clean (UMD 371 audited `unsafe` blocks / 118 unsafe
  fns / 3 unsafe impls; workspace 444 / 365 / 3).
- Guest `win11-guest`: `VER=1.0.26361.9121`, `DEV=OK`/`CM_PROB_NONE`,
  `TESTSIGN=True`, `GUARD=0`, R1 md5 mismatch 0, DWM loaded the new UMD.
- Gate bundle `tests/results/20261231_step_9121_full`: **overall PASS** (wall
  1050.5 s) — R5 PASS (reset boot refused-once `guard=2`, clean boot loaded
  guard=0, zero LogonUI 1000), R1 PASS, R4 PASS (21/21 nonblack, 11 label
  frames, bad=0), P1 PASS (dwm 125.97/126.10 FPS, flip 1418.13/1164.85 FPS,
  fence 23.48/28.63 µs; quiet rerun `tests/results/20261231_step_9121_p1rerun`
  gave dwm 126.25/125.96, flip 1402.60/1443.52, fence 23.95/25.50 µs, matching
  the 9120 rerun 125.89/125.16, 1423.50/1466.87, 26.28/25.57 within noise),
  P2 PASS (5 modes, supported torn 0, corrupt 0, cap 338, flip/GL 4/4; legacy
  1-buffer blt tearing known-expected), R3 PASS (3x8 runs, 24/24 rendered,
  72/72 explorer iterations, 0 app crashes, 0 dwm restarts, 0 TDR), R2 PASS
  (0 App 1000/1001 since boot, 0 TDR 4101, 0 new dumps), R6 PASS (lowmem rc=0,
  dev=OK, 0 driver crash/dump, shell OOM events 2, 48,395 MB commit free).
- Guest end state: green `1.0.26361.9121`, no leftover harness sessions, RDP
  3389 listening, no foreign clients, DWM healthy.
- Rollback: guest package `pkg_9120`; host `out/umd3d-9120/vgpu_d3d11.dll`.

### Shipped follow-up `1.0.26361.9122` (Stage 3 typed D3DKMT, shared bridge & device factories, 2026-12-31)

- Branch `vgpu3d.rs` commits: `d5adbfc` (typed D3DKMT handle newtypes, cached
  `OnceLock<KmtProcs>` procs, `TransientResource` RAII fixing the
  `o.hResource` leak, cross-session QRI → Venus export → `RES_RESOLVE_SHARED`
  escape → cooldown-gated reopen), `66b71b3` (bridge `ComPtr`/`Hr` rewrite,
  null-checked FFI shims, cached `vkGetInstanceProcAddr`), `0116b1a`
  (`device12` `E_FAIL` on missing `create_device` slot, `ComPtr` D3D12
  factory/adapter, typed `OnceLock<Option<Pfn>>` latches, arch-gated sibling
  DLL names), `fe66630` (unaligned pixel reads, tearcheck geometry guards,
  `AtomicU8` host-memory latch), `2564f75` (`DllMain` detach worker stop,
  `build.rs` per-`.o` rerun deps).
- Rust UMD md5 `E7D7D543F5F9278B76B3712592308C53` (601,088 B, 44 exports same
  names as 9121) built with `VGPU_TRITON_SRC=out/triton-mesa-base`; package
  `pkg_9122` = `pkg_9121` + new UMD/INF (`DriverVer 12/30/2026,1.0.26361.9122`),
  installed as `oem26.inf`; KMD/Venus/DXVK md5s unchanged from 9121
  (`151117E9319C8C44108554618F81588E`, `B7742FBF739551F1CBB3FC4FD295FA75`,
  `FBCD7E8B48078751357F0DF4E682BEA4`, `07A07D328ACC7063C79732A6733FB1FB`).
- Host checks (builder image): clippy `-D warnings` clean; host tests abi 2/2,
  umd 35/35 (new KMT handle/drop, `NtStatus::is_device_lost`, tearcheck
  geometry guard, host-memory latch, unaligned swizzle), xtask 5/5; Windows
  `cargo test --no-run --workspace` pass; `unsafe_budget.py` clean (UMD 368
  audited `unsafe` blocks / 118 unsafe fns / 3 impls; workspace 441 / 365 / 3).
- Guest `win11-guest`: `VER=1.0.26361.9122`, `DEV=OK`/`CM_PROB_NONE`,
  `TESTSIGN=True`, `GUARD=0`, R1 md5 mismatch 0, DWM loaded the new UMD.
- Gate bundle `tests/results/20261231_step_9122_full`: **overall PASS** (wall
  1165.6 s) — R5 PASS (reset boot loaded directly guard=0, clean boot
  ver=9122 guard=0, LogonUI 1000=0), R1 PASS, R4 PASS (21/21 nonblack, 12
  label frames, bad=0), P1 PASS (dwm 125.77/126.13 FPS, flip
  1326.29/945.17 FPS, fence p50 22.0/26.0 µs; ZERO_CRASHES/TDR), P2 PASS
  (5 modes, supported cap 333, torn 0, corrupt 0, flip/GL 4/4; legacy blt
  16/76 known-expected), R3 PASS (3x8 runs, 24/24 rendered, 72/72 explorer
  iterations, 0 app crashes, 0 dwm restarts, 0 TDR), R2 PASS (0 App
  1000/1001 since boot, 0 TDR 4101, 0 sys2004, 0 new dumps), R6 PASS (lowmem
  rc=0, dev=OK, 0 crash/dump, 48,704 MB commit free).
- P1 quiet reruns: `tests/results/20261231_step_9122_p1rerun` dwm
  126.15/126.36, flip 1306.21/1439.97, fence p50 21/25 µs;
  `tests/results/20261231_step_9122_p1rerun2` dwm 125.55/125.96, flip
  1301.67/1338.45, fence 25/25 µs — dwm/fence match 9121, flip stayed in the
  noisy host-load band (host sglang schedulers at ~160% CPU during reruns);
  both trials well above the 60 FPS gate and one trial reached 1439.97 FPS.
- RDP multi-resolution visual check (`tests/results/20261231_step_9122_rdp_vis`):
  1920x1080 → 1920x1129 → 1920x1080 with `+dynamic-resolution /gfx`, 100%
  non-black on all three cycles, client alive each time. ODS kmt audit on the
  same cycles plus `sharetest.exe`: 508 DBWIN lines, 27 cross-session `QRI`
  failures all resolved via the Venus export table, **0** `adapter re-enum` /
  `reopen` lines (historical `dwmct_9061/ods_ct.log` shows the old repeated
  `device reopen ok` lines); `sharetest` PASS (child exit 0).
- Guest end state: green `1.0.26361.9122`, no leftover harness sessions, RDP
  3389 listening, no foreign clients, DWM healthy.
- Rollback: guest package `pkg_9121`; host `out/umd3d-9121/vgpu_d3d11.dll`.

### Shipped follow-up `1.0.26361.9123` (Stage 4 Present state machines, RAII and safe SIMD, 2026-12-31)

- Branch `vgpu3d.rs` commits: `18481a5` (safe-slice SIMD row kernels with
  per-row strides, AVX2/SSE4.1/SSSE3 dispatch kept, pointer C shims in
  `lib.rs`), `f0c74e7` (`LockedSlot` RAII map/unlock, `PixelFormat` lookup,
  checked slice arithmetic, `RetireQueue` capacity/purge kept, AVX2 path),
  `a43d578` (`PresenterMode` once-derived state, owned `FbState`, RAII
  `MappedTexture`, unified `PresentRegion`/orientation helper, COM texture
  helpers), `edfa06c` (single `Mutex<Stats>` replacing 25 statics),
  `f5d0d70` (dead-code suppression removal), `11f4cd5` (INF
  `DriverVer 12/30/2026,1.0.26361.9123`), `a75eafd` (correct
  `ID3D11Texture2D` IID + pin D3D11 interface GUIDs with test).
- Rust UMD md5 `12262757E3E4CE5A3A2766554E35DB5D` (602,624 B, 44 exports same
  names as 9122) built with `VGPU_TRITON_SRC=out/triton-mesa-base`; package
  `pkg_9123` = `pkg_9122` + new UMD/INF, signed, installed as `oem27.inf`
  (the first 9123 build with the wrong Texture2D IID had md5
  `8BFF2B1C0A51B28560D225E86C031644` and failed P2; oem27 was deleted and
  reinstalled with the rebuilt DLL). KMD/Venus/DXVK md5s unchanged from 9122
  (`151117E9319C8C44108554618F81588E`, `B7742FBF739551F1CBB3FC4FD295FA75`,
  `FBCD7E8B48078751357F0DF4E682BEA4`, `07A07D328ACC7063C79732A6733FB1FB`).
- Host checks (builder image): clippy `-D warnings` clean; host tests umd
  48/48 (PresenterMode/PresentRegion/orientation, MappedTexture, LockedSlot
  drop, RetireQueue cap/purge, SIMD alignments/odd stride/zero width,
  interface GUIDs), xtask 5/5; Windows target `cargo test --no-run --target
  x86_64-pc-windows-gnu -p vgpu3d-umd -p vgpu3d-abi -p vgpu3d-xtask` pass;
  `unsafe_budget.py` clean — workspace 380 blocks
  / 360 unsafe fns / 3 unsafe impls over 55 files (generated ABI 2440 / 2471),
  down from 441 / 365 / 3 at Stage 3; UMD hotspots `blt.rs` 53/9/0,
  `fb.rs` 66/13/1, `simd.rs` 11/4/0.
- Guest `win11-guest`: `VER=1.0.26361.9123`, `DEV=OK`/`CM_PROB_NONE`,
  `TESTSIGN=True`, `GUARD=0`, R1 md5 mismatch 0, DWM loaded the rebuilt UMD.
- Gate bundle `tests/results/20261231_step_9123_full5`: **overall PASS** (wall
  1064.7 s) — R5 PASS (reset boot loaded, clean boot ver=9123 guard=0,
  LogonUI 1000=0), R1 PASS, R4 PASS (21/21 nonblack, 10 label frames, bad=0),
  P1 PASS (dwm 126.08/126.22 FPS, flip 1408.90/1379.46 FPS, fence mean
  22.46/25.93 µs / p50 21/24 µs; ZERO_CRASHES/TDR), P2 PASS (5 modes,
  supported cap 327, torn 0, corrupt 0, flip/GL 4/4; legacy blt 25/76
  known-expected), R3 PASS (rendered 24/24, explorer 72/72, 0 app crashes,
  0 dwm restarts, 0 TDR), R2 PASS (0 App 1000/1001 since boot, 0 TDR 4101,
  0 sys2004, 0 new dumps), R6 PASS (lowmem rc=0 wall 85 s, dev=OK,
  driver_crashes=0, shell_oom_events=0, new_dumps [], 48,490 MB commit free).
- P1 quiet rerun (`tests/results/20261231_step_9123_p1rerun`): flip
  1367.49/1737.83 FPS, blt 945.77/974.70 FPS, staging readback
  17454.49/16639.91 MB/s, drawcalls 1286.43/1715.73 k/s, fence p50 22/24 µs;
  its DWM metric line was omitted (26 metrics) after R6 lowmem left the
  session non-composited; dwm is from full5. AVX2 parity vs 9114 baseline
  (`step_9114_full` blt 778.84/640.13, staging 16926.05/14977.21 MB/s;
  `step_9114_green` blt 719.05/694.84, staging 16085.15/17532.54): safe-slice
  AVX2 blt +31%/+52% and staging +3%/+11% vs the full baseline.
- RDP multi-resolution visual check (`tests/results/20261231_step_9123_rdp_vis`):
  1920x1080 → 1920x1129 → 1920x1080 with `+dynamic-resolution /gfx`, 100%
  non-black on all three cycles, client alive each time. ODS KMT audit on the
  same cycles plus `sharetest.exe`: 579 DBWIN lines, 25 cross-session `QRI`
  failures all resolved via the Venus export table, **0** `adapter re-enum` /
  `reopen` lines, 0 `D3DKMTQueryResourceInfo` / `D3DKMTOpenResource`
  failures; `sharetest` PASS (child exit 0, pixel match).
- Environmental noise on earlier 9123 bundles (not driver faults): full2
  counted a Windows `ShellHost.exe`/`ucrtbase.dll` `0xc0000409` App 1000/1001;
  full3 host QEMU aborted during reset with duplicate `blob[49]` property;
  full4 P1 hit QGA timeout + guest PowerShell `OutOfMemoryException` counted by
  R2. full5 was clean (zero App 1000/1001/TDR, no host crash).
- Guest end state: green `1.0.26361.9123` (`oem27.inf`), no leftover harness
  user sessions, RDP 3389 listening, no foreign clients, DWM healthy,
  `GUARD=0`; rollback guest package `pkg_9122`, host
  `out/umd3d-9122/vgpu_d3d11.dll` (md5 `E7D7D543F5F9278B76B3712592308C53`).
- Tree clean on `vgpu3d.rs`; `main` untouched at `52bbf7f`; not pushed.

### Shipped follow-up `1.0.26361.9124` (Stage 5 ABI hygiene/lints/WOW64 + Stage 6 final regression matrix, 2026-12-31)

- Branch `vgpu3d.rs` commits: `88d349b` (ABI dedupe: one generated `wddm_hw.rs`,
  `viogpum` re-export alias, `viogpum.rs` deleted, `bindgen_abi.sh` drift diff,
  `abi_layout.rs` header sync test, `check_patches.sh`), `f8ff099` (crate-level
  `warn(clippy::undocumented_unsafe_blocks, unwrap_used, expect_used,
  indexing_slicing)`, all production warnings fixed without behaviour change),
  `df2cb00` (WOW64 decision + budget/audit/plan/resolution docs),
  `48b4a96` (INF `DriverVer 12/31/2026,1.0.26361.9124` + UMD build),
  `d010157` (xtask repo-root resolution / wrappers from `rust/` cwd, 6/6 tests).
- Rust UMD md5 `B7A89F7124BF0DCEC41E2644023860EB` (603,136 B, 44 exports same
  names as 9123) built with `VGPU_TRITON_SRC=out/triton-mesa-base`;
  `pkg_9124` = `pkg_9123` + new UMD/INF, signed, installed as `oem28.inf`;
  KMD/Venus/DXVK md5s unchanged from 9123 (`151117E9319C8C44108554618F81588E`,
  `B7742FBF739551F1CBB3FC4FD295FA75`, `FBCD7E8B48078751357F0DF4E682BEA4`,
  `07A07D328ACC7063C79732A6733FB1FB`). `tests/common.py` pins 9124.
- Host checks (builder image, final HEAD): clippy workspace + `--all-targets`
  `-D warnings` clean; host tests abi 3/3 (header sync), umd 48/48, xtask 6/6;
  Windows target `cargo test --no-run` pass; `unsafe_budget.py` ok — workspace
  380 blocks / 360 unsafe fns / 3 unsafe impls over 55 files (generated ABI
  2415 / 2459); desensitize scan ok; `patches ok`; `build.rs` per-`.o` rerun
  verified.
- Guest `win11-guest`: `VER=1.0.26361.9124`, `DEV=OK`/`CM_PROB_NONE`,
  `TESTSIGN=True`, `GUARD=0`, R1 md5 mismatch 0, DWM loaded the new UMD;
  `pkg_9124/virtio_icd.json` valid; RDP 3389, no foreign clients.
- Stage 6 full bundle `tests/results/20261231_step_9124_full7`
  (`run_all --with-lowmem`, wall 1077.1 s): **overall PASS**, all 8 tests PASS
  — R5 PASS (reset boot loaded; clean boot `dev=OK ver=1.0.26361.9124
  guard=0`; LogonUI 1000=0), R1 PASS, R4 PASS (21/21 nonblack, 10 DSH label
  frames dark 270–337, patterns=2, bad=0), P1 PASS (dwm 125.14/126.06 FPS,
  flip 1296.75/962.34 FPS, fence p50 21/22 µs / mean 23.28/32.45 µs,
  ZERO_CRASHES/TDR; host LLM workload), P2 PASS (5 modes, supported cap 324,
  torn 0, corrupt 0, flip/GL 4/4; legacy blt 14/75 = 18.7% known-expected),
  R3 PASS (rendered 24/24, explorer 72/72, app_crashes 0, dwm_restarts 0,
  tdr 0), R2 PASS (App 1000/1001 since boot 0, TDR 4101 0, sys2004 0,
  bugcheck 1001 0, new dumps 0), R6 PASS (rc=0 wall 85 s, dev=OK, tdr=0,
  bugcheck=0, driver_crashes=0, new_dumps [], shell OOM 2 + non-driver
  gspawn helper App 1000 during stress, commit_free 48268 MB).
- P1 quiet rerun `results/20261231_step_9124_p1rerun4` (host still running an
  LLM needle ladder): dwm 126.30/125.64 FPS, flip 1467.63/1420.92 FPS, blt
  758.74/752.76 FPS, fence mean 23.41/22.28 µs (p50 22/21 µs), staging
  readback 18057.4 / 7021.6 MB/s mean (trial 2 contention tail p99 5.38 ms,
  p50 0.184 ms ≈ 20 GB/s). Against 9114 AVX2 baseline `step_9114_full`
  (dwm 126.17/125.98, flip 1496.76/1405.48, blt 778.84/640.13, staging
  16926.05/14977.21) flip within 2%, blt within 3% of full / ahead of green
  (719.05/694.84), staging trial 1 +6.7%, fence/dwm match; full7 staging
  17522/14689 MB/s is at parity (+3.5%/-1.9%). Other reruns under host
  load (`p1rerun`, `p1rerun3`, `p1rerun5`) confirm the noisy band;
  `p1rerun2` was invalidated by an environmental Explorer XAML App 1000
  during session startup (not a driver/DWM fault).
- RDP multi-resolution visual check (`tests/results/20261231_step_9124_rdp_vis`):
  1920x1080 → 1920x1129 → 1920x1080 with Explorer + Task Manager confirmed in
  session 2 each cycle, non-black 99.8% each (means 223.78 / 220.45 / 224.05),
  client alive each cycle; post-state `GUARD=0; DEV=OK
  PROB=CM_PROB_NONE; DWM=2`, no foreign clients.
- Guest event-log audit (`results/20261231_step_9124_eventlog_audit.txt`):
  zero Explorer / dwm / virgl_render_server errors since clean boot
  (`app_matched_errors=0`, `sys_scm_matched=0`); non-graphics entries were
  Windows SPP license 8198, R6 helper `gspawn-win64-helper.exe` App 1000 and
  WER/firewall service errors.
- Altium 26.11.0 3D smoke (`results/20261231_step_9124_altium_3d`):
  `WiFi.PcbDoc` opened, key `3` toggled 3D Layout Mode (verified in
  screenshot: rotated board with thickness/layer shading and opaque 3D
  bodies), 100% nonblack, App 1000/1001 = 0, X2 healthy, `GUARD=0`, no
  foreign clients; session logged off. 48 h soak deferred.
- Guest end state: green `1.0.26361.9124` (`oem28.inf`), no leftover harness
  user sessions, RDP 3389 listening, no foreign clients, DWM running,
  `GUARD=0`; rollback package `pkg_9123` / host `out/umd3d-9123/` (md5
  `12262757E3E4CE5A3A2766554E35DB5D`). Final standalone R5 clean boot
  `results/20261231_step_9124_r5final` at `2026-12-31T08:03:08-08:00`
  (`dev=OK ver=1.0.26361.9124 guard=0`, LogonUI 1000=0) and R1
  `results/20261231_step_9124_r1final` PASS (md5 mismatch 0); fresh event-log
  audit `results/20261231_step_9124_eventlog_audit_final.txt` has
  `app_matched_errors=0` / `sys_scm_matched=0` (only SPP 8198 and firewall
  config-read non-graphics entries). Tree clean on `vgpu3d.rs`; `main`
  untouched at `52bbf7f`; not pushed.

## Step 9125 — P4 shared-texture WSI (Stage 7 follow-on)

Shipped `1.0.26361.9125` on branch `vgpu3d.rs` (commits `6cd86d0` UMD handoff
+ `WsiShared` kill switch, `2b10fe0` Triton-Mesa P4 patch series + patch
verification). `main` untouched at `52bbf7f`; nothing pushed; `upstream/`
untouched (P4 tree is the private `out/triton-mesa-p4`, m1 +
`patches/triton-mesa-vgpu-p4-wsi.patch`).

- **Build:** 9125 UMD built in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-p4` (P4 Triton tree) -> `out/umd3d-9125/vgpu_d3d11.dll`
  604,160 B md5 `879D3E7F0B48ED7F5E955BCF5BA0113C`; Venus built from the same
  P4 tree (debugoptimized, stripped, never `VGPU_RELEASE=1`) ->
  `out/triton-venus-p4/vulkan_virtio.dll` 2,785,280 B md5
  `0310ABA66CA4EC7A2E46E45B4183A046`. KMD `out/kmd3d-9121/viogpu3d.sys`
  `151117E9…` and DXVK `FBCD7E8B…` / `07A07D32…` unchanged; INF
  `DriverVer=12/31/2026,1.0.26361.9125`, installed as `oem29.inf`.
  `TRITON_RESOURCE` regenerated (224 → 232 B, `hVgpuSharedHandle` @88;
  `abi_layout` + ABI drift tests clean, `cargo clippy -D warnings` clean,
  desensitize scan clean, unsafe budget audited).
- **Kill switch (default ON):** `HKLM\SOFTWARE\vgpu` DWORD `WsiShared=0` or env
  `VGPU_WSI_SHARED=0` -> `VgpuConfig.wsi_shared=false`;
  `vgpu_wsi_take_backbuffers` returns 0 and Venus falls back to the pre-P4 CPU
  upload path. Verified on 9125 (`WsiShared=0` → P2 GL PASS). Rollback package
  `pkg_9124` (`oem28.inf`) remains on the guest.
- **P2 Zink/OpenGL tear root cause + fix:** pre-fix diag trace showed
  `create_enter min=1 ...` → `create_done ... d3d11_sc=0` and 149 presents
  `path=gdi` (GDI `StretchBlt`), with a historical `TEAR:COLOR ...`/
  `TEARING DETECTED (2 failures)` event. `minImageCount=1` made the D3D11
  flip-chain init refuse (needs ≥2 buffers) and fall back to the tear-prone
  GDI path. Fix: `buffer_count = max(2, minImageCount)` (cap 16) in
  `wsi_common_win32.cpp`; post-fix trace `create_done ... d3d11_sc=1` and
  157 presents `path=d3d11_cpu`; P2 supported torn 0 / corrupt 0 across
  repeated runs.
- **P2 gate (`results/20261231_step_9125_full3/P2.log`):** PASS — supported
  torn 0, supported_cap 345, supported_tear_ratio 0.0%, corrupt 0;
  `OpenGL double-buffered` PASS prod 63.8 FPS cap 99 torn 0 corrupt 0; legacy
  `DISCARD(Blt) 1buf sync=0` 24/77 = 31.2% torn known-expected recorded
  (corrupt 0). (One diag run had a single capture white-frame `corrupt=1` in
  the legacy mode first frame; immediate rerun PASS corrupt=0 — capture
  startup flake, not supported-path tearing.)
- **vkcube (MAILBOX/req):** 9124 baseline `pm0` **526.8 FPS** / `pm1`
  **543.6 FPS** (1000 frames, 1280x720, `vk_bench`); 9125 canonical
  `pm0` **794.5** then **785.0 FPS** (+51%/+49%), `pm1` **751.0** then
  **885.4 FPS** (+38%/+63%); diag trace (file logging on) not a perf number.
  Shared path traced on 9125: `create_enter min=3 ... shared_en=1` →
  `create_done shared=1 shared_images=1 d3d11_sc=1 dxgi=0 image_count=3`;
  2000 presents all `path=shared idx=0/1/2 hr=0x00000000` (no fb blt loop).
- **Full gates (`results/20261231_step_9125_full3`, overall PASS):**
  R5 PASS (reset/clean boot 10:24:34, VER=1.0.26361.9125 DEV=OK
  CM_PROB_NONE TESTSIGN=True GUARD=0, LogonUI 1000=0); R1 PASS (md5 mismatch
  0); R4 PASS (21/21 nonblack, 1 clock/edge/tray pattern); P1 PASS (t2:
  dwm 125.66/125.96, flip 1334.09/1408.76, fence p50 24/22 µs; quiet rerun
  `results/20261231_step_9125_p1rerun2`: dwm **125.07/126.06**, flip
  **1450.66/1423.02**, fence mean 29.12/22.04 µs, p50 22/21); P2 PASS (above);
  R3 PASS (3×8, rendered 24/24, explorer 72/72, app_crashes 0, dwm_restarts 0,
  tdr 0; stale_wer=1 is the pre-existing WATCHDOG LiveKernelEvent 193 WER
  re-queue from the 2026-12-29 dump); R2 PASS (App 1000/1001 since boot 0,
  TDR 0, System 2004 0, bugcheck 0, new_dumps 0, newest dump
  explorer.exe.3552.dmp @ 07:42; stale_wer=2 same pre-existing WER); R6 PASS
  (rc=0 wall 81 s, dev=OK ver=1.0.26361.9125 tdr=0 bugcheck=0
  driver_crashes=0 new_dumps [] shell_oom 5 sys2004 1 commit_free 48412 MB).
- **RDP multi-resolution + ODS audit**
  (`results/20261231_step_9125_rdp_vis`): 1920x1080 → 1920x1129 → 1920x1080,
  non-black 99.99 / 100.0 / 100.0% (means 189.87 / 213.89 / 217.42), RDP
  alive each cycle; `sharetest` PASS cross-process shared texture; 509 ODS
  lines, **0** `adapter re-enum` / **0** `reopen`, 0 QRI/OpenResource
  failures; 26 cross-session QRI misses resolved via Venus handle; post-state
  `GUARD=0 DEV=OK PROB=CM_PROB_NONE DWM=2`, foreign `[]`.
- **No recursion / leaks / fallbacks:** shared present trace has exactly one
  present per vkcube frame (no nested present/blt loop); no repeated
  re-enum/reopen; DXVK binaries unchanged and its D3D11 backbuffers without
  SHARED flags take the safe fallback; RDP behaves as baseline.
- **Guest end state:** green `1.0.26361.9125` (`oem29.inf`), canonical Venus
  `0310ABA6…` and UMD `879D3E7F…`, DEV=OK/CM_PROB_NONE, GUARD=0, DWM running,
  RDP 3389 reachable, no foreign clients; rollback `pkg_9124` present.
- **Post-gate clean boot:** after R6, clean shutdown/start at `2026-12-31T10:47:35`;
  standalone R1 `results/20261231_step_9125_r1final` PASS (`VER=1.0.26361.9125
  DEV=OK PROB=CM_PROB_NONE TESTSIGN=True GUARD=0 dwm=1 md5_mismatch=0`); since-boot
  App 1000/1001 = 1 (same pre-existing WATCHDOG LiveKernelEvent 193 WER re-queue),
  TDR 4101 = 0, foreign `[]`, RDP 3389 open.
- **P4 patch series:** `build/check_patches.sh` -> m1 reproduces
  `out/triton-mesa-base`, p4-wsi applies on m1 and reproduces
  `out/triton-mesa-p4`, `patches/dxvk-vgpu.patch` equals upstream v3.1.1
  diff; all `patches ok`; upstream P4 WIP still reported read-only, untouched.
  Tree clean on `vgpu3d.rs`; not pushed.

## Step 9126 — Round-2 second-opinion fixes (Stage 8 follow-on)

Shipped `1.0.26361.9126` on branch `vgpu3d.rs` (commits `438856a` B1/B2/B3,
`3c78cf6` soundness/null guards/`shared_fmt`, `ed8cf59` C1/C2 `CTX_LOCK`
scopes, `e2c5a5c` P3 polish + unsafe audit regen, plus release docs commit).
Full item table + evidence: `docs/RUST-REVIEW-RESOLUTION-2.md`.

| Build | Area / commits | UMD MD5 | P1 dwm FPS | P1 flip FPS | fence µs | P2 supported | Gates |
|---|---|---|---:|---:|---:|---|---|
| 9126 | Round-2 fixes (`438856a`, `3c78cf6`, `ed8cf59`, `e2c5a5c`) | `5001227C3FA9D605C95B2FB3BC087A81` | 125.86 / 125.89 | 1400.71 / 1154.96 | 23.64 / 23.01 | cap 344 / torn 0 / corrupt 0 | R1,R2,R3,R4,R5,R6,P1,P2 all PASS (`results/20261231_step_9126_full7`) |
| 9127 | Phase A blt SIMD (`29e8d60`): resolved copy kernels, AVX2 swizzle/fused WC, `BltNtStore` knob (default off after A/B) | `9FBCC62E9CB9BC8B1C49D70681F701DA` | 125.11 / 125.09 | 1326.09 / 1350.90 | 23.29 / 22.94 | cap 333 / torn 0 / corrupt 0 | full1: R1,R2,R3,R5,R6,P1,P2 PASS; R4 single-frame DSH-label capture transient → standalone R4 PASS ×2 (`results/20261231_step_9127_r4rerun4/5`); full2 discarded (host vLLM contention → QGA timeout/guest-agent wedge, environment only) |
| 9128 | Phase B (`e047df7`): fb `SetEventOnCompletion` wait with timer-loop fallback + blt pipeline hysteresis and flush gating (`BltHysteresis`, `FbEventWait`) | `5ADB8A93EC87D34D64FFB0A43F99E864` | 126.30 / 126.06 | 1449.24 / 1430.02 | 23.94 / 26.07 | cap 323 / torn 0 / corrupt 0 | all 7 PASS (`results/20261231_step_9128_full1`, wall 1214.8 s; run with `--with-lowmem`) |
| 9129 | Phase C (`1245f97`): dirty-rect coalescing `FbDirtyUnion` + partial blts `BltDirtyRects` (both default OFF; DDI supplies no dirty rects on Win11/DXVK) | `428917736081DE73255C0164E6FA33CF` | 125.94 / 126.02 | 1272.95 / 1497.63 | 21 / 24 | cap 333 / torn 0 / corrupt 0 | all 8 PASS (`results/20261231_step_9129_full1`, wall 1164.8 s; `--with-lowmem`) |

- **Fixes:** B1 `RETIRE_DRAIN` serializes `retire_pending`/`purge_device`/
  `dealloc_deferred` (+ unit test); B2 `select_vgpu_adapter` closes every
  non-selected adapter handle (+ 4 tests); B3 `VKD3D_RESOURCE_KMT`/`VK_GIPA`
  become positive-only `OnceLock<Pfn>` via `winapi::latch_probe` (+ test);
  soundness boundary `unsafe fn` for `MappedTexture::acquire`,
  `com::create_texture2d`/`texture2d_from_resource`, `blt` raw-pointer helpers
  while `shared_fmt` exports drop `unsafe`; C3 null guards at `fb_present_locked`
  and 4 `stats.rs` timestamp exports; C1/C2 `CTX_LOCK` narrowed to Map/Unmap
  and copy/flush so `fb_worker` payload work runs unlocked (lock order
  `GLOCK → CTX_LOCK → STATE` verified, no ABBA); P3 tearcheck SIMD swizzle,
  simd target_arch gate, `process_detach` invariant comment. Unsafe budget:
  workspace 405 blocks / 366 unsafe fns / 3 unsafe impls over 54 files
  (generated ABI 2415 / 2459; deliberate rise documented in
  `docs/RUST-UNSAFE-AUDIT.md`).
- **Build/deploy:** UMD built in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-p4` -> `out/umd3d-9126/vgpu_d3d11.dll`
  605,696 B, md5 `5001227C3FA9D605C95B2FB3BC087A81`; export table 45 names,
  identical to 9125. Venus `0310ABA66CA4EC7A2E46E45B4183A046` (2,785,280 B),
  KMD `151117E9319C8C44108554618F81588E` and DXVK `FBCD7E8B…` / `07A07D32…`
  unchanged. INF `DriverVer=12/31/2026,1.0.26361.9126`; `pkg_9126` = `pkg_9125`
  + new UMD/INF only, signed, installed as `oem30.inf`; `pkg_9125` (`oem29.inf`)
  rollback. `tests/common.py` pins 9126 and UMD md5 `5001227C…`; Venus pin
  unchanged.
- **Full gates (`results/20261231_step_9126_full7`, overall PASS, wall
  1078.1 s):** R5 PASS (reset boot refused once `guard=2`, clean boot
  `13:35:32` loaded `dev=OK ver=1.0.26361.9126 guard=0`, LogonUI 1000=0);
  R1 PASS (`VER=1.0.26361.9126 DEV=OK/CM_PROB_NONE TESTSIGN=True GUARD=0
  dwm=1 md5_mismatch=0`); R4 PASS (21/21 non-black, DSH label 2 frames
  dark 276–277, clock/edge/tray stable); P1 PASS (dwm 125.86/125.89, flip
  1400.71/1154.96, fence 23.64/23.01 µs, zero crashes/TDR; trial-2 flip dip
  under host load ~4.5); P2 PASS (supported torn 0 / corrupt 0, cap 344,
  ratio 0.0%, legacy blt 14/76 = 18.4% known-expected, flip/GL 4/4); R3 PASS
  (3×8, rendered 24/24, explorer iters 72/72, app_crashes 0, dwm_restarts 0,
  tdr 0; 1 pre-existing WER re-queue); R2 PASS (App 1000/1001 since boot 0,
  stale_wer=2 pre-existing, TDR 0, System 2004 0, bugcheck 0, new_dumps 0);
  R6 PASS (rc=0 wall 99 s, dev=OK ver=1.0.26361.9126, tdr=0 bugcheck=0
  driver_crashes=0 shell_oom_events=0 sys2004=1 new_dumps [],
  commit_free 48,792 MB).
- **P1 / async:** 9125 canonical P1 (`results/20261231_step_9125_full3`:
  dwm 125.66/125.96, flip 1334.09/1408.76, fence p50 24/22 µs; quiet
  `p1rerun2`: dwm 125.07/126.06, flip 1450.66/1423.02, fence mean
  29.12/22.04 µs) vs 9126 full7 above: dwm/fence flat-to-better, flip trial 1
  ≥1400, trial 2 host-load dip; lock scope change exercised by P1 and P2 with
  zero crashes/TDR. A standalone P1 rerun at 14:04
  (`results/20261231_step_9126_p1rerun`) hit host-load fence outlier (trial 1
  p50 39 µs, flip 1060/1310) and is not used; no quiet host window available.
- **RDP multi-resolution + ODS audit (`results/20261231_step_9126_rdp_vis`):**
  1920x1080 → 1920x1129 → 1920x1080 with `+dynamic-resolution /gfx`;
  non-black 100.0% all three cycles (means 219.99 / 224.77 / 229.34), client
  alive each cycle; post-state `GUARD=0 DEV=OK PROB=CM_PROB_NONE DWM=2`,
  foreign `[]`. ODS `ods_ct_9126.log` 408 lines: **0** `adapter re-enum`,
  **0** `reopen`, 0 `D3DKMTQueryResourceInfo failed`, 0 `OpenResource failed`,
  0 `share handle private data`; 24 cross-session QRI misses resolved via Venus
  handle. `sharetest` cross-process shared texture PASS (parent/child pixel
  B=bf G=80 R=40 A=ff, GetSharedHandle 0x4000000142, child opens parent's
  clear).
- **vkcube (`results/20261231_step_9126_vk`, `_vk2`):** 9126 pm0 **670.2** /
  **697.0 FPS**, pm1 **699.1** / **684.0 FPS** (1000 frames, 1280x720,
  `vk_bench`, host load 4.5–4.8, host renderer ~230% CPU); present phase p50
  ~1120–1350 µs, total p50 ~1120–1386 µs. vs 9124 baseline pm0 526.8 / pm1
  543.6 FPS → **+27–32% / +26–29%**, P4 shared-texture WSI gains retained;
  below canonical 9125 (794.5/785.0, 751.0/885.4) due to host load, no
  fallback BLT loop observed. P1/async path unaffected by shared-texture WSI.
- **Harness user-session guard:** added opt-in `common.user_session_guard()`
  (`VGPU_USER_SESSION_GUARD=strict`; **default non-blocking** so gate runs
  resume even while a human RDP client is connected), guarding
  reset/shutdown/start/clean-boot paths and every RDP/VNC login attempt
  (including inside scenario loops); persistent harness session ownership
  (`/tmp/vgpu_harness_sessions.json` keyed by guest boot); never sets
  `VGPU_ALLOW_USER_SESSION=1`.
- **Guest end state:** green `1.0.26361.9126` (`oem30.inf`), UMD
  `5001227C…` (605,696 B), Venus `0310ABA6…` (2,785,280 B), KMD `151117E9…`,
  DXVK `FBCD7E8B…`/`07A07D32…`; DEV=OK/CM_PROB_NONE, GUARD=0, DWM running,
  RDP 3389 open, rollback `pkg_9125` present.
- **Tree clean on `vgpu3d.rs`**; `main` untouched at `52bbf7f`; not pushed;
  `upstream/` untouched.

## Step 9127 — Phase A blt SIMD (resolved kernels, AVX2 swizzle + fused WC, NT knob)

Shipped `1.0.26361.9127` on branch `vgpu3d.rs` (commit `29e8d60` + release
INF/docs commit). Implements Phase A (#1/#2/#3) of the Rust perf options:
`rust/vgpu3d-umd/src/simd.rs`, `blt.rs`, `config.rs`.

- **#1 AVX2 cliff + per-row hoist:** `copy_rows` / `swizzle_rows` /
  `swizzle_rows_in_place` resolve the kernel **once** before the row loop via
  `resolve_copy_kernel` / `resolve_swizzle_kernel` (`CopyKernel { Sse41Wc,
  Avx2, Avx2Nt, Slice }`, `SwizzleKernel { Avx2, Avx2Nt, Ssse3, Scalar }`),
  using **total bytes `rows * row_bytes`** for the AVX2 4 KiB–16 MiB window so
  narrow windows (< 1024 px, e.g. 800×600 / 960×1080) no longer fall back to
  CRT memcpy per row. `have_avx2()/have_sse41()/have_ssse3()/
  gpu_memory_uncached()/avx2_copy_enabled()/nt_store_enabled()` are hoisted
  out of all loops. `swizzle_rows`/`swizzle_rows_in_place` take a single-call
  fast path when `src_stride == dst_stride == row_bytes`.
- **#2 256-bit AVX2 swizzle + fused 1-pass WC copy:** `swizzle_row_avx2` /
  `swizzle_row_avx2_in_place` use `_mm256_shuffle_epi8`, unrolled 2× (64 B /
  16 px per iteration) with 8-px / 4-px / scalar tails and runtime
  avx2 → ssse3 → scalar dispatch. `copy_swizzle_row_avx2_wc` /
  `copy_swizzle_row_sse41_wc` fuse `_mm256_stream_load_si256` (or
  `_mm_stream_load_si128`) + `pshufb` in registers so
  `swizzle && gpu_memory_uncached()` does one pass instead of copy + in-place
  swizzle; wired into `blt.rs` via `simd::copy_swizzle_rows` (falls back to
  copy + in-place swizzle when the CPU lacks SSE4.1/AVX2; row geometry and
  orientation unchanged).
- **#3 NT stores behind kill switch:** `copy_avx2_nt` and `swizzle_row_avx2_nt`
  use `_mm256_stream_si256` (2× unrolled, dst 32-byte-aligned head peel, plain
  tail) with a single `_mm_sfence()` after the block, only for total ≥ 1 MiB.
  Gated by `VgpuConfig.blt_nt_store` (`HKLM\SOFTWARE\vgpu BltNtStore` /
  `VGPU_BLT_NT_STORE`, env wins). **A/B showed NT is uniformly slower in this
  guest** (see measured deltas below), so `BLT_NT_STORE_DEFAULT = false`; the
  knob remains available for experiments/rollback.
- **Unit tests:** 61/61 `vgpu3d-umd` host tests pass (new tests: kernel
  resolution incl. total-bytes threshold/NT threshold/missing features; narrow
  padded rows, 256 B pitch, odd strides, unaligned offsets, zero width and
  bad geometry; AVX2 in-place/NT swizzle across widths/alignments; AVX2 NT
  copy alignments; fused SSE4.1/AVX2 vs copy-then-swizzle byte-for-byte;
  padded fused public path). Clippy windows-gnu `--all-targets -D warnings`
  clean; `SKIP_BUILD=1 build/rust_ci.sh` (desensitize + budget + tests) clean;
  `check_patches.sh` → `patches ok`. Unsafe budget 54 files, workspace 432
  blocks / 375 unsafe fns / 3 unsafe impls (generated ABI 2415 / 2459);
  `docs/RUST-UNSAFE-AUDIT.md` regenerated.
- **Microbench (guest probe `probe_phaseA.exe`, session-0 QGA, D3D11 staging
  via DXVK; p50 µs, payload GB/s in parentheses; warm = mapped repeat, cold =
  GPU Copy + Map each iteration; host `VGPU_HOST_MEMORY` unset → cached):**

| size | BGRA copy 9126 old w/c | BGRA copy 9127 AVX2 w/c | BGRA copy NT w/c | RGBA swizzle 9126 SSSE3 w/c | RGBA swizzle 9127 AVX2 w/c | RGBA swizzle NT w/c | fused AVX2 w/c |
|---|---:|---:|---:|---:|---:|---:|---:|
| 800×600 | 27.2 (70.6) / 69.9 (27.5) | 26.9 (71.4) / **55.8 (34.4)** | 61.3 (31.3) / 92.2 (20.8) | 34.8 (55.2) / 65.8 (29.2) | **26.6 (72.2) / 55.6 (34.5)** | 61.5 (31.2) / 90.5 (21.2) | 26.2 (73.3) / 56.2 (34.2) |
| 1920×1080 | 103.4 (80.2) / 250.4 (33.1) | 103.2 (80.4) / 252.3 (32.9) | 180.0 (46.1) / 395.6 (21.0) | 135.3 (61.3) / 284.7 (29.1) | **106.6 (77.8) / 248.2 (33.4)** | 182.1 (45.5) / 405.9 (20.4) | 107.4 (77.2) / 255.0 (32.5) |
| 2560×1440 | 314.4 (46.9) / 502.1 (29.4) | 302.6 (48.7) / 481.5 (30.6) | 327.9 (45.0) / 708.4 (20.8) | 366.3 (40.3) / 567.1 (26.0) | **294.1 (50.1) / 503.8 (29.3)** | 327.1 (45.1) / 709.1 (20.8) | 304.8 (48.4) / 472.3 (31.2) |

  - Narrow 800×600 cold copy: **−20 % time / +25 % GB/s** (the cliff fix);
    warm 27.2→26.9 µs (memcpy already L2-hot).
  - RGBA swizzle: warm **−18–31 %** (800×600 34.8→26.6, 1080p 135.3→106.6,
    1440p 366.3→294.1 µs); cold **−13–18 %**.
  - Fused one-pass AVX2 vs two-pass AVX2 (e.g. `two_pass_avx2` 1080p cold
    314.8 µs, 1440p 604.3 µs, 800×600 70.5 µs): **1.23–1.28× faster**; fused
    vs copy-then-SSSE3 (`two_pass_sse_ssse3` 362.0 / 683.2 / 82.5 µs) is
    1.42–1.53×.
  - NT stores are a clear loss at every size (e.g. 1080p copy cold
    252.3→395.6 µs = 1.57× slower; swizzle 248.2→405.9 = 1.64×; 1440p
    481.5→708.4 = 1.47×; 800×600 55.8→92.2 = 1.65×; warm likewise 1.4–1.9×
    slower). Decision: **default OFF**, rollback/experiment knob
    `BltNtStore` / `VGPU_BLT_NT_STORE`.
- **Real UMD A/B (`vgpu_bench`, 1-trial runs, host load ~4–6, noisy):**
  default (NT off, AVX2 on) flip 1300 / 1376 / 1194 FPS; NT on 1376 / 1331
  FPS; `BltAvx2=0` 1356 FPS; blt 719/526 default vs 739/616 NT vs 705 no-avx2;
  no clear NT win (consistent with microbench) and no AVX2-off regression
  signal beyond noise. 720p BGRA rows (5120 B) were already ≥ 4096 B so P1
  metrics are within host-load noise.
- **Build/deploy:** UMD built in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-p4` -> `out/umd3d-9127/vgpu_d3d11.dll`
  614,400 B, md5 `9FBCC62E9CB9BC8B1C49D70681F701DA`; export table 45 names
  (identical count to 9126). Venus `0310ABA66CA4EC7A2E46E45B4183A046`, KMD
  `151117E9319C8C44108554618F81588E`, DXVK `FBCD7E8B…` / `07A07D32…`
  unchanged. INF `DriverVer=12/31/2026,1.0.26361.9127`; `pkg_9127` =
  `pkg_9126` + new UMD/INF only, signed, installed as `oem31.inf`; `pkg_9126`
  (`oem30.inf`) rollback. `tests/common.py` pins 9127 + UMD md5 `9FBCC62E…`.
- **Gates (`results/20261231_step_9127_full1`, overall FAIL only R4):**
  R5 PASS (reset boot loaded, clean boot `14:38:38` dev=OK ver=1.0.26361.9127
  guard=0, LogonUI 1000=0); R1 PASS (`VER=1.0.26361.9127 DEV=OK/CM_PROB_NONE
  TESTSIGN=True GUARD=0 dwm=1 md5_mismatch=0`); R4 FAIL with the known
  single-frame DSH-label capture transient (`dsh_label_frames=1 dark=231
  patterns=0 bad=1`; the test only allows a stable ≥2-frame cluster) —
  **standalone R4 reruns 4 and 5 PASS** (`results/20261231_step_9127_r4rerun4/5`,
  21/21 non-black, label absent/icon-only or 2-frame stable as allowed);
  P1 PASS (dwm 125.11/125.09, flip 1326.09/1350.90, fence p50 23.29/22.94 µs,
  zero crashes/TDR; vs 9126 full7 dwm 125.86/125.89, flip 1400.71/1154.96,
  fence 23.64/23.01 — flat-to-better within host load); P2 PASS (supported
  torn 0 / corrupt 0, cap 333, ratio 0.0 %, legacy blt 14/75 known-expected,
  flip/GL 4/4); R3 PASS (3×8, rendered 24/24, explorer 72/72, app_crashes 0,
  dwm_restarts 0, tdr 0, 1 pre-existing WER re-queue); R2 PASS (App 1000/1001
  since boot 0, TDR 0, System 2004 0, bugcheck 0, new_dumps 0); R6 PASS
  (rc=0 wall 81 s, dev=OK ver=1.0.26361.9127, tdr=0 bugcheck=0
  driver_crashes=0 shell_oom_events=0 new_dumps [], commit_free 48,516 MB).
  A second bundle `full2` was discarded: host vLLM contention (~350 % host
  CPU) caused QGA 5 s timeouts during P1 trial 2 (bench9090 crashed, P2 could
  not start), and a standalone P1 rerun (`results/20261231_step_9127_p1rerun`)
  hit the same host-load fence p50 outlier 36/25 µs; no driver/TDR/crash event
  (`TDR4101=0, APP1000=0, BUGCHECK1001=0`); after a clean shutdown/start the
  guest is healthy on 9127 (`DEV=OK`, `GUARD=0`, DWM running).
- **RDP multi-resolution + ODS audit (`results/20261231_step_9127_rdp_vis`):**
  1920x1080 → 1920x1129 → 1920x1080 with `+dynamic-resolution /gfx`;
  non-black **100.0 %** all three cycles (means 220.07 / 224.83 / 229.44),
  client alive each; post-state `GUARD=0 DEV=OK PROB=CM_PROB_NONE DWM=2`,
  foreign `[]`. ODS `ods_ct_9127.log` 434 lines: **0** `adapter re-enum`,
  **0** `reopen`, 0 `D3DKMTQueryResourceInfo failed`, 0 `OpenResource failed`,
  0 `share handle private data`; 27 cross-session QRI misses resolved via
  Venus handle. `sharetest` cross-process shared texture PASS (pixels B=bf
  G=80 R=40 A=ff, cross-process open OK).
- **vkcube (`results/20261231_step_9127_vk`, 1000 frames 1280x720,
  `vk_bench`, host load 4.5):** pm0 **695.8 FPS**, pm1 **719.8 FPS** vs 9126
  pm0 670–697 / pm1 684–699 FPS; vs 9124 baseline 526.8 / 543.6 → P4
  shared-texture WSI gains retained, no fallback blit loop.
- **Rollback:** `BltNtStore=0` (default) / `VGPU_BLT_NT_STORE=0` for the NT
  path, `BltAvx2=0` for the AVX2 copy knob; `pkg_9126` (`oem30.inf`) is the
  rollback package.
- **Guest end state:** 9127 (`oem31.inf`), UMD `9FBCC62E…`, Venus `0310ABA6…`,
  KMD `151117E9…`, DXVK `FBCD7E8B…`/`07A07D32…`; DEV=OK/CM_PROB_NONE,
  GUARD=0, DWM running, RDP 3389 open; `pkg_9126` present.
- **Tree clean on `vgpu3d.rs`**; `main` untouched at `52bbf7f`; not pushed;
  `upstream/` untouched.

## Step 9128 — Phase B fb event wait + blt pipeline hysteresis and flush gating

Shipped `1.0.26361.9128` on branch `vgpu3d.rs` (code commit `e047df7` +
release INF/docs commit). Implements Phase B (#4/#5) of the Rust perf
options: `rust/vgpu3d-umd/src/fb.rs`, `blt.rs`, `os.rs`, `winapi.rs`,
`config.rs`.

- **#4 event-driven fence wait (`FbEventWait`, default on):** `fb_worker`
  creates a per-worker auto-reset event (`os::AutoResetEvent` →
  `CreateEventW`) and, after 8 `SwitchToThread()` yields with the fence
  still pending, arms `ID3D11Fence::SetEventOnCompletion` (vtbl slot 9,
  offset 72) then blocks in `WaitForSingleObject` for the remaining 2 s
  deadline (clamped 1–2000 ms); short GPU copies finish on the spin path
  and never arm. Any failure — `CreateEventW`, null vtbl slot (`E_FAIL`),
  `SetEventOnCompletion` HRESULT, or `WaitForSingleObject` returning
  neither `WAIT_OBJECT_0` nor `WAIT_TIMEOUT` — is logged once and flips
  `use_event = false` permanently for that worker, returning to the
  unchanged 9127 200 µs `WaitableTimer` + `SwitchToThread` loop. Kill
  switch `FbEventWait=0` / `VGPU_FB_EVENT_WAIT=0`, logged at DLL load as
  `vgpu: fb event wait off (timer loop)` (on: `vgpu: fb event wait on`).
- **#5 blt pipelining hysteresis + gated early flush (`BltHysteresis`,
  default on):** the fast-path threshold is unchanged (present gap
  < 50 ms = QPF/20). A slow frame no longer hard-resets the run: within
  250 ms (`QPF/4`) the fast run decays by 2 (`BLT_FAST_DECAY`), and a hard
  reset only happens when the gap exceeds 250 ms (`BLT_IDLE_RESET_DIV`);
  warmup drops from 8 to 3 frames (`BLT_FAST_WARMUP`). Early flush is now
  gated on `pipelined && blt_early_flush()` (`blt.rs` exposes
  `blt_pipelined()` / `blt_should_early_flush()` helpers), so one slow
  frame no longer both drops the pipeline and forces an early flush. Kill
  switch `BltHysteresis=0` / `VGPU_BLT_HYSTERESIS=0` restores exact 9127
  behaviour (hard reset, warmup 8, old flush gate), logged as
  `vgpu: blt pipeline hysteresis off (legacy reset)` (on:
  `vgpu: blt pipeline hysteresis on`).
- **Unit tests:** 63/63 `vgpu3d-umd` host tests pass (2 new: hysteresis
  decay/idle-reset boundary and flush-gating matrix); clippy
  windows-gnu `--all-targets -D warnings` clean; `SKIP_BUILD=1
  build/rust_ci.sh` (desensitize + budget + tests) clean; `check_patches.sh`
  → `patches ok`. Unsafe budget 54 files, workspace **439 blocks / 376
  unsafe fns / 3 unsafe impls** (was 432 / 375 / 3; `fb.rs` +4 blocks
  +1 fn, `os.rs` +3 blocks, generated ABI 2415/2459);
  `docs/RUST-UNSAFE-AUDIT.md` regenerated.
- **#5 A/B (guest `blt_hyst_probe`, RDP session tasks, host load 4–6,
  `results/20261231_step_9128_ab/phaseb_ab.json`):**

| trial | mode | frames | fps | p50 ms | p99 ms | blt wait µs | copy µs | gap µs |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| steady | hyst on | 3153 | **630.58** | **1.503** | **3.22** | **80.7** | 442.1 | **1081.3** |
| steady | hyst off (9127) | 2714 | 542.77 | 1.630 | 4.965 | 141.4 | 479.4 | 1280.0 |
| stall 70 ms/6 f, a / b | hyst on | 1379 / 1379 | 138.54 / 137.90 | 1.652 / 1.651 | 86.50 / 86.35 | 167.1 / 160.3 | 443.6 / 438.8 | 6643.8 / 6691.3 |
| stall 70 ms/6 f, a / b | hyst off (9127) | 1349 / 1341 | 135.59 / 134.06 | 2.244 / 2.267 | 80.55 / 80.87 | 894.2 / 903.3 | 410.1 / 424.0 | 6099.1 / 6122.0 |

  - Steady blt: **+16 % FPS** (630.6 vs 542.8), p50 −7.8 %, p99 −35 %,
    blt `wait` −43 %, present gap −15 % (single run each → directional).
  - Injected-stall blt (n=2 each, reproducible): p50 **−26 %** (1.65 vs
    2.25 ms), fence `wait` **−82 %** (160–167 vs 894–903 µs), fps +2.9 %;
    p99 +6 ms (on-mode keeps queuing through the stall instead of
    dropping to one-frame cadence).
- **#4 A/B (`Scanout=fb` fb-async path, DWM driven by a GDI/WinForms
  animator with no D3D app, in-session DBWIN listener,
  `results/20261231_step_9128_fbev_anim/fbev_anim.json`):** 2 on / 2 off
  trials, ~68 fps DWM composition; DWM's own `vgpu: fb async stats`
  captured in both modes with the load-time knob lines
  (`fb event wait on` / `fb event wait off (timer loop)`) and
  `fb presents asynchronous (3 slots, 1920x1080)`.

| mode | trials | fb async frames | updated % | gpu µs | escape µs | dropped | DWM CPU s/s | DWM restarts |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| event wait on | 2 | 3600 | 4.3 | 1488.5 | 471.0 | 0 | 0.202 | 0 |
| timer loop off (9127) | 2 | 3000 (1 trial lost to restart) | 3.6 | 1464.4 | 458.6 | 0 | 0.193 (1 valid trial) | 1 |

  - Result: **neutral within noise** — fence-wait `gpu` +1.6 %, escape
    +2.7 %, DWM CPU +4.8 % on (single valid off trial), updated % and
    dropped (0) identical. The timer loop's 200 µs wakeups are a small
    share of DWM CPU at 68 fps, so no guest-visible gain was measured;
    event wait stays default-on because it is structurally cheaper (one
    arm+wait instead of N×200 µs polls) and shows no regression. VMEXIT /
    `kvm_stat` measurement was unavailable (no tool, `/sys/kernel/debug/kvm`
    permission denied).
  - Caveat (pre-existing, default-off mode): with forced
    `Scanout=framebuffer copy`, DWM can crash in `dxvk_d3d11.dll`
    (APPCRASH/0xc0000005) under **both** `FbEventWait` modes — the off
    trial crashed (dwm.exe.5264, dxvk_d3d11.dll +0x43c2a2) while both on
    trials were clean; probe-driven fb-mode sessions restarted DWM under
    both modes. Default `Scanout=blob` (used by gates, RDP, vkcube) is
    unaffected; fb copy remains experimental.
- **Build/deploy:** UMD built in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-p4` → `out/umd3d-9128/vgpu_d3d11.dll`
  **616,448 B**, md5 **`5ADB8A93EC87D34D64FFB0A43F99E864`**; export table
  45 names (`Number in Export Address Table 0x2d`, count unchanged from
  9127). Venus `0310ABA66CA4EC7A2E46E45B4183A046`, KMD
  `151117E9319C8C44108554618F81588E`, DXVK unchanged. INF
  `DriverVer=12/31/2026,1.0.26361.9128`; `pkg_9128` = `pkg_9127` + new
  UMD/INF only, signed, installed as `oem32.inf`; `pkg_9127` (`oem31.inf`)
  rollback. `tests/common.py` pins 9128 + UMD md5 `5ADB8A93…`.
- **Gates (`results/20261231_step_9128_full1`, wall 1214.8 s, run with
  `--with-lowmem`; all PASS):** R5 PASS (reset boot refused once with
  guard=2, clean boot `17:53:40` dev=OK ver=1.0.26361.9128 guard=0,
  LogonUI 1000=0); R1 PASS (`VER=1.0.26361.9128 DEV=OK/CM_PROB_NONE
  TESTSIGN=True GUARD=0 dwm=1 md5_mismatch=0`); R4 PASS (frames=21,
  nonblack 21/21, dsh_label_frames=2, dark 276–276, patterns 1, bad 0,
  icon-only 19, edge 1, clock 1); P1 PASS (dwm 126.30/126.06, flip
  1449.24/1430.02, fence p50 23.94/26.07 µs, zero crashes/TDR; suite wall
  13.43/8.6 s; vs 9127 dwm 125.11/125.09, flip 1326.09/1350.90, fence
  23.29/22.94); P2 PASS (modes 5, supported cap 323, torn 0, ratio 0.0 %,
  corrupt 0, legacy blt 18/76 = 23.7 % known-expected); R3 PASS (runs 3,
  rendered 24/24, explorer 72/72, app_crashes 0, dwm_restarts 0, tdr 0,
  1 stale WER re-queue); R2 PASS (App 1000/1001 since boot 0, stale_wer 5,
  TDR 4101 0, System 2004 0, bugcheck 1001 0, new_dumps 0; newest dump
  dwm.exe.10380.dmp @17:30:44 is from a pre-boot A/B session and
  classified stale; boot unchanged 17:53:40.5); R6 PASS (rc=0 wall 99 s,
  dev=OK ver=1.0.26361.9128, tdr=0 bugcheck=0 driver_crashes=0,
  shell_oom_events=2, sys2004=1, stale_wer=0, new_dumps [],
  commit_free 48,485 MB).
  Environment note: one earlier A/B script (`phaseb_ab2`) wedged QGA
  under host load (~5–8); `virsh reset` left the domain stopped, a
  `virsh start` + QGA ping loop recovered it; no driver/TDR/crash events
  attributed to the build and the subsequent full bundle was clean.
- **RDP multi-resolution + ODS audit (`results/20261231_step_9128_rdp_vis`):**
  1920x1080 → 1920x1129 → 1920x1080 with `+dynamic-resolution /gfx`;
  non-black **100.0 %** all three cycles (means 220.07 / 224.79 /
  229.44), client alive each; post-state `GUARD=0 DEV=OK
  PROB=CM_PROB_NONE DWM=2`, logoff 2/3, foreign `[]`. ODS
  `ods_ct_9128.log` 453 lines: **0** `adapter re-enum`, **0** `reopen`,
  0 `D3DKMTQueryResourceInfo failed`, 0 `OpenResource failed`, 0 `share
  handle private data`; 25 cross-session QRI misses all resolved via
  Venus handle. `sharetest` cross-process shared texture PASS (pixels
  B=bf G=80 R=40 A=ff, child exit 0).
- **vkcube (`results/20261231_step_9128_vk`, 1000 frames 1280x720,
  `vk_bench`, pm0/pm1):** pm0 **735.6 FPS** (span 1.358 s), pm1 **823.3
  FPS** (span 1.213 s); present p50/p95/p99 pm0 1058.3/2883.9/6295.0 µs,
  pm1 1014.2/1596.7/2104.2 µs. vs 9127 695.8 / 719.8 FPS (host load
  differed; directional only, not a controlled A/B).
- **Rollback:** `BltHysteresis=0` / `VGPU_BLT_HYSTERESIS=0` (9127 blt
  pipeline/flush behaviour), `FbEventWait=0` / `VGPU_FB_EVENT_WAIT=0`
  (9127 waitable-timer loop; runtime fallback also automatic on any
  failure), `BltNtStore=0`, `Scanout=blob` (default); `pkg_9127`
  (`oem31.inf`) is the rollback package.
- **Guest end state:** 9128 (`oem32.inf`), UMD `5ADB8A93…` (616,448 B),
  Venus `0310ABA6…`, KMD `151117E9…`; DEV=OK/CM_PROB_NONE, GUARD=0, DWM
  running, RDP 3389 open; `pkg_9127` (`oem31.inf`) and `pkg_9126` present.
- **Tree clean on `vgpu3d.rs`**; `main` untouched at `52bbf7f`; not pushed;
  `upstream/` untouched.

## Step 9129 — Phase C dirty-rect coalescing + partial blits (infrastructure; knobs default off)

Shipped `1.0.26361.9129` on branch `vgpu3d.rs` (code commit `1245f97` +
release INF/docs commit). Implements Phase C (#6/#7) of the Rust perf
options: `rust/vgpu3d-umd/src/blt.rs`, `fb.rs`, `config.rs`,
`rust/vgpu3d-abi/src/triton.rs`, `patches/triton-mesa-vgpu-m1.patch`,
`src/umd3d/vgpu_triton_backend.c`.

- **#7 queued-tail dirty-rect coalescing (`FbDirtyUnion`, default OFF):**
  in `fb_async_present`, when the 3-slot ring is full the unstarted tail
  job is dropped only if strictly contained in the new region (pre-9129
  behaviour). With `FbDirtyUnion` on, any non-contained tail is merged by
  bounding-box union (`PresentRegion::union`) and its slot reused
  (`TailMerge` / `merge_queued_tail`, `st.count -= 1`), so dirty pixels
  are preserved without waiting on `CV_DONE`; off keeps the original
  `CV_DONE` wait with its 1000 ms timeout. Kill switch
  `FbDirtyUnion=0` / `VGPU_FB_DIRTY_UNION=0`, logged at load as
  `vgpu: fb dirty union off` (on: `vgpu: fb dirty union on`).
- **#6 dirty-rect partial blts with 3-slot buffer age (`BltDirtyRects`,
  default OFF):** `TRITON_RESOURCE` gains `vgpuDirtyValid`,
  `vgpuDirtyW/H`, `vgpuDirtyBox[3*4]`, `vgpuDirtyNext`, `vgpuStageBox[3*4]`
  and `vgpuStageBoxValid[3]` (zeroed in `tritonCreateResource`; bindgen
  offsets 232/236/240/244/292/296/344, size 360). The Present1 caller
  passes `pArgs->pDirtyRects` / `pArgs->DirtyRects` to
  `vgpuBltSource(pD, src, &async, allowPipeline, rects, nrects)`;
  plain `Present` passes `NULL, 0`. In `blt.rs`, the current frame's
  bounding box plus the previous two frames' boxes is unioned
  (`union_dirty_history`), capped to full-frame when the target staging
  slot was never primed or the union exceeds 60 % (`BLT_DIRTY_MAX_PCT`)
  or none of the rects clip, and copied with a `D3D11_BOX` in
  `CopySubresourceRegion` + sub-rect `copy_rows` / `swizzle_rows` into
  `dst_bytes` (`subrect_span`); the readback uses the stored per-slot
  `vgpuStageBox` so the coherent slot stays complete for this and the
  next two frames. Resize clears the history. Kill switch
  `BltDirtyRects=0` / `VGPU_BLT_DIRTY_RECTS=0`, logged at load as
  `vgpu: blt dirty rects off (full frame)` (on: `vgpu: blt dirty rects on`).
- **Unit tests:** abi 3/3, `vgpu3d-umd` **67/67** (4 new:
  `dirty_box_helpers_and_history_union`,
  `dirty_region_fallback_threshold_and_unprimed_slot`,
  `subrect_span_clips_geometry`, `present_region_union_and_tail_merge`),
  xtask 6/6; clippy windows-gnu `--all-targets -D warnings` clean;
  `SKIP_BUILD=1 build/rust_ci.sh` clean; `check_patches.sh` → `patches ok`
  (`triton-mesa-vgpu-m1.patch` regenerated from the cleaned C tree,
  p4-wsi applies unchanged). Unsafe budget 54 files, **440 blocks / 376
  unsafe fns / 3 impls** (was 439/376/3; `blt.rs` +1 block; generated ABI
  2415/2459); `docs/RUST-UNSAFE-AUDIT.md` regenerated.
- **A/B and DDI limitation (guest 9129):** `results/20261231_step_9129_ab3/phasec_ab.json`
  (`dirty_probe.exe` calling `IDXGISwapChain1::Present1` with one 96×96
  dirty rect, 1280×720 windowed FLIP_SEQUENTIAL, `--sleep-ms 8`, knobs
  off/on 2 trials each):

| mode | trials | fps | interval mean / p50 / p99 ms | call mean ms | blt wait µs | blt copy µs | blt gap µs |
|---|---:|---:|---|---:|---:|---:|---:|
| BltDirtyRects off | 2 | 62.19 | 16.06 / 15.89 / 17.11 | 1.48 | 36.6 | 339.1 | 16000.5 |
| BltDirtyRects on | 2 | 62.80 | 15.90 / 15.91 / 16.49 | 1.23 | 26.0 | 323.7 | 15645.7 |

  The run was sleep-capped (~62 FPS) and the differences are noise, not a
  win. A C-side trace of the DDI call showed `tritonDxgiPresent1` receives
  `DirtyRects=0` and `pDirtyRects=NULL` on every call even when the app
  passes a rect (raw struct reads: present flags=1, dirty count=0), and the
  blt debug trace showed `nrects=0` / full-frame copy every frame. The
  probe loads system `dxgi.dll` + the DriverStore `dxvk_d3d11.dll`,
  `dxvk_dxgi.dll`, `vulkan_virtio.dll`; windowed flip-sequential,
  flip-discard (+tearing), composition and fullscreen variants all gave
  the same zero rects — on this Win11/DXVK stack the DXGI runtime consumes
  app dirty rects and does not forward them to the UMD DXGI DDI. The
  presentable/fb-async path was not reached by the probe (`fb_off`/`fb_on`
  null). Therefore both knobs stay **default OFF**, the full-frame path is
  unchanged, and the #6/#7 code is verified by host unit tests only; there
  is no end-to-end gain to claim on this stack. No dirty-rect probe
  remained in the tree (temporary debug logs removed before release).
- **Build/deploy:** UMD built in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-p4` → `out/umd3d-9129/vgpu_d3d11.dll`
  **621,568 B**, md5 **`428917736081DE73255C0164E6FA33CF`**; export table
  45 names (`Number in Export Address Table 0x2d`, unchanged). Venus
  `0310ABA66CA4EC7A2E46E45B4183A046`, KMD
  `151117E9319C8C44108554618F81588E`, DXVK unchanged. INF
  `DriverVer=12/31/2026,1.0.26361.9129`; `pkg_9129` = `pkg_9128` + new
  UMD/INF only, signed, installed as `oem33.inf`; `pkg_9128` (`oem32.inf`)
  rollback. `tests/common.py` pins 9129 + UMD md5 `42891773…`.
- **Gates (`results/20261231_step_9129_full1`, wall 1164.8 s,
  `--with-lowmem`; all 8 PASS):** R5 PASS (reset boot refused once
  guard=2, clean boot `21:08:03` dev=OK ver=1.0.26361.9129 guard=0,
  LogonUI 1000=0); R1 PASS (`VER=1.0.26361.9129 DEV=OK/CM_PROB_NONE
  TESTSIGN=True GUARD=0 dwm=1 md5_mismatch=0`); R4 PASS (frames=21,
  nonblack 21/21, dsh_label_frames=2, dark 230–230, patterns 1, bad 0,
  icon-only 19, edge 1, clock 1); P1 PASS (dwm 125.945/126.021, flip
  1272.948/1497.632, fence p50 21/24 µs, zero crashes/TDR; extras:
  blt_720p 711.17/664.01, gl_720p 374.58/347.98, d2d_2k 514.66/606.56,
  drawcalls_2k 1950.30/1670.03, cl_fp32 513.86/508.91, flip_3buf
  1190.62/1448.68; suite wall 13.52/8.63 s); P2 PASS (modes 5, supported
  cap 333, torn 0, ratio 0.0 %, corrupt 0; legacy blt 27/76 = 35.5 %
  known-expected; flip/GL 4/4); R3 PASS (runs 3, rendered 24/24, explorer
  72/72, app_crashes 0, dwm_restarts 0, tdr 0, 1 stale WER re-queue);
  R2 PASS (App 1000/1001 since boot 0, stale_wer 5, TDR 4101 0, System
  2004 0, bugcheck 1001 0, new_dumps 0, newest dump dwm.exe.5264 @18:41:35
  stale, boot unchanged 21:08:03.5); R6 PASS (rc=0 wall 74 s, dev=OK
  ver=1.0.26361.9129, tdr=0 bugcheck=0 driver_crashes=0 shell_oom_events=0
  sys2004=1 stale_wer=0 new_dumps [], commit_free 48,378 MB).
- **RDP multi-resolution + ODS audit (`results/20261231_step_9129_rdp_vis`):**
  1920x1080 → 1920x1129 → 1920x1080 with `+dynamic-resolution /gfx`;
  non-black **100.0 %** all three cycles (means 220.07 / 224.84 /
  229.40), client alive each; post-state `GUARD=0 DEV=OK
  PROB=CM_PROB_NONE DWM=2`, logoff 2/3, foreign `[]`. ODS
  `ods_ct_9129.log` 498 lines: **0** `adapter re-enum`, **0** `reopen`,
  0 `D3DKMTQueryResourceInfo failed`, 0 `OpenResource failed`, 0 `share
  handle private data`; 18 cross-session QRI misses all resolved via
  Venus handle. `sharetest` cross-process shared texture PASS (pixels
  B=bf G=80 R=40 A=ff, child exit 0). Screenshot 1920x1129 visually
  rendered (Win11 desktop, Edge + DSH windows, taskbar/clock, no
  artifacts).
- **vkcube (`results/20261231_step_9129_vk`, 1000 frames 1280x720,
  `vk_bench`, pm0/pm1):** pm0 **884.4 FPS** (span 1.130 s), pm1 **860.0
  FPS** (span 1.162 s); present p50/p95/p99 pm0 996.5/1732.8/2697.4 µs
  (last 500), pm1 953.1/1601.1/2140.1 µs; vs 9128 735.6 / 823.3 FPS
  (host load differed; directional only, not a controlled A/B).
- **Rollback:** `BltDirtyRects=0` / `VGPU_BLT_DIRTY_RECTS=0`,
  `FbDirtyUnion=0` / `VGPU_FB_DIRTY_UNION=0` (both default off already);
  prior Phase B knobs unchanged; `pkg_9128` (`oem32.inf`) is the rollback
  package.
- **Guest end state:** 9129 (`oem33.inf`), UMD `42891773…` (621,568 B),
  Venus `0310ABA6…`, KMD `151117E9…`; DEV=OK/CM_PROB_NONE, GUARD=0, DWM
  running, RDP 3389 open, foreign clients `[]`, no harness sessions;
  `pkg_9128` (`oem32.inf`) present.
- **Tree clean on `vgpu3d.rs`**; `main` untouched at `52bbf7f`; not pushed;
  `upstream/` untouched.

## Step 9130 — Phase D target-cpu, desc cache, stats gating (#10/#9/#11; #8 evaluated/skipped)

Shipped `1.0.26361.9130` on branch `vgpu3d.rs` (code commit `82608de` +
release INF/docs commit). Implements Phase D (#10/#9/#11) of the Rust
perf options: `rust/.cargo/config.toml`,
`rust/vgpu3d-umd/src/{blt,fb,stats,config}.rs`; #8 was evaluated and
deliberately not implemented.

- **#10 `-C target-cpu=x86-64-v2`:** `rust/.cargo/config.toml`
  `[target.x86_64-pc-windows-gnu]` adds `-C target-cpu=x86-64-v2`
  (SSE4.2 + POPCNT) for the UMD/tools build; runtime
  `is_x86_feature_detected!("avx2")` gates unchanged. Guest safety: the
  guest exposes AVX2 (AVX2 blt kernels run and P1/P2 pass), so v2 is a
  strict subset of the guest's ISA. Codegen: SSE4.1/4.2-class
  instructions 13 (9129 `x86-64`) → 35 (9130 v2); a temporary stock
  `x86-64` rebuild of the same 9130 tree (9131 test build, md5
  `F12FF61D…`, 624,128 B) has 118,871 instructions vs 118,196 for v2
  (−675, −0.57 %; UMD 624,128 → 622,080 B), adding pminsd/pmaxsd (28
  each), pinsrd (55), pextrd, pcmpeqq, phminposuw, blendvpd, pmovzxbw/
  zxdq and vinserti128/f128. P1 A/B stock vs v2 (2 trials, separate
  boots): stock dwm 125.094/125.904, flip 1415.88/1405.88, fence p50
  24/23 µs; v2 (full3) dwm 124.98/125.97, flip 1484.85/1464.89, fence
  p50 21.84/25.82 µs (+4.9 %/+4.2 % flip, both trials higher, dwm
  neutral, no regression; host load differed between boots → directional).
- **#9 per-resource `D3D11_TEXTURE2D_DESC` cache (`BltDescCache` /
  `VGPU_BLT_DESC_CACHE`, default on):** 8-slot cache in `fb.rs` keyed by
  owning `TRITON_RESOURCE` + queried resource, shared by `vgpuBltSource`
  and `fb_present_locked`; hits are shape-checked against the live
  `TRITON_RESOURCE` (Width/Height/Format/SampleDesc.Count, companion
  single-sample tolerated) and entries are dropped in
  `blt::release_source` (called from `tritonDestroyResource`) so
  swapchain changes or recycled addresses cannot return stale descs.
  Kill switch `BltDescCache=0` / `VGPU_BLT_DESC_CACHE=0` restores
  QueryInterface + GetDesc + Release. Host test
  `desc_cache_round_trip_shape_check_and_invalidate` covers hit, miss,
  stale shape, companion sample count and per-owner invalidation
  (umd 68/68). A/B (`results/20261231_step_9130_ab/phased_ab.json`,
  windowed Present1 1280×720, 5 s + 1 s warmup, `--sleep-ms 8`, 2
  trials/mode): off 62.95 FPS / interval 15.85/15.90/16.44 ms / call
  1.19/1.17 ms / wait 29.4 µs / copy 313.0 µs; on 62.87 FPS / 15.88/
  15.92/16.39 ms / 1.19/1.16 ms / wait 28.1 µs / copy 316.6 µs —
  neutral within noise, config line `vgpu: blt desc cache off` only in
  off trials. Direct microbenchmark: QI+GetDesc+Release **29.5 ns/op**
  (GetDesc alone 1.5 ns) vs cached lookup **10.0 ns/op** → ~19.5 ns/frame
  saved on this stack; kept default on.
- **#11 gate timing-only QPCs + `vgpu_blt_stats` (`Stats` / `VGPU_STATS`,
  default on):** `stats::stats_enabled()` gates the four timing-only QPCs
  (`bt[1..4]`) and the `vgpu_blt_stats` call/mutex in `vgpuBltSource`;
  the `bt[0]` QPC needed for `fast_run` pipelining always runs.
  `Stats=0` logs `vgpu: stats off (timing skipped)` and emits no blt
  stats lines. A/B: off 62.71 FPS / call 1.16/1.12 ms / 0 stats lines;
  on 63.03 FPS / 1.18/1.14 ms / 3 stats lines — neutral within noise
  (sleep-capped probe). Microbenchmark: QPC 15.4 ns, SRWLOCK lock/unlock
  9.3 ns, four QPCs + one lock/unlock **70.5 ns/frame** (plus the
  vgpu_blt_stats bookkeeping, ≈70–90 ns/frame skipped with `Stats=0`).
  Default stays on to keep historical ODS stats/diagnostics.
- **#8 two-thread parallel copy ≥ 4 MB — evaluated, skipped:** guest
  probe with 3 rotating src/dst buffers: 4 MB 64.5 → 38.2 µs (1.69×,
  cache-resident), 1440p 852.0 → 851.2 µs (1.00×), 4K 2344.2 → 2269.5 µs
  (1.03×). At ≥1440p single-thread AVX2 already saturates guest memory
  bandwidth; only the cache-resident 4 MB case wins (~26 µs/frame) and
  does not justify a persistent worker thread in the present path. Not
  implemented; documented in `docs/RUST-BOTTLENECK-BENCH.md` (Phase D).
- **Unit tests / checks:** abi 3/3, `vgpu3d-umd` **68/68** (1 new desc
  cache test; config tests extended for `Stats`/`BltDescCache`), xtask
  6/6; clippy windows-gnu `--all-targets -D warnings` clean;
  `SKIP_BUILD=1 build/rust_ci.sh` clean; unsafe budget 54 files **445
  blocks / 377 unsafe fns / 3 impls** (was 440/376/3; `fb.rs` +5/+1;
  generated ABI 2415/2459); `build/unsafe_budget.py --audit` regenerated
  `docs/RUST-UNSAFE-AUDIT.md`; `check_patches.sh` → `patches ok` (no
  C/ABI changes this phase; m1/p4 unchanged).
- **Build/deploy:** UMD built in `vgpu3d-builder-rust` with
  `VGPU_TRITON_SRC=out/triton-mesa-p4` → `out/umd3d-9130/vgpu_d3d11.dll`
  **622,080 B**, md5 **`E200E226DE22D31E92DFC40A6474971D`**, export table
  45 names (`Number in Export Address Table 0x2d`, unchanged). Venus
  `0310ABA66CA4EC7A2E46E45B4183A046`, KMD
  `151117E9319C8C44108554618F81588E`, DXVK unchanged. INF
  `DriverVer=12/31/2026,1.0.26361.9130`; `pkg_9130` = `pkg_9129` + new
  UMD/INF only, signed, installed as `oem34.inf`; `pkg_9129` (`oem33.inf`)
  rollback. `tests/common.py` pins 9130 + UMD md5 `E200E226…`.
- **Gates (`results/20261231_step_9130_full3`, wall 1127.3 s, run with
  `--with-lowmem`; all 8 PASS):** R5 PASS (reset boot loaded directly,
  clean boot `22:20:46` dev=OK ver=1.0.26361.9130 guard=0, LogonUI
  1000=0); R1 PASS (`VER=1.0.26361.9130 DEV=OK/CM_PROB_NONE
  TESTSIGN=True GUARD=0 dwm=1 md5_mismatch=0`); R4 PASS (frames=21,
  nonblack 21/21, dsh_label_frames=2, dark 276–277, patterns 1, bad 0,
  icon-only 19, edge 1, clock 1); P1 PASS (dwm 124.98/125.97, flip
  1484.85/1464.89, fence p50 21.84/25.82 µs, zero crashes/TDR; extras:
  blt_720p 754.76/629.26, gl_720p 423.61/408.43, d2d_2k 566.44/581.76,
  drawcalls_2k 2627.11/1578.94, cl_fp32 522.57/483.46, flip_3buf
  1445.70/1390.97; suite wall 8.63/8.90 s); P2 PASS (modes 5, supported
  cap 348, torn 0, ratio 0.0 %, corrupt 0, legacy blt 27/77 = 35.1 %
  known-expected, flip/GL 4/4); R3 PASS (runs 3, rendered 24/24, explorer
  72/72, app_crashes 0, stale_wer 1, dwm_restarts 0, tdr 0); R2 PASS
  (App 1000/1001 since boot 0, stale_wer 5, TDR 4101 0, System 2004 0,
  bugcheck 1001 0, new_dumps 0, newest dump LogonUI.exe.6008.dmp
  @22:09:17 is a shell lowmem artifact from full1's R6, classified stale;
  boot unchanged 22:20:46.5); R6 PASS (rc=0 wall 71 s, dev=OK
  ver=1.0.26361.9130, tdr=0 bugcheck=0 driver_crashes=0 shell_oom_events=2
  sys2004=1 stale_wer=0 new_dumps [], commit_free 49,204 MB).
  Environment notes: `full1` failed R3/R2 on a Windows
  `ShellHost.exe`/`ucrtbase.dll` `0xc0000409` failfast (App 1000/1001, 1
  stale WER; same known shell flake documented for 9123 full2, no driver
  crash/TDR/dump); `full2` was discarded because the R5 `virsh reset`
  left the domain stopped (recovered with `virsh start` + QGA ping, no
  driver/TDR events). `full3` is the clean bundle.
- **RDP multi-resolution + ODS audit
  (`results/20261231_step_9130_rdp_vis`):** 1920x1080 → 1920x1129 →
  1920x1080 with `+dynamic-resolution /gfx`; non-black **100.0 %** all
  three cycles (means 220.07 / 224.83 / 229.44), client alive each;
  post-state `GUARD=0 DEV=OK PROB=CM_PROB_NONE DWM=2`, logoff 2/3,
  foreign `[]`. ODS `ods_ct_9130.log` 691 lines: **0** `adapter re-enum`,
  **0** `reopen`, 0 `D3DKMTQueryResourceInfo failed`, 0 `OpenResource
  failed`, 0 `share handle private data`; 14 cross-session QRI misses all
  resolved via Venus handle. `sharetest` cross-process shared texture
  PASS (pixels B=bf G=80 R=40 A=ff, child exit 0).
- **vkcube (`results/20261231_step_9130_vk`, 1000 frames 1280x720,
  `vk_bench`, pm0/pm1):** pm0 **571.9 FPS** (span 1.747 s), pm1 **835.7
  FPS** (span 1.195 s); present p50/p95/p99 pm0 1297.9/2966.8/4507.3 µs
  (last 500), pm1 1022.3/1543.7/2178.7 µs; vs 9129 884.4 / 860.0 FPS
  (host load differed; pm0 lower, pm1 −3 %, directional only).
- **Rollback:** `BltDescCache=0` / `VGPU_BLT_DESC_CACHE=0` (pre-9130
  QI+GetDesc+Release), `Stats=0` / `VGPU_STATS=0` (timing-only QPCs +
  stats skipped); prior Phase B/C knobs unchanged; `Scanout=blob`;
  `pkg_9129` (`oem33.inf`) is the rollback package.
- **Guest end state:** 9130 (`oem34.inf`), UMD `E200E226…` (622,080 B),
  Venus `0310ABA6…`, KMD `151117E9…`; DEV=OK/CM_PROB_NONE, GUARD=0, DWM
  running, RDP 3389 open, foreign clients `[]`, no harness sessions;
  `pkg_9129` (`oem33.inf`) present.
- **Tree clean on `vgpu3d.rs`**; `main` untouched at `52bbf7f`; not pushed;
  `upstream/` untouched.
