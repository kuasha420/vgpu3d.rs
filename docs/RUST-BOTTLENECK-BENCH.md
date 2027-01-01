# Rust UMD — Phase 7 bottleneck benchmark (latency vs throughput)

> **Phase 8 correction:** the "2 GPU copies (companion + staging)" path inference below
> is superseded by direct measurement — the present companion is absent on this host
> (shared LINEAR backbuffer); see `docs/RUST-BOTTLENECK-INVESTIGATION.md` §1.

Date: 2026-12-30. Guest build **1.0.26361.9110** (full Rust UMD, C backend retired;
UMD md5 `A66B24664FEA5EC98A93FD51DD5E41A1`). Measurement-only: no driver/KMD changes,
no fixes implemented (Phase 8). Raw data and probe sources are kept outside the repo in
the workspace `bottleneck_bench/` directory.

## Environment

- Host: AMD Ryzen 7 9700X (8C/16T) iGPU RAPHAEL_MENDOCINO, RADV/radeonsi; QEMU 10.2.1
  (`virtio-vga-gl`, `blob`, `venus`, `hostmem=4G`). Host load average 1.9–4.2 during runs
  (active background host workload); outlier trials marked.
- Guest: 4 vCPU / 24 GiB, Windows 11, 1920x1080 RDP (`xfreerdp3 /gfx`), DWM 125 Hz
  (`DWMFRAMEINTERVAL=8`), `Scanout=blob`, `vgpu.rs VirtIO GPU 3D (WDDM)`.
- Tools: `vgpu_bench` (C++ 27-metric suite, same binary as earlier reports) + Rust
  `vgpu_bench` cross-check; `vkcube`; phase-instrumented `vkcube_t`; `vm_fps_probe`;
  DXVK-direct probes (`probe_bottleneck`, `probe_copy`, `probe_dxvk`, `probe_d3d11`);
  ODS capture (`NPT_DEBUG=present_timing`, `VGPU_STATS_EVERY=120`); host iGPU busy % and
  QEMU CPU telemetry.

## Path map on 9110 (confirmed by ODS)

- All windowed D3D11 flip/flip3/blt presents and Vulkan WSI presents reach the UMD with
  `Blt` set (`flags` `0x21`/`0x31`/`0x1`) and take `vgpuBltSource`: **100 % blt** in ODS
  (`blt=120 flip=0` every window; 720 presents in `vgpu_bench`, 1920 in `vkcube_t`).
- Per present: 2 GPU copies (present companion + staging readback) + 2 CPU copies (UMD
  memcpy + KMD `CpuBltTo`) + 0 virtio-gpu commands + 0 UMD present fences. Under RDP/blob
  scanout `DwmComposing()` is false, so KMD `CpuBltTo` runs synchronously in the present
  packet; dxgkrnl serialises the next blt present behind it.
- Vulkan WSI (`vkcube`) adds a CPU round trip: `CopyImageToBuffer` + blocking
  `WaitForFences`, then `UpdateSubresource` (CPU memcpy + GPU upload) into a D3D11
  swapchain that then takes the same blt-readback path; 6–7 full-frame passes/frame.
- ODS on 9110 shows ODS stage means (`wait` 26–383 µs median 231; `copy` 372–741 µs
  median 431; `gate` 542–1711 µs; `cb` 33 µs) and **lock=0 / unlock=0–2 µs** (persistent
  blt-source mapping in Rust; C-9090 ODS had lock 4–7 / unlock 2–4 µs). ODS run FPS is
  reduced by the listener; probe/clean numbers below are canonical.
- Virtqueue traffic: **0 B/s steady state** (KMD-authored `VIOGPU_CMD_BLT_CPU_COPY` is a
  local DMA packet; Venus uses shared-memory rings). Not a bottleneck.

## Latency — per-stage p50/p95/p99 (DXVK-direct, clean, µs)

1280x720 (3.516 MiB) and 1/4/16 MiB (512x512 / 1024x1024 / 2048x2048 BGRA):

