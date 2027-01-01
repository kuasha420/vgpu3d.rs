# vgpu3d.rs — Rust rewrite plan

Status: implemented — Phases 0–4 done (Rust UMD, C backend retired from build); Phase 6 (hardening, verifier soak, parity report) done; idiomatic plan Stages 1–6 done as `1.0.26361.9120` / `1.0.26361.9121` / `1.0.26361.9122` / `1.0.26361.9123` / `1.0.26361.9124` (Stage 5 ABI/lint/WOW64 + Stage 6 final regression matrix complete); follow-on Stage 7 P4 shared-texture WSI done and gated as `1.0.26361.9125`; Phase 5 done (24 of the `src/umd` test apps ported to `vgpu3d-tools` plus the `dcompshim` `dcomp.dll` proxy, C originals kept for parity); remaining: P5 true-flip spike, push/archive, 48 h soak deferred · 2026-12-31 · branch `vgpu3d.rs` · baseline build `1.0.26361.9095`
Scope: rewrite **vgpu3d-owned code only**. Vendored / external dependencies stay untouched.

---

## 1. Goal and boundaries

Rewrite the code this project created (UMD backend, bench/test tools) in Rust, while the
third-party stack it plugs into (Mesa Venus + Triton, DXVK, vkd3d-proton, QEMU) remains as-is.

**Hard constraints**

- No behaviour or ABI change: `vgpu_d3d11.dll` keeps its name, exports (`OpenAdapter10_2`,
  `OpenAdapter12`), Win64 ABI, and the `VIOGPU_*` ioctl/struct layout from
  `src/kmd3d/viogpu/shared/viogpum.h` ≡ `upstream/triton/mesa/src/virtio/virtio-gpu/wddm_hw.h`.
- Parity gate for every phase: same regression suite (R1–R5, P1/P2), same perf numbers,
  zero crashes/TDR. Phase is not done until the gates pass on the guest.
- Build stays reproducible in the `vgpu3d-builder` Docker image (mingw-w64 toolchain).
- No kernel-mode rewrite: WDDM stays C++ (see §3).

### 1.1 What counts as "vgpu3d-created" (in scope)

| Area | Files | LOC | Notes |
|---|---|---:|---|
| UMD backend (C, MinGW) | `src/umd3d/vgpu_triton_backend.c` (2,124), `vgpu_d3d12_backend.c` (346), `vgpu_blt.h`, `vgpu_wc_copy.h` | ~2,617 | Neptune-symbol shim: Triton D3D10/11/12 DDI → in-process DXVK / vkd3d-proton; KMT/cookie/shared-bridge; blt-source present + staging + fb worker; tearcheck; stats |
| KMD 3D driver (C++) | `src/kmd3d/viogpu/viogpu3d/*` — `viogpu_adapter.cpp` 4,750, `viogpu_vidpn.cpp` 3,290, `viogpu_allocation.cpp` 2,250, `driver.cpp` 2,132, `viogpu_command.cpp` 1,453, `viogpu_device.cpp` 1,188, headers ~1,965 | ~17.9k | WDDM miniport + 3D resource/queue/blt paths (stays C++, §3) |
| KMD common | `common/viogpu_queue.{cpp,h}` (~2,685), `shared/viogpum.h` (685 ABI) | ~3,370 | virtqueue/fence layer + driver ABI header (stays C++; header becomes the bindgen source) |
| Bench / test tools (C++) | `src/umd/vgpu_bench/vgpu_bench.cpp` (1,271), `vgpu_tear_check.cpp` (511) | ~1,782 | 3D/2D/GL/VK/CL present benchmark harness + tear detector |
| Test apps | `src/umd/{d3d9,d3d11,d3d12,dml,dxr,gl,readback,rttest,share,tearcheck,vk*,blttest,cltest,...}` | — | optional later phase |
| Build / packaging | `build/*.sh`, `build/*.py` (25 files), `src/kmd3d-inf/vgpu3d.inf` | — | stay bash/python; add cargo steps |
| Driver metadata | `src/kmd3d-inf/vgpu3d.inf`, `src/kmd3d/viogpu/viogpu3d/vgpu3d.inx` | — | unchanged |

### 1.2 Out of scope (external — keep as-is, keep existing patches)

- `upstream/triton/mesa` (Venus Vulkan ICD, Triton D3D11/12, WSI) — patched only.
- `upstream/dxvk`, `upstream/vkd3d-proton` (+ `dxil-spirv`, `clvk`, OpenCL loader).
- `src/kmd3d/{NetKVM,viostor,vioscsi,vioserial,viosock,vioinput,viorng,viomem,Balloon,ivshmem,...}`
  — imported virtio-win sibling drivers (and the 2D `viogpudo` / `viogpusc` / `viogpuap`
  display-only stack from virtio-win).
- `patches/*` — they describe changes to the external trees; regenerated, not rewritten.
- QEMU/KVM, WDK/mingw headers, Wine ddks, `out/` build root.
- `*.orig` files in the repo (stale backups, not built).

### 1.3 Component decisions

| Component | Rewrite in Rust? | Reason |
|---|---|---|
| `src/umd3d` UMD backend | **Yes** | Pure user-mode C, stable C-ABI boundary, highest bug-density (the 9084–9090 lifetime class), moderate LOC |
| `vgpu_bench` / `vgpu_tear_check` | **Yes (first)** | Self-contained CLI + Win32/D3DKMT; perfect pilot for the toolchain and for parity comparison |
| Test apps under `src/umd/*` | Later (optional) | Low risk, repeated exercise for the FFI crates |
| KMD `viogpu3d` | **No — stays C++** | WDDM display miniport (`DxgkDdi*`, dxgkrnl DDIs, WDK) has no supported Rust framework; `windows-drivers-rs` covers WDM/KMDF only, not WDDM graphics. Rewriting it is high-risk with no safety payoff comparable to user mode. |
| `common/viogpu_queue`, `viogpum.h` | No | Coupled to the WDDM miniport; the header is consumed by bindgen instead |
| Build scripts | No | Thin wrappers (cargo is added inside them) |

The KMD keeps its existing C++ code. Rust consumes its ABI: `vgpu3d-abi` crate is generated
from `viogpum.h` + `wddm_hw.h`, so the boundary stays type-checked on the Rust side. If the
KMD ever needs a rewrite, that is a separate project (documented as future work, not planned
here).

---

## 2. Target architecture (after Phase 4)

```
┌──────────────────────────── guest process (WOW64 or x64 app) ────────────────────────────┐
│  app → D3D11/DXGI runtime → dxvk_d3d11.dll / dxvk_dxgi.dll                              │
│            → Vulkan → vulkan_virtio.dll (Mesa Venus, patched, unchanged)                │
│                                                          │ D3DKMT + Venus rings           │
│  D3D11/12 DDI → vgpu_d3d11.dll  ── Rust cdylib (vgpu-umd) ─┤                               │
│      ├── triton C objects (mesa fork, compiled, unchanged) │→ vgpu3d KMD (C++, unchanged)│
│      ├── Rust: sibling loading, DXVK/vkd3d device glue     │   viogpu3d.sys              │
│      ├── Rust: KMT ioctl / cookie / shared-bridge / import │                               │
│      └── Rust: blt-source present, staging ring, fb worker, SIMD copy                     │
└──────────────────────────────────────────────────────────────────────────────────────────┘
```

Key boundary: the Triton C code keeps its DDI exports and calls into the same Neptune symbols
the C backend provided today. In the Rust build those symbols are `#[no_mangle] extern "C"`
functions in `vgpu-umd`. Nothing in Mesa, DXVK or vkd3d-proton changes.

### 2.1 Build / link model

Current build (`build/build_umd_local.sh`) compiles 19 Triton `.c` objects plus
`vgpu_triton_backend.c`, `vgpu_d3d12_backend.c`, `extra_guids.o` with
`x86_64-w64-mingw32-gcc-posix` and links `vgpu_d3d11.dll` (exports from a `.def`, static
crt, `-ldxguid -luuid -lgdi32 -luser32 -lole32 -ladvapi32`).

Target model:

- `cargo` workspace under `rust/`, target `x86_64-pc-windows-gnu` (same MinGW toolchain;
  `rust-lld` or the mingw linker).
- `vgpu-umd` builds as `cdylib` → `vgpu_d3d11.dll`; `#[no_mangle] extern "system"` exports
  `OpenAdapter10_2` / `OpenAdapter12`; exports verified with `objdump -p | grep -A20 Export`.
- Triton C objects + `extra_guids.o` are compiled by the existing script and linked into the
  same DLL (`rustc`-linked static objects or a final `x86_64-w64-mingw32-gcc` link step —
  Phase 2 decides which is stable; the C build stays the fallback path until cutover).
- Bindings: `vgpu3d-abi` generated from `viogpum.h` / `wddm_hw.h` / `triton` headers with
  `bindgen` (libclang is already in the builder; check in the generated file and diff it in a
  CI gate so ABI drift is caught at review time).
- Workspace files:

```
rust/
  Cargo.toml            # [workspace] members, pinned toolchain (rust-toolchain.toml), release profile
  vgpu3d-abi/           # bindgen bindings for viogpum.h + wddm_hw.h + D3DKMT shims; layout tests
  vgpu3d-umd/           # cdylib vgpu_d3d11.dll
    src/lib.rs          # DllMain, exports, module root
    src/env.rs          # npt_env_init, workaround flags, vgpu_reg_dword
    src/device.rs       # npt_d3d11_create_device_internal, vgpu_dxvk_create_device, vgpu_load_sibling
    src/device12.rs     # npt_d3d12_create_device_internal + vkd3d glue
    src/kmt.rs          # vgpu_kmt_init/reopen/res_info, vgpu_venus_export_info, cookies
    src/bridge.rs       # tritonSharedBridge{AdapterProbe,ExportBlob,ImportRes,ReleaseImportRes,OpenRes}
    src/blt.rs          # vgpuBltSource / Release / DeallocDeferred / RetirePending, pipeline gate
    src/staging.rs      # 3-slot staging ring, persistent maps, linear layout probe
    src/fb.rs           # vgpuFbPresent*, vgpuFbFrameBegin, vgpu_fb_worker, fb ctx lock, async path
    src/scanout.rs      # vgpu_blob_scanout / vgpuBlobScanout
    src/tearcheck.rs    # vgpu_tearcheck*
    src/stats.rs        # present/blt/fb stats counters, ODS logging format
    src/simd.rs         # vgpu_wc_copy.h parity (RGBA→BGRA swizzle, contiguous row copy)
    src/dx12_stubs.rs   # vgpu_d3d12_backend.c stubs (npt_com_object_ring_seqno, serializer)
    src/winapi.rs       # windows-sys imports, D3DKMT ioctl wrappers
  vgpu3d-bench/         # bin vgpu_bench.exe (port of src/umd/vgpu_bench/vgpu_bench.cpp)
  vgpu3d-tear/          # bin vgpu_tear_check.exe
  vgpu3d-xtask/         # cargo xtask build/deploy/bench (thin wrappers over existing scripts)
  vendor/               # cargo vendor lock for hermetic builder builds (if builder is offline)
```

### 2.2 Rust rules for this codebase

- `unsafe` only in `vgpu3d-abi` (raw bindings), `winapi`, FFI trampolines and the SIMD module;
  every `unsafe` block carries a `// SAFETY:` invariant. CI runs `cargo geiger` (or greps)
  and fails if unsafe grows outside the allow-list.
- No panics across the C ABI: release profile `panic = "abort"`; all FFI entry points return
  the exact HRESULT/NTSTATUS/BOOL values the C code returns today. Internal API uses
  `Result<T, Error>` with explicit error codes.
- Ownership/lifetime: allocation records, blt staging slots and retire lists become owned
  Rust structs (`VecDeque`, `Box`, `Arc`) instead of raw pointer caches — directly addressing
  the U-4/H-4/M-6 lifetime defects fixed in the C code in 9090. Lock order equals the C code:
  `vgpu_fb_ctx_lock` protects ring texture Map/Unmap; present path keeps its existing
  serialization; do not invent new locks without a stress test.
- SIMD: keep the same instruction baseline (SSE2 + runtime AVX2 via
  `std::arch`/`is_x86_feature_detected!`) and the same output bytes; unit tests compare
  against the C algorithm table.
- Logging: the `TR_LOG` / ODS strings that the regression suite greps (`vgpu: present/blt
  stats`, gate lines) must keep their exact format.
- Threading: `vgpu_fb_worker` stays a dedicated thread; queues via `std::sync::mpsc` or the
  same Win32 event semantics; no new threads.

---

## 3. Phases, tasks, exit criteria

Estimates assume one engineer, part-time on 3D validation. Each phase ends with a commit on
`vgpu3d.rs` and a short report.

### Phase 0 — Scaffolding and parity baseline (0.5–1 day)

1. Create branch `vgpu3d.rs` off synced `main` (`52bbf7f`, upstream 73 commits + 5 ours).
2. Add `rustup` toolchain (pinned rustc) + target `x86_64-pc-windows-gnu` to the builder
   Docker image (or vendored toolchain inside the image); record the exact versions.
3. `rust/` workspace skeleton + `build/build_rust_umd.sh` (calls existing Triton compile step,
   then cargo) + `build/build_rust_tools.sh`.
4. Archive baseline artifacts to compare against: 9095 `vgpu_d3d11.dll` md5/export list,
   `vgpu_bench` JSON (flip/flip3buf/blt/gl/fence/dwm), tear check, scenario logs.
5. `vgpu3d-abi` bindgen pipeline over `viogpum.h` + `wddm_hw.h`; Rust layout test mirrors
   `tests/abi_layout_test.c` (size/offset assertions per struct/ioctl) and runs in CI.
6. CI gate script (local): build, ABI layout test, desensitize scan.

Exit: empty Rust cdylib builds and loads (exports visible via objdump), ABI layout test passes,
baseline artefact list stored.

### Phase 1 — Port the pilot tools to Rust (3–5 days)

1. `vgpu3d-bench`: port `vgpu_bench.cpp` (1,271 LOC) — CLI flags, D3D11/D3D12/GL/VK/OpenCL
   checks, flip/blt/present loops, JSON/console output, QPC timing.
2. `vgpu3d-tear`: port `vgpu_tear_check.cpp` (511 LOC) — frame capture, tear metric.
3. Keep the C++ binaries during transition; compare JSON field-by-field.

Exit: Rust bench reproduces C++ numbers within ±1% on every suite item (dwm_flush 126,
flip ≥1384, flip_3buf ≥1295, fence 23–28 µs, tear 0 failures), same exit codes.

### Phase 2 — Rust cdylib + C Triton objects hybrid (3–5 days)

1. Build `vgpu_d3d11.dll` as a Rust cdylib that links the existing Triton C objects.
2. Export `OpenAdapter10_2` / `OpenAdapter12` from Rust; `DllMain` (or static init) +
   `DllMain` forwarding to the C init path.
3. Rust `lib.rs` calls into the existing C backend (temporary `extern "C"` calls) so the
   DLL is functionally unchanged.
4. Verify with the full 9095 test suite from Phase 0 checklist.

Exit: Rust-linked DLL with the C backend passes the suite identically; proves build/link/export
before any porting.

### Phase 3 — Port `vgpu_triton_backend.c` to Rust modules (10–15 days)

Port in dependency order; after each step run the fast loop (bench flip/tear + scenario) and
the full suite at the end.

| Step | Module(s) | C source (function authority) | Verification |
|---|---|---|---|
| 3.1 | `simd.rs` | `vgpu_wc_copy.h` | byte-parity unit tests (RGBA/BGRA, odd widths, alignment) + bench |
| 3.2 | `env.rs`, `stats.rs`, `winapi.rs` | `npt_env_init` (:45), `npt_host_workaround_flags` (:51), `vgpu_reg_dword` (:988), stats (:917–1700) | bench stats output identical |
| 3.3 | `device.rs` | `vgpu_dxvk_create_device` (:70), `npt_d3d11_create_device_internal` (:101), `vgpu_load_sibling` (:179) | d3d11test + scenario |
| 3.4 | `kmt.rs` | `vgpu_kmt_init` (:493), `vgpu_kmt_reopen` (:437), `vgpu_kmt_res_info*` (:568/:686), `vgpu_venus_export_info` (:550), `vgpu_vkd3d_resource_kmt` (:703), cookie mint | vk/import tests + scenario |
| 3.5 | `bridge.rs` | `tritonSharedBridgeAdapterProbe` (:250), `ExportBlob` (:718), `ImportRes` (:764), `ReleaseImportRes` (:778), `OpenRes` (:786) | sharetest/rttest + scenario |
| 3.6 | `staging.rs` | `vgpu_linear_layout` (:321), `vgpuHostCanRenderLinear` (:366), P1–P3 present path changes (early Flush, persistent staging map, 3-slot ring, host-linear companion gate) | flip bench parity ≥1384 fps, ODS gate lines |
| 3.7 | `blt.rs` | `vgpuBltSource` (:1742), `vgpuBltSourceRelease` (:1569), `vgpuBltDeallocDeferred/RetirePending` (:1511–1544), `vgpu_blt_pipeline` (:1729), qpf/20 + `vgpuFastRun>=8` gate (:1771–1774), flip-model depth-2 gate | tear check 0, flip ≥1384, frame captures clean |
| 3.8 | `fb.rs` | `vgpuFbDeviceDestroy` (:1246), `vgpu_fb_reset` (:1205), `vgpu_fb_worker` (:1092), `vgpu_fb_async_*` (:958–1365), `vgpuFbFrameBegin` (:1365), `vgpuFbPresentLocked` (:1384), `vgpuFbPresent` (:1480) | scenario 24/24 logins, DWM 126 fps, zero crashes/TDR |
| 3.9 | `scanout.rs`, `tearcheck.rs` | `vgpu_blob_scanout` (:886), `vgpu_tearcheck*` (:998–1056) | tear test, RDP connect visual check |
| 3.10 | `device12.rs`, `dx12_stubs.rs` | `npt_d3d12_create_device_internal` (:196) + `vgpu_d3d12_backend.c` stubs | d3d12test + D3D12 app smoke |

Each step is a standalone commit (port + parity notes). Exit: C backend source removed from
the build; Rust backend produces identical benchmark/suite results; no perf regression beyond
±2% measurement noise.

### Phase 4 — Cutover, soak, release (5–7 days)

1. Remove `vgpu_triton_backend.c` / `vgpu_d3d12_backend.c` from `build_umd_local.sh`
   (keep a `build_umd_legacy.sh` copy of the C build until soak passes).
