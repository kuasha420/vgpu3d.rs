# AGENT-NOTES.md: notes for AI agents working in this repo

Windows 11 guest GPU driver for QEMU/KVM virtio-gpu: a WDDM kernel driver plus Venus (Vulkan),
Triton DDI + DXVK (D3D10/11) and Zink (OpenGL) user-mode drivers, 64- and 32-bit.
Start with `README.md`, then `docs/SETUP.md`, then `docs/STATUS.md` (newest sections at the end).

## Ground rules

- **Plan first.** Show a numbered plan and get explicit approval before plan-level changes or new
  components. Small fixes inside an approved step don't need a new plan.
- **Commit only when asked.** Never push. Third-party trees get local branches only.
- **Mesa** (`mesa/`, `upstream/triton/mesa/`): follow its AGENTS.md. Never open MRs or comments
  upstream. Commits you write need the trailer `Generated-by: LLM`. Don't touch the directories
  that AGENTS.md lists as AI-restricted.
- **No personal data in the repo:** host IPs, SSH users/ports/key names, MACs, UUIDs, home paths,
  emails, credentials. Use placeholders or environment variables (e.g. `VGPU_SSH`). Before
  committing, check with `git grep`.
- Keep `patches/*.patch` in sync with the third-party branches:
  ```sh
  git -C mesa diff 7d52dbb HEAD > patches/mesa-venus-windows-vgpu.patch
  git -C upstream/dxvk diff v3.1.1 HEAD > patches/dxvk-vgpu.patch
  git -C upstream/triton/mesa diff $(git -C upstream/triton/mesa merge-base HEAD neptune) HEAD > patches/triton-mesa-vgpu-m1.patch
  git -C upstream/vkd3d-proton diff v3.1 HEAD > patches/vkd3d-proton-vgpu.patch
  git -C upstream/vkd3d-proton/subprojects/dxil-spirv diff > patches/vkd3d-proton-dxil-spirv.patch  # submodule, kept uncommitted
  git -C upstream/clvk diff 5aa061c HEAD > patches/clvk-vgpu.patch
  ```

## Architecture (where the code lives)

```
D3D12 → Triton DDI + vkd3d-proton ┐   D3D9 → Windows D3D9On12 → our D3D12
D3D10/11 → Triton DDI + DXVK ─────┤   (DXVK/vkd3d-proton run in-process inside the UMD)
OpenGL → Zink, OpenCL → clvk ─────┼→ Mesa Venus ICD (vulkan_virtio.dll, D3DKMT backend)
Vulkan → vulkan-1 ────────────────┘     → viogpu3d.sys (WDDM 2) → virtio-gpu → host virgl_render_server
```

- Most user-mode code is **not in this repo**: it lives in third-party trees (`mesa/`, `upstream/triton/mesa`,
  `upstream/dxvk`, `upstream/vkd3d-proton`, `upstream/clvk`), which are only recorded here as `patches/*.patch`.
  Those trees, `toolchain/` (WDK/SDK headers, `cl.sh`) and `out/` live in this checkout but are git-ignored.
  Everything the build and the tests need belongs under `/workspace`; the old `/driver` tree is abandoned.
- Every build script hardcodes `R=/workspace/driver` as the tree root, so `/workspace/driver` is a symlink to
  `/workspace` (git-ignored; recreate it with `ln -s /workspace /workspace/driver`). The `mesa/` worktree and the
  `build/incfix` links resolve through it too.
- In-repo code: `src/kmd3d/viogpu/viogpu3d/` (the KMD; `common/` = virtio-gpu queues/PCI, `shared/` = UMD↔KMD
  header and logging), `src/kmd3d-inf/` (INF + ICD manifests), `src/umd3d/` (Triton→DXVK/vkd3d-proton backend glue),
  `src/installer/` (NSIS), `src/umd/` (guest test programs), `tools/windows/` (guest install/test/bench scripts).
- The rest of `src/kmd3d/` is the vendored virtio-win tree; `src/kmd/` is the old phase-1 display-only driver.
  `viogpu3d/BUILDING.md` is upstream's Visual Studio/Neptune guide and doesn't apply. Our KMD build is
  `build/build_kmd3d.sh` (clang-cl + lld-link).
- Releases: version entry in `CHANGELOG.md`, the README badge/benchmarks, and a `docs/STATUS.md` section.

## Building

- `build/package_kmd3d.sh` builds the kernel driver and both UMDs and produces `out/vgpu3d-m1.zip`.
  It **fails if a binary wasn't rebuilt**, so never work around that check.
