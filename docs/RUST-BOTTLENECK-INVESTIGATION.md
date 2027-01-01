# Rust UMD — Phase 8 bottleneck investigation and ranked fixes

Date: 2026-12-30. Guest build **1.0.26361.9110** (full Rust UMD). The stage attribution
used a temporary instrumented UMD (9111) plus an instrumentation patch to `tritonDxgi.c`
(not committed; external tree restored byte-for-byte) and probes kept outside the repo
in the workspace `bottleneck_investigation/` directory. Full report with raw numbers:
workspace `BOTTLENECK-INVESTIGATION-2026-12-30.md`.

## Corrections to the Phase 7 path map

- **No present companion on this host.** `comp_present=0` in every run (all sizes, flip
  and blt, D3D11 and vkcube); `vgpuHostCanRenderLinear()` returns 1 on the AMD RADV host,
  so present-only back buffers are shared LINEAR textures and the companion copy
  (`vgpuHostCanRenderLinear` P3) is already absent. A `skip-companion` A/B is identical
  to baseline. Phase 7's "2 GPU copies (companion + staging)" is therefore **1 GPU
  copy** (staging readback from the shared LINEAR backbuffer) + **2 CPU copies** (UMD
  memcpy into the coherent ring + KMD `CpuBltTo`, the latter only for blt-model).
- Flip-model windowed presents pay a 24–26 µs present callback (`cb`); blt-model pays
  0.56–0.80 ms at 720p and 2.45–3.10 ms at 1080p inside `cb` (synchronous KMD/dxgkrnl
  redirection copy). That is the whole FLIP-vs-BLT slope penalty (b 150 vs 284–619
  µs/MiB) and is outside the Rust UMD.
- Persistent map lock/unlock is 0.0–0.5 µs; early flush is worth ≤3 % at 720p and 0
  elsewhere; pipelining depth 2 is the active lever (depth 0 loses 32–55 % FPS, depth 1
  loses 15 % on flip 720p; blt-model is capped to effective depth 1).

## Stage breakdown (9111 instrumented, medians, µs)

| path | rec+flush | Map wait | CPU memcpy | UMD src | cb | present total | gap | FPS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| flip 1280x720 | 7.2 | 198 | 309 | 514 | 24 | 539 | 59 | 1749 |
| blt 1280x720 | 7.8 | 47 | 269 | 324 | **791** | 1114 | 816 | 882 |
| flip 1920x1080 | 7.6 | 586 | 730 | 1319 | 26 | 1346 | 64 | 723 |
| blt 1920x1080 | 10.0 | 31 | 714 | 820 | **2927** | 3749 | 2954 | 276 |

Skip-stage A/B on the same build (`VGPU_EXP_SKIP`, timing-only, stale output):

| config | flip 720p FPS | flip 1080p FPS | flip src / map / cpu / cb (720p) | blt 720p FPS | blt 1080p FPS | blt cb (720p / 1080p) |
|---|---:|---:|---|---:|---:|---|
| base | 1749 | 723 | 514 / 198 / 309 / 24 | 882 | 276 | 791 / 2927 |
| skip GPU copy | 6538 | 2495 | 98 / 0.5 / 89 / 23 | 1166 | 323 | 650 / 2866 |
| skip CPU memcpy | 2120 | 895 | 416 / 407 / 0 / 23 | 1097 | 330 | 754 / 3018 |
| skip GPU+CPU | 12958 | 11014 | 9 / 0.6 / 0 / 25 | 1673 | 406 | 565 / 2454 |
| skip Map+unmap+copy | 14582 | 15259 | 15 / 0 / 0 / 21 | 1244 | 350 | 767 / 2884 |

- Flip present is 73–77 % one staging-readback chain: GPU staging copy + Map wait +
  cold-source penalty on the CPU copy (417 µs @720p, 982 µs @1080p). The CPU copy's
  marginal cost is ~100/270 µs (19–20 %); the fixed UMD track is ~35 µs (8–15 µs UMD +
  20–26 µs cb), plus ~60 µs app/runtime gap (given).
- BLT present still costs 565/2454 µs in `cb` with all UMD work skipped → KMD/dxgkrnl
  copy, not UMD.
- vkcube: the UMD present (src + cb) is 311–353 µs of a 1.72 ms frame (~18–20 %); the
  WSI CPU round trip (UpdateSubresource 490 µs + `CopyImageToBuffer`/fence wait + async
  handoff) is ~1.3–1.4 ms (~80 %).