| stage | 720p p50/p95/p99 | 1 MiB | 4 MiB | 16 MiB |
|---|---:|---:|---:|---:|
| Map stall (wait staging copy) | 356.1 / 379.6 / 408.1 | 153.8 / 187.3 / 498.6 | 367.8 / 919.9 / 954.3 | 2015.7 / 2152.9 / 2281.5 |
| in-frame CPU memcpy | 187.9 / 206.4 / 211.4 | 56.3 / 66.3 / 73.1 | 214.4 / 234.7 / 287.3 | 881.3 / 924.2 / 1038.2 |
| Flush+Signal+fence wait | 89.6 / 113.0 / 127.8 | 48.6 / 70.2 / 75.6 | 74.4 / 95.5 / 105.4 | 79.6 / 103.0 / 107.7 |
| serial blt frame total | 638.4 / 677.8 / 729.7 | 260.8 / 305.6 / 633.2 | 661.6 / 1234.8 / 1283.8 | 2975.8 / 3128.8 / 3238.0 |
| UMD-like async pipeline total | 505.2 / 548.7 / 556.7 | 107.1 / 180.8 / 194.6 | 575.3 / 738.2 / 760.7 | 1430.7 / 2770.4 / 3016.2 |
| `UpdateSubresource` total | 490.0 / 667.6 / 4810.9 | 188.4 / 213.3 / 220.2 | 530.9 / 587.9 / 4910.4 | 1685.7 / 1728.9 / 1750.7 |
| `UpdateSubresource` call only | 151.4 / 199.7 / 4057.6 | 43.5 / 49.6 / 56.8 | 171.9 / 188.8 / 4227.8 | 696.3 / 722.7 / 729.8 |
| GPU copy single + fence | 120.2 / 133.3 / 136.2 | 89.5 / 111.1 / 117.8 | 132.5 / 149.9 / 156.2 | 327.2 / 353.7 / 363.8 |
| GPU copy chain (100, per copy) | 64.1 / 86.9 / 86.9 | 52.1 / 57.1 / 57.1 | 72.0 / 76.5 / 76.5 | 264.2 / 270.6 / 270.6 |
| Copy + blocking Map | 232.9 / 261.1 / 320.8 | 120.0 / 136.2 / 145.6 | 260.6 / 282.2 / 288.1 | 919.5 / 1048.7 / 1562.8 |
| raw cached memcpy | 151.0 / 167.5 / 169.1 | 42.5 / 49.5 / 62.4 | 170.6 / 185.2 / 187.4 | 694.0 / 729.7 / 783.9 |

UMD-like async pipeline at 720p (505 µs p50) matches clean present-clear p50 (514 µs).
`UpdateSubresource` has multi-ms p99 tails (DXVK staging-buffer throttle).

### Clear-only present by frame size (`vm_fps_probe`, sync 0)

| frame | MiB | FLIP p50/p95/p99 (ms) | FLIP FPS | BLT p50/p95/p99 (ms) | BLT FPS |
|---|---:|---:|---:|---:|---:|
| 320x180 | 0.220 | 0.069 / 0.099 / 0.155 | 13576 | 0.163 / 0.208 / 0.257 | 5849 |
| 640x360 | 0.879 | 0.128 / 0.180 / 0.226 | 7449 | 0.344 / 0.442 / 0.515 | 2806 |
| 960x540 | 1.978 | 0.271 / 0.752 / 1.378 | 2115 | 0.781 / 1.072 / 1.407 | 1308 |
| 1280x720 | 3.516 | **0.514 / 1.082 / 1.253** | **1713** (mean 0.584 ms) | **1.022 / 1.478 / 1.646** | **904** |
| 1600x900 | 5.493 | 0.859 / 1.502 / 1.692 | 1103 | 1.700 / 2.212 / 2.441 | 570 |
| 1920x1080 | 7.910 | 1.189 / 2.244 / 2.410 | 718 | **3.743 / 4.479 / 5.073** | **263** |

1920x1080 BLT was reproduced in two extra 3 s trials (3.74–3.77 ms p50) — a real
full-desktop BLT non-linearity.

### Vsync / DWM / WSI modes

| test | mean | p50 | p95 | p99 | jitter (p95−mean) |
|---|---:|---:|---:|---:|---:|
| D3D11 FLIP `Present(1)` 1280x720 (2 trials) | 8.000 ms | 7.93–7.95 ms | 8.36 ms | 8.48 ms | 0.36–0.42 ms |
| D3D11 BLT `Present(1)` 1280x720 | 8.001 ms | 8.05 ms | 9.25 ms | 9.50 ms | 1.25 ms |
| `DwmFlush` 125 Hz (clean) | 8.000 ms (124.999 FPS) | 8.081 ms | 8.296 ms | 8.410 ms | 0.296 ms |
| Host frame callback 120 Hz (reference) | 8.338 ms | 8.332 ms | 8.449 ms | 8.522 ms | 0.111 ms |

- Sync0 vs sync1 at 1280x720 FLIP: 1713 FPS uncapped vs 125.0 FPS locked to the DWM 125 Hz
  timer. Guest sync1 jitter is 0.36–0.42 ms (2.8–3.4× host 120 Hz); GL swap1 does not lock
  cleanly (61 FPS, p50 12.6 ms, p99 49.7 ms, bimodal).
- `vkcube` 1280x720: MAILBOX 575.2/580.7 FPS, IMMEDIATE 553.4/554.1 FPS, FIFO 124.7 FPS.
  Phase probe: `vkQueuePresentKHR` p50 1607–1628 µs / p95 2151–2319 / p99 2442–5007 µs;
  wait_fence 2–3 µs, acquire 3–5 µs, record+submit 21–26 µs → >98 % inside present.
  MAILBOX and IMMEDIATE are equal (CPU-present-bound, not queue-bound).

### VKCUBE phase p50 vs size (MAILBOX)

| size | MiB | FPS | present p50/p95/p99 (µs) |
|---|---:|---:|---:|
| 128x128 | 0.062 | 4259 | 145.2 / 230.8 / 463.9 |
| 256x256 | 0.250 | 4133 | 164.6 / 242.5 / 510.9 |
| 512x512 | 1.000 | 1885 | 364.4 / 559.4 / 2724.3 |
| 1024x1024 | 4.000 | 465.3 | 1868.4 / 2923.5 / 5828.9 |
| 1280x720 | 3.516 | 548.7 clean (578 canonical) | 1617.7 / 2235.1 / 3724.3 |
| 1920x1080 | 7.910 | 291.1 | 3134.0 / 4384.1 / 8300.2 |