- `build/package_kmd3d.sh release` is the release package: NDEBUG kernel driver with only error prints
  compiled in, INF `DebugLevel=2`, and NDEBUG Venus/Zink from `VGPU_RELEASE=1` builds (`out/*-rel`).
  Without `release` you get the debug package (asserts, INF `DebugLevel=4` = information traces), which
  is the one to use while debugging. DXVK logs only when `DXVK_LOG_LEVEL` is set.
- `build/build_installer.sh [--package]` wraps the staged package into the NSIS installer
  `out/vgpu3d-setup-<version>.exe` (needs `makensis`). It refreshes `install.ps1`/`uninstall3d.ps1` in the
  package, so script fixes need no full rebuild. Test it with `/S` over SSH; the GUI needs the `vgpu-run` task.
- The UMD backend is the Rust `vgpu3d-umd` crate (`rust/`): `build/build_rust_umd.sh` builds
  `out/umd3d-rust/vgpu_d3d11.dll` inside the `vgpu3d-builder-rust` image (Triton C DDI objects compiled
  by the same script and linked into the cdylib). `build/build_umd_legacy.sh` is the C backend fallback;
  `build/rust_ci.sh` runs the desensitize scan, unsafe budget, ABI/pure-logic tests and the build.
- Third-party builds take an optional `32` argument for the WOW64 variant:
  `build_triton_venus.sh`, `build_dxvk.sh`, `build_vkd3d.sh`, `build_umd.sh`, `build_gl.sh`.
- After a container or session restart, apt packages may be gone. Check
  `which x86_64-w64-mingw32-gcc-posix i686-w64-mingw32-gcc-posix clang-cl-19 meson ninja`.
  After reinstalling the toolchain, **delete the meson build dirs (`out/*-build`)**: a partial
  rebuild mixing old and new objects produced a DLL that failed to load (error 1114).
- Builds pipe through `grep`/`tail`, so check that output files really have new timestamps.

## Rust workspace (`rust/`)

Workspace crates (`rust/Cargo.toml`, toolchain pinned in `rust-toolchain.toml` to `1.100.0`,
target `x86_64-pc-windows-gnu`, sources vendored in `rust/vendor` / `rust/vendor.tar.gz`):

- `vgpu3d-abi` — bindgen bindings, checked in: `vgpu_abi` (`src/include/vgpu_abi.h`),
  `viogpum` (`src/kmd3d/viogpu/shared/viogpum.h`), `wddm_hw`
  (`upstream/triton/mesa/src/virtio/virtio-gpu/wddm_hw.h`) and `triton` (Triton DDI
  structs + Win32/D3D/DXGI/D3DKMT COM/interfaces, 28.8k lines). Layout tests in
  `tests/abi_layout.rs`. Never hand-edit generated files; regenerate with
  `build/bindgen_abi.sh` and `build/bindgen_triton.sh`.
- `vgpu3d-umd` — cdylib `vgpu_d3d11.dll`. Rust modules: `env`, `stats`, `winapi`,
  `device`, `device12`, `kmt`, `bridge`, `staging`, `scanout`, `tearcheck`, `blt`,
  `fb`, `dx12_stubs`, `simd`, `shared_fmt`, `lib` (`DllMain`, `OpenAdapter10_2`,
  `OpenAdapter12`); `build.rs` links the Triton C DDI objects. The C backend
  (`vgpu_triton_backend.c`) is retired from this build; `vgpu_d3d12_backend.c`
  supplies only the four `vgpuBlt12*` blt-present helpers.
- `vgpu3d-bench` → `vgpu_bench.exe`; `vgpu3d-tear` → `vgpu_tear_check.exe`;
  `vgpu3d-xtask` (build/parity helper).
- `vgpu3d-tools` — one binary per ported `src/umd/*` test app (Phase 5, 24 bins):
  `modes`, `vgpulat`, `vgpuvram`, `vkmapleak`, `vkprops`, `vkfeat`, `d3d11test`,
  `sharetest`, `vgputest`, `cltest`, `gltest`, `dsbtest`, `blttest`,
  `readbacktest`, `d3d12test`, `d3d9test`, `dmltest`, `vkcompute`, `dxrprobe`,
  `tearcheck`, `tearcheck12`, `tearcheckvk`, `rttest`, `dxrtest`. Shared
  `src/tear.rs` runs the capture worker for the tearcheck family; `src/data/`
  embeds the `vkcompute` fill SPIR-V, `rttest` ray-tracing SPIR-V and `dxrtest`
  DXIL blobs. `vgpu3d-vk` is the bindgen Vulkan 1.4 core-types crate the tools
  load at runtime through `vulkan-1.dll` (generated, allow-listed as generated
  in the unsafe budget). `vgpu3d-dcompshim` builds the `dcomp.dll` proxy.

