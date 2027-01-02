<div align="center">

# vgpu3d.rs

### Rust rewrite of vgpu3d — hardware 3D acceleration for Windows 11 VMs on QEMU/KVM, compatible with RDP

**Vulkan 1.4 · Direct3D 9 / 10 / 11 / 12 · OpenGL 4.6 · OpenCL 3.0** on `virtio-gpu` (Venus).<br>
No GPU passthrough, no second card, no vGPU licence. The host keeps its desktop.

![Guest: Windows 11 x64](https://img.shields.io/badge/guest-Windows%2011%20x64-0078D6?logo=windows11&logoColor=white)
![Host: QEMU/KVM](https://img.shields.io/badge/host-QEMU%2FKVM-FF6600?logo=qemu&logoColor=white)
![UMD: Rust](https://img.shields.io/badge/UMD-Rust-dea584?logo=rust&logoColor=white)
![Release](https://img.shields.io/badge/release-1.0.26361.9135-brightgreen)
[![License: MITNC-1.1](https://img.shields.io/badge/License-MITNC--1.1-red.svg)](https://github.com/the-shop/mitnc/blob/v1.1/LICENSE)

</div>

---

## What this is

`vgpu3d` is a virtual GPU stack that gives a Windows 11 guest real hardware 3D
acceleration through the host's existing GPU (KVM `virtio-gpu` + Mesa Venus), and is
compatible with RDP sessions.

`vgpu3d.rs` is the **Rust rewrite of the vgpu3d user-mode display driver** and its
tooling, with the performance and stability work on top:

- The **UMD (`vgpu_d3d11.dll`) is written in Rust** — the old C backend is retired from
  the build. The Rust UMD exports the same 45 functions as the C baseline.
- **RDP-compatible 3D acceleration**: 125 Hz DWM composition, pipelined D3D11 blt/flip present,
  shared-texture Vulkan WSI that bypasses the CPU readback, a fixed OpenGL/Zink tear
  path, and crash-free session transitions.
- **Measured performance**: D3D11 flip present 30 FPS (upstream baseline) → **~1,400–1,500 FPS**;
  blt present 15 FPS → **~760–970 FPS**; `vkcube` mailbox 527 → **~735–884 FPS**;
  DWM composition 32 → **126 FPS**.
- **Stability and memory safety**: RDP reconnect crashes, tearing, stale-pointer/UAF
  teardown bugs and boot-guard recovery are fixed; SIMD kernels are safe-slice Rust with
  runtime AVX2 dispatch.

Scope: the kernel driver (`viogpu3d.sys`, WDDM DDI contract) stays C++ from the
virtio-win lineage; Triton/Mesa (Venus) and DXVK stay upstream C/C++ with patches under
`patches/`.

---

## Performance

Tested platforms:
- **AMD iGPU:** AMD Ryzen 7 9700X with integrated AMD Radeon Graphics (RDNA2, gfx1036),
  Mesa RADV / Venus, Ubuntu 26.04 host, QEMU/KVM.
- **NVIDIA GPU:** NVIDIA RTX PRO 6000 Blackwell Max-Q Workstation Edition, NVIDIA Vulkan
  ICD (driver 620.85.02), Ubuntu 26.04 host, QEMU/KVM, `virtio-vga-gl.hostmem=4G`.

Both platforms: Windows 11 Enterprise LTSC guest, 24 GiB RAM, RDP session at 1920×1080,
`Scanout = blob`. Numbers come from the guest gate/perf suite and `vgpu_bench`; noisy
trials under host load are noted.

### Against the upstream baseline (`1.0.26361.9004`) — AMD iGPU

The upstream-baseline comparison below was measured on the AMD iGPU platform.

| Benchmark | API | Upstream `9004` | Current (`1.0.26361.9135` class) | Gain |
|---|---|---:|---:|---:|
| `win32_dwm_flush` (DWM composition) | Win32 | 32.2 FPS | **125.9 FPS** (125–126) | 3.9× |
| `d3d11_3d_flip_720p` (flip present) | D3D11 | 29.7 FPS | **~1,400 FPS** (quiet rerun 1,450.7 / 1,423.0) | ~47× |
| `d3d11_3d_blt_720p` (blt present) | D3D11 | 15.0 FPS | **~759 FPS** (SIMD quiet runs up to 946 / 975) | ~50× |
| `gl_3d_scene_720p` | OpenGL | 15.4 FPS | **324.7 FPS** | 21× |
| `d2d_hw_rects_2k` | Direct2D | 31.8 kPrims/s | **542.2 kPrims/s** | 17× |
| `d3d11_drawcalls_2k` | D3D11 | 383.9 kDraws/s | **7,342 kDraws/s** | 19× |
| `d3d11_shared_open_512` | D3D11 | 39,841 µs/op | **1,452 µs/op** | 27× faster |
| `cl_fp32_compute` | OpenCL | 219.6 GFLOPS | **494.0 GFLOPS** | 2.2× |
| full 27-metric suite wall time | — | 58.8 s | **6.8 s** | 8.6× |

Full tables: [docs/BENCHMARKS.md](docs/BENCHMARKS.md).

Benchmark sources for the FPS figures:
- `vgpu_bench.exe` — guest 27-metric suite (`src/umd/vgpu_bench/vgpu_bench.cpp`,
  run by `tests/bench9090.py`): `d3d11_3d_flip_720p` = 720p D3D11 flip-model
  present chain.
- Geeks3D GpuTest 0.7.0 OpenGL benchmarks — FurMark (GL 2.1/3.2), TessMark (GL 4.0),
  GiMark (GL 3.3), 1920×1080, 10 s benchmark mode; AvgFPS read from GpuTest's scores CSV.

### Platform comparison — 1.0.26361.9134 qualification build

| Benchmark | NVIDIA RTX PRO 6000 Blackwell Max-Q | AMD Radeon Graphics (Ryzen 7 9700X iGPU) | NVIDIA / AMD |
|---|---:|---:|---:|
| GpuTest FurMark | **171 FPS** | 9 FPS | 19.0× |
| GpuTest TessMark | **217 FPS** | 66 FPS | 3.29× |
| GpuTest GiMark | **135 FPS** | 25 FPS | 5.40× |
| `vgpu_bench` `d3d11_3d_flip_720p` | **2555 / 2929 FPS** | 1367 / 1459 FPS | 1.87× / 2.00× |

NVIDIA numbers were measured with a co-resident serving container holding ~87 GB per
GPU but idle; under active decode, G1 fell to 102/78/69 FPS.

### Rust-era gains (qualified builds)

| Change | Build | Measurement | Result |
|---|---|---|---:|
| Rust UMD parity with the C baseline | 9110 | flip 720p / DWM / fence | 1,357 vs 1,354 FPS / 125.9 vs 126.1 FPS / 22–23 µs — parity |
| AVX2 staging copy (`BltAvx2`) | 9114 | 720p flip A/B 1705 → 1902 / 1976 | **+12–14 %**; cold copy 174 → 106 µs (4 KiB), 396 → 238 µs (16 MiB) |
| Safe-slice SIMD rewrite | 9123 | blt FPS / staging bandwidth vs 9114 | **+31 % / +52 %**; staging +3 % / +11 % (17.5 / 16.6 GB/s) |
| P4 shared-texture WSI | 9125 | `vkcube` MAILBOX / IMMEDIATE | 526.8 → **794.5 / 785.0** (+51 % / +49 %); 543.6 → **751.0 / 885.4** (+38 % / +63 %) |
| OpenGL tear fix (`minImageCount` clamp) | 9125 | P2 tear check, GL mode | 0 torn / 0 corrupt (was 1–2 tears per ~100 frames) |
| Round-2 soundness/concurrency fixes | 9126 | P1 / P2 / RDP multi-res | dwm 125.86 / flip 1400.71, fence 23.6 / 23.0 µs, torn 0 / corrupt 0, RDP 100 % non-black |
| Phase A blt SIMD — resolved kernels, AVX2 swizzle, fused 1-pass WC copy+swizzle, NT stores behind `BltNtStore` | 9127 | copy/swizzle microbench; `vkcube`; P1 / P2 | 800×600 cold copy **−20 % time / +25 % GB/s**; RGBA swizzle warm **−18–31 %**, cold −13–18 %; fused 1-pass **1.23–1.28×** vs two-pass; NT stores 1.4–1.9× slower → default OFF; dwm 125.11/125.09, flip 1326.09/1350.90, `vkcube` 695.8 / 719.8, torn 0 / corrupt 0 |
| Phase B — event-driven fence wait (`FbEventWait`) + blt pipeline hysteresis (`BltHysteresis`) | 9128 | blt A/B; injected 70 ms stall; `vkcube`; P1 / P2 | steady blt 630.58 vs 542.77 FPS (**+16 %**), p50 1.503 vs 1.630 ms, p99 3.22 vs 4.965 ms; injected stall fence wait 167 vs 894 µs (**−82 %**); dwm 126.30/126.06, flip 1449.24/1430.02, fence 23.94/26.07 µs, `vkcube` 735.6 / 823.3, torn 0 / corrupt 0 |
| Phase C — dirty-rect union (`FbDirtyUnion`) + 3-slot buffer-age partial blits (`BltDirtyRects`) | 9129 | A/B + DDI trace; `vkcube`; P1 / P2 | **no end-to-end gain on Win11/DXVK**: `tritonDxgiPresent1` receives `DirtyRects=0`/`pDirtyRects=NULL` for every app `Present1` (DXGI runtime strips app dirty rects before the UMD); code kept, knobs default OFF, full-frame fallback; dwm 125.95/126.02, flip 1272.95/1497.63, fence 21/24 µs, `vkcube` 884.4 / 860.0, torn 0 / corrupt 0 |
| Phase D — `target-cpu=x86-64-v2`, texture-desc cache, stats/QPC gating; 2-thread copy skipped | 9130 | stock-x86-64 vs v2 A/B; P1 / P2; `vkcube` | flip **1415.88/1405.88 → 1484.85/1464.89 FPS (+4.9 % / +4.2 %, directional)**, fence p50 21.84/25.82 µs, dwm 124.98/125.97, `vkcube` 571.9 / 835.7 (host load differed), torn 0 / corrupt 0; desc cache ~19.5 ns/frame, stats-off ~70–90 ns/frame; 2-thread copy skipped (1440p 852.0 → 851.2 µs, 4K 2344 → 2269 µs, single-thread already bandwidth-bound) |
| Taskbar glyph-corruption fixes: 9131 NVIDIA depth-stencil/linear-companion + Venus device-lost propagation; 9132 conservative blt pipeline gate; 9133 present fence for A8/R8 glyph-atlas presents | 9131–9133 | NVIDIA `win11-nv` probe matrix + GpuTest; R4 fresh/reused 60 s rollover; P1 / P2 | NVIDIA Xid 69 zero, probe modes 5/13/21/37 pass, G1 158/180/131 FPS; R4 10/10 clean (61/61 frames, dated XOR 0), P1 dwm 125.88/125.64, flip 1269/1391 FPS, fence 22.2/24.1 µs, zero crashes/TDR, P2 torn 0/339, corrupt 0; UMD 9133 md5 `97056bd3…` |
| Dynamic host-derived VRAM reporting: fw_cfg descriptor `opt/vgpu3d/hostmem`, libvirt qemu hook, no stored `VideoMemoryMB`, Rust `vramalloc` guest test | 9135 | AMD iGPU UMA readback + gates; forced-discrete descriptor | AMD: DXGI dedicated 0 / dedicated_system 4096 MiB, `qwMemorySize` 4,294,967,296, stale `VideoMemoryMB=84955` ignored, `vramalloc 2048` pass; R1/R2/P1/P2/G1 pass, R3 functional 8/8 zero crashes/TDR; forced discrete descriptor 97,887 MiB reads back 97,887 MiB / 102,641,958,912 B; live NVIDIA pending |

Dirty-rect partial blits are infrastructure only on this stack: on Win11 with DXVK and the
system `dxgi.dll`, app-supplied present dirty rects never reach the UMD, so the dirty path
falls back to full-frame copies. The knobs are off by default and the unit-tested path is
kept for environments that do forward dirty rects.

Present-path headroom (Phase 7/8 profiling, 720p): flip clear p50 **0.514 ms** (1,713 FPS),
blt clear **1.022 ms** (904 FPS), 1080p blt **3.743 ms** (263 FPS). Under RDP the 2D desktop
is cadence-bound by the DWM 8 ms timer (125–126 Hz); copy and WSI gains show up in 3D
throughput, uncapped present and `vkcube`.

### What makes it faster

- **125 Hz RDP composition** — guest `DWMFRAMEINTERVAL=8` (was 31 ms).
- **No QEMU fence-poll gate on synchronous KMD submits** — `VIRTIO_GPU_FLAG_FENCE` removed
  from synchronous CtrlQueue commands; flip present 30 → 1,193 FPS.
- **Blt-present pipelining** — depth-2 pipeline on flip-model swapchains, 3-slot staging
  ring, persistent map, early `Flush` overlapping GPU copy and CPU copy; a slow or
  settling present is never pipelined (warmup 8, `fast_now` required), and the optional
  hysteresis decay (`BltHysteresis=1`) also requires a fast current present.
- **Event-driven fence wait** — the 2D worker sleeps on `ID3D11Fence::SetEventOnCompletion`
  + `WaitForSingleObject` instead of polling a 200 µs timer (`FbEventWait=0`, or any API
  failure, falls back to the timer loop).
- **Build and per-frame overhead tuning** — UMD built for `x86-64-v2` (SSE4.2/POPCNT
  codegen, runtime AVX2 gates kept), per-resource `D3D11_TEXTURE2D_DESC` cache
  (`BltDescCache=0`), and timing-QPC/stats gating (`Stats=0`); 2-thread copy was measured
  and skipped (single-thread AVX2 already saturates bandwidth ≥ 1440p).
- **AVX2 staging copy** — runtime-detected 256-bit streaming copy for write-combined GPU
  memory (4 KiB–16 MiB, registry kill-switch `BltAvx2=0`), CRT `memcpy` fallback; AVX2
  256-bit swizzle and a fused one-pass copy+swizzle path for WC surfaces. Non-temporal
  stores are available behind `BltNtStore` (default off; measured slower).
- **P4 shared-texture WSI** — the Vulkan swapchain projects the backbuffer as a shared
  texture through the UMD, so Venus presents from the client image directly and the
  `CopyImageToBuffer` + `UpdateSubresource` readback round trip is gone (`path=shared`,
  3-image swapchain, one present per frame, no nested blt loop). Kill-switch
  `HKLM\SOFTWARE\vgpu\WsiShared=0` or env `VGPU_WSI_SHARED=0`.
- **Per-frame overhead removed** — 1.5 ms present-fence spin before the event wait,
  `DwmComposing()` stall removed, faster shared-LINEAR readback copy (Mesa patch).

---

## RDP compatibility

3D acceleration runs on the guest GPU regardless of how the desktop is viewed. In an RDP
session the guest desktop is composed by `dwm.exe` on the virtual GPU, and the RDP server
captures that composed desktop.

```
app (D3D11/D3D12/Vulkan/GL/CL)
   │  Triton / Venus (vulkan_virtio.dll) ── Vulkan ── host GPU (RADV / Venus)
   ▼
vgpu_d3d11.dll (Rust UMD) — blt/flip present, 3-slot staging ring, AVX2 copy
   ▼
viogpu3d.sys (KMD) — virtio-gpu command queue, CpuBltTo scanout
   ▼
dwm.exe compose @ 125 Hz  ──►  RDP capture / display
```

What was done to make 3D acceleration work with RDP:

- **Present path** — the UMD serves the DWM/RDP blt-present model with an async worker
  ring and the flip-model path for uncapped clients; `CTX_LOCK` is held only for
  `Map`/`Unmap` and the GPU copy, so the next frame queues while the worker reads the
  current one.
- **Frame integrity** — each frame is flushed and gated before its copy reaches the remote
  session (`tritonPresentFlushAndGate`); frames are not captured mid-update and windows
  no longer break up while being dragged.
- **Shared-texture WSI** — OpenGL/Zink double-buffered tearing was fixed: a swapchain with
  `minImageCount=1` fell back to GDI `StretchBlt` mid-blit; the flip chain now clamps to
  ≥ 2 buffers (`path=d3d11_cpu`, torn 0).
- **Session transitions** — cross-session shared-resource lookup resolves through the
  Venus export table and `VIOGPU_RES_RESOLVE_SHARED` before any adapter reopen
  (cooldown-gated, 0 re-enum/reopen in ODS audits); reconnect crashes in `dwm.exe`,
  `LogonUI.exe` and `explorer.exe` are fixed (D3DKMT device refresh, Venus export
  registry, DXVK instance invalidation, ring-lost state).
- **Boot guard** — an unclean reset no longer bricks the driver; stale refusal markers are
  retried on the next boot.

---

## The Rust rewrite

| Crate / component | Role |
|---|---|
| `rust/vgpu3d-umd` | The UMD (`vgpu_d3d11.dll`) — present paths (`fb`, `blt`), staging ring, SIMD copy/swizzle, KMT bridge, device factories, tear check, scanout, stats |
| `rust/vgpu3d-abi` | Generated ABI from `src/kmd3d-inf` headers (`wddm_hw`, `triton`) with layout drift test |
| `rust/vgpu3d-tools` | 25 command-line bin tools (ported test/bench apps + `dcompshim` `dcomp.dll` proxy + `vramalloc` guest VRAM test) |
| `rust/vgpu3d-bench`, `vgpu3d-tear`, `vgpu3d-vk` | Benchmark, tearing and Vulkan helpers |
| `rust/vgpu3d-xtask` | Workspace automation (ABI regeneration, parity tools) |
| `src/kmd3d`, `src/kmd` | Kernel driver (C++, unchanged WDDM DDIs) |
| `patches/` | Triton/Mesa Venus, DXVK, vkd3d-proton, clvk patches (checked by `build/check_patches.sh`) |

Quality gates enforced on every build:

- **No `static mut`** — all 49 process/global slots are `OnceLock`, `Atomic*` or `Mutex`.
- **RAII ownership** — `ComPtr<T>`, `OwnedHandle`, `WaitableTimer`, `ThreadHandle`,
  `MappedTexture`, `TransientResource` with `Drop` cleanup; one `VgpuConfig` loader for
  registry/env knobs.
- `#![deny(unsafe_op_in_unsafe_fn)]`, `clippy::undocumented_unsafe_blocks`,
  `unwrap_used`, `expect_used`, `indexing_slicing` gates; raw-pointer helpers are
  `unsafe fn` with documented preconditions.
- Unsafe budget tracked per file (`rust/unsafe-budget.txt`, `docs/RUST-UNSAFE-AUDIT.md`):
  446 blocks / 378 unsafe functions / 3 unsafe impls across 55 files (generated ABI
  reported separately).
- Host tests: abi 3, umd 68, xtask 6; clippy clean for `x86_64-pc-windows-gnu`.
- **64-bit Rust UMD**: `vgpu_d3d11_32.dll` stays on the legacy C backend for WOW64
  processes; the x64 Rust DLL is never loaded there.

---

## Qualification and rollback

Each release ships only after the guest gate suite passes on a real Windows 11 VM:

- **R1** driver state / md5 / boot guard; **R2** event-log crash audit (App 1000/1001,
  TDR, bugcheck, new dumps); **R3** 24 alternating RDP/VNC logins and 72 Explorer
  iterations; **R4** UI label/glyph probes; **R5** unclean reset recovery + clean boot;
  **R6** low-memory stress.
- **P1** DWM / 3D flip / fence latency; **P2** tear check (supported paths torn 0,
  corrupt 0).
- **RDP multi-resolution** 1920×1080 → 1920×1129 → 1920×1080 non-black image checks;
  OutputDebugString audit for adapter re-enum/reopen; **Altium 3D** smoke check.

Last full 8-gate bundle: **`1.0.26361.9130`** — all 8 gate results PASS in the full bundle
(R5, R1, R4, P1, P2, R3, R2, R6 with lowmem): RDP multi-res 100 % non-black, ODS 0
re-enum / 0 reopen, R3 24/24 and 72/72, 0 App 1000/1001, 0 TDR, 0 new dumps;
dwm 124.98 / 125.97 FPS, flip 1484.85 / 1464.89 FPS, fence p50 21.84 / 25.82 µs;
`vkcube` 571.9 / 835.7 FPS (host load varied). Rollback package on the guest: `pkg_9129`.

Current build **`1.0.26361.9135`** — AMD iGPU qualification for dynamic host VRAM reporting:
UMA readback (DXGI dedicated 0 MiB, dedicated_system 4096 MiB, `qwMemorySize` 4,294,967,296 B,
stale `VideoMemoryMB=84955` ignored), `vramalloc 2048` pass, R1/R2/P1/P2/G1 pass, R3
functional 8/8 (24/24 Explorer, zero App 1000/1001, zero TDR, zero DWM restarts; only the
legacy build-number check 9090 false), P1 dwm 125.11/125.06 FPS, flip 1358.79/1408.04 FPS,
fence p50 26/27 µs, zero crashes/TDR, P2 supported torn 0, corrupt 0. R4 glyph masks clean;
its taskbar label absence is guest taskbar config (`TaskbarGlomLevel` + pinned File Explorer),
not a driver defect. The 9135 discrete path was validated on the AMD guest with a forced
descriptor (97,887 MiB / 102,641,958,912 B); live NVIDIA 9135 qualification is pending.
The 9134 dual-platform numbers above remain the NVIDIA comparison build.
Qualification records: [docs/RUST-PARITY-REPORT.md](docs/RUST-PARITY-REPORT.md),
[docs/RUST-REVIEW-RESOLUTION-2.md](docs/RUST-REVIEW-RESOLUTION-2.md),
[docs/RUST-PLAN.md](docs/RUST-PLAN.md).

---

## Build and install

Build the Rust UMD inside the `vgpu3d-builder-rust` container (or on Linux with the mingw
toolchain):

```bash
VGPU_TRITON_SRC=out/triton-mesa-p4 build/build_rust_umd.sh   # -> out/umd3d-<ver>/vgpu_d3d11.dll
build/build_rust_tools.sh                                    # 24 Rust tools
build/check_patches.sh                                       # verify upstream patch series
```

The Triton C source tree for the UMD build is the shipped P4 tree
(`out/triton-mesa-base` + `patches/triton-mesa-vgpu-m1.patch` +
`patches/triton-mesa-vgpu-p4-wsi.patch`, built by `build/build_triton_venus.sh`).
The Venus DLL (`vulkan_virtio.dll`) is built from the same tree; never build it with
`VGPU_RELEASE=1`.

Host and guest setup, package layout, INF/DriverVer and install steps are in
[docs/SETUP.md](docs/SETUP.md) and [docs/HOST-SETUP.md](docs/HOST-SETUP.md).
Runtime knobs live under `HKLM\SOFTWARE\vgpu` (e.g. `BltAvx2=0`, `WsiShared=0`,
`FbEventWait=0`, `BltHysteresis=0`, `BltNtStore=0`, `BltDirtyRects=1`, `FbDirtyUnion=1`,
`BltDescCache=0`, `Stats=0`; env `VGPU_WSI_SHARED=0`).

---

## Repository layout

```
rust/       Rust UMD, ABI, tools, bench/tear/vk helpers, xtask, builder Dockerfile
src/        kernel driver (viogpu3d.sys, WDDM C++) + INF/installer + legacy C UMD
patches/    Triton/Mesa Venus, DXVK, vkd3d-proton, clvk patches
build/      build, patch-check and packaging scripts
docs/       benchmarks, qualification/parity reports, setup, design notes
tests/      ABI layout and probe tests
tools/      host and Windows helper scripts
```

## How this was built

Coding, performance work and qualification were done primarily with
**DeepSeek V4.1 Flash 1214**, with **Gemini Neon** as secondary opinion critic.

## Issues and pull requests

The project accepts pull requests and issue reports, provided the maintainer has the
hardware to test them. The author holds hardware covering AMD RDNA2, AMD RDNA3, and
NVIDIA Blackwell.

## Licence

vgpu3d.rs is released under the **MIT + No Capture License (MITNC-1.1)** — an MIT-style
permissive licence with an exclusion for parties that impose asymmetric AI research
restrictions or VIP gating. Source-available, not OSI open source.

- Licence text: [LICENSE](LICENSE)
- SPDX identifier: `LicenseRef-MITNC-1.1`
- Upstream licence text: https://github.com/the-shop/mitnc

Third-party components keep their own licences:

| Component | Used for | Licence |
|---|---|---|
| virtio-win / kvm-guest-drivers-windows | Base of `viogpu3d.sys` and its virtio layer | BSD-3-Clause |
| Triton / Neptune | D3D10/11/12 DDI layer, Venus transport for Windows | MIT (Mesa side), BSD-3-Clause (kernel side) |
| Mesa (Venus, Zink) | Vulkan and OpenGL on virtio-gpu | MIT |
| DXVK | Direct3D 10/11 on Vulkan (in-process) | zlib |
| vkd3d-proton | Direct3D 12 on Vulkan (in-process) | LGPL-2.1-or-later |
| clvk / clspv / LLVM | OpenCL 3.0 on Vulkan | Apache-2.0 (Apache-2.0 WITH LLVM-exception) |

Upstream-derived files retain their original notices.
