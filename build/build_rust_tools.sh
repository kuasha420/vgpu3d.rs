#!/bin/bash
# Build the Rust bench/tear tools -> out/bench_rust/*.exe and the ported
# src/umd test apps -> out/rust-tools/*.exe.
set -eu
R=${R:-/workspace/driver}
[ -d "$R/rust/vendor" ] || tar xzf "$R/rust/vendor.tar.gz" -C "$R/rust"
cd "$R/rust"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$R/out/rust-target}
export CARGO_NET_OFFLINE=true
cargo build --release --offline --target x86_64-pc-windows-gnu -p vgpu3d-bench -p vgpu3d-tear "$@"
O=$R/out/bench_rust
mkdir -p "$O"
T=$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release
cp "$T/vgpu_bench.exe" "$O/vgpu_bench.exe"
cp "$T/vgpu_tear_check.exe" "$O/vgpu_tear_check.exe"
ls -la "$O"

cargo build --release --offline --target x86_64-pc-windows-gnu -p vgpu3d-tools "$@"
TO=$R/out/rust-tools
mkdir -p "$TO"
for b in modes vgpulat vgpuvram vkmapleak vkprops vkfeat d3d11test sharetest \
         vgputest cltest gltest dsbtest blttest readbacktest d3d12test \
         d3d9test dmltest vkcompute dxrprobe tearcheck tearcheck12 tearcheckvk \
         rttest dxrtest vramalloc; do
  cp "$T/$b.exe" "$TO/$b.exe"
done
cargo build --release --offline --target x86_64-pc-windows-gnu -p vgpu3d-dcompshim "$@"
cp "$T/dcomp.dll" "$TO/dcomp.dll"
ls -la "$TO"