## Supporting probes

- `probe_gpucopy`: backbuffer(shared LINEAR)→staging `Copy + Map` p50 **303 / 931 µs**
  (720p/1080p) vs private default-texture→staging (with clear) 180 / 334 µs — the
  linear shared source is 1.7×/2.8× slower.
- `probe_cpucopy` cold staging (GPU copy each iteration): `memcpy` **174 / 396 µs**,
  SSE4.1 streaming 112 / 256, SSE2 113 / 255, **AVX2 106 / 238 µs** (1.65×);
  AVX2 NT 170 / 386; 32 MiB DRAM: memcpy 1537 µs, AVX2 1691, AVX2 NT 1478 (so AVX2 is
  limited to 4 KiB–16 MiB).

## Classification

- **Latency floor (given):** WDDM/DXGI present chain + runtime loop (~35 µs UMD floor +
  ~60 µs gap), DWM/RDP 125 Hz cadence.
- **Reducible latency:** staging GPU copy + Map chain (417/982 µs), UMD CPU memcpy
  (309/730 µs cold), WSI CPU round trip (1.3–1.4 ms of vkcube).
- **Throughput ceiling / implementation:** KMD blt-model callback copy (0.56–3.1 ms,
  2.7–3.4 GB/s payload at 1080p), guest memory-copy bandwidth / iGPU 100 %; the
  virtqueue is not a limit (0 B/s steady state).

## Ranked fixes

| rank | fix | expected gain | risk | effort | files | evidence / status |
|---|---|---|---|---|---|---|
| 1 | **AVX2 staging copy** (`BltAvx2`, default on, 4 KiB–16 MiB, runtime AVX2 detect, memcpy fallback) | **+12–14 %** flip 720p present (1705→1900–1980 FPS); **+3–8 %** 3D flip bench; ~+3–5 % flip 1080p; blt/WSI neutral | low | small | `rust/vgpu3d-umd/src/simd.rs`, budget/audit | cold copy 174→106 µs / 396→238 µs; 3-cycle A/B; R1/R2/R5/P1/P2 PASS (9113). **DONE (separate commit)** |
| 2 | **P4 shared-texture WSI** (remove `CopyImageToBuffer` + `UpdateSubresource` + async round trip) | vkcube 1.72 ms → 0.9–1.1 ms (**+55–90 %**, 900–1100 FPS) | medium | high | `upstream/triton/mesa` (private `out/triton-mesa-p4`) via `patches/triton-mesa-vgpu-m1.patch` + `patches/triton-mesa-vgpu-p4-wsi.patch` | UMD ≤20 % of frame; WSI remainder ~1.3–1.4 ms; **DONE 1.0.26361.9125**: pm0 785–795 vs 527 (+49–51 %), pm1 751–885 vs 544 (+38–63 %); GL tear root cause `minImageCount=1` GDI fallback fixed by 2-buffer flip-chain clamp |
| 3 | **P5 true flip / no-readback windowed present** | remove 417/982 µs staging chain → 2.5–6 kFPS clear; 3D flip +40–90 % | high | high | `blt.rs` + Triton Dxgi + KMD DDI | skip_gpu 6538/2495 FPS, skip_both 35 µs |
| 4 | **Faster shared-LINEAR readback copy** (DXVK/Venus linear→staging path) | match private copy: flip src -22 % @720p, -40 % @1080p | medium | medium | external patch only | bb_copy_map 303/931 vs priv 180/334 µs |
| 5 | **KMD blt-model copy path** (contiguous/SIMD `CpuBltTo`, present serialisation, full-desktop nonlinearity) | blt 1080p 3.75→~1.2–1.4 ms (~2× FPS); blt 720p 1.11→~0.6 ms | medium-high | medium | `src/kmd3d` C++ (out of scope for Rust phases) | `skip_both` cb 565/2454 µs |
| 6 | Deeper blt ring/pipeline (4+, depth 3) | <5 % (already max(GPU,CPU)-bound) | low | small | `blt.rs` | pipe1→pipe2 +15 % already |
| 7 | Early flush / persistent map further work | none (0–3 % noise) | — | — | already default on | knob A/B |

Phase 7 headroom revisions: P3 (linear companion removal) is already in effect (+0
available), P2 at 0 µs, P1 ≤3 %; the AVX2 copy delivers the measured flip-720p gain;
P4 was implemented and shipped as 1.0.26361.9125 (below); P5 and the KMD blt path
hold the remaining large headroom.

