//! Rust port of `src/umd/vgputest/vgputest.c` — smoke test for the VGpu3D
//! control device (`\\.\VGpu3D`). Usage: vgputest [-v].

use core::ffi::c_void;
use std::sync::atomic::{AtomicI32, Ordering};

use vgpu3d_abi::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_MODE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;

use vgpu3d_tools::util::wide;

static FAILS: AtomicI32 = AtomicI32::new(0);

fn line(tag: &str, msg: &str) {
    println!("{} {}", tag, msg);
}

fn check(ok: bool, msg: &str) {
    if !ok {
        FAILS.fetch_add(1, Ordering::Relaxed);
    }
    line(if ok { "[PASS]" } else { "[FAIL]" }, msg);
}

fn errcode(what: &str, e: u32) {
    println!("       {} -> Win32 error {} (0x{:x})", what, e, e);
}

unsafe fn ioctl_bytes(h: HANDLE, code: u32, buf: &mut [u8], in_len: u32, out_len: u32) -> Option<u32> {
    let mut r: u32 = 0;
    let ok = DeviceIoControl(
        h,
        code,
        Some(buf.as_ptr() as *const c_void),
        in_len,
        Some(buf.as_mut_ptr() as *mut c_void),
        out_len,
        Some(&mut r as *mut u32),
        None,
    );
    if ok.is_ok() {
        Some(r)
    } else {
        None
    }
}

unsafe fn ioctl_struct<T: Copy>(h: HANDLE, code: u32, t: &mut T) -> Option<u32> {
    let n = std::mem::size_of::<T>() as u32;
    let mut buf = vec![0u8; n as usize];
    std::ptr::copy_nonoverlapping(t as *const T as *const u8, buf.as_mut_ptr(), n as usize);
    let r = ioctl_bytes(h, code, &mut buf, n, n)?;
    std::ptr::copy_nonoverlapping(buf.as_ptr(), t as *mut T as *mut u8, n as usize);
    Some(r)
}

fn last_err(e: &windows::core::Error) -> u32 {
    e.code().0 as u32 & 0xffff
}

fn hexdump(p: &[u8], n: usize) {
    for (i, &b) in p.iter().enumerate().take(n) {
        if i % 16 == 0 {
            print!("       {:04x}: ", i);
        }
        print!("{:02x}{}", b, if i % 16 == 15 || i + 1 == n { "\n" } else { " " });
    }
}

