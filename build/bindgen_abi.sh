#!/bin/bash
# Regenerate the checked-in Rust bindings for the vgpu3d ABI headers.
# Run inside the vgpu3d-builder-rust image (needs bindgen + libclang).
# The generated files in rust/vgpu3d-abi/src/ are committed; CI diffs them.
# Single source of truth for the UMD<->KMD header: `viogpum.h` and `wddm_hw.h`
# must produce byte-identical bindgen output. Both headers are bound into a
# temp directory, diffed, and only one module (`wddm_hw.rs`) is installed; the
# crate exposes `viogpum` as a re-export alias (see `src/lib.rs`). A drift fails
# the script instead of silently producing two diverging copies.
set -eu
R=${R:-/workspace/driver}
M=${VGPU_TRITON_SRC:-$R/upstream/triton/mesa}
OUT=$R/rust/vgpu3d-abi/src
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$OUT" "$TMP"

bindgen "$R/src/include/vgpu_abi.h" -o "$OUT/vgpu_abi.rs" \
    --no-doc-comments --use-core \
    --allowlist-type "VGPU_.*" \
    --allowlist-var "VGPU_.*|IOCTL_VGPU_.*|FILE_DEVICE_UNKNOWN|METHOD_BUFFERED|FILE_READ_ACCESS|FILE_WRITE_ACCESS" \
    -- -DVGPU_ABI_STANDALONE=1

for pair in "viogpum:$R/src/kmd3d/viogpu/shared/viogpum.h" \
            "wddm_hw:$M/src/virtio/virtio-gpu/wddm_hw.h"; do
    name=${pair%%:*}; hdr=${pair#*:}
    bindgen "$hdr" -o "$TMP/$name.rs" \
        --no-doc-comments --use-core \
        --allowlist-type "VIOGPU_.*" \
        --allowlist-var "VIOGPU_.*|VIRGL_.*|VGPU_.*" \
        -- -target x86_64-pc-windows-gnu -fms-extensions \
           -I"$R/out/winddk" -I/usr/x86_64-w64-mingw32/include \
           -include windows.h -include "$R/out/winddk/vgpu_mingw_ddk.h" -include stddef.h
done
# On Windows LONG/ULONG are 32-bit; bindgen maps them to ::core::ffi::c_long/c_ulong,
# which are 64-bit on Linux. Pin the Windows widths so host-side layout tests match.
for f in "$TMP/viogpum.rs" "$TMP/wddm_hw.rs" "$OUT/vgpu_abi.rs"; do
    sed -i 's/::core::ffi::c_ulong\b/u32/g; s/::core::ffi::c_long\b/i32/g' "$f"
done

if ! diff -u "$TMP/viogpum.rs" "$TMP/wddm_hw.rs"; then
    echo "ABI DRIFT: viogpum.h and wddm_hw.h generate different bindings" >&2
    exit 1
fi
cp "$TMP/wddm_hw.rs" "$OUT/wddm_hw.rs"
rm -f "$OUT/viogpum.rs"
echo "bindings written to $OUT (viogpum.h == wddm_hw.h)"