## AVX2 prototype — measurement and gates

Same 9113 build, `BltAvx2` on/off, 3 interleaved paired cycles (fresh process per run):
flip 720p present FPS on/off 1902/1705, 1976/1745, 1966*/1732 (mean ms 0.52/0.59,
0.51/0.57) → **+12–14 %**; flip 1080p 697/711, 752/718, 490*/722 → ~+3–5 % on clean
cycles; 3D flip bench 1351/1315, 1431/1324, 1441/1352 → **+3–8 %**; 3D blt neutral
within noise; DWM 125.5–126.3 FPS unchanged. `*` host-load outlier.

Gates on 9113: **R1 PASS** (VER=1.0.26361.9113, DEV=OK/CM_PROB_NONE, md5 match),
**R2 PASS** (0 App 1000/1001, 0 TDR, 0 System 2004, no new dumps), **P1 PASS**
(dwm 125.58/125.91, 3D flip 1323.99/1451.15, fence 21–22 µs, zero crashes/TDR),
**P2 PASS** (supported paths 0 torn, corrupt 0, legacy blt known expected),
**R5 PASS** (reset refused-once then clean boot loaded, guard 0).

Rollback: `HKLM\SOFTWARE\vgpu BltAvx2 = 0` (no redeploy) or restore package `pkg_9110`.
Guest restored to 1.0.26361.9110 after the runs.

## Artifacts

Raw data (not committed): workspace `bottleneck_investigation/` — `raw/{knobs,exp,micro_cold,gpuprobe2,avx2ab,proto_9112,rdp_smoke_9110}/`, `raw/analysis.txt`, `probes/` (`probe_cpucopy.cpp`, `probe_gpucopy.cpp`), `patches/` (`pristine/`, `exp-umd-blt.patch`, `exp-umd-tritonDxgi.patch`), `run_inv.py`, `analyze_inv.py`.

Guest left on 1.0.26361.9110, DEV=OK/CM_PROB_NONE, testsigning Yes, guard 0,
DWMFRAMEINTERVAL=8, Scanout=blob, RDP open and login smoke OK, no leftover sessions,
zero App 1000/TDR since boot.


## Shipped — AVX2 as 1.0.26361.9114

`DriverVer` bumped to `1.0.26361.9114` (`oem50.inf` on the guest); Rust UMD
rebuilt from the branch tip (`9877892`, AVX2 `copy_avx2` default on, registry
knob `BltAvx2`). Package `pkg_9114` cloned from `pkg_9110`; UMD + INF only
(KMD/Venus/DXVK unchanged).

- MD5s: UMD `DAC1D240C9DE82D6665B44CBCDCC4FEF` (585,216 B), KMD
  `52864CE1B0899C5E5D43B151DDD28E64`, Venus `B7742FBF739551F1CBB3FC4FD295FA75`,
  DXVK `FBCD7E8B48078751357F0DF4E682BEA4` / `07A07D328ACC7063C79732A6733FB1FB`.
- Guest: `VER=1.0.26361.9114`, `DEV=OK/CM_PROB_NONE`, testsigning Yes, guard 0,
  DWM loaded the new UMD (R1 md5 match).
- Full gates on 9114 (`rust_parity/step_9114_full`): **R5, R1, R2, R6, P1, P2
  PASS**; P1 dwm 126.17/125.98, 3D flip 1496.76/1405.48 (AVX2 +4–11 % vs the
  1337–1350 baseline), fence p50 22/21 µs, zero crashes/TDR; P2 supported paths
  0 torn/corrupt; R6 lowmem rc=0 dev=OK tdr=0 bugcheck=0. R4 failed with the
  old single-title matcher on the dynamic DSH taskbar title (test fixed
  separately, green re-run recorded in the workspace progress log); R3 failed
  only on host-side `no free X display` from accumulated stale `/tmp/.X*-lock`
  files (harness now cleans stale locks).
- Rollback: `HKLM\SOFTWARE\vgpu BltAvx2=0` (no redeploy) or restore package
  `pkg_9110`; `pkg_9114` remains as the known-good 9114 package.

## Shipped — P4 shared-texture WSI as 1.0.26361.9125

