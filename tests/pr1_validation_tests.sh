#!/bin/bash
# SPDX-License-Identifier: LicenseRef-MITNC-1.1
# PR #1 validation tests that are not Rust unit tests.
# Each test prints PASS/FAIL; exit 0 only if all pass.
set -u
cd "$(dirname "$0")/.."
fail=0

pass() { echo "PASS  $1"; }
neg()  { echo "FAIL  $1: $2"; fail=1; }

# Extract a top-level source function body: from the line containing `pat` up
# to a line that is exactly `}` (both Rust and C++ here close at column 1).
fn_body() {
  awk -v pat="$2" '
    !found && index($0, pat) > 0 { found = 1 }
    found { print }
    found && $0 == "}" { exit }
  ' "$1"
}

# PR request: no executable artifacts in the PR.
if git ls-files | grep -qiE '\.exe$'; then
  neg pr1_no_tracked_exe "tracked .exe file present"
else
  pass pr1_no_tracked_exe
fi

# PR request: headless Windows 11 certificate trust via certutil.
if grep -q "certutil.exe -addstore -f Root" tools/windows/install.ps1 &&
   grep -q "certutil.exe -addstore -f TrustedPublisher" tools/windows/install.ps1; then
  pass pr1_install_certutil_headless
else
  neg pr1_install_certutil_headless "install.ps1 does not use certutil -addstore -f for both stores"
fi

# PR request: KMD CpuBltTo contiguous fast path uses the source vertical offset dy.
if grep -q "(SIZE_T)(y0 + dy) \* sstride" src/kmd3d/viogpu/viogpu3d/viogpu_allocation.cpp; then
  pass pr1_kmd_cputblt_dy_source_offset
else
  neg pr1_kmd_cputblt_dy_source_offset "CpuBltTo fast path does not apply dy to source"
fi

# PR request: DwmComposing expires stale FB_PRESENT brackets after 500 ms.
if grep -q "VIOGPU_FB_BRACKET_STALE_100NS = 5000000ULL" src/kmd3d/viogpu/viogpu3d/viogpu_adapter.cpp &&
   grep -q "now - end > VIOGPU_FB_BRACKET_STALE_100NS" src/kmd3d/viogpu/viogpu3d/viogpu_adapter.cpp; then
  pass pr1_kmd_dwm_stale_bracket
else
  neg pr1_kmd_dwm_stale_bracket "DwmComposing has no 500 ms stale bracket check"
fi

# Review fix: an orphan BEGUN bracket is timestamped and expires after 500 ms
# so DwmComposing does not return TRUE forever with no END.
kmd_cpp=src/kmd3d/viogpu/viogpu3d/viogpu_adapter.cpp
kmd_h=src/kmd3d/viogpu/viogpu3d/viogpu_adapter.h
kmd_begin="$(fn_body "$kmd_cpp" 'VioGpuAdapter::FbFrameBegin(')"
kmd_dwm="$(fn_body "$kmd_cpp" 'VioGpuAdapter::DwmComposing(')"
stamp_line="$(printf '%s\n' "$kmd_begin" | grep -nF 'InterlockedExchange64(&m_DwmBeginTime, (LONG64)KeQueryInterruptTime());' | cut -d: -f1 | head -1)"
begun_line="$(printf '%s\n' "$kmd_begin" | grep -nF 'InterlockedExchange(&m_DwmFrameBegun, (LONG)frameId);' | cut -d: -f1 | head -1)"
stale_line="$(printf '%s\n' "$kmd_dwm" | grep -nF 'static const ULONGLONG VIOGPU_FB_BRACKET_STALE_100NS = 5000000ULL;' | cut -d: -f1 | head -1)"
begun_check_line="$(printf '%s\n' "$kmd_dwm" | grep -nF 'const LONG begun = InterlockedCompareExchange(&m_DwmFrameBegun, 0, 0);' | cut -d: -f1 | head -1)"
guard_ok=0
if printf '%s\n' "$kmd_dwm" | grep -qF 'begin != 0 && !(now > begin && now - begin > VIOGPU_FB_BRACKET_STALE_100NS)'; then
  guard_ok=1
fi
if grep -qF 'volatile LONG64 m_DwmBeginTime; // KeQueryInterruptTime of the latest BEGIN' "$kmd_h" &&
   grep -qF 'm_DwmBeginTime = 0;' "$kmd_cpp" &&
   [ -n "$stamp_line" ] && [ -n "$begun_line" ] && [ "$stamp_line" -lt "$begun_line" ] &&
   [ -n "$stale_line" ] && [ -n "$begun_check_line" ] && [ "$stale_line" -lt "$begun_check_line" ] &&
   [ "$guard_ok" -eq 1 ]; then
  pass pr1_kmd_dwm_begun_bracket_guard
else
  neg pr1_kmd_dwm_begun_bracket_guard "KMD DwmComposing has no stale begun-bracket timestamp guard"
fi

# Review fix: UMD scanout takeover must stop FB_PRESENT frame BEGINs and reset
# an async fb worker left running by an earlier presenter mode.
fb_src=rust/vgpu3d-umd/src/fb.rs
fb_begin="$(fn_body "$fb_src" 'fn vgpuFbFrameBegin(')"
fb_guard_line="$(printf '%s\n' "$fb_begin" | grep -nF 'blob_scanout()' | cut -d: -f1 | head -1)"
fb_lock_line="$(printf '%s\n' "$fb_begin" | grep -nF 'lock_glock()' | cut -d: -f1 | head -1)"
if [ -n "$fb_guard_line" ] && [ -n "$fb_lock_line" ] && [ "$fb_guard_line" -lt "$fb_lock_line" ]; then
  pass pr1_umd_fb_begin_scanout_guard
else
  neg pr1_umd_fb_begin_scanout_guard "vgpuFbFrameBegin sends FB_PRESENT without an early blob_scanout() return"
fi

fb_present="$(fn_body "$fb_src" 'fn fb_present_locked(')"
fb_normal_branch="$(printf '%s\n' "$fb_present" | awk '
  !found && index($0, "PresenterMode::NormalFlip") > 0 { found = 1 }
  found { print }
  found && index($0, "return;") > 0 { exit }
')"
if printf '%s\n' "$fb_normal_branch" | grep -qF 'fb_reset()'; then
  pass pr1_umd_fb_normalflip_reset
else
  neg pr1_umd_fb_normalflip_reset "NormalFlip early return does not reset an async fb worker"
fi

# Build hygiene: extra_guids.o must be rebuilt when build/extra_guids.c changes.
if grep -qE 'extra_guids\.c" +-nt|extra_guids\.c -nt|\-nt +"?\$R/out/umd3d-build/extra_guids\.o' build/build_rust_umd.sh; then
  pass pr1_build_extra_guids_rebuild
else
  neg pr1_build_extra_guids_rebuild "build_rust_umd.sh reuses extra_guids.o whenever it exists (no mtime check)"
fi

exit "$fail"