Build commands (run inside `vgpu3d-builder-rust:latest` with the repo mounted at
`/workspace/driver`):

- UMD: `bash build/build_rust_umd.sh` → `out/umd3d-rust/vgpu_d3d11.dll` (+ DXVK
  pair). Compiles the 19 Triton DDI `.c` files into `out/rust-umd-c/` (renames
  `OpenAdapter10_2`/`OpenAdapter12` to `vgpu_c_*`), then
  `cargo build --release --offline --target x86_64-pc-windows-gnu -p vgpu3d-umd`
  with `VGPU_C_OBJ_DIR=$C`; strips to `out/umd3d-rust/`.
- Tools: `bash build/build_rust_tools.sh` → `out/bench_rust/` (bench + tear) and
  `out/rust-tools/` (the 24 ported test apps + `dcomp.dll`).
- Legacy fallback: `bash build/build_umd_legacy.sh` (C backend, for rollback).
- CI gate: `bash build/rust_ci.sh` (desensitize scan, unsafe budget, host tests,
  then tools+UMD build; `SKIP_BUILD=1` skips the cross build).
- Host unit tests (pure logic, no Windows target needed):
  `cd rust && CARGO_NET_OFFLINE=true CARGO_TARGET_DIR=../out/rust-target-host cargo test --offline -p vgpu3d-abi -p vgpu3d-umd -p vgpu3d-xtask --target x86_64-unknown-linux-gnu`
  (2 ABI layout tests, 5 SIMD parity tests, 4 xtask parser/compare tests). `vgpu3d-bench`/
  `vgpu3d-tear` only build on Windows; compile their test targets with
  `cargo test --offline --no-run --target x86_64-pc-windows-gnu -p vgpu3d-bench -p vgpu3d-tear`.
- Clippy (`-D warnings`): `docker run --rm -v "$PWD":/workspace/driver -w
  /workspace/driver/rust vgpu3d-builder-rust:latest cargo clippy --offline --target
  x86_64-pc-windows-gnu --workspace -- -D warnings`. Generated `vgpu3d-abi` modules
  carry `#![allow(clippy::all)]`; `vgpu3d-umd` allows `static_mut_refs` for the
  C-port statics.
- `cargo audit` (host, scans `rust/Cargo.lock`; only the vendored `windows` tree,
  0 advisories).
- Unsafe budget: `python3 build/unsafe_budget.py` (or `cargo xtask unsafe` from
  `rust/`): allow-list (`vgpu3d-abi` generated, `vgpu3d-umd`, `vgpu3d-bench`,
  `vgpu3d-tear`, `vgpu3d-tools`) + checked-in counts `rust/unsafe-budget.txt`;
  every `unsafe {}` block needs a `// SAFETY:` comment. `python3
  build/unsafe_budget.py --audit` regenerates `docs/RUST-UNSAFE-AUDIT.md` (every
  block listed with justification).
- xtask (`cargo xtask <cmd>` from `rust/`, or `cargo run --offline -p
  vgpu3d-xtask -- <cmd>`): `abi`, `test-umd`, `test`, `unsafe`, `build-tools`,
  `build-umd`, `ci`, `clippy`, `parity <base.json> <cand.json> [--pct N]`,
  `parity-tools <base_dir> <cand_dir> [name...]` (C-vs-Rust tool output compare:
  decimal numbers masked, PASS/FAIL/RESULT/tags must match).

### FFI invariants (Rust ↔ Triton C / Windows ABI)

- **Struct layouts.** `vgpu3d-abi` is the single source of truth. `viogpum` and
  `wddm_hw` must stay identical; the ABI stays pointer-size neutral
  (`VIOGPU_UM_PTR`/`HANDLE` are 64-bit). `tests/abi_layout.rs` pins sizes/offsets
  against `tests/abi_layout_test.c`; run `tests/abi32/check.sh` after any ABI
  change. The D3DDDICB_* structs (`hResource` is a runtime `HANDLE`, not a
  `D3DKMT_HANDLE`) and COM vtable shapes must match `triton.rs` exactly.
- **Calling conventions.** C-visible symbols are `#[no_mangle] pub unsafe extern
  "C" fn` (Triton/Neptune symbols `npt_*`, `vgpuBlt*`, `vgpuFb*`,
  `vgpu_tearcheck*`, `tritonSharedBridge*`, `npt_shared_texture_*`, `vgpu_rs_*`
  SIMD helpers) or `extern "system"` (`DllMain`, `OpenAdapter10_2`,
  `OpenAdapter12` in `lib.rs`, forwarding to the renamed `vgpu_c_*` C exports).
  Parameter/return types must match the C declarations exactly
  (HRESULT/BOOL/i32/u32/raw pointers). No panic may cross the C ABI: release
  profile is `panic = "abort"`, and every entry point returns the exact C error
  code (`FAILED`/`E_*`, 0/1, `-1`) on failure instead of unwinding.