fn main() {
    let _verbose = std::env::args().any(|a| a == "-v");
    // SAFETY: opens the control device and issues ABI-versioned ioctls.
    unsafe {
        let path = wide("\\\\.\\VGpu3D");
        let h = CreateFileW(
            windows::core::PCWSTR(path.as_ptr()),
            FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        );
        let h = match h {
            Ok(h) => h,
            Err(e) => {
                check(false, "open \\\\.\\VGpu3D");
                errcode("CreateFile", last_err(&e));
                println!("       Is vgpu.sys installed on the virtio-gpu adapter, and does the host offer VIRGL (virtio-gpu-gl)?");
                std::process::exit(1);
            }
        };
        check(true, "open \\\\.\\VGpu3D");
        println!("vgputest - VGpu3D control device smoke test (ABI {})", VGPU_ABI_VERSION);

        let params: [(&str, u32); 9] = [
            ("ABI_VERSION", VGPU_PARAM_ABI_VERSION),
            ("3D_FEATURES", VGPU_PARAM_3D_FEATURES),
            ("RESOURCE_BLOB", VGPU_PARAM_RESOURCE_BLOB),
            ("HOST_VISIBLE", VGPU_PARAM_HOST_VISIBLE),
            ("CONTEXT_INIT", VGPU_PARAM_CONTEXT_INIT),
            ("SUPPORTED_CAPSET_IDS", VGPU_PARAM_SUPPORTED_CAPSET_IDS),
            ("HOST_VISIBLE_SIZE", VGPU_PARAM_HOST_VISIBLE_SIZE),
            ("MAX_EXECBUF_SIZE", VGPU_PARAM_MAX_EXECBUF_SIZE),
            ("NUM_CAPSETS", VGPU_PARAM_NUM_CAPSETS),
        ];
        let mut pv = [0u64; 9];
        let mut params_ok = true;
        for (i, (name, id)) in params.iter().enumerate() {
            let mut p = VGPU_GETPARAM { param: *id as u64, value: 0 };
            match ioctl_struct(h, IOCTL_VGPU_GETPARAM, &mut p) {
                Some(_) => {
                    pv[i] = p.value;
                    println!("[INFO] {} = {}", name, p.value);
                }
                None => {
                    params_ok = false;
                    errcode(name, 0);
                }
            }
        }
        check(params_ok && pv[0] == VGPU_ABI_VERSION as u64, "GETPARAM / ABI version matches");
        let have_blob = pv[2] != 0;
        let have_hostvis = pv[3] != 0;
        let ncap = pv[8] as u32;

        let mut venus_ver = 0u32;
        let mut venus_size = 0u32;
        let mut virgl2_ver = 0u32;
        let mut virgl2_size = 0u32;
        let mut virgl1_ver = 0u32;
        check(ncap > 0, "host advertises at least one capset");
        for i in 0..ncap {
            let mut ci = VGPU_GET_CAPSET_INFO { index: i, capset_id: 0, max_version: 0, max_size: 0 };
            if ioctl_struct(h, IOCTL_VGPU_GET_CAPSET_INFO, &mut ci).is_none() {
                check(false, "GET_CAPSET_INFO");
                errcode("index", 0);
                continue;
            }
            let tag = if ci.capset_id == VGPU_CAPSET_VENUS {
                "  (Venus / Vulkan)"
            } else if ci.capset_id == VGPU_CAPSET_VIRGL {
                "  (virgl)"
            } else if ci.capset_id == VGPU_CAPSET_VIRGL2 {
                "  (virgl2)"
            } else {
                ""
            };
            println!(
                "[INFO] capset {}: max_version {}, max_size {}{}",
                ci.capset_id, ci.max_version, ci.max_size, tag
            );
            if ci.capset_id == VGPU_CAPSET_VENUS {
                venus_ver = ci.max_version;
                venus_size = ci.max_size;
            }
            if ci.capset_id == VGPU_CAPSET_VIRGL2 {
                virgl2_ver = ci.max_version;
                virgl2_size = ci.max_size;
            }
            if ci.capset_id == VGPU_CAPSET_VIRGL {
                virgl1_ver = ci.max_version;
            }
            let hdr = std::mem::size_of::<VGPU_GET_CAPS>();
            let total = (hdr + 4096).div_ceil(8);
            let mut buf = vec![0u64; total];
            let bytes = buf.as_mut_ptr() as *mut u8;
            // SAFETY: buf is zeroed, aligned, and large enough for the header + 4096 bytes.
            let gc = bytes as *mut VGPU_GET_CAPS;
            (*gc).cap_set_id = ci.capset_id;
            (*gc).cap_set_ver = ci.max_version;
            (*gc).size = 4096;
            let r = ioctl_bytes(
                h,
                IOCTL_VGPU_GET_CAPS,
                std::slice::from_raw_parts_mut(bytes, hdr + 4096),
                (hdr + 4096) as u32,
                (hdr + 4096) as u32,
            );
            match r {
                Some(_) => {
                    let sz = (*gc).size;
                    check(sz > 0, "GET_CAPS returned data");
                    println!("       bytes: {}", sz);
                    if _verbose {
                        let data = std::slice::from_raw_parts(bytes.add(hdr), (sz as usize).min(128));
                        hexdump(data, data.len());
                    }
                }
                None => {
                    check(false, "GET_CAPS");
                    errcode("capset", 0);
                }
            }
            let _ = &mut venus_size;
            let _ = (venus_ver, virgl2_size);
        }

        let capset = if venus_size != 0 {
            VGPU_CAPSET_VENUS
        } else if virgl2_ver != 0 {
            VGPU_CAPSET_VIRGL2
        } else {
            0
        };
        let mut cx: VGPU_CONTEXT_INIT = std::mem::zeroed();
        cx.capset_id = capset;
        cx.num_rings = if venus_size != 0 { 4 } else { 0 };
        let n = b"vgputest";
        for (i, &b) in n.iter().enumerate() {
            cx.debug_name[i] = b as core::ffi::c_char;
        }
        let have_ctx = ioctl_struct(h, IOCTL_VGPU_CONTEXT_INIT, &mut cx).is_some();
        check(have_ctx, "CONTEXT_INIT");
        if have_ctx {
            println!("       ctx_id {}, capset {}", cx.ctx_id, capset);
        } else {
            errcode("CONTEXT_INIT", 0);
        }

        if !have_blob {
            line("[SKIP]", "guest blob (host has no RESOURCE_BLOB)");
        } else {
            let mut b: VGPU_RESOURCE_CREATE_BLOB = std::mem::zeroed();
            b.blob_mem = VGPU_BLOB_MEM_GUEST;
            b.blob_flags = VGPU_BLOB_FLAG_USE_MAPPABLE;
            b.size = 1 << 20;
            let ok = ioctl_struct(h, IOCTL_VGPU_RESOURCE_CREATE_BLOB, &mut b).is_some();
            check(ok, "RESOURCE_CREATE_BLOB (1 MiB guest memory)");
            if !ok {
                errcode("create blob", 0);
            } else {
                let handle = b.handle;
                let mut m = VGPU_MAP { handle, flags: 0, user_va: 0, size: 0 };
                let mok = ioctl_struct(h, IOCTL_VGPU_MAP, &mut m).is_some();
                check(mok && m.user_va != 0, "MAP guest blob into this process");
                if mok && m.user_va != 0 {
                    let p = m.user_va as *mut u32;
                    let mut zero = true;
                    let mut good = true;
                    // SAFETY: mapping covers 1 MiB and was returned by the ioctl.
                    for i in (0..(1 << 20) / 4).step_by(997) {
                        if *p.add(i) != 0 {
                            zero = false;
                        }
                    }
                    check(zero, "mapped pages are zero-filled (no stale kernel data)");
                    for i in 0..(1 << 20) / 4 {
                        *p.add(i) = 0xA500_0000u32 ^ i as u32;
                    }
                    for i in 0..(1 << 20) / 4 {
                        if *p.add(i) != (0xA500_0000u32 ^ i as u32) {
                            good = false;
                            break;
                        }
                    }
                    check(good, "write/read pattern through user mapping");
                    let mut hh = VGPU_HANDLE { handle, reserved: 0 };
                    check(
                        ioctl_struct(h, IOCTL_VGPU_UNMAP, &mut hh).is_some(),
                        "UNMAP",
                    );
                } else if !mok {
                    errcode("map", 0);
                }
                let mut hh = VGPU_HANDLE { handle, reserved: 0 };
                check(
                    ioctl_struct(h, IOCTL_VGPU_RESOURCE_CLOSE, &mut hh).is_some(),
                    "RESOURCE_CLOSE (host UNREF completed)",
                );
            }
        }

        if !have_ctx {
            line("[SKIP]", "fence test (no context)");
        } else {
            let mut eb: VGPU_EXECBUFFER = std::mem::zeroed();
            eb.flags = VGPU_EXECBUF_FENCE;
            eb.size = 0;
            let ok = ioctl_struct(h, IOCTL_VGPU_EXECBUFFER, &mut eb).is_some();
            check(ok, "EXECBUFFER (empty, fenced, global timeline)");
            if ok {
                let mut w: VGPU_WAIT_FENCE = std::mem::zeroed();
                w.ring_idx = VGPU_RING_NONE;
                w.fence_id = eb.fence_id;
                w.timeout_ms = 3000;
                let wok = ioctl_struct(h, IOCTL_VGPU_WAIT_FENCE, &mut w).is_some();
                println!(
                    "       fence_id {}, wait {}, signaled {}",
                    eb.fence_id,
                    if wok { "ok" } else { "error" },
                    w.signaled
                );
                check(wok && w.signaled != 0, "fence signaled by the host");
            } else {
                errcode("execbuffer", 0);
            }
            if capset == VGPU_CAPSET_VENUS {
                let mut er: VGPU_EXECBUFFER = std::mem::zeroed();
                er.flags = VGPU_EXECBUF_FENCE | VGPU_EXECBUF_RING_IDX;
                er.ring_idx = 1;
                er.size = 0;
                let rok = ioctl_struct(h, IOCTL_VGPU_EXECBUFFER, &mut er).is_some();
                check(rok, "EXECBUFFER (empty, fenced, Venus ring 1)");
                if rok {
                    let mut w: VGPU_WAIT_FENCE = std::mem::zeroed();
                    w.ring_idx = 1;
                    w.fence_id = er.fence_id;
                    w.timeout_ms = 3000;
                    let wok = ioctl_struct(h, IOCTL_VGPU_WAIT_FENCE, &mut w).is_some();
                    println!(
                        "       fence_id {}, wait {}, signaled {}",
                        er.fence_id,
                        if wok { "ok" } else { "error" },
                        w.signaled
                    );
                    check(wok && w.signaled != 0, "ring fence signaled by the host");
                } else {
                    errcode("execbuffer", 0);
                }
            }
        }

        if virgl2_ver != 0 || virgl1_ver != 0 {
            let h2 = CreateFileW(
                windows::core::PCWSTR(path.as_ptr()),
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            );
            match h2 {
                Err(_) => check(false, "open second handle for virgl test"),
                Ok(h2) => {
                    let mut c2: VGPU_CONTEXT_INIT = std::mem::zeroed();
                    c2.capset_id = if virgl2_ver != 0 {
                        VGPU_CAPSET_VIRGL2
                    } else {
                        VGPU_CAPSET_VIRGL
                    };
                    let cok = ioctl_struct(h2, IOCTL_VGPU_CONTEXT_INIT, &mut c2).is_some();
                    check(cok, "virgl CONTEXT_INIT on second handle");
                    if !cok {
                        errcode("CONTEXT_INIT", 0);
                    }
                    let mut rc: VGPU_RESOURCE_CREATE = std::mem::zeroed();
                    rc.target = 2;
                    rc.format = 1;
                    rc.bind = 0x0A;
                    rc.width = 64;
                    rc.height = 64;
                    rc.depth = 1;
                    rc.array_size = 1;
                    rc.size = 64 * 64 * 4;
                    rc.stride = 64 * 4;
                    let rok = cok && ioctl_struct(h2, IOCTL_VGPU_RESOURCE_CREATE, &mut rc).is_some();
                    check(rok, "RESOURCE_CREATE virgl 64x64 BGRA texture");
                    if cok && !rok {
                        errcode("RESOURCE_CREATE", 0);
                    }
                    if rok {
                        let mut m = VGPU_MAP { handle: rc.handle, flags: 0, user_va: 0, size: 0 };
                        let mok = ioctl_struct(h2, IOCTL_VGPU_MAP, &mut m).is_some();
                        check(mok && m.user_va != 0, "MAP virgl resource backing");
                        if mok && m.user_va != 0 {
                            let px = m.user_va as *mut u32;
                            let mut t: VGPU_TRANSFER = std::mem::zeroed();
                            t.handle = rc.handle;
                            t.stride = 64 * 4;
                            t.box_.w = 64;
                            t.box_.h = 64;
                            t.box_.d = 1;
                            for i in 0..64 * 64 {
                                *px.add(i) = 0xFF00_0000 | i as u32;
                            }
                            let mut tok = ioctl_struct(h2, IOCTL_VGPU_TRANSFER_TO_HOST, &mut t).is_some();
                            check(tok, "TRANSFER_TO_HOST (guest -> host texture)");
                            if !tok {
                                errcode("transfer to host", 0);
                            }
                            for i in 0..64 * 64 {
                                *px.add(i) = 0;
                            }
                            tok = tok && ioctl_struct(h2, IOCTL_VGPU_TRANSFER_FROM_HOST, &mut t).is_some();
                            check(tok, "TRANSFER_FROM_HOST (host texture -> guest)");
                            if tok {
                                let mut same = true;
                                for i in 0..64 * 64 {
                                    if *px.add(i) != (0xFF00_0000 | i as u32) {
                                        same = false;
                                        break;
                                    }
                                }
                                check(same, "pixels survived the host round trip");
                            }
                        }
                        let mut hh = VGPU_HANDLE { handle: rc.handle, reserved: 0 };
                        check(
                            ioctl_struct(h2, IOCTL_VGPU_RESOURCE_CLOSE, &mut hh).is_some(),
                            "RESOURCE_CLOSE virgl resource",
                        );
                    }
                    // SAFETY: close the second handle opened above.
                    let _ = CloseHandle(h2);
                }
            }
        } else {
            line("[SKIP]", "virgl round trip (no virgl capset)");
        }

        if have_blob && have_hostvis && venus_ver != 0 {
            line(
                "[INFO]",
                "host-visible region present: HOST3D mappable blobs are possible (needs Venus-created object ids, tested by the Mesa winsys)",
            );
        }
        // SAFETY: close the device handle opened above.
        let _ = CloseHandle(h);
        let fails = FAILS.load(Ordering::Relaxed);
        if fails != 0 {
            println!("\nRESULT: {} check(s) failed", fails);
        } else {
            println!("\nRESULT: all checks passed");
        }
        std::process::exit(fails);
    }
}