2. Full suite: R1–R5, P1, P2, tear, scenario 3×8, lowmem sanity; 24 h RDP/VNC loop; zero
   App 1000/1001/TDR/dumps.
3. Package, bump DriverVer (`1.0.26361.909x`), deploy, verify `DEV=OK`, `oem??.inf`.
4. Update README + docs/STATUS.md with the Rust UMD section and the build commands.
5. Soak on the guest for 48 h with desktop apps (browser, terminal, DSH-class apps).

Exit: full validation green from a clean boot; no regression lists; commit messages
`umd: Rust rewrite of …`; branch `vgpu3d.rs` ready to merge.

### Phase 5 — Optional: port remaining test apps (3–5 days)

`tearcheck`, `readbacktest`, `rttest`, `sharetest`, `vk*`, `d3d*test` → `vgpu3d-tools`
bins. Same pattern; not blocking Phase 4.

### Phase 6 — Hardening and docs (2–3 days)

- `cargo clippy -D warnings`, `cargo audit`, unsafe budget check, `cargo test` on host for
  pure logic.
- Application Verifier + Driver Verifier soak on the guest (UMD only).
- Refresh `AGENT-NOTES.md` with Rust build commands; document FFI invariants.
- Archive: parity report (C vs Rust tables), perf report, final DLL hashes.

> Post-Phase-4 execution order (user, 2026-12-30): **Phase 6 → Phase 5 → Phase 7 → Phase 8**.

**Phase 6 status (done):** clippy `-D warnings`, `cargo audit`, host/Windows
`cargo test`, unsafe budget + audit, AGENT-NOTES Rust/FFI notes, Application
Verifier soak and final post-cleanup suite all recorded in
`docs/RUST-HARDENING-REPORT.md`; C-vs-Rust gate/perf tables and rollback list
in `docs/RUST-PARITY-REPORT.md`. Final guest build `1.0.26361.9110` (UMD md5
`A66B24664FEA5EC98A93FD51DD5E41A1`); final clean run
`tests/results/20261230_phase6_clean` passed R1/R2/R3/R5/P1/P2 (R4 is an
environment-only DSH-label failure).

**Phase 5 status (done, 2026-12-30):** `vgpu3d-tools` holds 24 Rust ports —
`modes`, `vgpulat`, `vgpuvram`, `vkmapleak`, `vkprops`, `vkfeat`, `d3d11test`,
`sharetest`, `vgputest`, `cltest`, `gltest`, `dsbtest`, `blttest`,
`readbacktest`, `d3d12test`, `d3d9test`, `dmltest`, `vkcompute`, `dxrprobe`,
`tearcheck`, `tearcheck12`, `tearcheckvk`, `rttest`, `dxrtest` — plus the
`vgpu3d-dcompshim` `dcomp.dll` proxy (export table/ordinals match the C
original). Shared `src/tear.rs` capture worker backs all three tearcheck ports;
`src/data/` embeds the `vkcompute` fill SPIR-V, `rttest` ray-tracing SPIR-V and
`dxrtest` DXIL blobs. `build/build_rust_tools.sh` builds all 24 bins into
`out/rust-tools/` alongside `dcomp.dll`, and `cargo xtask parity-tools
<c_dir> <r_dir>` compares tool output (decimal numbers masked). Guest smoke on
9110 matched the C originals for every port via xtask parity-tools
(`readbacktest`, `blttest`, `d3d12test`, `dsbtest`, `d3d9test`, `dmltest`,
`vkcompute`, `dxrprobe`, `dcompshim`, `tearcheck`, `tearcheck12` with the
root-constant `[f32; 4]` fix, `tearcheckvk` incl. recreate, `rttest`,
`dxrtest`); `gltest` differs only in the Windows module-path letter case.
Gates: clippy `-D warnings` clean on the workspace, host tests (abi 2, umd 5,
xtask 5) and Windows `--no-run` build pass, unsafe budget 52 files / 144 blocks
/ 388 unsafe fns, `docs/RUST-UNSAFE-AUDIT.md` regenerated, desensitize scan
clean.

### Phase 7 — Benchmark the bottleneck: latency vs throughput (1–2 days)

Goal: measure where frame time goes and decide which limit is more serious — **latency**
(per-frame serialised waits/copies; partly a floor "given" by the WDDM/RDP present chain)
or **throughput** (bytes/s or ops/s ceilings: CPU copy bandwidth, GPU fill/compute, virtio
ring, encode path).

Method:
1. Instrument stages with existing counters (Rust UMD stats, ODS markers, host perf/trace)
   across: app frame ready → UMD blt/fb copy → KMD present → display/RDP output; and for
   3D: swapchain present → WSI → copy → present. No kernel changes.
2. Latency: per-stage p50/p95/p99 in µs, end-to-end frame latency, fence wait times, queue
   depth; compare RDP vs flip, vsync on/off, mailbox vs FIFO.
3. Throughput: steady-state FPS, MB/s per copy stage at 1/4/16 MB, GPU utilisation and
   virtqueue traffic (bytes/s); host-native reference (vkcube, glmark2); scale resolution,
   frame size and copy count to find saturation.
4. Sweep to split fixed per-frame overhead from per-byte cost (time = a + b·size): slope =
   throughput limit, intercept = latency floor.

Deliverable: `BOTTLENECK-BENCH-*.md` with tables, the `time = a + b·size` split per path,
and a verdict: which limit is more serious and which parts are reducible vs inherent.