### Fence / submit / queue depth

- `vk_submit_fence_lat` p50 22–23 µs, p95 26–44 µs, p99 41–68 µs (C++ 5 trials; Rust
  continuation 23.3/26.0 µs).
- DXVK-direct `Signal+Flush+spin` empty p50 41.4 µs; 3 waits p50 117.3 µs (p99 1045 µs);
  clear+copy+spin p50 33.7 µs. System runtime monitored fence (DXGI, not the Triton
  present fence) 1.1 µs.
- Queue depth: swapchain 2 (flip) / 3 (flip3) / 1 (BLT); UMD coherent ring 3 slots,
  ODS `pipelined depth 2`; WSI `FRAME_LAG=2` + 1 pending async present. Displayed output
  lags app by ~1–2 present intervals + DWM 8 ms + RDP encode.
- Concurrency saturation (FLIP sync0 1280x720): N=1 ~1713 FPS; N=2 each 847/887 →
  aggregate 1734 FPS; N=4 each 426–435 → aggregate 1716 FPS. Throughput is flat from one
  process; per-process latency scales linearly (0.51 → 1.08 → 2.14 ms p50).

## Throughput — copy stages at 1 / 4 / 16 MiB (p50, payload GB/s)

| stage | 1 MiB | 4 MiB | 16 MiB | 720p |
|---|---:|---:|---:|---:|
| CPU cached memcpy | 24.3 GB/s | 24.2 | 23.9 | 23.9 |
| UMD in-frame CPU memcpy | 18.3 | 19.3 | 18.9 | 19.3 |
| GPU copy single + fence | 11.2 | 31.6 | 50.8 | 30.3 |
| GPU copy chain (per copy) | 19.7 | 57.9 | 63.3 | 53.3 |
| Copy + blocking Map | 8.7 | 16.0 | 17.6 | 15.5 |
| `UpdateSubresource` total | 5.6 | 6.4 | 9.9 | 7.0 |
| Vulkan H2D / D2H sync | 14.5 / 14.0 | 19.4 / 19.3 | 19.6 / 19.5 | — |
| Vulkan copy chain | 20.2 | 22.1 | 22.5 | — |
| OpenCL write / read sync | 18.9 / 18.7 | 21.9 / 22.6 | 23.4 / 23.4 | — |

- Present frame payload rates: FLIP clear 6.31 GB/s (1713 FPS), BLT clear 3.33 GB/s,
  3D flip 5.00 GB/s (1357 FPS), vkcube 2.13 GB/s (578 FPS); DXVK-direct blt frame
  probe 5.70 GB/s. Aggregate traffic is ~24–40 GB/s across 4–7 full-frame passes —
  at the measured CPU/GPU copy ceilings.
- KMD `CpuBltTo` is not instrumented (no kernel changes); inferred same memory-copy
  class as CPU memcpy (~24 GB/s payload ceiling, 80–150 µs at 720p).
- GPU utilisation (host telemetry, 0.25 s samples): iGPU busy avg 19–27 % for the full
  `vgpu_bench` suite, 42–70 % FLIP sweep, 55–71 % BLT sweep, 79 % vkcube MAILBOX, 37 %
  FIFO/IMMEDIATE, 52 % vkcube 1080p, 62 % 2/4 concurrent; **max 100 %** in every path.
  QEMU CPU 120–370 % of one host core.
- Virtqueue: 0 B/s steady state (see path map); protocol/ring is not a ceiling.

## `time = a + b·size` fits (p50, least squares)

| path | range | a (µs) | b (µs/MiB) | 1/b (GB/s payload) | R² |
|---|---|---:|---:|---:|---:|
| D3D11 clear FLIP sync0 present | 0.22–7.91 MiB | **3.7** | **150.4** | 6.6 | 0.997 |
| D3D11 clear BLT sync0 present | 0.22–5.49 MiB | **116.1** | **283.8** | 3.5 | 0.986 |
| vkcube WSI MAILBOX present | 0.062–7.91 MiB | **106.2** | **397.7** | 2.5 | 0.989 |
| D3D11 blt frame probe (serial) | 1–16 MiB | ≈2 | **184.7** | 5.4 | 0.997 |
| UMD-like async pipeline (no fence wait) | 1–16 MiB | 154.3 | 81.6 | 12.3 | 0.967 |
| `UpdateSubresource` total | 1–16 MiB | **122.1** | **98.2** | 10.2 | 0.999 |
| CPU cached memcpy | 1–16 MiB | −2.1 | **43.4** | **23.0** | 1.000 |
| GPU copy chain | 1–16 MiB | 21.5 | **15.0** | **66.9** | 0.986 |
| Copy + blocking Map | 1–16 MiB | 52.2 | 54.0 | 18.5 | 0.999 |
| Vulkan H2D / D2H sync | 1–16 MiB | 5.4 / 14.3 | 52.2 / 51.8 | 19.2 / 19.3 | 0.999 |
| OpenCL write / read sync | 1–16 MiB | 10.4 / 8.5 | 43.6 / 43.7 | 22.9 / 22.9 | 1.000 |