- **Ownership.** C-side `TRITON_DEVICE`/`TRITON_RESOURCE`/DDI state are allocated
  and freed by Triton C; Rust borrows them for a call or keeps a pointer only for
  the device lifetime guaranteed by the C side (e.g. `FbState.km_ptr` is passed to
  the fb worker and cleared by `vgpuFbDeviceDestroy`). Rust-owned state (`kmt`
  handles under its `Mutex`, `FbState` under `STATE`, blt retire list `RETIRE`,
  staging slots) is never freed by C. Ref-counted COM objects (`pResource`,
  `pPresentCompanion`) stay owned by `TRITON_RESOURCE` and are released only via
  `ID3D11Resource_Release`; `vgpuBltSourceRelease` releases Rust blt records before
  Triton's `tritonDestroyResource` calls `pfnDeallocateCb`. Allocation handles are
  opaque `D3DKMT_HANDLE`/lookup cookies (`VIOGPU_CREATE_ALLOCATION_EXCHANGE_EX.LookupCookie`,
  minted by `kmt.rs`), never cast pointers.
- **Locking.** Preserve the C lock order: present serialization; `CTX_LOCK`
  (`lock_ctx`) around ring-texture Map/Unmap; `STATE` (`lock_state`) for fb
  state; `GLOCK` for the fb worker job list; `kmt` device/adapter behind its
  `Mutex`. Never hold a lock across a host escape/queue wait (same rule as the
  KMD). `vgpu_fb_ctx_lock` semantics from the C backend are preserved.
- **Shared tables.** `shared_fmt.rs` provides the `npt_shared_texture_*` symbol
  functions the Triton C files call; virgl/DXGI enum values must match
  `virgl_hw.h` and the removed `npt_shared_texture.c`.
- **Generated C objects.** Triton C is compiled unchanged except the OpenAdapter
  rename and `-DVGPU_RUST_*` guards; never recompile `vgpu_d3d12_backend.c` with a
  stale arg list — reuse its `.o` (the script handles it). External trees
  (`upstream/triton/mesa`, `upstream/dxvk`) stay untouched except via
  `patches/*.patch`.

## Tests

- Host-side: `build/run_tests.sh` (ABI struct-layout test, clang) and `tests/abi32/check.sh` (32- vs 64-bit DWARF
  layout of `wddm_hw.h`).
- Guest test programs (`src/umd/*`): `build/build_tests.sh` → `out/tests64/` (64- and 32-bit), plus `gltest` from
  `build_gl.sh`. The whole regression suite is `tools/windows/suite.ps1` (27 tests, a PASS/FAIL table, screenshots
  of the windowed tests): copy the exes to `C:\vgpu\suite` and run it with `tools/vgpu-job.sh` (below).
  `d3d9test` checks the composed screen inside its window, so it catches frames that render but never reach DWM.

## The UMD ↔ KMD ABI

- Shared structs live in `upstream/triton/mesa/src/virtio/virtio-gpu/wddm_hw.h`, mirrored in
  `src/kmd3d/viogpu/shared/viogpum.h`. Keep the two identical.
- The ABI must stay pointer-size neutral (`VIOGPU_UM_PTR`/`VIOGPU_UM_HANDLE` are 64-bit).
  After changing it, run `tests/abi32/check.sh`.
- UMD-created allocations need a `VIOGPU_CREATE_ALLOCATION_EXCHANGE_EX` lookup cookie. Without
  one, `DxgkDdiOpenAllocation` can resolve a stale KMT handle to another process's allocation.
- Under GpuMmu, a TYPE_3D allocation only gets host backing once it has a GPU VA
  (`pfnMapGpuVirtualAddressCb`). vrend's "Illegal resource" in `transfer_iov` also means
  "no guest backing".

## Testing in the Windows VM

- Reach the guest over SSH. The connection details are environment-specific (`VGPU_SSH`), so
  ask the user and don't hardcode them. The guest shell is PowerShell 5.1. Use `scp -O` (legacy
  protocol) if SFTP is broken. For multi-line scripts, write a file, copy it over, and run it
  with `powershell -File`.
