//! Rust port of `src/umd/vgpulat/vgpulat.c` — fence round-trip latency of the
//! vgpu control device (no Vulkan).

use std::ffi::c_void;

use vgpu3d_abi::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_MODE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;

use vgpu3d_tools::util::{qpc, qpf, wide};

fn ioctl(h: HANDLE, code: u32, buf: &mut [u8], n: usize) -> bool {
    let mut r: u32 = 0;
    // SAFETY: DeviceIoControl passes the same valid buffer in/out with its byte size.
    unsafe {
        DeviceIoControl(
            h,
            code,
            Some(buf.as_ptr() as *const c_void),
            n as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            n as u32,
            Some(&mut r as *mut u32),
            None,
        )
        .is_ok()
    }
}

fn run(h: HANDLE, capset: u32, ring: u32, name: &str) {
    let f = qpf();
    let t0 = qpc();
    let mut mn = 1e9;
    let mut mx = 0.0;
    for _ in 0..100 {
        // SAFETY: VGPU_EXECBUFFER is a POD ioctl struct; zeroed is a valid initial state.
        let mut eb: VGPU_EXECBUFFER = unsafe { std::mem::zeroed() };
        eb.flags = VGPU_EXECBUF_FENCE
            | if ring != VGPU_RING_NONE {
                VGPU_EXECBUF_RING_IDX
            } else {
                0
            };
        eb.ring_idx = if ring == VGPU_RING_NONE { 0 } else { ring };
        let a = qpc();
        let mut ebuf = vec![0u8; std::mem::size_of::<VGPU_EXECBUFFER>()];
        // SAFETY: VGPU_EXECBUFFER is a POD struct; copy into byte buffer.
        unsafe {
            std::ptr::copy_nonoverlapping(
                &eb as *const VGPU_EXECBUFFER as *const u8,
                ebuf.as_mut_ptr(),
                ebuf.len(),
            );
        }
        let n = ebuf.len();
        if !ioctl(h, IOCTL_VGPU_EXECBUFFER, &mut ebuf, n) {
            println!("execbuffer failed 0");
            return;
        }
        // SAFETY: VGPU_EXECBUFFER is the struct the ioctl wrote back.
        let eb_out: VGPU_EXECBUFFER =
            unsafe { std::ptr::read(ebuf.as_ptr() as *const VGPU_EXECBUFFER) };
        let mut w: VGPU_WAIT_FENCE = unsafe { std::mem::zeroed() };
        w.ring_idx = ring;
        w.fence_id = eb_out.fence_id;
        w.timeout_ms = 1000;
        let mut wbuf = vec![0u8; std::mem::size_of::<VGPU_WAIT_FENCE>()];
        // SAFETY: VGPU_WAIT_FENCE is a POD struct.
        unsafe {
            std::ptr::copy_nonoverlapping(
                &w as *const VGPU_WAIT_FENCE as *const u8,
                wbuf.as_mut_ptr(),
                wbuf.len(),
            );
        }
        let n = wbuf.len();
        let ok = ioctl(h, IOCTL_VGPU_WAIT_FENCE, &mut wbuf, n);
        // SAFETY: VGPU_WAIT_FENCE is the struct the ioctl wrote back.
        let w_out: VGPU_WAIT_FENCE =
            unsafe { std::ptr::read(wbuf.as_ptr() as *const VGPU_WAIT_FENCE) };
        if !ok || w_out.signaled == 0 {
            println!("wait failed 0");
            return;
        }
        let b = qpc();
        let ms = (b - a) as f64 * 1000.0 / f as f64;
        if ms < mn {
            mn = ms;
        }
        if ms > mx {
            mx = ms;
        }
    }
    let t1 = qpc();
    let avg = (t1 - t0) as f64 * 1000.0 / f as f64 / 100.0;
    println!(
        "{:<28} capset {}: avg {:.3} ms  min {:.3}  max {:.3}",
        name, capset, avg, mn, mx
    );
}

fn main() {
    let caps = [VGPU_CAPSET_VIRGL2, VGPU_CAPSET_VENUS];
    for &capset in &caps {
        let path = wide("\\\\.\\VGpu3D");
        // SAFETY: CreateFileW on the fixed device path; handle checked.
        let h = unsafe {
            CreateFileW(
                windows::core::PCWSTR(path.as_ptr()),
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            )
        };
        let h = match h {
            Ok(h) => h,
            Err(e) => {
                println!("open failed {}", e.code().0 & 0xffff);
                std::process::exit(1);
            }
        };
        // SAFETY: VGPU_CONTEXT_INIT is a POD ioctl struct; zeroed is a valid initial state.
        let mut ci: VGPU_CONTEXT_INIT = unsafe { std::mem::zeroed() };
        ci.capset_id = capset;
        ci.num_rings = if capset == VGPU_CAPSET_VENUS { 4 } else { 0 };
        let mut cibuf = vec![0u8; std::mem::size_of::<VGPU_CONTEXT_INIT>()];
        // SAFETY: VGPU_CONTEXT_INIT is a POD struct.
        unsafe {
            std::ptr::copy_nonoverlapping(
                &ci as *const VGPU_CONTEXT_INIT as *const u8,
                cibuf.as_mut_ptr(),
                cibuf.len(),
            );
        }
        let n = cibuf.len();
        if !ioctl(h, IOCTL_VGPU_CONTEXT_INIT, &mut cibuf, n) {
            println!("context init failed 0");
            std::process::exit(1);
        }
        run(h, capset, VGPU_RING_NONE, "global timeline");
        if capset == VGPU_CAPSET_VENUS {
            run(h, capset, 0, "venus ring 0 (cpu)");
            run(h, capset, 1, "venus ring 1 (queue)");
        }
        // SAFETY: close the handle opened above.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }
}