BLT nonlinearity: 720p→1080p local slope 619 µs/MiB (3.74 ms at 7.91 MiB); FLIP stays
linear through 8.29 MiB. Fixed `Flush+fence` cost ≈ 67 µs (b≈1 µs/MiB), not size-driven.

## Verdict

**3D apps / uncapped present — throughput is the more serious bottleneck.** At 1280x720
the fixed latency floor is ~4–120 µs (0.5–7 % of frame time) while the per-byte copy term
is 72–100 %: FLIP clear p50 514 µs (fit b·size 529 µs), 3D flip mean 737 µs (1357 FPS),
BLT clear 1.02 ms (904 FPS), vkcube mean 1729 µs (578 FPS; 81 % per-byte, 6 % fixed).
Copy stages scale linearly 1/4/16 MiB at 19–24 GB/s (CPU/Vulkan/OpenCL payload) and
63–67 GB/s (GPU payload), iGPU hits 100 %, and aggregate FPS is flat from 1 to 4
concurrent processes — the path saturates guest memory-copy/GPU bandwidth with 4–7
redundant full-frame passes.

Reducible headroom (720p, measured where possible): UMD CPU memcpy 188 µs; KMD `CpuBltTo`
inferred 80–150 µs; companion GPU copy ~64 µs; staging copy + Map stall 356 µs (GPU copy
~64 µs, rest sync/ordering; early Flush overlaps it); Flush/fence wait 90 µs; WSI round
trip `UpdateSubresource` 490 µs + `CopyImageToBuffer`/WSI fence wait ~100–200 µs +
async-handoff fixed ~110–145 µs. Prior P1+P2+P3 estimate ~+10–35 % 3D flip; P4 shared-
texture WSI ~vkcube 0.9–1.1 ms (900–1100 FPS, +55–90 %); true windowed flip (P5) is the
only route toward the host-native 0.228 ms (4389 FPS) ceiling.

**RDP interactive 2D desktop — latency is the binding limit, but it is given (DWM/RDP).**
The DWM 8 ms timer (125 Hz, `DwmFlush` 125.00 FPS, jitter 0.30 ms) and dxgkrnl present
serialisation set the cadence; sync1 locks to 125 FPS regardless of driver copy cost.
Per-present copy at a 720p window is 0.51 ms FLIP / 1.02 ms BLT (6 % / 13 % of budget);
1080p FLIP is 1.19 ms (15 %), only full-screen BLT reaches 3.74 ms (47 % of budget).
Reducing copy work improves headroom/jitter, not sync1 FPS.

Classification: **given** = WDDM/DXGI blt-present model, dxgkrnl present serialisation
(synchronous KMD copy under RDP), DWM/vsync 125 Hz, swapchain depth; **reducible** =
redundant companion/staging GPU copies, UMD/KMD CPU copy efficiency, Map/fence ordering,
WSI CPU→GPU round trip and async handoff; **throughput ceiling** = guest memory-copy
bandwidth and iGPU copy/compose (virtqueue 0 B/s steady state is not a limit).

## Parity — 9110 (full Rust UMD) vs 9102 reference

Lineage: 9090/9095 = C UMD baseline; 9102 = Rust UMD hybrid (C backend still compiled);
9110 = full Rust UMD (C backend retired). 9102 numbers are from the earlier AMD-iGPU FPS
rerun (same C++ bench/RDP/DWM settings).

| metric | 9102 | 9110 (median / range) | delta |
|---|---:|---:|---|
| `win32_dwm_flush` | 125.19 | 125.92 (124.97–126.06) | +0.6 % |
| `d3d11_3d_flip_720p` | 1337.81 | 1357.15 (1234–1360; one 681 outlier) | +1.4 % |
| `d3d11_3d_flip_3buf_720p` | 1343.08 | 1317–1357 | −2 % |
| `d3d11_3d_blt_720p` | 751.15 | 725.45 (678–746) | −3 % |
| `gl_3d_scene_720p` | 398.25 | 398.3 quiet (median 293 under host load) | ≈0 |
| `vk_submit_fence_lat` | 23.03 µs | p50 22–23 µs | ≈0 |
| `cl_fp32_compute` | 520.35 GFLOPS | 515–518 quiet | −0.5 % |
| `vkcube` MAILBOX / FIFO / IMMEDIATE | 580.37 / 124.81 / 555.53 | 578 (575/581) / 124.69 / 553.7 | ≤0.5 % |
| present clear FLIP sync0 | 1746.3 | 1726 / 1700 / 1726 | ≈0 |
| present clear BLT sync0 | 883.8 | 903.9 | +2.3 % |
| DWM `=8` jitter | 0.313 ms | 0.296 ms clean | similar |
| ODS blt lock/unlock | 4–7 / 2–4 µs (C) | **0 / 0–2 µs** (Rust) | persistent-map win |

No throughput or latency regression vs 9102; path classification, stage ratios and size
fits match the earlier audit, plus the persistent-mapping lock/unlock improvement.