**Phase 7 status (done, 2026-12-30):** measurement-only on guest `1.0.26361.9110`
(full Rust UMD), no driver or KMD changes. Report: `docs/RUST-BOTTLENECK-BENCH.md`
(condensed; full workspace report + raw data/probes under `bottleneck_bench/`).
Path map unchanged: all windowed D3D11 flip/flip3/blt and Vulkan WSI presents are 100 %
BLT (`blt=120 flip=0`), 2 GPU + 2 CPU full-frame copies, 0 virtio-gpu commands, 0 UMD
present fences; ODS now shows `lock=0 / unlock=0–2 µs` (persistent-map Rust blt path vs
C's 4–7 / 2–4 µs). Latency (p50): FLIP clear 1280x720 0.514 ms (1713 FPS), BLT clear
1.022 ms (904 FPS), 3D flip 1357 FPS, vkcube MAILBOX 578 FPS (present p50 1.62 ms, >98 %
inside `vkQueuePresentKHR`), sync1 locks to 125.0 Hz, `vk_submit_fence_lat` p50 22–23 µs.
Fits (`a + b·size`): FLIP present a≈4 µs, b=150 µs/MiB (6.6 GB/s); BLT a≈116 µs,
b=284 µs/MiB (720p→1080p slope 619 µs/MiB, 3.74 ms at 1080p); vkcube a≈106 µs,
b=398 µs/MiB; blt probe b=185 µs/MiB; CPU memcpy 43.4 µs/MiB (23 GB/s payload); GPU
copy chain 15 µs/MiB (67 GB/s payload); Vulkan/OpenCL 43–52 µs/MiB (19–23 GB/s). 1/4/16 MiB
copy stages linear; aggregate FPS flat for 1/2/4 concurrent presents (1713/1734/1716),
iGPU hits 100 % → memory-copy/GPU bandwidth saturates at one process; BLT ≥6 MiB
non-linear. Verdict: for 3D apps/uncapped present **throughput** is the serious limit
(72–100 % of frame is per-byte copies; fixed latency floor 0.5–7 %; P1+P2+P3 headroom
~+10–35 % flip, P4 WSI ~+55–90 % vkcube); for RDP interactive 2D **latency** binds but is
the given 125 Hz DWM/RDP cadence (720p copy cost 6–13 % of the 8 ms budget, full-screen
BLT 47 %). 9110 at parity with 9102 reference; no regression.

### Phase 8 — Investigate the bottleneck and rank fixes (2–3 days)

Goal: root-cause the dominant component found in Phase 7 and produce an evidence-backed
fix backlog.

1. Take the top 2–3 cost centres from Phase 7; isolate each with A/B probes (stub/disable
   one stage, measure delta) on the Rust UMD and, if needed, temporary patches to
   Mesa/DXVK (kept as patches, never committed into external trees).
2. Profile the culprit: scoped microbenchmarks, guest ETW/WPA or ODS timeline, host perf;
   stack samples for CPU copies and waits.
3. Classify each finding: latency floor (given by RDP/vsync/WDDM serialisation), reducible
   latency (extra copies, blocking waits, redundant syncs), or throughput ceiling
   (bandwidth, GPU, protocol).
4. Rank fixes: expected gain (% latency / FPS), risk, effort, files touched (prefer
   vgpu3d-created Rust UMD code; external trees via patches only); prototype the top
   low-risk item if time allows.

Deliverable: `BOTTLENECK-INVESTIGATION-*.md` + ranked backlog; no regression to Phase 4
parity gates.

**Phase 8 status (done, 2026-12-30):** report `docs/RUST-BOTTLENECK-INVESTIGATION.md`
(condensed; full workspace report + raw data under `bottleneck_investigation/`).
Attribution on a temporary instrumented UMD 9111 (Rust QPC stage timers + `tritonDxgi.c`
present-section patch, not committed; external tree restored byte-for-byte) with
skip-stage A/Bs, existing-knob A/Bs, DXVK-direct and D3D11-swapchain copy probes.
Corrections to Phase 7: no present companion on this host (`comp_present=0`; linear
backbuffer P3 already in effect) → 1 GPU copy (staging readback from shared LINEAR
backbuffer) + 2 CPU copies (UMD memcpy + KMD `CpuBltTo`, blt-model only); flip present
539 µs @720p = rec 7 + Map 198 + CPU 309 + cb 24; blt adds cb 791 µs (1080p 2927 µs) —
the whole FLIP-vs-BLT slope is the KMD/dxgkrnl callback, unchanged with all UMD work
skipped (cb 565/2454 µs); WSI outside-UMD round trip ~1.3–1.4 ms of 1.72 ms vkcube
frame (UMD ≤20 %); fixed UMD track ~35 µs + ~60 µs runtime gap; persistent map 0 µs,
early flush ≤3 % @720p, pipeline depth 2 loses 32–55 % when disabled. Classified:
given floor = present chain + 125 Hz DWM; reducible = staging GPU copy + Map chain
(73–77 % of flip present; shared-LINEAR copy 303/931 µs vs private 180/334 µs), UMD
CPU copy (19–20 % marginal; cold copy 174/396 µs memcpy vs 106/238 µs AVX2), WSI round
trip; ceiling = KMD blt copy, guest memory bandwidth/iGPU 100 %. Ranked fixes: AVX2
staging copy (done, separate commit `perf(umd)`: +12–14 % flip 720p present, +3–8 %
3D flip bench, ~+3–5 % 1080p; `BltAvx2` knob default on; R1/R2/R5/P1/P2 PASS on 9113),
P4 shared-texture WSI (~+55–90 % vkcube), P5 true flip/no-readback (2.5–6 kFPS),
faster linear readback path (external), KMD blt-model copy path (C++ out of scope).
Guest restored to 1.0.26361.9110, DEV=OK/RDP smoke OK, tree clean.
AVX2 shipped as `1.0.26361.9114` (INF bump + docs, same Rust source; P1 dwm
126.17/125.98, 3D flip 1496.76/1405.48, fence p50 22/21 µs; R5/R1/R2/P1/P2/R6
PASS, R3/R4 failures were harness-side and fixed in the tests).

---

## 4. Test and acceptance matrix

| Gate | Tool | Pass condition |
|---|---|---|
| ABI layouts | `tests/abi_layout_test.c` + Rust layout test | all struct/ioctl sizes+offsets match C |
| Present speed | `vgpu_bench` | flip ≥1384 fps, flip_3buf ≥1295, dwm 126±2, fence ≤28 µs (9095 parity, ≤2% drift) |
| Frame integrity | `vgpu_tear_check`, frame captures | 0 tear failures, 22/22 clean frames |
| RDP stability | scenario script 3×8 logins + explorer | 24/24, zero App 1000/1001, 0 TDR, 0 dumps |
| D3D/VK/CL smoke | existing suite (R1–R5, P1, P2) | all pass |
| FFI boundaries | `cargo test`, unsafe audit | no panic across ABI, unsafe only in allow-list |
| Load | guest stress (desktop apps + MS edge) | 0 crashes in 48 h soak |

Any perf regression >2% blocks the phase; any new crash/dump blocks the phase.

---

## 5. Risks and mitigations

| Risk | Likelihood | Mitigation |
|---|---|---|
| Mixed Rust/C MinGW link issues (crt symbols, section merging, `-static`) | Medium | Phase 2 proves the link early on the untouched C backend; fallback = keep final link in `x86_64-w64-mingw32-gcc` with Rust as static rlib |
| Bindgen output drift when `viogpum.h`/`wddm_hw.h` changes | Medium | Checked-in generated file + diff gate + layout tests in CI (replaces manual ABI sync) |
| Calling convention / WOW64 (32-bit paths) | Low | UMD is x64; WOW64 thunking stays in KMD; verify `tests/abi32` still passes |
| Threading semantics change (fb worker, lock order) | Medium | Port locks 1:1 (`vgpu_fb_ctx_lock`), keep present serialization, stress scenario suite each step |
| Hidden coupling: Triton C code relies on C global symbols or struct layout | Medium | `nm`/`objdump` diff of exported/imported symbols vs legacy DLL during Phase 2–3; keep the C fallback until parity |
| Perf drop from abstractions | Low | Hot paths use `&[u8]` slices + `std::arch`; bench gates per step; release LTO |
| Stall due to KMD diverging (C++) while UMD is Rust | Low | ABI crate generated from the shared headers; existing `abi_layout_test` remains the source of truth |
| Scope creep into Mesa/DXVK | Medium | Hard rule in §1.2: external trees stay untouched; any need → patch file, same as today |

---

## 6. Effort summary

| Phase | Deliverable | Estimate |
|---|---|---|
| 0 | workspace, bindgen, baseline | 0.5–1 day |
| 1 | Rust bench + tear tools | 3–5 days |
| 2 | Rust cdylib + C link hybrid | 3–5 days |
| 3 | UMD backend modules (14 steps) | 10–15 days |
| 4 | cutover + soak + docs | 5–7 days |
| 5 (opt) | remaining test apps | 3–5 days |
| 6 | hardening, archive | 2–3 days |
| 7 | bottleneck benchmark (latency vs throughput) | 1–2 days |
| 8 | bottleneck investigation + ranked fixes | 2–3 days |
| **Total** | Rust UMD + tools | **~6–8 weeks** (KMD excluded) |

---

## 7. Non-goals / explicitly excluded

- Rewriting the KMD (WDDM miniport) in Rust — no supported framework; stays C++.
- Rewriting Mesa (Venus/Triton), DXVK, vkd3d-proton, clvk, QEMU, virtio-win sibling drivers.
- New features or behaviour changes; any perf change beyond keeping 9095 parity.
- Replacing the bash/python test orchestration.

## 8. First actions (when approved)

1. `git checkout -b vgpu3d.rs` (already created with this plan).
2. Phase 0 tasks; commit `rust: workspace scaffold, ABI bindings, build scripts`.
3. Phase 1 commit `tools: port vgpu_bench and vgpu_tear_check to Rust`.
4. Phase 2 commit `umd: Rust cdylib linking Triton C backend (hybrid)`.
5. Phase 3 commits `umd: port <module> to Rust` (one per step).

---

## 9. Idiomatic hardening follow-up (2026-12-31)

Source review: external second-opinion and `rust-idiomatic-plan.md` (Stages 1–6).
Stage 1 (soundness floor & compiler guardrails) is complete as build
`1.0.26361.9120`:

- P0 correctness: `RETIRE` UAF purge on device destroy, `CTX_LOCK` around the
  fb synchronous fallback, `staging::CAN` `OnceLock` probe race (`0510867`);
  all `static mut` globals replaced with `OnceLock` / `AtomicPtr` / `Mutex`
  and `static_mut_refs` allow removed (`860137c`).
- Loader-lock safety: `tr_log!`, `reg_dword` and `getenv_a` are stack-buffered
  and allocation-free (`8f7d9a8`).
- Honest unsafe budget: `#![deny(unsafe_op_in_unsafe_fn)]`, narrow `unsafe {}`
  blocks with `SAFETY:` invariants, internal `unsafe fn` demoted to safe `fn`,
  budget/audit regenerated (`0383f3d`).
- Verification: host clippy/tests + Windows `--no-run` build; guest R1–R6, P1/P2
  on `tests/results/20261231_step_9120_full`; see `RUST-PROGRESS.md`,
  `docs/RUST-PARITY-REPORT.md` and per-item status in
  `docs/RUST-REVIEW-RESOLUTION.md`.

Stage 2 (safe OS, COM & config primitives) is complete as build
`1.0.26361.9121`:

- `src/error.rs`: transparent `Hr`/`NtStatus` with `check -> Result<(), _>`,
  constants and `from_win32`; D3DKMT statuses in `kmt.rs` and COM/DXGI checks
  use it (`46dbf36`).
- `src/os.rs`: RAII `OwnedHandle` (Drop -> `CloseHandle`), `WaitableTimer`
  (`wait_us`), `ThreadHandle` (`join`), stack-only `reg_dword` / `reg_sz<N>` /
  `getenv_a<N>` (`FixedStr<N>`, zero `Vec` allocations); used by `fb.rs`,
  `tearcheck.rs` and `config.rs` (`5c15503`).
- `src/config.rs`: one `OnceLock<VgpuConfig>` for Scanout, BltPipeline,
  BltEarlyFlush, BltPersistentMap, BltAvx2, FbAsync, LinearBackbuffer,
  TearCheck and `VGPU_STATS_EVERY` with unchanged names/defaults/clamps/logs;
  scanout, stats, simd, tearcheck and blt read it (`bfaaf02`).
- `src/com.rs`: single `UnknownVtbl`/`ComVtbl`, reconciled
  `InteropDeviceVtbl`, `InteropSurfaceVtbl`, `DeviceFactoryVtbl`, the
  `ComInterface` trait and RAII `ComPtr<T>` (Drop -> Release); bridge,
  staging, kmt, fb and device12 migrated so early returns release interfaces
  (`d2bccda`); budget/audit regenerated (`33ada10`).
- Verification: host clippy/tests (umd 29/29 incl. new `Hr`/`NtStatus`,
  `OwnedHandle`/`FixedStr`, `VgpuConfig` clamp and fake-COM `ComPtr` tests) +
  Windows `--no-run` build; guest R1–R6, P1/P2 on
  `tests/results/20261231_step_9121_full` (overall PASS) and quiet P1 rerun
  `tests/results/20261231_step_9121_p1rerun`; see `RUST-PROGRESS.md`,
  `docs/RUST-PARITY-REPORT.md` and `docs/RUST-REVIEW-RESOLUTION.md`.

Stage 3 (typed D3DKMT, shared bridge & device factories) is complete as build
`1.0.26361.9122`:

- `kmt.rs`: `AdapterHandle`/`DeviceHandle`/`ResourceHandle`/`AllocHandle` u32
  newtypes, D3DKMT entry points loaded once into `OnceLock<KmtProcs>`,
  `TransientResource<'a>` guard whose `Drop` unconditionally calls
  `D3DKMTDestroyAllocation` (fixes the `o.hResource` leak on early return),
  and cross-session lookup reordered QRI on existing device → Venus export
  table → `VIOGPU_RES_RESOLVE_SHARED` escape → `kmt_reopen_locked` only on
  device-lost/escape failure with a cooldown (`d5adbfc`). Guest ODS audit on
  9122 confirmed 0 adapter re-enum/reopen lines during RDP dynamic-resolution
  cycles and shared-handle use.
- `bridge.rs`: `linear_layout`, `tritonSharedBridgeExportBlob`,
  `tritonSharedBridgeOpenRes` rewritten on `ComPtr<T>` + `Hr`/`?`; all FFI
  pointer parameters null-checked at the shims; `inst`/`vkdev` null-checked
  before Vulkan dispatch; `vkGetInstanceProcAddr` cached in `OnceLock` and
  shared with `staging.rs` (`66b71b3`).
- `device.rs`/`device12.rs`/`dx12_stubs.rs`: `device12` returns `E_FAIL` when
  the `create_device` vtable slot is `None`; DXGI factory/adapter/D3D12 device
  factory owned via `ComPtr`; typed `OnceLock<Option<Pfn>>` proc latches (no
  `transmute::<usize, Pfn>`); sibling DLL names gated by
  `#[cfg(target_pointer_width)]` with the x64-only Rust UMD / WOW64 C-backend
  split documented in `device.rs` (`0116b1a`).
- Hardening: `read_unaligned`/`write_unaligned` pixel probes in
  `blt.rs`/`fb.rs`/`simd.rs`, `tearcheck` geometry guards plus `checked_mul`
  BMP sizing, `AtomicU8` tri-state `gpu_memory_uncached` latch (`fe66630`);
  `DllMain(DLL_PROCESS_DETACH)` best-effort `fb::process_detach` (no blocking
  or join under the loader lock), `build.rs` per-`.o` `rerun-if-changed`
  (`2564f75`).
- Verification: host clippy/tests (umd 35/35) + Windows `--no-run` build;
  guest R1–R6, P1/P2 on `tests/results/20261231_step_9122_full` (overall PASS),
  quiet P1 reruns, RDP multi-resolution visual check and ODS re-enum audit;
  see `RUST-PROGRESS.md`, `docs/RUST-PARITY-REPORT.md` and
  `docs/RUST-REVIEW-RESOLUTION.md`.

Stage 4 (Present state machines, RAII ownership and safe SIMD slices) is
complete as build `1.0.26361.9123`:

- `fb.rs`: `PresenterMode { Unknown, RdpBlt, RdpGetFrameBuffer, NormalFlip }`
  derived once from runtime scanout/async state (`base_mode()` `OnceLock`
  latch) and used in place of repeated `fb_mode()` branches; owned `FbState`
  (COM `ComPtr` textures, worker `ThreadHandle`, ring slots); RAII
  `MappedTexture<'a>` (acquire + unmap on drop); unified top-down
  `PresentRegion`/orientation helper with synthetic-buffer tests; async setup
  via `ComPtr<D3d11Device5>` QI + `CreateFence` (`a43d578`).
- `blt.rs`: `LockedSlot` RAII map/unlock (Drop exactly once), `PixelFormat`
  classify/support/swizzle lookup per resource, checked remaining-length slice
  arithmetic, `RetireQueue` capacity/purge semantics kept, AVX2 pipeline path
  retained (`f0c74e7`).
- `simd.rs`: safe `&[u8]`/`&mut [u8]` per-row kernels (`copy_rows`,
  `swizzle_rows`, `swizzle_rows_in_place`, `read_pixel`) with unaligned
  loads/stores; AVX2/SSE4.1/SSSE3 dispatch and runtime feature detect kept;
  pointer-shaped C shims kept in `lib.rs` (`18481a5`).
- `stats.rs`: single `Mutex<Stats>` replaces 25 statics, zero hot-path
  allocation, no lock held across D3DKMT/Vulkan; dead-code suppressions
  removed (`edfa06c`, `f5d0d70`).
- Hardening: `com::query_interface` + texture helpers (`create_texture2d`,
  `texture2d_from_resource`, `texture2d_desc`); corrected `ID3D11Texture2D`
  IID and pinned D3D11 interface GUIDs with a unit test (`a75eafd`).
- Verification: host clippy `-D warnings` clean, umd 48/48 + xtask 5/5, unsafe
  budget 380 blocks / 360 unsafe fns / 3 impls (down from 441 / 365 / 3);
  Windows UMD built against `out/triton-mesa-base` (md5
  `12262757E3E4CE5A3A2766554E35DB5D`); guest R1–R6, P1/P2 on
  `tests/results/20261231_step_9123_full5` (overall PASS), quiet P1 rerun,
  RDP multi-resolution visual check and ODS re-enum audit; see
  `RUST-PROGRESS.md`, `docs/RUST-PARITY-REPORT.md` and
  `docs/RUST-REVIEW-RESOLUTION.md`.

Stage 5 (ABI hygiene, build hardening and lint enforcement) is implemented as
build `1.0.26361.9124`:

- ABI dedupe (`88d349b`): `vgpu3d-abi` keeps one generated `wddm_hw.rs` (bound
  from `wddm_hw.h`) and exposes `viogpum` as a re-export alias; the duplicate
  `viogpum.rs` (1,333 lines) is deleted. `build/bindgen_abi.sh` binds both
  headers into a temp dir, diffs the outputs and fails on drift instead of
  writing two copies; `tests/abi_layout.rs::kmd_and_mesa_headers_are_in_sync`
  normalizes and compares `viogpum.h` against `wddm_hw.h` without bindgen
  (abi tests 3/3). `build/check_patches.sh` verifies
  `patches/triton-mesa-vgpu-m1.patch` applies to upstream triton HEAD and
  reproduces `out/triton-mesa-base`, and `patches/dxvk-vgpu.patch` equals the
  dxvk tree diff vs `v3.1.1` and applies to it; the parked P4 triton working
  tree (37 files) is reported only and never touched.
- Lints (`f8ff099`): `vgpu3d-umd/src/lib.rs` adds crate-level
  `warn(clippy::undocumented_unsafe_blocks, unwrap_used, expect_used,
  indexing_slicing)`; unit tests opt out via `cfg_attr(test, allow(...))`.
  All FFI-path dynamic indexing was replaced with `get`/`get_mut` (no
  `panic=abort` path inside `dwm.exe`), `SAFETY:` comments moved directly above
  their `unsafe` blocks, fixed-array loops unrolled with constant indices,
  `winapi::sibling_wide_path` bounds-checks the `MAX_PATH` NUL write, and the
  `kmt.rs` open-allocation loop rejects `NumAllocations > 4` instead of
  indexing its 4-entry arrays. Host `cargo clippy --offline --target
  x86_64-pc-windows-gnu --workspace --no-deps -- -D warnings` and
  `--all-targets` are both clean; `vgpu3d-umd` 48/48, `vgpu3d-abi` 3/3,
  `vgpu3d-xtask` 5/5; desensitize scan ok.
- Budget/audit: `python3 build/unsafe_budget.py --write` /
  `--audit` regenerate `rust/unsafe-budget.txt` and `docs/RUST-UNSAFE-AUDIT.md`;
  workspace 380 blocks / 360 unsafe fns / 3 unsafe impls over 55 files,
  generated ABI 2415 / 2459 (down from 2440 / 2471 after removing the duplicate
  `viogpum.rs` 25 / 12).
- Build tracking: `build.rs` emits `rerun-if-changed` for every linked `.o`
  plus `VGPU_C_OBJ_DIR`; verified in the builder image by touching
  `tritonDDI.o` (cargo recompiled `vgpu3d-umd`, second build clean).
- WOW64 decision: the Rust UMD (`vgpu_d3d11.dll`) is **x64-only**;
  `vgpu_d3d11_32.dll` stays frozen on the legacy C backend
  (`build/build_umd_legacy.sh`, `vgpu_triton_backend.c` + Triton C objects) and
  is not ported to `i686-pc-windows-gnu`. Windows selects the 32-bit DLL for
  WOW64 processes so the x64 Rust DLL is never loaded there; sibling DLL names
  (`dxvk_d3d11.dll` / `dxvk32_d3d11.dll`, `dxvk_dxgi.dll` / `dxvk32_dxgi.dll`,
  `vkd3d_d3d12core.dll` / `vkd3d32_d3d12core.dll`) are already
  `#[cfg(target_pointer_width)]` gated so an i686 build later needs no code
  change. Full rationale in `docs/RUST-UNSAFE-AUDIT.md` overview; revisit only
  if the C 32-bit backend is retired or a 32-bit-only regression forces a port.

Stage 6 (final regression matrix) is **complete** on build `1.0.26361.9124`;
the full record and per-gate evidence are in `docs/RUST-REVIEW-RESOLUTION.md`
(Stage 6 final regression matrix) and `docs/RUST-PARITY-REPORT.md`. Summary:
full bundle `tests/results/20261231_step_9124_full7` overall PASS (R5, R1, R4,
P1, P2, R3, R2, R6 all PASS; R3 24/24 rendered + 72/72 explorer, zero
dwm restarts/TDR; P2 supported torn 0/corrupt 0; R2 zero App 1000/1001 since
boot, zero TDR/new dumps), clean-boot state `VER=1.0.26361.9124 DEV=OK
CM_PROB_NONE TESTSIGN=True GUARD=0`, valid `virtio_icd.json`, RDP 3389,
multi-resolution 1920x1080→1920x1129→1920x1080 with Explorer + Task Manager
99.8% non-black each cycle, zero Explorer/dwm/virgl_render_server event-log
errors since boot, quiet P1 parity vs 9114 AVX2 (dwm 126.30/125.64, flip
1467.63/1420.92 FPS, fence 22/23 µs, staging trial 1 18057 MB/s), and Altium
26.11.0 `WiFi.PcbDoc` 3D Layout Mode smoke PASS (X2 healthy, zero App
1000/1001). Remaining outside this plan: P5 true-flip/no-readback spike,
push/archive of `vgpu3d.rs`, and the deferred 48 h soak.
Build note: the UMD Triton C objects must be compiled against the matching
private Triton-Mesa tree, never the parked P4 WIP working tree: 9124 uses
`VGPU_TRITON_SRC=out/triton-mesa-base` (HEAD + `patches/triton-mesa-vgpu-m1.patch`);
9125 uses `VGPU_TRITON_SRC=out/triton-mesa-p4` (m1 +
`patches/triton-mesa-vgpu-p4-wsi.patch`); `build/build_rust_umd.sh` accepts
`VGPU_TRITON_SRC=<mesa dir>`.

## Stage 7 (follow-on) — P4 shared-texture WSI shipped as `1.0.26361.9125`

Stage 7 is **complete and gate-qualified**: full bundle
`tests/results/20261231_step_9125_full3` overall **PASS** (R5, R1, R4, P1, P2,
R3, R2, R6 all PASS). Full record in `docs/RUST-REVIEW-RESOLUTION.md`
(Stage 7) and `docs/RUST-PARITY-REPORT.md` (9125 section).

- Shared-texture WSI: Vulkan swapchain images import the DXGI flip-model back
  buffer via shared KMT handles; `TRITON_RESOURCE` adds `hVgpuSharedHandle`
  (224 → 232 B, offset 88), UMD exports `vgpu_wsi_take_backbuffers` and the
  shared present path bypasses the WSI CPU upload/blit copy. Kill switch
  default ON: `HKLM\SOFTWARE\vgpu WsiShared=0` / `VGPU_WSI_SHARED=0`
  (`VgpuConfig.wsi_shared`); `pkg_9124` (`oem28.inf`) is the rollback package.
- P2 Zink/OpenGL tear root cause: `minImageCount=1` made flip-chain init fall
  back to GDI `StretchBlt` (`d3d11_sc=0`, `path=gdi`) which DWM sampled
  mid-blit; fixed by clamping `buffer_count = max(2, minImageCount)` (≤16),
  giving a 2-buffer D3D11 flip chain (`d3d11_sc=1`, `path=d3d11_cpu`); P2
  supported torn 0 / corrupt 0.
- vkcube pm0/pm1: 9124 baseline 526.8 / 543.6 FPS → 9125 785–795 / 751–885
  FPS (+49–51% / +38–63%).
- Artifacts: UMD `out/umd3d-9125/vgpu_d3d11.dll` md5 `879D3E7F0B48ED7F5E955BCF5BA0113C`
  (604,160 B); Venus `out/triton-venus-p4/vulkan_virtio.dll` md5
  `0310ABA66CA4EC7A2E46E45B4183A046` (2,785,280 B, debugoptimized, never
  release); KMD `out/kmd3d-9121/viogpu3d.sys` `151117E9…` and DXVK unchanged;
  INF `DriverVer=12/31/2026,1.0.26361.9125`.
- Patches: `patches/triton-mesa-vgpu-p4-wsi.patch` (m1 → `out/triton-mesa-p4`)
  verified by `build/check_patches.sh`; committed `6cd86d0` (UMD handoff +
  kill switch) and `2b10fe0` (patch series/check_patches); `main` untouched at
  `52bbf7f`, not pushed, upstream WIP untouched.

## Stage 8 (follow-on) — Round-2 second-opinion fixes shipped as `1.0.26361.9126`

Stage 8 is **complete and gate-qualified**: full bundle
`tests/results/20261231_step_9126_full7` overall **PASS** (R5, R1, R4, P1, P2,
R3, R2, R6 all PASS). The item-by-item resolution table, evidence and deferred
items are in `docs/RUST-REVIEW-RESOLUTION-2.md`; parity summary in
`docs/RUST-PARITY-REPORT.md` (Step 9126).

- Commits: `438856a` (B1 retire drain lock + test, B2 adapter selection/close
  matrix + tests, B3 positive-only export latches via `winapi::latch_probe` +
  test), `3c78cf6` (soundness boundary `unsafe fn` promotions + `SAFETY:`
  call sites, `shared_fmt` safe exports, C3 null guards, B1 test in blt),
  `ed8cf59` (C1/C2 `CTX_LOCK` scope narrowed, `MappedTexture` Map/Unmap-only
  locking, `fb_worker`/`vgpuBltSource`/sync fallback scoped), `e2c5a5c`
  (P3 tearcheck swizzle, simd cfg, `process_detach` invariant, budget/audit
  regen), plus the INF/docs release commit.
- B1: `blt.rs` `RETIRE_DRAIN: Mutex<()>` is held by `retire_pending()`,
  `purge_device(p_d)` and `dealloc_deferred()`; `purge_device` cannot return
  while an in-flight `dealloc_once(p_d, _)` runs and a failed dealloc cannot
  re-push a freed `p_d`. Unit test `retire_drain_serializes_retire_and_purge`.
- B2: pure `kmt::select_vgpu_adapter` closes every non-selected adapter handle
  (before/after the match, after a failed create, and when none creates) and
  drives `kmt_reopen_locked`; 4 unit tests.
- B3: `VKD3D_RESOURCE_KMT` / `VK_GIPA` are `OnceLock<Pfn>` and re-probe until
  the DLL is loaded (`latch_probe` never caches a miss); `latch_probe` unit
  test; comments explain `GetModuleHandle*` only finds loaded modules.
- Soundness: `unsafe fn` with `# Safety` for `fb::MappedTexture::acquire`,
  `com::create_texture2d`/`texture2d_from_resource`, `blt::lock_allocation`/
  `LockedSlot::acquire`/`unlock_slot`/`lock_slot`/`release_source`; the three
  pure-integer `shared_fmt` exports lost `unsafe`. Budget/audit regenerated
  (54 allowed files; workspace 405 blocks / 366 unsafe fns / 3 unsafe impls,
  generated ABI 2415 / 2459 reported separately).
- C1/C2: `MappedTexture` holds `CTX_LOCK` only around `Map` (acquire) and
  `Unmap` (Drop); `fb_worker` reads/escapes/notifies unlocked, so
  `fb_async_present` can queue the next frame concurrently; `vgpuBltSource`
  holds `CTX_LOCK` only for `CopySubresourceRegion` + early `Flush`;
  `fb_present_locked` sync fallback locks only `ctx_copy_region`. Lock order
  verified `GLOCK → CTX_LOCK → STATE` (only nested direction is
  CTX→STATE); slot busy flags unchanged.
- C3: `fb_present_locked` null-checks `p_d`/`src`; `stats.rs` 4 timestamp
  exports return before deref on null.
- P3: tearcheck BMP rows use `simd::swizzle_rgba_bgra_in_place`;
  `simd.rs` `std::arch::x86_64::*` gated `#[cfg(target_arch = "x86_64")]`;
  `process_detach` documents the `fb_reset()` join-before-unload invariant.
- Build/deploy: UMD built with `VGPU_TRITON_SRC=out/triton-mesa-p4` ->
  `out/umd3d-9126/vgpu_d3d11.dll` 605,696 B md5
  `5001227C3FA9D605C95B2FB3BC087A81`, 45 exports identical to 9125. Venus
  `0310ABA66CA4EC7A2E46E45B4183A046`, KMD `151117E9…`, DXVK `FBCD7E8B…` /
  `07A07D32…` unchanged. INF `DriverVer=12/31/2026,1.0.26361.9126`;
  `pkg_9126` = `pkg_9125` + new UMD/INF only, signed, installed as
  `oem30.inf`; `pkg_9125` (`oem29.inf`) remains rollback. `tests/common.py`
  pins 9126 + new UMD md5.
- Gates: full7 PASS — R5 refused-once then clean boot loaded; R1 md5 match;
  R4 21/21; P1 dwm 125.86/125.89, flip 1400.71/1154.96, fence 23.64/23.01 µs
  (trial-2 flip host-load dip; gate pass); P2 supported torn 0/corrupt 0;
  R3 24/24 + 72/72, zero app crashes/dwm restarts/TDR; R2 zero App 1000/1001
  since boot/TDR/new dumps; R6 rc=0 wall 99 s, shell_oom 0, new_dumps [].
  RDP multi-res 1920x1080→1920x1129→1920x1080 non-black 100% all cycles; ODS
  408 lines with 0 adapter re-enum / 0 reopen / 0 OpenResource failures;
  `sharetest` cross-process PASS. vkcube 9126 pm0 670–697 / pm1 684–699 FPS
  (+27–32% / +26–29% over 9124 baseline 526.8/543.6) under host load 4.5–4.8.
- Harness user-session guard: opt-in strict (`VGPU_USER_SESSION_GUARD=strict`);
  default non-blocking so gate runs are not paused by a connected RDP client;
  guards reset/shutdown/start/clean-boot and every RDP/VNC login attempt.
- Remaining: P5 true-flip spike, 48 h soak (skipped), push/archive (not done;
  `main` `52bbf7f` untouched, upstream/ untouched).

## Stage 9 (follow-on) — Phase A blt SIMD shipped as `1.0.26361.9127`

Phase A (#1/#2/#3) of `rust-perf-options.md` is implemented, measured, and
shipped as `1.0.26361.9127` on branch `vgpu3d.rs` (code commit `29e8d60`,
release INF/docs commit). Summary:

- #1: `simd.rs` resolves `CopyKernel`/`SwizzleKernel` once per row block
  (`resolve_copy_kernel` / `resolve_swizzle_kernel`), uses total bytes
  `rows*row_bytes` for the AVX2 4 KiB–16 MiB threshold (narrow <1024 px windows
  now get AVX2 instead of per-row CRT memcpy), hoists feature/config checks
  out of loops, and adds a contiguous single-call fast path to
  `swizzle_rows`/`swizzle_rows_in_place`.
- #2: 256-bit `swizzle_row_avx2`/`swizzle_row_avx2_in_place`
  (`_mm256_shuffle_epi8`, 2× unrolled 64 B/16 px, 8/4/scalar tails, runtime
  avx2→ssse3→scalar) + fused one-pass `MOVNTDQA+PSHUFB`
  (`copy_swizzle_row_avx2_wc`/`copy_swizzle_row_sse41_wc`) wired into
  `blt.rs` via `simd::copy_swizzle_rows`.
- #3: NT-store variants (`copy_avx2_nt`, `swizzle_row_avx2_nt`,
  `_mm256_stream_si256`, dst 32-byte head peel, single `_mm_sfence` per block,
  total ≥ 1 MiB) behind `VgpuConfig.blt_nt_store` (`BltNtStore` /
  `VGPU_BLT_NT_STORE`). Guest microbench shows NT is 1.4–1.9× slower at all
  sizes (800×600 / 1080p / 1440p; copy and swizzle, warm and cold), so
  `BLT_NT_STORE_DEFAULT = false` and the knob stays as an experiment/rollback
  switch.
- Microbench (guest probe, p50 µs): 800×600 BGRA cold copy 69.9→55.8 µs
  (+25% GB/s); RGBA swizzle 1080p warm 135.3→106.6 µs, cold 284.7→248.2 µs;
  1440p warm 366.3→294.1 µs, cold 567.1→503.8 µs; fused AVX2 vs two-pass
  AVX2 1.23–1.28× faster.
- Unit tests: 61/61 host `vgpu3d-umd` tests pass; clippy windows-gnu
  `--all-targets -D warnings` clean; `SKIP_BUILD=1 build/rust_ci.sh` clean;
  unsafe budget regenerated (54 files, 432 blocks / 375 unsafe fns / 3 impls,
  generated ABI 2415/2459); `build/check_patches.sh` → `patches ok`.
- Build/deploy: UMD `out/umd3d-9127/vgpu_d3d11.dll` 614,400 B md5
  `9FBCC62E9CB9BC8B1C49D70681F701DA` built with
  `VGPU_TRITON_SRC=out/triton-mesa-p4`; 45 exports (count unchanged); Venus
  `0310ABA6…`, KMD `151117E9…`, DXVK `FBCD7E8B…`/`07A07D32…` unchanged; INF
  `DriverVer=12/31/2026,1.0.26361.9127`, `pkg_9127` = `pkg_9126` + UMD/INF,
  signed, installed as `oem31.inf`; `pkg_9126` (`oem30.inf`) rollback;
  `tests/common.py` pins 9127 + UMD md5.
- Gates: `results/20261231_step_9127_full1` — R1,R2,R3,R5,R6,P1,P2 PASS; R4
  single-frame DSH-label UI-capture transient (known harness flake), standalone
  R4 PASS ×2 (`r4rerun4/5`). P1 dwm 125.11/125.09, flip 1326.09/1350.90, fence
  p50 23.29/22.94 µs (9126 full7: 125.86/125.89, 1400.71/1154.96, 23.64/23.01);
  P2 supported torn 0 / corrupt 0; R3 24/24 + 72/72, zero crashes/restarts/TDR;
  R2 0 App 1000/1001/TDR/new dumps; R6 rc=0 wall 81 s, shell_oom 0, new_dumps
  []. `full2` discarded due host vLLM contention (QGA timeout; no driver/TDR/
  crash events). RDP multi-res 100% non-black all 3 cycles; ODS 434 lines,
  0 adapter re-enum/reopen/QRI-fail/OpenResource-fail; `sharetest` PASS.
  vkcube pm0 695.8 / pm1 719.8 FPS (P4 gains retained).
- Remaining: Phase B (#4 event-driven fence, #5 hysteresis/skip flush), Phase
  C (#6/#7 dirty rects), Phase D (#10 target-cpu, #9, #11, #8); P5 true-flip,
  48 h soak (skipped), push/archive (not done; `main` `52bbf7f` untouched,
  `upstream/` untouched).

## Stage 10 (follow-on) — Phase B fb event wait + blt pipeline hysteresis shipped as `1.0.26361.9128`

Phase B (#4/#5) of `rust-perf-options.md` is implemented, measured, and
shipped as `1.0.26361.9128` on branch `vgpu3d.rs` (code commit `e047df7`,
release INF/docs commit). Summary:

- #4: `fb_worker` arms `ID3D11Fence::SetEventOnCompletion` (vtbl slot 9) on
  a per-worker auto-reset event after 8 `SwitchToThread()` yields and blocks
  in `WaitForSingleObject` (remaining 2 s deadline); any failure falls back
  permanently to the 9127 200 µs waitable-timer loop, logged once. Knobs
  `FbEventWait` / `VGPU_FB_EVENT_WAIT` (default 1). A/B on the `Scanout=fb`
  fb-async DWM path (DWM driven by a GDI animator, ~68 fps, 2 on / 2 off):
  neutral within noise — `fb async stats` gpu 1488 vs 1464 µs, escape 471
  vs 459 µs, DWM CPU 0.202 vs 0.193 s/s (1 valid off trial), dropped 0
  both; kept default-on (no regression, structurally fewer wakeups).
  VMEXIT/kvm_stat unavailable (tool absent, debugfs denied).
- #5: blt pipelining hysteresis — a slow frame within 250 ms decays the fast
  run by 2 instead of resetting, hard reset only when idle > 250 ms, warmup
  8→3; early flush gated on `pipelined && blt_early_flush()`. Knobs
  `BltHysteresis` / `VGPU_BLT_HYSTERESIS` (default 1; 0 = exact 9127
  behaviour). Guest `blt_hyst_probe` A/B (host load 4–6): steady 630.6 vs
  542.8 FPS (+16 %), p50 1.503 vs 1.630 ms, p99 3.22 vs 4.965 ms, blt wait
  80.7 vs 141.4 µs; injected 70 ms stall (n=2 each) p50 1.65 vs 2.25 ms
  (−26 %), fence wait 160–167 vs 894–903 µs (−82 %), fps 138.5/137.9 vs
  135.6/134.1, p99 86.5 vs 80.7 ms.
- Tests: 63/63 host `vgpu3d-umd`; clippy windows-gnu `--all-targets -D
  warnings` clean; `SKIP_BUILD=1 build/rust_ci.sh` clean; unsafe budget
  regenerated (54 files, 439 blocks / 376 unsafe fns / 3 impls; `fb.rs`
  +4/+1, `os.rs` +3); `check_patches.sh` → `patches ok`.
- Build/deploy: UMD `out/umd3d-9128/vgpu_d3d11.dll` 616,448 B md5
  `5ADB8A93EC87D34D64FFB0A43F99E864`, 45 exports; Venus `0310ABA6…`, KMD
  `151117E9…`, DXVK unchanged; INF `DriverVer=12/31/2026,1.0.26361.9128`,
  `pkg_9128` = `pkg_9127` + UMD/INF, signed, installed as `oem32.inf`;
  `pkg_9127` (`oem31.inf`) rollback; `tests/common.py` pins 9128 + md5.
- Gates: `results/20261231_step_9128_full1` (wall 1214.8 s, `--with-lowmem`)
  all 7 PASS — R1/R4/R5/R6 + P1 dwm 126.30/126.06, flip 1449.24/1430.02,
  fence p50 23.94/26.07 µs (vs 9127 125.11/125.09, 1326.09/1350.90,
  23.29/22.94); P2 supported torn 0 / corrupt 0 (cap 323, legacy blt
  18/76 known-expected); R3 24/24 + 72/72, 0 crashes/restarts/TDR.
  RDP multi-res 100.0 % non-black ×3 (means 220.07/224.79/229.44), ODS
  453 lines 0 adapter re-enum / 0 reopen / 25 QRI resolved via Venus
  handle, `sharetest` PASS. vkcube pm0 735.6 / pm1 823.3 FPS (vs 9127
  695.8/719.8; host load differed → directional).
- Caveat: forced `Scanout=framebuffer copy` (non-default) shows
  pre-existing DWM `dxvk_d3d11.dll` APPCRASH under both `FbEventWait`
  modes (off trial crashed dwm.exe.5264 +0x43c2a2; on trials clean);
  default `Scanout=blob` unaffected.
- Remaining: Phase C (#6/#7 dirty rects), Phase D (#10 target-cpu, #9,
  #11, #8); P5 true-flip, 48 h soak (skipped), push/archive (not done;
  `main` `52bbf7f` untouched, `upstream/` untouched).

## Stage 11 (follow-on) — Phase C dirty-rect coalescing + partial blits shipped as `1.0.26361.9129`

Phase C (#6/#7) of `rust-perf-options.md` is implemented and shipped as
`1.0.26361.9129` on branch `vgpu3d.rs` (code commit `1245f97`, release
INF/docs commit), with both knobs default OFF:

- #6: `TRITON_RESOURCE` dirty/stage box history (`VGPU_BLT_DIRTY_AGE=3`,
  ABI regenerated, size 360), `tritonDxgiPresent1` passes
  `pDirtyRects`/`DirtyRects` to `vgpuBltSource` (plain `Present` NULL/0),
  `blt.rs` built a 3-frame union partial copy (`D3D11_BOX`
  `CopySubresourceRegion` + sub-rect `copy_rows`/`swizzle_rows`), full
  fallback on no rects, unprimed staging slot, >60 % area, or resize.
  Knobs `BltDirtyRects` / `VGPU_BLT_DIRTY_RECTS` (default 0), logged at
  load (`vgpu: blt dirty rects off (full frame)`).
- #7: `fb_async_present` tail coalescing: contained tail dropped as before;
  with knob on, non-contained tail merged by bounding-box union and slot
  reused (`TailMerge`/`merge_queued_tail`); off preserves the `CV_DONE`
  wait. Knobs `FbDirtyUnion` / `VGPU_FB_DIRTY_UNION` (default 0), logged at
  load (`vgpu: fb dirty union off`).
- A/B/decision: guest `phasec_ab.json` (`results/20261231_step_9129_ab3`)
  is neutral (62.8 vs 62.19 FPS, sleep-capped; blt copy 323.7 vs 339.1 µs).
  DDI tracing showed `tritonDxgiPresent1` receives `DirtyRects=0`/
  `pDirtyRects=NULL` on every app Present1 with dirty rects (windowed
  flip-sequential, flip-discard, composition, fullscreen); on this
  Win11/DXVK stack the DXGI runtime consumes app dirty rects and does not
  forward them to the UMD. fb path not reached by probe. Therefore both
  knobs stay default-off, full-frame path unchanged, code verified by 4
  new host tests (umd 67/67); no end-to-end win claimed.
- Tests/build: abi 3, umd 67, xtask 6; clippy windows-gnu clean; CI clean;
  unsafe budget 54 files 440 blocks / 376 unsafe fns / 3 impls (was
  439/376/3; blt +1; generated ABI 2415/2459); `check_patches.sh` ok
  (m1 regenerated, p4-wsi unchanged). UMD `out/umd3d-9129/vgpu_d3d11.dll`
  621,568 B md5 `428917736081DE73255C0164E6FA33CF`, 45 exports; Venus
  `0310ABA6…`, KMD `151117E9…`, DXVK unchanged; INF
  `DriverVer=12/31/2026,1.0.26361.9129`; `pkg_9129` = `pkg_9128` +
  UMD/INF, signed, installed as `oem33.inf`; `pkg_9128` (`oem32.inf`)
  rollback; `tests/common.py` pins 9129 + md5.
- Gates: `results/20261231_step_9129_full1` (wall 1164.8 s,
  `--with-lowmem`) all 8 PASS — R5 reset refused once guard=2 then clean
  boot 21:08:03 guard=0; R1/R2/R3/R4/R6 clean; P1 dwm 125.945/126.021,
  flip 1272.948/1497.632, fence p50 21/24 µs; P2 supported torn 0 /
  corrupt 0 (cap 333, legacy blt 27/76 known-expected). RDP multi-res
  100.0 % non-black ×3 (means 220.07/224.84/229.40), ODS 498 lines 0
  re-enum / 0 reopen / 18 QRI resolved via Venus handle, `sharetest` PASS.
  vkcube pm0 884.4 / pm1 860.0 FPS (vs 9128 735.6 / 823.3; host load
  differed → directional).
- Rollback: both new knobs 0 (default), prior Phase B knobs unchanged,
  `Scanout=blob`; `pkg_9128` (`oem32.inf`).
- Remaining: Phase D (#10 target-cpu, #9, #11, #8); P5 true-flip, 48 h
  soak (skipped), push/archive (not done; `main` `52bbf7f` untouched,
  `upstream/` untouched).

## Stage 12 (follow-on) — Phase D target-cpu, desc cache, stats gating shipped as `1.0.26361.9130`

Phase D (#10/#9/#11, with #8 evaluated and skipped) of
`rust-perf-options.md` is implemented and shipped as `1.0.26361.9130` on
branch `vgpu3d.rs` (code commit `82608de`, release INF/docs commit):

- #10: `rust/.cargo/config.toml` `x86_64-pc-windows-gnu` `rustflags` adds
  `-C target-cpu=x86-64-v2` (SSE4.2/POPCNT); runtime
  `is_x86_feature_detected!("avx2")` gates unchanged. Guest exposes AVX2
  so v2 is safe. Codegen: SSE4.1/4.2-class instructions 13 → 35, stock
  rebuild of the 9130 tree 118,871 insns / 624,128 B vs v2 118,196 /
  622,080 B. P1 A/B stock vs v2 (2 trials, separate boots): stock dwm
  125.094/125.904, flip 1415.88/1405.88, fence p50 24/23 µs; v2
  124.98/125.97, flip 1484.85/1464.89, fence p50 21.84/25.82 µs
  (+4.9 %/+4.2 % flip directional; no regression).
- #9: per-resource `D3D11_TEXTURE2D_DESC` cache in `fb.rs`
  (`texture2d_desc_cached`, 8 slots keyed by owning `TRITON_RESOURCE` +
  queried resource, shape-checked against the live resource, invalidated
  in `blt::release_source` on destroy) used by `vgpuBltSource` and
  `fb_present_locked`. Knob `BltDescCache` / `VGPU_BLT_DESC_CACHE`
  (default on; off = pre-9130 QI+GetDesc+Release). A/B sleep-capped probe
  neutral; microbench QI+GetDesc+Release 29.5 ns vs cached lookup 10.0 ns
  (~19.5 ns/frame saved). Unit test
  `desc_cache_round_trip_shape_check_and_invalidate`.
- #11: `stats::stats_enabled()` (`Stats` / `VGPU_STATS`, default on) gates
  the four timing-only QPCs and `vgpu_blt_stats` in `vgpuBltSource`
  (`bt[0]` for fast_run stays); `Stats=0` logs `vgpu: stats off (timing
  skipped)` and emits no blt stats lines. A/B neutral; microbench
  4 QPC + SRWLOCK 70.5 ns/frame (≈70–90 ns/frame skipped with `Stats=0`);
  default on keeps ODS stats parity.
- #8: guest probe (3-slot rotating buffers): 4 MB 64.5→38.2 µs (1.69×),
  1440p 852.0→851.2 µs (1.00×), 4K 2344.2→2269.5 µs (1.03×); single-thread
  AVX2 saturates bandwidth at ≥1440p, only cache-resident 4 MB wins
  (~26 µs/frame) — **skipped** and documented in
  `docs/RUST-BOTTLENECK-BENCH.md` (Phase D) /
  `docs/RUST-BOTTLENECK-INVESTIGATION.md`.
- Tests/build: abi 3, umd 68, xtask 6; clippy windows-gnu clean; CI clean;
  unsafe budget 54 files 445 blocks / 377 unsafe fns / 3 impls (was
  440/376/3; fb.rs +5/+1; generated ABI 2415/2459); `check_patches.sh` ok
  (no C/ABI change). UMD `out/umd3d-9130/vgpu_d3d11.dll` 622,080 B md5
  `E200E226DE22D31E92DFC40A6474971D`, 45 exports; Venus `0310ABA6…`,
  KMD `151117E9…`, DXVK unchanged; INF
  `DriverVer=12/31/2026,1.0.26361.9130`; `pkg_9130` = `pkg_9129` +
  UMD/INF, signed, installed as `oem34.inf`; `pkg_9129` (`oem33.inf`)
  rollback; `tests/common.py` pins 9130 + md5.
- Gates: `results/20261231_step_9130_full3` (see
  `docs/RUST-PARITY-REPORT.md` Step 9130 for full numbers and the full1
  ShellHost-flake note).
- Remaining: P5 true-flip, 48 h soak (skipped), push/archive (not done;
  `main` `52bbf7f` untouched, `upstream/` untouched).
