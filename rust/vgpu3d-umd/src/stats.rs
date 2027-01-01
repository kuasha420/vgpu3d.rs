//! Present/blt/framebuffer statistics counters and ODS logging.
//!
//! Port of `vgpu_reg_dword`, `vgpu_stats_every`, `vgpu_fb_stats`,
//! `vgpuPresentTailStats`, `vgpuPresentStats` and `vgpu_blt_stats` from
//! `vgpu_triton_backend.c`. The `TR_LOG` line formats are unchanged (the
//! regression suite greps them).
//!
//! All hot-path counters live in one `Mutex<Stats>` (zero allocation, no
//! locking of other state while held). Callers release the framebuffer state
//! lock and the context lock before calling in, so no deadlock is possible.

use std::sync::{Mutex, OnceLock};

use crate::tr_log;
use crate::winapi;

static QPF_FREQ: OnceLock<i64> = OnceLock::new();

/// Cached `QueryPerformanceFrequency`.
pub(crate) fn qpf() -> i64 {
    *QPF_FREQ.get_or_init(|| {
        let mut freq: i64 = 0;
        // SAFETY: QueryPerformanceFrequency writes through a valid stack pointer.
        unsafe { winapi::QueryPerformanceFrequency(&mut freq) };
        freq
    })
}

pub fn qpc() -> i64 {
    let mut v: i64 = 0;
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe { winapi::QueryPerformanceCounter(&mut v) };
    v
}

/// `VGPU_STATS_EVERY=<n>` overrides the 600-frame interval (default 600).
pub fn stats_every() -> u32 {
    crate::config::config().stats_every
}

/// Whether hot-path timing collection is enabled (`Stats` / `VGPU_STATS`,
/// default on). When off, `vgpuBltSource` skips its four timing-only QPCs and
/// the `vgpu_blt_stats` call; the QPC that feeds `fast_run` pipelining stays.
pub fn stats_enabled() -> bool {
    crate::config::config().stats
}

#[no_mangle]
pub extern "C" fn vgpu_stats_every() -> u32 {
    stats_every()
}

/// HKLM\SOFTWARE\vgpu <name> (REG_DWORD), default `def`.
pub fn reg_dword(name: &str, def: u32) -> u32 {
    winapi::reg_dword(name, def)
}

#[no_mangle]
pub unsafe extern "C" fn vgpu_reg_dword(name: *const i8, def: u32) -> u32 {
    let s = if name.is_null() {
        ""
    } else {
        // SAFETY: caller passes a NUL-terminated registry value name.
        unsafe { core::ffi::CStr::from_ptr(name) }.to_str().unwrap_or("")
    };
    reg_dword(s, def)
}

#[derive(Clone, Copy)]
struct FbStats {
    map_us: f64,
    esc_us: f64,
    sum_area: u64,
    sum_full: u64,
    n: u32,
}

