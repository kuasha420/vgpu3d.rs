#!/bin/bash
# Regenerate the checked-in Rust bindings for the Triton DDI state structs and
# the Win32/D3D/DXGI/D3DKMT COM interfaces the UMD backend calls.
# Run inside the vgpu3d-builder-rust image (needs bindgen + libclang).
# The generated file in rust/vgpu3d-abi/src/ is committed.
set -eu
R=${R:-/workspace/driver}
M=${VGPU_TRITON_SRC:-$R/upstream/triton/mesa}; N=$M/src/virtio/neptune
OUT=$R/rust/vgpu3d-abi/src
HDR=$R/out/triton_bindgen.h
mkdir -p "$R/out" "$OUT"

cat > "$HDR" <<'EOF'
#include "triton.h"
#include "tritonSharedBridge.h"
#include "npt_env.h"
#include "vgpu_blt.h"
EOF

bindgen "$HDR" -o "$OUT/triton.rs" --no-doc-comments --use-core \
    --allowlist-type "TRITON_DEVICE|TRITON_RESOURCE|TRITON_KM|triton_shared_texture_desc|triton_adapter_probe|npt_env|ID3D11Device|ID3D11Device1|ID3D11Device3|ID3D11Device5|ID3D11DeviceContext|ID3D11DeviceContext1|ID3D11DeviceContext3|ID3D11DeviceContext4|ID3D11Fence|ID3D11Texture2D|ID3D11Resource|IDXGIResource|IDXGIFactory1|IDXGIAdapter|IDXGIVkInteropSurface|D3DKMT_OPENRESOURCE|D3DKMT_QUERYRESOURCEINFO|D3DKMT_CREATEDEVICE|D3DKMT_ESCAPE|D3DKMT_DESTROYALLOCATION|D3D11_TEXTURE2D_DESC|D3D11_TEXTURE2D_DESC1|D3D11_BOX|D3D11_MAPPED_SUBRESOURCE|D3DDDICB_LOCK|D3DDDICB_UNLOCK|D3DDDICB_DEALLOCATE|D3DDDICB_ALLOCATE|D3DDDI_ALLOCATIONINFO|D3DDDI_ALLOCATIONINFO2|VIOGPU_CREATE_ALLOCATION_EXCHANGE_EX|VIOGPU_CREATE_ALLOCATION_EXCHANGE|D3DKMT_HANDLE|HANDLE|IUnknown|D3DKMT_ADAPTERINFO|D3DKMT_ENUMADAPTERS2|D3DKMT_QUERYADAPTERINFO|D3DKMT_CLOSEADAPTER|D3DKMT_DESTROYDEVICE|D3DDDI_MAPGPUVIRTUALADDRESS|D3DDDI_OPENALLOCATIONINFO|VIOGPU_ADAPTERINFO|DXGI_FORMAT|D3D_FEATURE_LEVEL|D3D_DRIVER_TYPE|D3D11_USAGE|D3D11_MAP|D3D11_CPU_ACCESS_FLAG|D3D11_RESOURCE_MISC_FLAG|D3D11_BIND_FLAG|D3D11_FENCE_FLAG|D3DDDICB_LOCK2|D3DDDICB_UNLOCK2|D3DKMT_CREATEDEVICE|D3DKMT_DESTROYDEVICE|D3DKMT_CLOSEADAPTER" \
    --allowlist-var "TRITON_.*|VGPU_.*|DXGI_FORMAT_.*|D3D11_.*|D3DKMT_.*|KMTQAITYPE_.*|VIOGPU_.*|VIRGL_.*" \
    -- -target x86_64-pc-windows-gnu -fms-extensions \
       -I"$R/out/winddk" -I/usr/x86_64-w64-mingw32/include \
       -include windows.h -include "$R/out/winddk/vgpu_mingw_ddk.h" -include stddef.h \
       -I"$N/triton" -I"$N" -I"$M/src" -I"$M/include" -I"$M/src/util" -I"$M/src/virtio" \
       -I"$R/out/umd3d-build" -I"$R/src/umd3d" \
       -DCOBJMACROS -DWIN32_LEAN_AND_MEAN -DVGPU_DXVK_INPROC
# On Windows LONG/ULONG are 32-bit; bindgen maps them to ::core::ffi::c_long/c_ulong,
# which are 64-bit on Linux. Pin the Windows widths so host-side tests match.
sed -i 's/::core::ffi::c_ulong\b/u32/g; s/::core::ffi::c_long\b/i32/g' "$OUT/triton.rs"
echo "bindings written to $OUT/triton.rs ($(wc -l < "$OUT/triton.rs") lines)"
