#!/bin/bash
# Verify the external-tree patches are clean against their upstream trees.
#
#   * triton: patches/triton-mesa-vgpu-m1.patch must apply cleanly to the
#     upstream HEAD export and reproduce `out/triton-mesa-base` byte-for-byte
#     (the m1 baseline); patches/triton-mesa-vgpu-p4-wsi.patch then applies on
#     top of m1 and reproduces `out/triton-mesa-p4` (the shared-WSI tree the
#     9125 Venus/UMD are built from). The upstream working tree may
#     additionally carry parked P4 WSI experiments; they are reported, not
#     touched (AGENT-NOTES rule: never edit upstream/*).
#   * dxvk: patches/dxvk-vgpu.patch must equal the upstream tree's diff from
#     the v3.1.1 tag (working tree included) and apply cleanly to v3.1.1.
#
# Read-only: uses git archive into temp dirs, never modifies upstream trees.
set -eu
R=${R:-$(cd "$(dirname "$0")/.." && pwd)}
TRITON=$R/upstream/triton/mesa
DXVK=$R/upstream/dxvk
P_TRITON=$R/patches/triton-mesa-vgpu-m1.patch
P_TRITON_P4=$R/patches/triton-mesa-vgpu-p4-wsi.patch
P_DXVK=$R/patches/dxvk-vgpu.patch
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

echo "== triton-mesa-vgpu-m1.patch"
mkdir -p "$TMP/triton"
git -C "$TRITON" archive HEAD | tar -x -C "$TMP/triton"
if ! (cd "$TMP/triton" && git apply --check -p1 "$P_TRITON"); then
    echo "FAIL: $P_TRITON does not apply to upstream triton HEAD" >&2
    exit 1
fi
(cd "$TMP/triton" && git apply -p1 "$P_TRITON")
if [ -d "$R/out/triton-mesa-base" ]; then
    if ! diff -qr "$TMP/triton" "$R/out/triton-mesa-base" >/dev/null; then
        echo "FAIL: HEAD + triton patch != out/triton-mesa-base" >&2
        diff -qr "$TMP/triton" "$R/out/triton-mesa-base" | head -20 >&2 || true
        exit 1
    fi
    echo "ok: patch applies to HEAD and reproduces out/triton-mesa-base"
else
    echo "ok: patch applies cleanly to upstream triton HEAD"
fi

echo "== triton-mesa-vgpu-p4-wsi.patch"
if ! (cd "$TMP/triton" && git apply --check -p1 "$P_TRITON_P4"); then
    echo "FAIL: $P_TRITON_P4 does not apply on top of m1" >&2
    exit 1
fi
(cd "$TMP/triton" && git apply -p1 "$P_TRITON_P4")
if [ -d "$R/out/triton-mesa-p4" ]; then
    if ! diff -qr "$TMP/triton" "$R/out/triton-mesa-p4" \
        --exclude=subprojects --exclude=__pycache__ >/dev/null; then
        echo "FAIL: HEAD + m1 + p4-wsi != out/triton-mesa-p4" >&2
        diff -qr "$TMP/triton" "$R/out/triton-mesa-p4" --exclude=subprojects --exclude=__pycache__ | head -20 >&2 || true
        exit 1
    fi
    echo "ok: p4-wsi applies on top of m1 and reproduces out/triton-mesa-p4"
else
    echo "ok: p4-wsi applies cleanly on top of m1"
fi
PARKED=$(git -C "$TRITON" diff --stat | tail -1 || true)
if git -C "$TRITON" status --short | grep -q .; then
    echo "info: upstream triton working tree carries parked P4 experiments ($PARKED)"
else
    echo "ok: upstream triton working tree clean"
fi

echo "== dxvk-vgpu.patch"
mkdir -p "$TMP/dxvk"
git -C "$DXVK" archive v3.1.1 | tar -x -C "$TMP/dxvk"
if ! (cd "$TMP/dxvk" && git apply --check -p1 "$P_DXVK"); then
    echo "FAIL: $P_DXVK does not apply to upstream dxvk v3.1.1" >&2
    exit 1
fi
git -C "$DXVK" diff v3.1.1 > "$TMP/dxvk-diff.patch"
if ! diff -q "$TMP/dxvk-diff.patch" "$P_DXVK" >/dev/null; then
    echo "FAIL: $P_DXVK does not match upstream dxvk tree diff vs v3.1.1" >&2
    diff -u "$P_DXVK" "$TMP/dxvk-diff.patch" | head -40 >&2 || true
    exit 1
fi
echo "ok: patch matches upstream dxvk tree diff and applies to v3.1.1"
echo "patches ok"