- GUI and GPU tests must run in the interactive session (session 0 sees no display adapter).
  `VGPU_SSH="<ssh args> <user>@<host>" tools/vgpu-job.sh job.ps1 [timeout] [files...]` copies the files, runs
  the script through the scheduled task `vgpu-run` (`tools/windows/run1.ps1`, `runjob.ps1`) and prints
  `C:\vgpu\job.txt`. Install a staged package over plain SSH with `tools/windows/install-zip.ps1`.
- Session 0 also sees no window titles: check for the user's open apps (Fusion is often open, maximized) with a
  screenshot, not `Get-Process` over SSH. A window behind them makes screen-pixel checks fail.
- Installing or reinstalling the driver restarts the adapter. With builds before 1.0.26313.15979 loaded, **every app holding a GPU
  device crashes** (Explorer, DWM, Fusion). Close the user's apps first, or say so.
- Logs:
  - Guest: DbgView writes `C:\vgpu\dbg.log`. It grows without limit, so rotate it.
  - Host QEMU/virgl: `/var/log/libvirt/qemu/<domain>.log`. If it is mounted into the
    container, read it with `sudo -n`.
- Screenshots (`C:\vgpu\shot.ps1`) are the only proof a frame rendered: a white or black window
  can still produce benchmark scores. Check a mid-run screenshot for every benchmark.

## Benchmark hygiene

- Before measuring, list the guest's environment variables:
  `^(VN_|MESA|ZINK|DXVK|GALLIUM|VGPU)`. Leftover `VN_PERF`/`VN_DEBUG` debug settings once made
  every Venus call synchronous and skewed all results.
- Compare runs only at the **same desktop resolution**: the CPU display path scales with desktop size
  (Steel Nomad 2300 on a 4K desktop, 3084 on 1080p). Switch modes with `tools/windows/setmode.ps1`.
- The guest display must be **awake**: Windows turns it off after 5 idle minutes and a `vgpu-run` job is not
  input. With it asleep DWM stops composing and windowed scores jump (GravityMark D3D11 30230 vs 8165, FurMark
  OpenGL 8771 vs 5900); exclusive fullscreen gets slower. `bench-release.ps1` wakes it before each run.
- Benchmarks such as GravityMark cancel on any input. Ask the user not to touch the VM window.
- Runners:
  - `tools/windows/unigine-run.ps1` (Heaven/Valley, Phoronix automation define)
  - `tools/windows/bench3.ps1` (FurMark 2, GravityMark)
  - `tools/fusion-bench/bench.sh` (Autodesk Fusion via MCP)
- Known issues to keep in mind:
  - DX9 comes from Windows' D3D9On12 on our D3D12; OpenCL is clvk (64-bit, `build/build_clvk.sh`, two-stage
    LLVM build) registered as OpenCLDriverName (never install the MS Compatibility Pack: Dozen <-> our D3D12
    deadlocks Vulkan). DX12 is vkd3d-proton with a CPU-waited queue gate.
  - `VgpuBootGuard` (VioGpu3D service key) holds the driver's start time until 45 s of uptime. If it is still
    set at the next boot and Windows recorded no clean shutdown after it, DriverEntry refuses to load (Code 37,
    0xC0000001, guard = 2); install.ps1 resets it.
  - Superposition D3D11 renders darker, harder shadows than its OpenGL path. Investigated and closed as
    not a driver bug (docs/STATUS.md); don't reopen without a native-Windows reference.
  - Fullscreen tests need the app in the foreground: run `C:\vgpu\fg.ps1 -Name <process>` beside it.
    A GDI screenshot shows only DWM's black desktop while a blt-model app owns exclusive fullscreen;
    the frames go through the framebuffer copy (check the "fb async frame ... centre=" log lines).
  - Never kill DbgView while apps run: a dead DbgView that still owns DBWIN_BUFFER makes every
    OutputDebugString block (looks like a driver hang inside OpenAdapter/present).
  - Stuck GPU queue: `VN_VGPU_TRACE_SUBMIT=C:\vgpu\vn-trace.txt` logs every Venus submit's semaphores.
  - 3DMark (Steam demo): the first launch shows a UAC prompt on the secure desktop (screenshots fail and
    nothing in the user session can click it). Accept it from the hypervisor: `virsh send-key <domain>
    KEY_LEFTALT KEY_Y` once `consent.exe` is running. Start runs from the GUI, watch with `3dmark-watch.ps1`. The workload's vkd3d-proton log lands in `Documents\3DMark\3DMark.log`. After
    killing 3DMark, also kill its `javaw.exe`, or Steam keeps the game "running" and refuses to relaunch it.
  - Driver changes that touch shared (external-memory) images can crash DWM in a loop (viewer: "display not
    active"); check `Dwminit` events in the Application log right after installing.
