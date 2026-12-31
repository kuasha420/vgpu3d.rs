#!/bin/bash
# Local CI gate for the Rust rewrite: ABI layout test, desensitize scan, build.
# Run inside the vgpu3d-builder-rust image, or on the host with rust installed.
set -eu
R=${R:-/workspace/driver}
cd "$R"

# 1. Repo hygiene scan on everything staged/committed in the rust workspace.
bad=0
pat='(/home/[a-z]|[Cc]l[a]ude|an[t]hropic|192\.168\.|10\.0\.2\.|ssh-r[s]a|gh[p]_|s[k]-|BEGIN [A-Z ]*PRIVATE K[E]Y)'
if git rev-parse --git-dir >/dev/null 2>&1; then
  if git diff --cached --name-only -- rust build | grep -q .; then
    if git diff --cached -- rust build | grep -En "$pat" | grep -v 'vendor.tar.gz'; then bad=1; fi
  fi
  if git ls-files -- rust build | grep -v '^rust/vendor.tar.gz$' | xargs grep -En "$pat" 2>/dev/null; then bad=1; fi
fi
[ $bad -eq 0 ] || { echo "desensitize scan FAILED"; exit 1; }
echo "desensitize scan ok"

# 2. Unsafe budget (allow-list, SAFETY comments, per-file counts).
python3 "$R/build/unsafe_budget.py"

# 3. Host-side ABI layout + pure-logic unit tests (no Windows target needed).
cd "$R/rust"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$R/out/rust-target}
cargo test --offline -p vgpu3d-abi --target x86_64-unknown-linux-gnu
cargo test --offline -p vgpu3d-umd --target x86_64-unknown-linux-gnu
cargo test --offline -p vgpu3d-xtask --target x86_64-unknown-linux-gnu
echo "abi layout + umd/xtask unit tests ok"

# 4. Build tools + UMD (Windows target).
if [ "${SKIP_BUILD:-}" = "" ]; then
  cd "$R" && build/build_rust_tools.sh && build/build_rust_umd.sh
fi
echo "rust ci ok"