## Artifacts

Raw data (not committed): workspace `bottleneck_bench/` — `raw/{clean,rest,verify,ods}/`,
`raw/probe_bottleneck.txt`, `raw/probe_copy.txt`, `raw/probe_dxvk.txt`,
`raw/probe_d3d11.txt`, `raw/analysis.txt`, `raw/guest_final_state.txt`; probe sources and
runners in `probes/`, `run_probes.py`, `run_session.py`, `analyze.py`.

Guest left on 1.0.26361.9110, DEV=OK, RDP open, DWMFRAMEINTERVAL=8, Scanout=blob, no
active tests, no leftover sessions, zero App 1000 / TDR since the run window.

## Phase A kernels — guest microbench and 9127 decision

Date: 2026-12-31. Guest build under test during end-to-end checks 9127
(`9FBCC62E…`); CPU microbench runs the exact 9126/9127 kernels in a standalone
guest probe (`phaseA_bench/probe_phaseA.cpp`, workspace) against a D3D11
staging texture mapped via DXVK, same method as `probe_cpucopy` but with the
row-copy/swizzle kernels and 800×600 / 1080p / 1440p. Session-0 QGA run,
`VGPU_HOST_MEMORY` unset (cached), Ryzen 7 9700X 4-vCPU guest, p50 µs
(payload GB/s), warm = repeat on mapped frame, cold = GPU Copy + Map per
iteration.

| size | BGRA copy old 9126 w/c | BGRA copy 9127 AVX2 w/c | BGRA copy NT w/c | RGBA swz old SSSE3 w/c | RGBA swz 9127 AVX2 w/c | RGBA swz NT w/c | fused AVX2 w/c |
|---|---:|---:|---:|---:|---:|---:|---:|
| 800×600 | 27.2 (70.6) / 69.9 (27.5) | 26.9 (71.4) / 55.8 (34.4) | 61.3 (31.3) / 92.2 (20.8) | 34.8 (55.2) / 65.8 (29.2) | 26.6 (72.2) / 55.6 (34.5) | 61.5 (31.2) / 90.5 (21.2) | 26.2 (73.3) / 56.2 (34.2) |
| 1920×1080 | 103.4 (80.2) / 250.4 (33.1) | 103.2 (80.4) / 252.3 (32.9) | 180.0 (46.1) / 395.6 (21.0) | 135.3 (61.3) / 284.7 (29.1) | 106.6 (77.8) / 248.2 (33.4) | 182.1 (45.5) / 405.9 (20.4) | 107.4 (77.2) / 255.0 (32.5) |
| 2560×1440 | 314.4 (46.9) / 502.1 (29.4) | 302.6 (48.7) / 481.5 (30.6) | 327.9 (45.0) / 708.4 (20.8) | 366.3 (40.3) / 567.1 (26.0) | 294.1 (50.1) / 503.8 (29.3) | 327.1 (45.1) / 709.1 (20.8) | 304.8 (48.4) / 472.3 (31.2) |

- `copy_rows` total-bytes resolution fixes the narrow cliff: 800×600 cold copy
  −20% time (+25% GB/s); 960×1080 and other sub-1024 px widths share the path
  (unit-tested, padded 256 B pitch included).
- 256-bit AVX2 swizzle: warm −18–31%, cold −13–18% vs SSSE3 at all sizes.
- Fused one-pass AVX2 vs two-pass AVX2 (`copy + in-place swizzle`) cold:
  800×600 56.2 vs 70.5 µs, 1080p 255.0 vs 314.8, 1440p 472.3 vs 604.3
  (1.23–1.28×); vs copy-SSE41 + SSSE3 (82.5 / 362.0 / 683.2) 1.42–1.53×.
  The production host runs cached (`VGPU_HOST_MEMORY` unset), so fused path
  is for write-combined hosts; correctness is unit-tested byte-for-byte.
- NT stores are uniformly slower: copy cold 1080p 252→396 µs (1.57× slower),
  swizzle 248→406 µs (1.64×), 1440p 482→708 / 504→709 µs (1.47×/1.41×),
  800×600 56→92 µs (1.65×); warm also 1.4–1.9× slower. `BltNtStore` stays
  default OFF; env/registry knob available.
- End-to-end `vgpu_bench` A/B (1 trial each, host load 4–6): default vs
  `VGPU_BLT_NT_STORE=1` vs `BltAvx2=0` — flip 1300/1376/1194, 1376/1331,
  1356 FPS; blt 719/526, 739/616, 705 FPS; no NT win and no AVX2-off signal
  beyond noise (720p BGRA rows ≥4096 B so no cliff; BGRA skips swizzle).
  P1 9127 full1 vs 9126 full7: dwm 125.11/125.09 vs 125.86/125.89, flip
  1326.09/1350.90 vs 1400.71/1154.96, fence 23.29/22.94 vs 23.64/23.01 µs.
- Raw data/scripts: workspace `phaseA_bench/` (`probe_phaseA.cpp/.exe`,
  `raw_micro/probe_phaseA_t1.txt`, `run_phaseA_micro.py`, `run_bench_ab.py`,
  `ab_def/`, `ab_nt/`, `ab_noavx/`).

