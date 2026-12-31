# Rust rewrite parity baseline — build 1.0.26361.9095

Reference artifacts for the Phase 1/2/3 parity gates (see `docs/RUST-PLAN.md`).
The 9095 package is the last known-good driver on the `win11-guest` guest.

## Binaries (MD5)

| Component | MD5 | Bytes | Source artefact |
|---|---|---|---:|---|
| `viogpu3d.sys` (KMD) | `52864CE1B0899C5E5D43B151DDD28E64` | 186,880 | `out/kmd3d/viogpu3d.sys` |
| `vgpu_d3d11.dll` (UMD) | `6E86458E392805CA8F2D37E482017842` | 326,144 | `out/umd3d-9091/vgpu_d3d11.dll` |
| `vulkan_virtio.dll` (Venus, debugoptimized) | `B7742FBF739551F1CBB3FC4FD295FA75` | 2,793,472 | `out/triton-venus-9087/vulkan_virtio.dll` |
| `dxvk_d3d11.dll` | `FBCD7E8B48078751357F0DF4E682BEA4` | 7,106,560 | `out/dxvk/dxvk_d3d11.dll` |
| `dxvk_dxgi.dll` | `07A07D328ACC7063C79732A6733FB1FB` | 5,156,352 | `out/dxvk/dxvk_dxgi.dll` |

UMD exports: `OpenAdapter10_2`, `OpenAdapter12` (`exports_9095.txt`).
Venus is a **debugoptimized** build (~2.79 MB); never a `VGPU_RELEASE=1` build
(4.1 MB, `dwm.exe` 0xc0000005 on RDP connect).

## Guest state at baseline

- Driver `1.0.26361.9095`, `DEV=OK/CM_PROB_NONE`, testsigning Yes, `VgpuBootGuard=0`.
- 4 vCPU, 24 GiB RAM, desktop 1920x1080.

## Performance baseline (`vgpu_bench`, active RDP session)

Trial JSONs: `bench_9095_t1.json`, `bench_9095_t2.json` (median/observed across runs on 9095):

| Metric | Value |
|---|---|
| `d3d11_3d_flip_720p` | 1354–1406 FPS (mean ~1384) |
| `d3d11_3d_flip_3buf_720p` | ~1295 FPS (1188–1379 observed) |
| `win32_dwm_flush` | 126.1 FPS |
| `vk_submit_fence_lat` | 22.8–24.5 µs |
| `d3d11_3d_blt_720p` | 627–765 FPS |

Gate: every metric within ±2 % of the 9095 baseline (measurement noise).

## Frame integrity baseline

`vgpu_tear_check` (see `tear_9095.log`): FLIP 2-buf/3-buf sync=0/1 and OpenGL
PASS with 0 torn/corrupt captures; the legacy 1-buffer Blt mode (`DISCARD(Blt)
1buf sync=0`) is known-legacy-expected tearing and is excluded from the gate.

## RDP stability baseline

Alternating RDP/VNC login scenario (`scenario_rdp_vnc.py`, sequence of 8
logins, 3 runs = 24/24): all logins succeed, zero Application 1000/1001,
zero TDR (System 4101), zero dwm restarts, zero new crash dumps.
