//! Rust port of `src/umd/cltest/cltest.c` — OpenCL probe and consistency test.
//! Usage: cltest [path-to-icd-dll]   (CLTEST_DEVICE=<n> picks device n of platform 0)

use core::ffi::c_void;
use core::ptr::null_mut;

use windows::core::PCSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::LoadLibraryA;

use vgpu3d_tools::cl::*;

const N: usize = 1 << 20;

fn cstr_buf(buf: &[u8]) -> String {
    let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

unsafe fn check_c(
    api: &ClApi,
    q: ClHandle,
    mc: ClHandle,
    c: &mut [f32],
    name: &str,
    expect: impl Fn(usize) -> f32,
) -> i32 {
    let mut bad = 0;
    (api.enqueue_read_buffer)(
        q,
        mc,
        1,
        0,
        std::mem::size_of_val(c),
        c.as_mut_ptr() as *mut c_void,
        0,
        std::ptr::null(),
        null_mut(),
    );
    for (i, v) in c.iter().enumerate() {
        if *v != expect(i) {
            bad += 1;
        }
    }
    println!(
        "[{}] {}: {} mismatches",
        if bad != 0 { "FAIL" } else { "PASS" },
        name,
        bad
    );
    if bad != 0 {
        1
    } else {
        0
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // SAFETY: OpenCL entry points are resolved from LoadLibraryA/GetProcAddress and
    // called with their documented C ABI; handles are opaque pointers checked for null.
    unsafe {
        if args.len() > 1 {
            let mut z = args[1].as_bytes().to_vec();
            z.push(0);
            match LoadLibraryA(PCSTR::from_raw(z.as_ptr())) {
                Ok(m) => println!("[INFO] LoadLibrary({}) = {:p} (err 0)", args[1], m.0),
                Err(e) => println!(
                    "[INFO] LoadLibrary({}) = 0x0 (err {})",
                    args[1],
                    e.code().0 as u32 & 0xffff
                ),
            }
        }
        let api = match ClApi::load("OpenCL.dll") {
            Some(a) => a,
            None => {
                println!("[FAIL] OpenCL.dll not loadable");
                std::process::exit(1);
            }
        };

        let mut plats: [ClHandle; 8] = [null_mut(); 8];
        let mut np: ClUint = 0;
        let err = (api.get_platform_ids)(8, plats.as_mut_ptr(), &mut np);
        println!("[INFO] clGetPlatformIDs err={} platforms={}", err, np);
        let mut gpu: ClHandle = null_mut();
        for i in 0..np {
            let mut name = [0u8; 256];
            (api.get_platform_info)(
                plats[i as usize],
                CL_PLATFORM_NAME,
                name.len(),
                name.as_mut_ptr() as *mut c_void,
                std::ptr::null_mut(),
            );
            let mut devs: [ClHandle; 8] = [null_mut(); 8];
            let mut nd: ClUint = 0;
            (api.get_device_ids)(
                plats[i as usize],
                CL_DEVICE_TYPE_ALL,
                8,
                devs.as_mut_ptr(),
                &mut nd,
            );
            println!("[INFO] platform {}: {}, {} device(s)", i, cstr_buf(&name), nd);
            for j in 0..nd {
                let mut dn = [0u8; 256];
                (api.get_device_info)(
                    devs[j as usize],
                    CL_DEVICE_NAME,
                    dn.len(),
                    dn.as_mut_ptr() as *mut c_void,
                    std::ptr::null_mut(),
                );
                println!("[INFO]   device {}: {}", j, cstr_buf(&dn));
            }
            let pick = std::env::var("CLTEST_DEVICE").ok();
            if gpu.is_null() && i == 0 {
                if let Some(p) = pick {
                    let k = p.trim().parse::<u32>().unwrap_or(0);
                    if k < nd {
                        gpu = devs[k as usize];
                    }
                }
            }
            if gpu.is_null() {
                let mut one = null_mut();
                let mut n2 = 0;
                if (api.get_device_ids)(plats[i as usize], CL_DEVICE_TYPE_GPU, 1, &mut one, &mut n2) == 0 {
                    gpu = one;
                } else {
                    gpu = null_mut();
                }
            }
        }
        if gpu.is_null() {
            println!("[FAIL] no GPU device");
            std::process::exit(1);
        }
        let mut err: ClInt = 0;
        let ctx = (api.create_context)(
            std::ptr::null(),
            1,
            &gpu,
            std::ptr::null(),
            std::ptr::null(),
            &mut err,
        );
        if ctx.is_null() {
            println!("[FAIL] clCreateContext {}", err);
            std::process::exit(1);
        }
        let q = (api.create_command_queue)(ctx, gpu, 0, &mut err);
        if q.is_null() {
            println!("[FAIL] clCreateCommandQueue {}", err);
            std::process::exit(1);
        }
        let mut a = vec![0.0f32; N];
        let mut b = vec![0.0f32; N];
        let mut c = vec![0.0f32; N];
        for i in 0..N {
            a[i] = i as f32;
            b[i] = 2.0 * i as f32;
        }
        let ma = (api.create_buffer)(
            ctx,
            CL_MEM_READ_WRITE | CL_MEM_COPY_HOST_PTR,
            std::mem::size_of_val(&a[..]),
            a.as_mut_ptr() as *mut c_void,
            &mut err,
        );
        let mb = (api.create_buffer)(
            ctx,
            CL_MEM_READ_WRITE | CL_MEM_COPY_HOST_PTR,
            std::mem::size_of_val(&b[..]),
            b.as_mut_ptr() as *mut c_void,
            &mut err,
        );
        let mc = (api.create_buffer)(
            ctx,
            CL_MEM_READ_WRITE,
            std::mem::size_of_val(&c[..]),
            null_mut(),
            &mut err,
        );
        let src = b"__kernel void add(__global const float *a, __global const float *b, __global float *c){ size_t i = get_global_id(0); c[i] = a[i] + b[i]; }\0";
        let srcp = src.as_ptr() as *const i8;
        if ma.is_null() || mb.is_null() || mc.is_null() {
            println!("[FAIL] clCreateBuffer {}", err);
            std::process::exit(1);
        }
        let prog = (api.create_program_with_source)(
            ctx,
            1,
            &srcp,
            std::ptr::null(),
            &mut err,
        );
        if prog.is_null() {
            println!("[FAIL] clCreateProgramWithSource {}", err);
            std::process::exit(1);
        }
        err = (api.build_program)(prog, 1, &gpu, c"".as_ptr(), std::ptr::null(), std::ptr::null());
        if err != 0 {
            println!("[FAIL] clBuildProgram {}", err);
            std::process::exit(1);
        }
        let k = (api.create_kernel)(prog, c"add".as_ptr(), &mut err);
        if k.is_null() {
            println!("[FAIL] clCreateKernel {}", err);
            std::process::exit(1);
        }
        println!("[PASS] context, queue, buffers, program build, kernel");
        let hs = std::mem::size_of::<ClHandle>();
        let _ = (api.set_kernel_arg)(k, 0, hs, &ma as *const _ as *const c_void);
        let _ = (api.set_kernel_arg)(k, 1, hs, &mb as *const _ as *const c_void);
        let _ = (api.set_kernel_arg)(k, 2, hs, &mc as *const _ as *const c_void);
        let gs: usize = N;
        err = (api.enqueue_ndrange_kernel)(
            q, k, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), null_mut(),
        );
        (api.enqueue_read_buffer)(
            q, mc, 1, 0, std::mem::size_of_val(&c[..]),
            c.as_mut_ptr() as *mut c_void, 0, std::ptr::null(), null_mut(),
        );
        (api.finish)(q);
        let mut bad = 0;
        for (i, v) in c.iter().enumerate() {
            if *v != 3.0 * i as f32 {
                bad += 1;
            }
        }
        println!(
            "[{}] vector add of {} floats: {} mismatches (enqueue err {})",
            if bad != 0 { "FAIL" } else { "PASS" },
            N,
            bad,
            err
        );
        let mut fails = if bad != 0 { 1 } else { 0 };

        for v in b.iter_mut() {
            *v = 5.0;
        }
        (api.enqueue_write_buffer)(
            q, mb, 1, 0, std::mem::size_of_val(&b[..]),
            b.as_ptr() as *const c_void, 0, std::ptr::null(), null_mut(),
        );
        (api.enqueue_ndrange_kernel)(
            q, k, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), null_mut(),
        );
        let mut c_arr: Vec<f32> = c.clone();
        fails += check_c(&api, q, mc, &mut c_arr, "WriteBuffer -> kernel -> ReadBuffer", |i| {
            i as f32 + 5.0
        });
        let mut merr: ClInt = 0;
        let pa = (api.enqueue_map_buffer)(
            q,
            ma,
            1,
            CL_MAP_READ | CL_MAP_WRITE,
            0,
            std::mem::size_of_val(&a[..]),
            0,
            std::ptr::null(),
            null_mut(),
            &mut merr,
        ) as *mut f32;
        if !pa.is_null() {
            let mut mbad = 0;
            for i in 0..N {
                let p = pa.add(i);
                if *p != i as f32 {
                    mbad += 1;
                }
                *p = 2.0;
            }
            (api.enqueue_unmap_mem_object)(q, ma, pa as *mut c_void, 0, std::ptr::null(), null_mut());
            println!(
                "[{}] MapBuffer read of an input: {} mismatches",
                if mbad != 0 { "FAIL" } else { "PASS" },
                mbad
            );
            if mbad != 0 {
                fails += 1;
            }
        } else {
            println!("[FAIL] clEnqueueMapBuffer {}", merr);
            fails += 1;
        }
        (api.enqueue_ndrange_kernel)(
            q, k, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), null_mut(),
        );
        fails += check_c(&api, q, mc, &mut c_arr, "Map write -> kernel", |_| 7.0);
        let one = 1.0f32;
        (api.enqueue_fill_buffer)(
            q,
            ma,
            &one as *const f32 as *const c_void,
            std::mem::size_of::<f32>(),
            0,
            std::mem::size_of_val(&a[..]),
            0,
            std::ptr::null(),
            null_mut(),
        );
        (api.enqueue_ndrange_kernel)(
            q, k, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), null_mut(),
        );
        fails += check_c(&api, q, mc, &mut c_arr, "FillBuffer -> kernel", |_| 6.0);
        (api.enqueue_copy_buffer)(
            q,
            mc,
            ma,
            0,
            0,
            std::mem::size_of_val(&a[..]),
            0,
            std::ptr::null(),
            null_mut(),
        );
        (api.enqueue_ndrange_kernel)(
            q, k, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), null_mut(),
        );
        fails += check_c(&api, q, mc, &mut c_arr, "kernel -> CopyBuffer -> kernel", |_| 11.0);

        #[repr(C)]
        struct Region {
            origin: usize,
            size: usize,
        }
        let half = Region {
            origin: std::mem::size_of_val(&a[..]) / 2,
            size: std::mem::size_of_val(&a[..]) / 2,
        };
        let sa = (api.create_sub_buffer)(
            ma,
            CL_MEM_READ_WRITE,
            CL_BUFFER_CREATE_TYPE_REGION,
            &half as *const Region as *const c_void,
            &mut merr,
        );
        let sb = (api.create_sub_buffer)(
            mb,
            CL_MEM_READ_WRITE,
            CL_BUFFER_CREATE_TYPE_REGION,
            &half as *const Region as *const c_void,
            &mut merr,
        );
        let sc = (api.create_sub_buffer)(
            mc,
            CL_MEM_READ_WRITE,
            CL_BUFFER_CREATE_TYPE_REGION,
            &half as *const Region as *const c_void,
            &mut merr,
        );
        if !sa.is_null() && !sb.is_null() && !sc.is_null() {
            let _ = (api.set_kernel_arg)(k, 0, hs, &sa as *const _ as *const c_void);
            let _ = (api.set_kernel_arg)(k, 1, hs, &sb as *const _ as *const c_void);
            let _ = (api.set_kernel_arg)(k, 2, hs, &sc as *const _ as *const c_void);
            let hs_n: usize = N / 2;
            for v in b.iter_mut() {
                *v = 100.0;
            }
            (api.enqueue_write_buffer)(
                q, mb, 1, 0, std::mem::size_of_val(&b[..]),
                b.as_ptr() as *const c_void, 0, std::ptr::null(), null_mut(),
            );
            (api.enqueue_ndrange_kernel)(
                q, k, 1, std::ptr::null(), &hs_n, std::ptr::null(), 0, std::ptr::null(), null_mut(),
            );
            fails += check_c(
                &api,
                q,
                mc,
                &mut c_arr,
                "sub-buffer kernel (second half only)",
                |i| if i < N / 2 { 11.0 } else { 106.0 },
            );
        } else {
            println!("[FAIL] clCreateSubBuffer {}", merr);
            fails += 1;
        }
        (api.finish)(q);
        println!(
            "[{}] consistency checks",
            if fails != 0 { "FAIL" } else { "PASS" }
        );
        let _ = (&mut a, &mut c);
        let _ = api.module;
        let _ = HMODULE(std::ptr::null_mut());
        std::process::exit(if fails != 0 { 1 } else { 0 });
    }
}