## Phase B fence wait and blt pipeline — guest A/B and 9128 decision

Date: 2026-12-31. Guest build under test 9128 (`5ADB8A93…`); all A/B runs
on the RELEASE UMD via session-scoped RDP tasks (host load 4–6, noisy
host, so run-to-run deltas are directional unless repeated).

**#5 blt pipeline hysteresis + gated early flush** (`blt_hyst_probe.exe`,
windowed 1600×900 blt-model swapchain, `--stall-every 0` steady and
`--stall-every 6 --stall-ms 70` injected stalls; `results/20261231_step_9128_ab/phaseb_ab.json`):

| trial | mode | frames | fps | mean ms | p50 ms | p99 ms | blt wait µs | copy µs | gap µs |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| steady | hyst on | 3153 | 630.58 | 1.586 | 1.503 | 3.22 | 80.7 | 442.1 | 1081.3 |
| steady | hyst off (9127) | 2714 | 542.77 | 1.842 | 1.630 | 4.965 | 141.4 | 479.4 | 1280.0 |
| stall 70 ms/6 f, a / b | hyst on | 1379 / 1379 | 138.54 / 137.90 | 7.187 / 7.238 | 1.652 / 1.651 | 86.50 / 86.35 | 167.1 / 160.3 | 443.6 / 438.8 | 6643.8 / 6691.3 |
| stall 70 ms/6 f, a / b | hyst off (9127) | 1349 / 1341 | 135.59 / 134.06 | 7.328 / 7.407 | 2.244 / 2.267 | 80.55 / 80.87 | 894.2 / 903.3 | 410.1 / 424.0 | 6099.1 / 6122.0 |

- Steady: +16.2 % FPS (630.6 vs 542.8), p50 −7.8 %, p99 −35.1 %, blt
  `wait` −43 %, present gap −15.5 % (single run each; directional).
- Stalled (n=2 per mode): p50 −26.0 %, fence `wait` −82 %, fps +2.9 %;
  p99 +5.9 ms because hysteresis keeps queuing through the stall (p99
  is dominated by the injected stall itself, 70 ms).
- Decision: default `BltHysteresis=1`; `BltHysteresis=0` /
  `VGPU_BLT_HYSTERESIS=0` restores the 9127 hard-reset/warmup-8/old-flush
  behaviour exactly (kill switch, logged at load).

**#4 fence event wait** (`exp_fbev_anim.py`; `Scanout=fb` fb-async path,
DWM driven by a GDI/WinForms animator with no D3D app so DWM's own
`vgpu: fb async stats` is the measurement; in-session DBWIN listener;
`results/20261231_step_9128_fbev_anim/fbev_anim.json`):

| mode | trials | fb async frames | updated % | gpu µs | escape µs | dropped | DWM CPU s/s | DWM restarts |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| event wait on | 2 | 3600 | 4.3 | 1488.5 | 471.0 | 0 | 0.202 | 0 |
| timer loop off (9127) | 2 | 3000 (1 trial lost to restart) | 3.6 | 1464.4 | 458.6 | 0 | 0.193 (1 valid trial) | 1 |

- Load-time knob lines captured in both modes (`fb event wait on` /
  `fb event wait off (timer loop)`) plus `fb presents asynchronous
  (3 slots, 1920x1080)`; DWM ~68 fps composition, ~600-frame stats window.
- Result: neutral within noise — fence-wait latency +1.6 %, escape +2.7 %,
  DWM CPU +4.8 % (on vs one valid off trial); updated % and dropped (0)
  equal. Timer-loop wakeups (200 µs) are a small share of DWM CPU at this
  frame rate, so no guest-visible gain was measured. Kept default-on
  (`FbEventWait=1`): one arm+wait per frame instead of N×200 µs polls, no
  regression, and any failure falls back to the 9127 timer loop
  automatically. VMEXIT rate could not be measured (`kvm_stat` absent,
  `/sys/kernel/debug/kvm` permission denied).
- Caveat: forced `Scanout=framebuffer copy` (default is `blob`) is
  unstable for DWM independent of this change — `dxvk_d3d11.dll` APPCRASH
  with both `FbEventWait` modes (off trial dwm.exe.5264 +0x43c2a2; on
  trials clean in the animator A/B; probe-driven fb sessions restarted
  DWM in both modes, pre-existing). Default `Scanout=blob` (all gates/RDP/
  vkcube) unaffected.
- Raw data/scripts: scratch `exp_fbev_anim.py`, `anim.ps1`,
  `blt_hyst_probe.cpp`; results `20261231_step_9128_{ab,fbev_anim,fbev_ods}`.

## Phase C dirty-rect coalescing and partial blts — guest A/B and 9129 decision

Date: 2026-12-31. Guest build under test 9129 (`42891773…`), release UMD;
A/B on the windowed Present1 probe (`results/20261231_step_9129_ab3/phasec_ab.json`,
2 trials per mode, `--sleep-ms 8` so the run is sleep-capped at ~62 FPS;
host load noisy). `dirty_probe.exe` calls `IDXGISwapChain1::Present1` with
one 96×96 dirty rect in a 1280×720 FLIP_SEQUENTIAL swapchain.