impl FbStats {
    const fn new() -> Self {
        Self {
            map_us: 0.0,
            esc_us: 0.0,
            sum_area: 0,
            sum_full: 0,
            n: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct TailStats {
    fb: [f64; 2],
    cb: [f64; 2],
    cbmax: [f64; 2],
    n: [u32; 2],
}

impl TailStats {
    const fn new() -> Self {
        Self {
            fb: [0.0; 2],
            cb: [0.0; 2],
            cbmax: [0.0; 2],
            n: [0; 2],
        }
    }
}

#[derive(Clone, Copy)]
struct PresentStats {
    gate: f64,
    gap: f64,
    n: u32,
    blt: u32,
    flip: u32,
    other: u32,
    last: i64,
    pgate: f64,
    pgap: f64,
    pn: u32,
    plast: i64,
}

impl PresentStats {
    const fn new() -> Self {
        Self {
            gate: 0.0,
            gap: 0.0,
            n: 0,
            blt: 0,
            flip: 0,
            other: 0,
            last: 0,
            pgate: 0.0,
            pgap: 0.0,
            pn: 0,
            plast: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct BltStats {
    acc: [f64; 5],
    n: u32,
    last: i64,
}

impl BltStats {
    const fn new() -> Self {
        Self {
            acc: [0.0; 5],
            n: 0,
            last: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct FbAsyncStats {
    wait_us: f64,
    esc_us: f64,
    sum_area: u64,
    sum_full: u64,
    n: u32,
    dropped: u32,
}

impl FbAsyncStats {
    const fn new() -> Self {
        Self {
            wait_us: 0.0,
            esc_us: 0.0,
            sum_area: 0,
            sum_full: 0,
            n: 0,
            dropped: 0,
        }
    }
}

struct Stats {
    fb: FbStats,
    tail: TailStats,
    present: PresentStats,
    blt: BltStats,
    fb_async: FbAsyncStats,
}

impl Stats {
    const fn new() -> Self {
        Self {
            fb: FbStats::new(),
            tail: TailStats::new(),
            present: PresentStats::new(),
            blt: BltStats::new(),
            fb_async: FbAsyncStats::new(),
        }
    }
}

static STATS: Mutex<Stats> = Mutex::new(Stats::new());

fn lock_stats() -> std::sync::MutexGuard<'static, Stats> {
    STATS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Every `vgpu_stats_every()` presents: average share of the frame updated and
/// time waiting for the readback (Map) and in the KMD escape.
#[no_mangle]
pub unsafe extern "C" fn vgpu_fb_stats(area: u64, full: u64, t: *const i64) {
    if t.is_null() {
        return;
    }
    let mut st = lock_stats();
    let s = &mut st.fb;
    let us = 1e6 / qpf() as f64;
    // SAFETY: caller passes three QPC timestamps (t[0]..t[2]).
    let (t0, t1, t2) = unsafe { (*t, *t.add(1), *t.add(2)) };
    s.map_us += (t1 - t0) as f64 * us;
    s.esc_us += (t2 - t1) as f64 * us;
    s.sum_area += area;
    s.sum_full += full;
    s.n += 1;
    if s.n == stats_every() {
        tr_log!(
            "vgpu: fb stats n={} updated={}% avg us: copy+map={} escape={}",
            s.n,
            (s.sum_area * 100 / if s.sum_full != 0 { s.sum_full } else { 1 }) as u32,
            (s.map_us / s.n as f64) as u32,
            (s.esc_us / s.n as f64) as u32
        );
        *s = FbStats::new();
    }
}

/// Time after the GPU gate: framebuffer copy (scanout) and runtime present
/// callback (windowed); logged every 300 presents of each kind.
#[no_mangle]
pub unsafe extern "C" fn vgpuPresentTailStats(
    windowed: i32,
    t1: *const i64,
    t2: *const i64,
    t3: *const i64,
) {
    if t1.is_null() || t2.is_null() || t3.is_null() {
        return;
    }
    let mut st = lock_stats();
    let s = &mut st.tail;
    let us = 1e6 / qpf() as f64;
    // SAFETY: caller passes three QPC timestamps.
    let (a1, a2, a3) = unsafe { (*t1, *t2, *t3) };
    let c = (a3 - a2) as f64 * us;
    let (fb, cb, cbmax, n) = if windowed != 0 {
        (&mut s.fb[1], &mut s.cb[1], &mut s.cbmax[1], &mut s.n[1])
    } else {
        (&mut s.fb[0], &mut s.cb[0], &mut s.cbmax[0], &mut s.n[0])
    };
    *fb += (a2 - a1) as f64 * us;
    *cb += c;
    if c > *cbmax {
        *cbmax = c;
    }
    *n += 1;
    if *n == 300 {
        tr_log!(
            "vgpu: {} present tail n=300 avg us: fb={} cb={} (max {})",
            if windowed != 0 { "windowed" } else { "scanout" },
            (*fb / 300.0) as u32,
            (*cb / 300.0) as u32,
            *cbmax as u32
        );
        *fb = 0.0;
        *cb = 0.0;
        *cbmax = 0.0;
        *n = 0;
    }
}

/// Per-process present statistics. Windowed: count by DXGI present flags,
/// average gate time and present gap, every `vgpu_stats_every()`. Scanout:
/// own counters, every 300.
#[no_mangle]
pub unsafe extern "C" fn vgpuPresentStats(
    flags: u32,
    windowed: i32,
    t0: *const i64,
    t1: *const i64,
) {
    if t0.is_null() || t1.is_null() {
        return;
    }
    let mut st = lock_stats();
    let s = &mut st.present;
    // SAFETY: caller passes two QPC timestamps.
    let (a0, a1) = unsafe { (*t0, *t1) };
    if windowed == 0 {
        let pus = 1e6 / qpf() as f64;
        s.pgate += (a1 - a0) as f64 * pus;
        if s.plast != 0 {
            s.pgap += (a0 - s.plast) as f64 * pus;
        }
        s.plast = a1;
        s.pn += 1;
        if s.pn == 300 {
            tr_log!(
                "vgpu: scanout present stats n={} avg us: gate={} gap={} ({:.1} fps)",
                s.pn,
                (s.pgate / s.pn as f64) as u32,
                (s.pgap / (s.pn - 1) as f64) as u32,
                1e6 * (s.pn - 1) as f64 / if s.pgap != 0.0 { s.pgap } else { 1.0 }
            );
            s.pgate = 0.0;
            s.pgap = 0.0;
            s.pn = 0;
        }
        return;
    }
    let us = 1e6 / qpf() as f64;
    s.gate += (a1 - a0) as f64 * us;
    if s.last != 0 {
        s.gap += (a0 - s.last) as f64 * us;
    }
    s.last = a1;
    if flags & 0x1 != 0 {
        s.blt += 1;
    } else if flags & 0x2 != 0 {
        s.flip += 1;
    } else {
        s.other += 1;
    }
    s.n += 1;
    if s.n == stats_every() {
        tr_log!(
            "vgpu: present stats n={} blt={} flip={} other={} avg us: gate={} gap={}",
            s.n,
            s.blt,
            s.flip,
            s.other,
            (s.gate / s.n as f64) as u32,
            (s.gap / (s.n - 1) as f64) as u32
        );
        s.gate = 0.0;
        s.gap = 0.0;
        s.n = 0;
        s.blt = 0;
        s.flip = 0;
        s.other = 0;
    }
}

/// VGPU_BLT_STATS: per-process averages of the blt-source stages, every
/// `vgpu_stats_every()` frames.
#[no_mangle]
pub unsafe extern "C" fn vgpu_blt_stats(w: u32, h: u32, bt: *const i64) {
    if bt.is_null() {
        return;
    }
    let mut st = lock_stats();
    let s = &mut st.blt;
    let ms = 1000.0 / qpf() as f64;
    // SAFETY: caller passes five QPC timestamps (bt[0]..bt[4]).
    let b: [i64; 5] = unsafe { [*bt, *bt.add(1), *bt.add(2), *bt.add(3), *bt.add(4)] };
    s.acc[0] += (b[1] - b[0]) as f64 * ms;
    s.acc[1] += (b[2] - b[1]) as f64 * ms;
    s.acc[2] += (b[3] - b[2]) as f64 * ms;
    s.acc[3] += (b[4] - b[3]) as f64 * ms;
    if s.last != 0 {
        s.acc[4] += (b[0] - s.last) as f64 * ms;
    }
    s.last = b[4];
    s.n += 1;
    if s.n == stats_every() {
        tr_log!(
            "vgpu: blt stats {}x{} avg us: wait={} lock={} copy={} unlock={} gap={}",
            w,
            h,
            (s.acc[0] * 1000.0 / s.n as f64) as u32,
            (s.acc[1] * 1000.0 / s.n as f64) as u32,
            (s.acc[2] * 1000.0 / s.n as f64) as u32,
            (s.acc[3] * 1000.0 / s.n as f64) as u32,
            (s.acc[4] * 1000.0 / (s.n - 1) as f64) as u32
        );
        s.acc = [0.0; 5];
        s.n = 0;
    }
}

/// Worker-side statistics, logged every `vgpu_stats_every()` frames:
/// queue-to-ready (GPU copy latency) and the escape. `dropped` is the number
/// of queued jobs discarded since the previous worker completion.
pub(crate) fn fb_async_stats(
    area: u64,
    full: u64,
    queued: i64,
    ready: i64,
    done: i64,
    dropped: u32,
) {
    let mut st = lock_stats();
    let s = &mut st.fb_async;
    let us = 1e6 / qpf() as f64;
    s.wait_us += (ready - queued) as f64 * us;
    s.esc_us += (done - ready) as f64 * us;
    s.sum_area += area;
    s.sum_full += full;
    s.dropped += dropped;
    s.n += 1;
    if s.n == stats_every() {
        tr_log!(
            "vgpu: fb async stats n={} updated={}% avg us: gpu={} escape={}, dropped {}",
            s.n,
            (s.sum_area * 100 / if s.sum_full != 0 { s.sum_full } else { 1 }) as u32,
            (s.wait_us / s.n as f64) as u32,
            (s.esc_us / s.n as f64) as u32,
            s.dropped
        );
        *s = FbAsyncStats::new();
    }
}