`DriverVer` bumped to `1.0.26361.9125` (`oem29.inf` on the guest); Rust UMD
built with `VGPU_TRITON_SRC=out/triton-mesa-p4` (private P4 tree, m1 +
`patches/triton-mesa-vgpu-p4-wsi.patch`), UMD + INF + Venus DLL only
(KMD/DXVK unchanged). Commits `6cd86d0` (UMD handoff `vgpu_wsi_take_backbuffers`,
`TRITON_RESOURCE.hVgpuSharedHandle`, `WsiShared` kill switch, INF) and
`2b10fe0` (patch series + `check_patches.sh`).

- **Design:** Vulkan WSI imports the DXGI flip-model back buffer as a shared
  KMT texture; the shared present calls `IDXGISwapChain1::Present` directly on
  that buffer (no `UpdateSubresource` / fb blt copy). DXVK's D3D11 path has no
  SHARED MiscFlags and stays on the safe fallback (binaries unchanged).
- **MD5s:** UMD `879D3E7F0B48ED7F5E955BCF5BA0113C` (604,160 B), Venus
  `0310ABA66CA4EC7A2E46E45B4183A046` (2,785,280 B, debugoptimized, stripped,
  never `VGPU_RELEASE=1`), KMD `151117E9319C8C44108554618F81588E`, DXVK
  `FBCD7E8B48078751357F0DF4E682BEA4` / `07A07D328ACC7063C79732A6733FB1FB`.
- **P2 Zink/OpenGL tear root cause:** `minImageCount=1` (Zink/WGL) made the
  D3D11 flip-chain init refuse a 1-buffer chain and fall back to GDI
  `StretchBlt` (`d3d11_sc=0`, `path=gdi`), which DWM sampled mid-blit
  (historical `TEAR:COLOR ... TEARING DETECTED (2 failures)`). Fix
  `buffer_count = max(2, minImageCount)` capped at 16 in
  `wsi_common_win32.cpp` → 2-buffer flip chain (`d3d11_sc=1`,
  `path=d3d11_cpu`); P2 supported torn 0 / corrupt 0.
- **vkcube (canonical 9125, 1000 frames 1280x720):** 9124 baseline pm0 526.8 /
  pm1 543.6 FPS → 9125 pm0 785–795 / pm1 751–885 FPS (+49–51% / +38–63%);
  diag trace verified `path=shared` on 2000 presents (`idx 0/1/2`, `hr=0x0`,
  no nested present/blt loop).
- **Gates (`tests/results/20261231_step_9125_full3`, overall PASS):** R5, R1,
  R4, P1, P2, R3, R2, R6 PASS; P1 full3 dwm 125.66/125.96, flip
  1334.09/1408.76, fence p50 24/22 µs; quiet rerun
  `results/20261231_step_9125_p1rerun2` dwm 125.07/126.06, flip 1450.66/1423.02,
  fence mean 29.12/22.04 µs; P2 supported torn 0 / corrupt 0 (GL 63.8 FPS
  cap 99), legacy 1-buf Blt 31.2% known-expected; R3 24/24 rendered + 72/72
  explorer, dwm_restarts 0, tdr 0; R2 App 1000/1001 since boot 0, new dumps 0
  (stale_wer=2 is the pre-existing WATCHDOG LiveKernelEvent 193 re-queue from
  the 2026-12-29 dump); R6 lowmem rc=0 wall 81 s, tdr=0 bugcheck=0 new_dumps [].
- **RDP multi-res + ODS (`results/20261231_step_9125_rdp_vis`):**
  1920x1080→1920x1129→1920x1080 non-black 99.99/100.0/100.0%, `sharetest`
  PASS, 0 adapter re-enum / 0 reopen, 0 QRI/OpenResource failures, 26
  cross-session QRI misses resolved via Venus handle; GUARD=0 DEV=OK DWM=2.
- **Kill switch (default ON):** `HKLM\SOFTWARE\vgpu WsiShared=0` /
  `VGPU_WSI_SHARED=0` (`VgpuConfig.wsi_shared`) → `vgpu_wsi_take_backbuffers`
  returns 0 and Venus uses the pre-P4 CPU upload path; `WsiShared=0` verified
  on 9125 (P2 GL PASS). Rollback: `pkg_9124` (`oem28.inf`).
- **Patches:** `bash build/check_patches.sh` → `patches ok` (m1 reproduces
  `out/triton-mesa-base`; p4-wsi applies on m1 and reproduces
  `out/triton-mesa-p4`; dxvk patch matches upstream v3.1.1). Upstream dirty
  WIP tree reported read-only and untouched.

