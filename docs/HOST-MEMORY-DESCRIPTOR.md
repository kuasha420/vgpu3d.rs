# Host memory descriptor (`opt/vgpu3d/hostmem`)

The vgpu3d KMD reports dedicated video memory from a read-only descriptor
supplied by the host at VM start. It does not read `VideoMemoryMB` from the
registry, and no per-host value is stored in the guest.

## Format

ASCII, key=value lines, maximum 256 bytes:

```text
vgpu_host_memory=1
kind=uma|discrete
dedicated_bytes=<u64 decimal>
source=<render-node or PCI BDF>
```

- `kind=uma`: `dedicated_bytes` must be 0. KMD publishes no VRAM segment and
  marks the shmem segment `PopulatedFromSystemMemory = TRUE`. DXGI reports the
  shmem window as dedicated system memory; no 83 GiB GTT value is exposed.
- `kind=discrete`: `dedicated_bytes` is the real dedicated VRAM of the host GPU
  behind the VM's render node. KMD publishes `dedicated_bytes - shmem.length`
  as the extra VRAM segment.
- Missing, malformed, or zero-sized discrete descriptors fall back to UMA.
- A stale guest `VideoMemoryMB` value is ignored.

## Host transport

Stock QEMU `-fw_cfg` carries the descriptor:

```xml
<qemu:arg value='-fw_cfg'/>
<qemu:arg value='name=opt/vgpu3d/hostmem,file=/run/vgpu3d/win11-guest.hostmem'/>
```

The libvirt qemu hook writes `/run/vgpu3d/<domain>.hostmem` before QEMU starts:

```sh
sudo tools/host/install-libvirt-qemu-hook.sh
sudo systemctl restart libvirtd
```

The hook in `tools/host/libvirt-qemu-hook.sh`:

- reads the VM's `<gl rendernode='...'>` from its domain XML;
- maps the render node to its PCI BDF;
- NVIDIA: queries `nvidia-smi --query-gpu=memory.total,pci.bus_id` and matches
  the PCI BDF (never guesses GPU 0); writes `kind=discrete` and the real VRAM;
- AMD/Intel: uses the host Vulkan ICD from the domain XML to classify
  `deviceType`; integrated -> `kind=uma`, discrete -> `mem_info_vram_total`;
- writes the UMA fallback on any probe error, so VM start never depends on the
  probe succeeding.

A host GPU or CPU change is picked up automatically on the next VM start
because the hook recomputes the descriptor from the current render node.

## Guest verification and VRAM test

`vramalloc.exe` (Rust tool, built by `build/build_rust_tools.sh`, outputs to
`out/rust-tools/vramalloc.exe`) prints the DXGI adapter memory, the Venus
device-local heap, and allocates device-local Vulkan memory in chunks:

```text
vramalloc [target_mib] [chunk_mib]    # default 65536 1024
```

- AMD iGPU UMA: `vramalloc 2048` -> DXGI dedicated=0 MiB, dedicated_system=4096 MiB.
- NVIDIA discrete: `vramalloc 65536` -> target 64 GiB device-local allocation.

Expected readback on the current AMD iGPU VM (`hostmem=4G`):

```text
DXGI adapter vgpu: dedicated=0 MiB, dedicated_system=4096 MiB
HardwareInformation.qwMemorySize = 4294967296
HardwareInformation.MemorySize   = 4294967295
```

Expected readback on NVIDIA RTX PRO 6000 (97,887 MiB):

```text
DXGI adapter vgpu: dedicated=97887 MiB, dedicated_system=0 MiB
HardwareInformation.qwMemorySize = 102641958912
```