| mode | trials | fps | interval mean / p50 / p99 ms | call mean ms | blt wait µs | blt copy µs | blt gap µs |
|---|---:|---:|---|---:|---:|---:|---:|
| `BltDirtyRects` off | 2 | 62.19 | 16.06 / 15.89 / 17.11 | 1.48 | 36.6 | 339.1 | 16000.5 |
| `BltDirtyRects` on | 2 | 62.80 | 15.90 / 15.91 / 16.49 | 1.23 | 26.0 | 323.7 | 15645.7 |

- No measurable gain: fps is sleep-capped and the 2-trial deltas are
  within host noise. A C-side trace of `tritonDxgiPresent1` showed the DDI
  call receives `DirtyRects=0` and `pDirtyRects=NULL` on every present
  even though the app passed one rect; the blt debug trace showed
  `nrects=0` and a full 1280×720 copy every frame. Windowed flip-sequential,
  flip-discard (+tearing), composition and fullscreen variants all gave
  the same zero rects; the probe loads system `dxgi.dll` plus the
  DriverStore DXVK/Venus modules. On this Win11/DXVK stack the DXGI runtime
  consumes app dirty rects itself and does not forward them to the UMD
  DXGI DDI. The presentable fb-async path (#7) was not reached by the
  probe (`fb_off`/`fb_on` trials produced no metrics).
- #6/#7 code is therefore infrastructure behind default-off knobs:
  `BltDirtyRects` / `VGPU_BLT_DIRTY_RECTS` (3-frame union, 60 % / unprimed
  / resize full-frame fallback) and `FbDirtyUnion` / `VGPU_FB_DIRTY_UNION`
  (tail union + slot reuse), verified by 4 new host unit tests and the
  existing 67-test suite; full-frame path unchanged. Removal of the
  temporary probe debug logs and regeneration of the m1 patch preceded
  the release build.
- Decision: ship 9129 with both knobs **default OFF** and the DDI
  limitation documented; no end-to-end win claimed. Full qualification
  results are in `docs/RUST-PARITY-REPORT.md` (Step 9129) and
  `results/20261231_step_9129_full1`.
- Raw data/scripts: scratch `phasec_ab.py`, `dirty_probe.cpp`,
  `pc_quick.py`; results `20261231_step_9129_ab3`, `..._probetest`,
  `..._quick`.

## Phase D target-cpu, desc cache and stats gating — measurements and 9130 decision

Date: 2026-12-31. Guest build under test 9130 (`E200E226…`); A/B runs on
the RELEASE UMD via interactive RDP scheduled tasks (2 trials/mode, host
load 4–6). #8 was evaluated with a guest CPU probe only and **skipped**.

### #10 `-C target-cpu=x86-64-v2` (build flag)

- `rust/.cargo/config.toml` `[target.x86_64-pc-windows-gnu]` now carries
  `-C target-cpu=x86-64-v2` (SSE4.2 + POPCNT) for the UMD/tools build.
  Runtime `is_x86_feature_detected!("avx2")` gates are unchanged for the
  AVX2 kernels. Guest safety: the guest exposes AVX2 (AVX2 blt kernels
  run and P1/P2 gates pass), so the x86-64-v2 subset is a strict subset
  of what the guest already executes.
- Codegen (mingw objdump): 9129 stock `x86-64` has 13 SSE4.1/4.2-class
  instructions (popcnt/ptest/crc32/pmulld/pcmpistri/pshufb); 9130 v2 has
  35. A stock-`x86-64` rebuild of the exact 9130 tree (temporary 9131
  test build, md5 `F12FF61D…`, 624,128 B) has 118,871 instructions vs
  118,196 for v2 (−675, −0.57 %; UMD 624,128 → 622,080 B). New v2
  mnemonics include pminsd/pmaxsd (28 each), pinsrd (55), pextrd,
  pcmpeqq, phminposuw, blendvpd, pmovzxbw/zxdq and vinserti128/f128,
  replacing scalar pmaxub/word tail sequences.
- P1 A/B (2 trials each, separate boots; stock 9131 vs shipped 9130 v2):
  stock dwm 125.094/125.904, flip 1415.88/1405.88, fence p50 24/23 µs,
  blt 729.80/730.69, flip_3buf 1349.28/1394.30; v2 (full3) dwm
  124.98/125.97, flip 1484.85/1464.89, fence p50 21.84/25.82 µs, blt
  754.76/629.26, flip_3buf 1445.70/1390.97. Flip is +4.9 %/+4.2 % (both
  trials higher), dwm −0.1 %/+0.1 %, fence p50 21.84/25.82 vs 24/23 µs,
  blt +3.4 %/−13.9 % (host-load mixed), flip_3buf +7.1 %/−0.2 %; host
  load differed between boots, so directional with no regression. 9129
  full1 P1 for reference: dwm 125.945/126.021, flip 1272.95/1497.63,
  fence p50 21/24 µs.

### #9 per-resource `D3D11_TEXTURE2D_DESC` cache (`BltDescCache`, default on)

- `fb.rs` caches `(TRITON_RESOURCE, resource)` → desc in an 8-slot mutex
  array shared by `vgpuBltSource` / `fb_present_locked`; every hit is
  shape-checked against the live `TRITON_RESOURCE`
  (Width/Height/Format/SampleDesc.Count), entries are dropped in
  `blt::release_source` (called from `tritonDestroyResource`), and
  `BltDescCache=0` / `VGPU_BLT_DESC_CACHE=0` restores the QueryInterface
  + GetDesc + Release path. Host test
  `desc_cache_round_trip_shape_check_and_invalidate` covers hit, stale
  shape, companion sample-count, and owner invalidation.
- A/B (`results/20261231_step_9130_ab/phased_ab.json`, windowed Present1
  probe 1280×720, 5 s + 1 s warmup, `--sleep-ms 8`, 2 trials/mode; probe
  is sleep-capped at ~63 FPS):

| mode | trials | fps | interval mean / p50 / p99 ms | call mean / p50 ms | blt wait/copy µs |
|---|---:|---:|---|---:|---:|
| `BltDescCache` off | 2 | 62.95 | 15.85 / 15.90 / 16.44 | 1.19 / 1.17 | 29.4 / 313.0 |
| `BltDescCache` on | 2 | 62.87 | 15.88 / 15.92 / 16.39 | 1.19 / 1.16 | 28.1 / 316.6 |

  Neutral within noise; the config line `vgpu: blt desc cache off` is
  present only in the off trials. A direct CPU microbenchmark
  (`probe_phaseD_overhead.exe`, RDP session, 1280×720 FLIP_SEQUENTIAL
  backbuffer, 200 k iterations) measured QueryInterface+GetDesc+Release
  at **29.5 ns/op** (GetDesc alone 1.5 ns) vs a cached lookup
  (SRWLOCK + 8-slot scan + shape compare) at **10.0 ns/op** — about
  **19.5 ns/frame saved** on this DXVK/Windows COM stack. Kept default-on
  (3 virtual COM calls + 2 refcount ops removed per present, safe
  invalidation, kill switch).

### #11 gate timing-only QPCs + `vgpu_blt_stats` (`Stats`, default on)

- `stats::stats_enabled()` (`Stats` registry / `VGPU_STATS` env, default
  on) gates the four timing-only QPCs (`bt[1..4]`) and the
  `vgpu_blt_stats` call/mutex in `vgpuBltSource`; `bt[0]` (fast_run
  pipelining) always runs. `Stats=0` logs `vgpu: stats off (timing
  skipped)` and emits no blt stats lines.
- A/B (same probe, 2 trials/mode):

| mode | trials | fps | interval mean / p50 / p99 ms | call mean / p50 ms | blt stats lines |
|---|---:|---:|---|---:|---:|
| `Stats` off | 2 | 62.71 | 15.92 / 15.92 / 16.43 | 1.16 / 1.12 | 0 |
| `Stats` on | 2 | 63.03 | 15.86 / 15.92 / 16.42 | 1.18 / 1.14 | 3 |

  Neutral within noise (sleep-capped probe). Direct microbenchmark: QPC
  **15.4 ns/op**, SRWLOCK lock/unlock **9.3 ns/op**, four QPCs + one
  lock/unlock **70.5 ns/frame** (plus the vgpu_blt_stats float/array
  bookkeeping ≈ 70–90 ns/frame skipped when `Stats=0`). Default stays
  `Stats=1` so the historical ODS timing logs remain available for
  diagnostics/parity; `Stats=0` is the opt-out.

### #8 two-thread parallel copy for frames ≥ 4 MB — evaluated, skipped

- Guest CPU probe (`probe_thread_copy.exe`, Win32 threads, AVX2 row
  copy, 3 rotating source + 3 destination buffers per size so the
  working set exceeds L3 like the UMD 3-slot rings; p50 µs / payload
  GB/s):

| frame | bytes | 1 thread | 2 threads | speedup |
|---|---:|---:|---:|---:|
| 1024×1024 (4 MB) | 4,194,304 | 64.5 µs / 65.03 GB/s | 38.2 µs / 109.80 GB/s | 1.69× |
| 2560×1440 (1440p) | 14,745,600 | 852.0 µs / 17.31 GB/s | 851.2 µs / 17.32 GB/s | 1.00× |
| 3840×2160 (4K) | 33,177,600 | 2344.2 µs / 14.15 GB/s | 2269.5 µs / 14.62 GB/s | 1.03× |

- At the ≥1440p targets single-thread AVX2 copy already saturates guest
  memory bandwidth (working set > L3; 2 threads give ≤3 %, within noise).
  Only the cache-resident 4 MB case gains (≈26 µs/frame at 63 FPS
  present cadence), which is not worth a persistent-thread worker and
  its synchronization/teardown risk in the present path. **Not
  implemented**; kept as a documented negative result.

- Raw data/scripts: scratch `phaseD_bench/` (`probe_thread_copy.cpp`,
  `probe_phaseD_overhead.cpp`, `phased_ab.py`); results
  `20261231_step_9130_ab`, `..._overhead`, `..._stock_p1`.