## Phase A blt SIMD — shipped as 1.0.26361.9127

Phase A (#1/#2/#3) of `rust-perf-options.md` is implemented in
`simd.rs`/`blt.rs`/`config.rs` (commit `29e8d60`; INF/docs release commit):

- **#1 resolved kernels / cliff fix:** `copy_rows`, `swizzle_rows`,
  `swizzle_rows_in_place` pick `CopyKernel`/`SwizzleKernel` once per block;
  AVX2 window is applied to total `rows*row_bytes` (narrow <1024 px windows
  take AVX2), all feature/config probes hoisted, contiguous fast path added.
- **#2 AVX2 swizzle + fused WC:** 256-bit `vpshufb` 2× unrolled swizzle
  (in-place too) with avx2→ssse3→scalar dispatch; `copy_swizzle_rows` fuses
  `MOVNTDQA + PSHUFB` one pass for write-combined sources, wired into the blt
  source swizzle branch (fallback copy + in-place swizzle preserved).
- **#3 NT stores:** `_mm256_stream_si256` copy/swizzle variants with aligned
  dst peel and one `_mm_sfence` per block for ≥1 MiB, behind `BltNtStore` /
  `VGPU_BLT_NT_STORE`. Guest microbench (`phaseA_bench`, 800×600/1080p/1440p,
  BGRA/RGBA, warm/cold): NT is 1.4–1.9× slower everywhere (1080p copy cold
  252→396 µs, swizzle 248→406 µs; 1440p 482→708 / 504→709; 800×600 56→92), so
  default stays **OFF**; real-UMD `vgpu_bench` A/B (NT off/on, `BltAvx2=0`)
  confirms no NT win (flip/blt within host-load noise).
- **Wins (guest microbench, p50 µs):** 800×600 cold copy 69.9→55.8 (+25%
  GB/s); RGBA swizzle warm 34.8→26.6 (800×600), 135.3→106.6 (1080p),
  366.3→294.1 (1440p) = −18–31%; cold 65.8→55.6, 284.7→248.2, 567.1→503.8 =
  −13–18%; fused AVX2 vs two-pass AVX2 1.23–1.28× (1080p 255.0 vs 314.8 µs,
  1440p 472.3 vs 604.3).
- **Verification:** 61/61 host unit tests, clippy `--all-targets -D warnings`
  clean, `SKIP_BUILD=1 build/rust_ci.sh` clean, unsafe budget/audit regenerated
  (54 files, 432 blocks / 375 unsafe fns / 3 impls, generated ABI 2415/2459),
  `check_patches.sh` ok. `results/20261231_step_9127_full1`: R1,R2,R3,R5,R6,
  P1,P2 PASS (R4 single-frame DSH-label UI-capture transient → standalone R4
  PASS ×2 `r4rerun4/5`; `full2` discarded due host vLLM contention causing
  QGA timeouts, no driver/TDR/crash events). RDP multi-res 100% non-black
  (1920×1080→1920×1129→1920×1080), ODS 434 lines with 0 re-enum / 0 reopen /
  0 QRI-fail / 0 OpenResource-fail, `sharetest` PASS; vkcube pm0 695.8 / pm1
  719.8 FPS (P4 gains retained). Detailed tables in
  `docs/RUST-PARITY-REPORT.md` (Step 9127) and `docs/RUST-BOTTLENECK-BENCH.md`
  (Phase A kernels).

## Phase B fb event wait + blt hysteresis — shipped as 1.0.26361.9128

Phase B (#4/#5) of `rust-perf-options.md` is implemented in
`fb.rs`/`blt.rs`/`os.rs`/`winapi.rs`/`config.rs` (code commit `e047df7`;
INF/docs release commit), shipped as `1.0.26361.9128` (oem32.inf):

- **#4 event-driven fence wait (`FbEventWait`, default on):** `fb_worker`
  creates a per-worker auto-reset event, spins 8 `SwitchToThread()` yields,
  then arms `ID3D11Fence::SetEventOnCompletion` (slot 9, offset 72) and
  blocks in `WaitForSingleObject` (2 s deadline clamp); any error on
  event creation, arming, or waiting logs once and permanently reverts
  that worker to the 9127 200 µs waitable-timer loop. A/B on `Scanout=fb`
  fb-async DWM (GDI animator, ~68 fps, 2 on / 2 off, in-session DBWIN):
  neutral within noise — `fb async stats` gpu 1488.5 vs 1464.4 µs,
  escape 471.0 vs 458.6 µs, DWM CPU 0.202 vs 0.193 s/s (1 valid off
  trial), dropped 0 both, updated 4.3 vs 3.6 %; kept default-on
  (structurally one arm+wait vs N×200 µs polls, no regression). VMEXIT /
  kvm_stat unavailable.
- **#5 blt pipelining hysteresis + gated early flush (`BltHysteresis` /
  `VGPU_BLT_HYSTERESIS`, default on):** decay fast run by 2 on a slow
  frame within 250 ms, hard reset only when idle > 250 ms, warmup 8→3,
  early flush gated on `pipelined && blt_early_flush()`; `BltHysteresis=0`
  restores exact 9127 behaviour. Guest `blt_hyst_probe` A/B: steady
  630.6 vs 542.8 FPS (+16.2 %), p50 1.503 vs 1.630 ms, p99 3.22 vs 4.965
  ms, blt wait 80.7 vs 141.4 µs; injected 70 ms stall (n=2 each) p50
  1.652/1.651 vs 2.244/2.267 ms (−26 %), fence wait 167.1/160.3 vs
  894.2/903.3 µs (−82 %), fps 138.54/137.90 vs 135.59/134.06, p99
  86.50/86.35 vs 80.55/80.87 ms.
- **Verification:** 63/63 host unit tests (2 new), clippy
  `--all-targets -D warnings` clean, `SKIP_BUILD=1 build/rust_ci.sh`
  clean, unsafe budget/audit regenerated (54 files, 439 blocks / 376
  unsafe fns / 3 impls, was 432/375/3; generated ABI 2415/2459),
  `check_patches.sh` ok. `results/20261231_step_9128_full1` (wall 1214.8 s,
  `--with-lowmem`): all 7 gates PASS — P1 dwm 126.30/126.06, flip
  1449.24/1430.02, fence 23.94/26.07 µs; P2 supported torn 0 / corrupt 0
  (cap 323, legacy blt 18/76 known-expected); R3 24/24 + 72/72, 0
  crashes/restarts/TDR; R4 21/21 non-black; R5 clean boot 17:53:40
  guard=0; R2/R6 clean. RDP multi-res 100.0 % non-black ×3 (means
  220.07/224.79/229.44), ODS 453 lines 0 re-enum / 0 reopen / 25 QRI via
  Venus handle, `sharetest` PASS; vkcube pm0 735.6 / pm1 823.3 FPS
  (vs 9127 695.8/719.8, host load differed → directional). Detailed
  tables in `docs/RUST-PARITY-REPORT.md` (Step 9128) and
  `docs/RUST-BOTTLENECK-BENCH.md` (Phase B).
- **Caveat:** forced `Scanout=framebuffer copy` (non-default) shows
  pre-existing DWM `dxvk_d3d11.dll` APPCRASH under both `FbEventWait`
  modes; default `Scanout=blob` path unaffected.
- **Rollback:** `BltHysteresis=0`, `FbEventWait=0`, `BltNtStore=0`,
  `Scanout=blob`; `pkg_9127` (`oem31.inf`). Release notes: UMD 616,448 B
  md5 `5ADB8A93EC87D34D64FFB0A43F99E864`, 45 exports; `pkg_9128` signed,
  installed as `oem32.inf`; guest green on 9128, tree clean on
  `vgpu3d.rs`, not pushed.

## Phase C dirty-rect coalescing + partial blits — shipped as 1.0.26361.9129 (default off)

Phase C (#6/#7) of `rust-perf-options.md` is implemented (`1245f97`,
release INF/docs commit) and shipped as `1.0.26361.9129` (`oem33.inf`),
with both new knobs **default OFF**:

- **#7 `FbDirtyUnion` / `VGPU_FB_DIRTY_UNION`:** in `fb_async_present`, a
  full 3-slot ring drops the unstarted tail only when it is contained in
  the new region; with the knob on, the tail is merged by bounding-box
  union and its slot reused (`TailMerge`/`merge_queued_tail`) instead of
  waiting on `CV_DONE`; off preserves the pre-9129 wait path.
- **#6 `BltDirtyRects` / `VGPU_BLT_DIRTY_RECTS`:** `TRITON_RESOURCE`
  carries 3 frames of dirty/stage boxes (ABI regenerated, size 360);
  `tritonDxgiPresent1` passes the DDI's `pDirtyRects`/`DirtyRects` to
  `vgpuBltSource`; `blt.rs` copies the union of the current box and the
  previous two, using a `D3D11_BOX` `CopySubresourceRegion` and sub-rect
  `copy_rows`/`swizzle_rows`, with full-frame fallback when no rects are
  supplied, the staging slot is unprimed, the union exceeds 60 %, or on
  resize. Plain `Present` passes `NULL, 0`; the legacy C backend prototype
  is updated.
- **Decision (DDI limitation):** the guest A/B
  (`results/20261231_step_9129_ab3/phasec_ab.json`) is neutral (62.8 vs
  62.19 FPS, sleep-capped; blt copy 323.7 vs 339.1 µs) because the DDI
  supplies **no dirty rects**: C-side tracing showed `tritonDxgiPresent1`
  sees `DirtyRects=0`/`pDirtyRects=NULL` for an app Present1 with one rect
  across windowed flip-sequential, flip-discard+tearing, composition and
  fullscreen probes (system `dxgi.dll` + DriverStore DXVK/Venus loaded).
  The DXGI runtime consumes app dirty rects itself; the UMD cannot see
  them on this stack. The presentable fb-async path was not reached by
  the probe. #6/#7 are therefore infrastructure-only here, verified by 4
  new host unit tests (67 `vgpu3d-umd` total) and kept off; full-frame
  behaviour is unchanged, so no performance win is attributed to 9129.
  The A/B table and probe evidence are in
  `docs/RUST-BOTTLENECK-BENCH.md` (Phase C); qualification numbers in
  `docs/RUST-PARITY-REPORT.md` (Step 9129).
- **Verification:** abi 3/3, umd 67/67, xtask 6/6; clippy windows-gnu
  `--all-targets -D warnings` clean; `SKIP_BUILD=1 build/rust_ci.sh`
  clean; unsafe budget 54 files **440 blocks / 376 unsafe fns / 3 impls**
  (was 439/376/3; `blt.rs` +1), generated ABI 2415/2459;
  `docs/RUST-UNSAFE-AUDIT.md` regenerated; `check_patches.sh` → `patches
  ok` (m1 regenerated from the cleaned C tree; p4-wsi unchanged).
  `results/20261231_step_9129_full1` (wall 1164.8 s, `--with-lowmem`): all
  8 PASS — P1 dwm 125.945/126.021, flip 1272.948/1497.632, fence p50
  21/24 µs; P2 supported torn 0 / corrupt 0 (cap 333, legacy blt 27/76
  known-expected); R3 24/24 + 72/72, 0 crashes/restarts/TDR; R4 21/21
  non-black; R5 reset refused once (guard=2) then clean boot 21:08:03
  guard=0; R2/R6 clean. RDP multi-res 100.0 % non-black ×3 (means
  220.07/224.84/229.40), ODS 498 lines 0 re-enum / 0 reopen / 18 QRI via
  Venus handle, `sharetest` PASS; vkcube pm0 884.4 / pm1 860.0 FPS.
- **Release:** UMD 621,568 B md5 `428917736081DE73255C0164E6FA33CF`, 45
  exports; Venus `0310ABA6…`, KMD `151117E9…`, DXVK unchanged;
  `pkg_9129` = `pkg_9128` + UMD/INF, signed, installed as `oem33.inf`;
  `pkg_9128` (`oem32.inf`) rollback; guest green on 9129, tree clean on
  `vgpu3d.rs`, not pushed.

## Phase D target-cpu, desc cache and stats gating — shipped as 1.0.26361.9130

Phase D (#10/#9/#11, with #8 evaluated and skipped) of `rust-perf-options.md`
is implemented in `rust/.cargo/config.toml`,
`rust/vgpu3d-umd/src/{blt,fb,stats,config}.rs` (code commit `82608de`;
release INF/docs commit):

- **#10 `target-cpu=x86-64-v2` (build flag):** `rust/.cargo/config.toml`
  adds `-C target-cpu=x86-64-v2` for `x86_64-pc-windows-gnu` (UMD/tools);
  runtime `is_x86_feature_detected!("avx2")` gates unchanged. Guest has
  AVX2 (AVX2 kernels run, P1/P2 pass), so v2 (SSE4.2/POPCNT) is safe.
  Codegen: SSE4.1/4.2-class instructions 13 → 35; stock-`x86-64` rebuild
  of the 9130 tree (temporary 9131 test build) 118,871 instructions /
  624,128 B vs v2 118,196 / 622,080 B; adds pminsd/pmaxsd, pinsrd,
  pextrd, pcmpeqq, phminposuw, blendvpd, pmovzx*, vinserti128/f128.
  P1 A/B stock vs v2 (2 trials, separate boots): stock dwm
  125.094/125.904, flip 1415.88/1405.88, fence p50 24/23 µs; v2
  124.98/125.97, flip 1484.85/1464.89, fence p50 21.84/25.82 µs
  (+4.9 %/+4.2 % flip, directional, host load differed; no regression).
- **#9 per-resource `D3D11_TEXTURE2D_DESC` cache (`BltDescCache` /
  `VGPU_BLT_DESC_CACHE`, default on):** 8-slot `(TRITON_RESOURCE,
  resource)` cache in `fb.rs` shared by `vgpuBltSource` and
  `fb_present_locked`; shape-checked against the live resource
  (Width/Height/Format/SampleDesc.Count) and invalidated in
  `blt::release_source` (called by `tritonDestroyResource`) so swapchain
  changes/recycled addresses cannot go stale. Host test
  `desc_cache_round_trip_shape_check_and_invalidate` (umd 68/68). A/B
  (windowed Present1 probe, sleep-capped ~63 FPS) neutral: off 62.95 FPS,
  call 1.19/1.17 ms; on 62.87 FPS, 1.19/1.16 ms. Microbench: QI+GetDesc+
  Release 29.5 ns vs cached lookup 10.0 ns → **~19.5 ns/frame saved**;
  kept default on.
- **#11 `Stats` / `VGPU_STATS` (default on) gates timing-only QPCs +
  `vgpu_blt_stats`:** `stats::stats_enabled()` gates `bt[1..4]` and the
  stats call/mutex in `vgpuBltSource`; `bt[0]` (fast_run pipelining)
  always runs. A/B neutral (off 62.71 FPS / call 1.16 ms / 0 stats lines
  + `vgpu: stats off (timing skipped)`; on 63.03 FPS / 1.18 ms / 3 lines).
  Microbench: QPC 15.4 ns, SRWLOCK 9.3 ns, 4 QPC + lock 70.5 ns/frame
  (≈70–90 ns/frame skipped with `Stats=0`). Default stays on to keep the
  historical ODS diagnostics; `Stats=0` is the opt-out.
- **#8 two-thread copy ≥ 4 MB — evaluated, skipped:** guest probe with 3
  rotating src/dst buffers: 4 MB 64.5 → 38.2 µs (1.69×, cache-resident),
  1440p 852.0 → 851.2 µs (1.00×), 4K 2344.2 → 2269.5 µs (1.03×). At
  ≥1440p single-thread AVX2 already saturates memory bandwidth; the only
  win is cache-resident 4 MB (~26 µs/frame) and does not justify a
  persistent worker thread in the present path. Documented in
  `docs/RUST-BOTTLENECK-BENCH.md` (Phase D); not implemented.
- **Verification:** abi 3/3, umd 68/68 (1 new desc-cache test, config
  tests extended), xtask 6/6; clippy windows-gnu `--all-targets -D
  warnings` clean; `SKIP_BUILD=1 build/rust_ci.sh` clean; unsafe budget
  54 files **445 blocks / 377 unsafe fns / 3 impls** (was 440/376/3;
  `fb.rs` +5/+1; generated ABI 2415/2459); `check_patches.sh` → `patches
  ok` (no C/ABI changes this phase; m1/p4 unchanged). A/B artifacts:
  `results/20261231_step_9130_ab`, `..._overhead`, `..._stock_p1`.
- **Release:** UMD 622,080 B md5 `E200E226DE22D31E92DFC40A6474971D`, 45
  exports; Venus `0310ABA6…`, KMD `151117E9…`, DXVK unchanged;
  `pkg_9130` = `pkg_9129` + UMD/INF, signed, installed as `oem34.inf`;
  `pkg_9129` (`oem33.inf`) rollback; guest green on 9130, tree clean on
  `vgpu3d.rs`, not pushed. Qualification in `docs/RUST-PARITY-REPORT.md`
  (Step 9130).
