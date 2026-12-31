use crate::util::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use windows::core::PCSTR;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

type ClInt = i32;
type ClUint = u32;
type ClUlong = u64;
type ClHandle = *mut c_void;

type FnGetPlatformIDs = unsafe extern "system" fn(ClUint, *mut ClHandle, *mut ClUint) -> ClInt;
type FnGetDeviceIDs = unsafe extern "system" fn(ClHandle, ClUlong, ClUint, *mut ClHandle, *mut ClUint) -> ClInt;
type FnGetDeviceInfo = unsafe extern "system" fn(ClHandle, ClUint, usize, *mut c_void, *mut usize) -> ClInt;
type FnCreateContext = unsafe extern "system" fn(*const c_void, ClUint, *const ClHandle, *const c_void, *const c_void, *mut ClInt) -> ClHandle;
type FnCreateCommandQueue = unsafe extern "system" fn(ClHandle, ClHandle, ClUlong, *mut ClInt) -> ClHandle;
type FnCreateBuffer = unsafe extern "system" fn(ClHandle, ClUlong, usize, *mut c_void, *mut ClInt) -> ClHandle;
type FnEnqueueWriteBuffer = unsafe extern "system" fn(ClHandle, ClHandle, ClUint, usize, usize, *const c_void, ClUint, *const c_void, *mut c_void) -> ClInt;
type FnEnqueueReadBuffer = unsafe extern "system" fn(ClHandle, ClHandle, ClUint, usize, usize, *mut c_void, ClUint, *const c_void, *mut c_void) -> ClInt;
type FnCreateProgramWithSource = unsafe extern "system" fn(ClHandle, ClUint, *const *const i8, *const usize, *mut ClInt) -> ClHandle;
type FnBuildProgram = unsafe extern "system" fn(ClHandle, ClUint, *const ClHandle, *const i8, *const c_void, *const c_void) -> ClInt;
type FnCreateKernel = unsafe extern "system" fn(ClHandle, *const i8, *mut ClInt) -> ClHandle;
type FnSetKernelArg = unsafe extern "system" fn(ClHandle, ClUint, usize, *const c_void) -> ClInt;
type FnEnqueueNDRangeKernel = unsafe extern "system" fn(ClHandle, ClHandle, ClUint, *const usize, *const usize, *const usize, ClUint, *const c_void, *mut c_void) -> ClInt;
type FnFinish = unsafe extern "system" fn(ClHandle) -> ClInt;
type FnReleaseMemObject = unsafe extern "system" fn(ClHandle) -> ClInt;
type FnReleaseKernel = unsafe extern "system" fn(ClHandle) -> ClInt;
type FnReleaseProgram = unsafe extern "system" fn(ClHandle) -> ClInt;
type FnReleaseCommandQueue = unsafe extern "system" fn(ClHandle) -> ClInt;
type FnReleaseContext = unsafe extern "system" fn(ClHandle) -> ClInt;

unsafe fn proc(m: HMODULE, name: &str) -> Option<unsafe extern "system" fn() -> isize> {
    let mut z = name.as_bytes().to_vec();
    z.push(0);
    GetProcAddress(m, PCSTR::from_raw(z.as_ptr()))
}

macro_rules! clfn {
    ($m:expr, $name:literal, $ty:ty) => {
        proc($m, $name).map(|p| std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p))
    };
}

pub fn run_opencl_bench(r: &mut Results) {
    // SAFETY: OpenCL entry points are validated by LoadLibraryA/GetProcAddress and called with matching C ABI types.
    unsafe {
        let cl = match LoadLibraryA(PCSTR::from_raw(c"OpenCL.dll".as_ptr() as *const u8)) {
            Ok(m) => m,
            Err(_) => {
                r.record("OpenCL", "cl_init", 0.0, "SKIP", vec![], "OpenCL.dll not found");
                return;
            }
        };
        let cl_get_platform_ids: FnGetPlatformIDs = clfn!(cl, "clGetPlatformIDs", FnGetPlatformIDs).unwrap();
        let cl_get_device_ids: FnGetDeviceIDs = clfn!(cl, "clGetDeviceIDs", FnGetDeviceIDs).unwrap();
        let cl_get_device_info: FnGetDeviceInfo = clfn!(cl, "clGetDeviceInfo", FnGetDeviceInfo).unwrap();
        let cl_create_context: FnCreateContext = clfn!(cl, "clCreateContext", FnCreateContext).unwrap();
        let cl_create_command_queue: FnCreateCommandQueue =
            clfn!(cl, "clCreateCommandQueue", FnCreateCommandQueue).unwrap();
        let cl_create_buffer: FnCreateBuffer = clfn!(cl, "clCreateBuffer", FnCreateBuffer).unwrap();
        let cl_enqueue_write_buffer: FnEnqueueWriteBuffer =
            clfn!(cl, "clEnqueueWriteBuffer", FnEnqueueWriteBuffer).unwrap();
        let cl_enqueue_read_buffer: FnEnqueueReadBuffer =
            clfn!(cl, "clEnqueueReadBuffer", FnEnqueueReadBuffer).unwrap();
        let cl_create_program_with_source: FnCreateProgramWithSource =
            clfn!(cl, "clCreateProgramWithSource", FnCreateProgramWithSource).unwrap();
        let cl_build_program: FnBuildProgram = clfn!(cl, "clBuildProgram", FnBuildProgram).unwrap();
        let cl_create_kernel: FnCreateKernel = clfn!(cl, "clCreateKernel", FnCreateKernel).unwrap();
        let cl_set_kernel_arg: FnSetKernelArg = clfn!(cl, "clSetKernelArg", FnSetKernelArg).unwrap();
        let cl_enqueue_ndrange_kernel: FnEnqueueNDRangeKernel =
            clfn!(cl, "clEnqueueNDRangeKernel", FnEnqueueNDRangeKernel).unwrap();
        let cl_finish: FnFinish = clfn!(cl, "clFinish", FnFinish).unwrap();
        let cl_release_mem_object: FnReleaseMemObject =
            clfn!(cl, "clReleaseMemObject", FnReleaseMemObject).unwrap();
        let cl_release_kernel: FnReleaseKernel = clfn!(cl, "clReleaseKernel", FnReleaseKernel).unwrap();
        let cl_release_program: FnReleaseProgram = clfn!(cl, "clReleaseProgram", FnReleaseProgram).unwrap();
        let cl_release_command_queue: FnReleaseCommandQueue =
            clfn!(cl, "clReleaseCommandQueue", FnReleaseCommandQueue).unwrap();
        let cl_release_context: FnReleaseContext = clfn!(cl, "clReleaseContext", FnReleaseContext).unwrap();

        let mut nplat: ClUint = 0;
        if cl_get_platform_ids(0, std::ptr::null_mut(), &mut nplat) != 0 || nplat == 0 {
            r.record("OpenCL", "cl_init", 0.0, "SKIP", vec![], "no OpenCL platforms");
            let _ = FreeLibrary(cl);
            return;
        }
        let mut plats: Vec<ClHandle> = vec![std::ptr::null_mut(); nplat as usize];
        cl_get_platform_ids(nplat, plats.as_mut_ptr(), std::ptr::null_mut());
        let mut dev: ClHandle = std::ptr::null_mut();
        for p in &plats {
            if cl_get_device_ids(*p, 4, 1, &mut dev, std::ptr::null_mut()) == 0 && !dev.is_null() {
                break;
            }
        }
        if dev.is_null() {
            r.record("OpenCL", "cl_init", 0.0, "SKIP", vec![], "no GPU OpenCL device");
            let _ = FreeLibrary(cl);
            return;
        }
        let mut dname = [0u8; 256];
        cl_get_device_info(dev, 0x102B, dname.len(), dname.as_mut_ptr() as *mut c_void, std::ptr::null_mut());
        let dev_name = String::from_utf8_lossy(
            dname[..dname.iter().position(|&c| c == 0).unwrap_or(256)].as_ref(),
        )
        .into_owned();

        let mut err: ClInt = 0;
        let ctx = cl_create_context(std::ptr::null(), 1, &dev, std::ptr::null(), std::ptr::null(), &mut err);
        let q = cl_create_command_queue(ctx, dev, 0, &mut err);

        // 6a & 6b. 16 MB H2D / D2H bandwidth
        let sz: usize = 16 * 1024 * 1024;
        let hbuf: Vec<u8> = vec![0x42u8; sz];
        let dbuf = cl_create_buffer(ctx, 1, sz, std::ptr::null_mut(), &mut err);
        if !dbuf.is_null() {
            cl_enqueue_write_buffer(q, dbuf, 1, 0, sz, hbuf.as_ptr() as *const c_void, 0, std::ptr::null(), std::ptr::null_mut());
            let mut samples: Vec<f64> = Vec::new();
            let n_bw = 25;
            let mut t0 = now_ms();
            for _ in 0..n_bw {
                let s0 = now_ms();
                cl_enqueue_write_buffer(q, dbuf, 1, 0, sz, hbuf.as_ptr() as *const c_void, 0, std::ptr::null(), std::ptr::null_mut());
                samples.push(now_ms() - s0);
            }
            let mut dt = now_ms() - t0;
            r.record("OpenCL", "cl_h2d_16MB", (n_bw as f64 * 16.0) / (dt / 1000.0), "MB/s", samples, &dev_name);

            samples = Vec::new();
            t0 = now_ms();
            for _ in 0..n_bw {
                let s0 = now_ms();
                cl_enqueue_read_buffer(q, dbuf, 1, 0, sz, hbuf.as_ptr() as *mut c_void, 0, std::ptr::null(), std::ptr::null_mut());
                samples.push(now_ms() - s0);
            }
            dt = now_ms() - t0;
            r.record("OpenCL", "cl_d2h_16MB", (n_bw as f64 * 16.0) / (dt / 1000.0), "MB/s", samples, "");
            cl_release_mem_object(dbuf);
        }

        // 6c & 6d. Kernel launch latency + FP32 GFLOPS
        let ksrc: Vec<u8> = b"__kernel void noop(__global float* out) { if (get_global_id(0) == 0) out[0] = 1.0f; }\n\
__kernel void fp32_mad(__global float* out, int iters) {\n\
  int gid = get_global_id(0);\n\
  float a = (float)(gid & 255) * 0.001f + 1.0f, b = 1.0001f, c = 0.9999f;\n\
  for (int i = 0; i < iters; i++) {\n\
    a = a * b + c; b = b * c + a; c = c * a + b; a = a * b + c;\n\
    a = a * b + c; b = b * c + a; c = c * a + b; a = a * b + c;\n\
  }\n\
  out[gid] = a + b + c;\n\
}\n\0".to_vec();
        let ksrc_ptr = ksrc.as_ptr() as *const i8;
        let prog = cl_create_program_with_source(ctx, 1, &ksrc_ptr, std::ptr::null(), &mut err);
        if !prog.is_null() && cl_build_program(prog, 1, &dev, std::ptr::null(), std::ptr::null(), std::ptr::null()) == 0 {
            let n_wi: usize = 65536;
            let out = cl_create_buffer(ctx, 1, n_wi * std::mem::size_of::<f32>(), std::ptr::null_mut(), &mut err);
            let mut noop_z = b"noop\0".to_vec();
            let mut mad_z = b"fp32_mad\0".to_vec();
            let k_noop = cl_create_kernel(prog, noop_z.as_ptr() as *const i8, &mut err);
            let k_mad = cl_create_kernel(prog, mad_z.as_ptr() as *const i8, &mut err);
            let _ = &mut noop_z;
            let _ = &mut mad_z;

            if !k_noop.is_null() && !out.is_null() {
                cl_set_kernel_arg(k_noop, 0, std::mem::size_of::<ClHandle>(), &out as *const _ as *const c_void);
                let mut gs: usize = 64;
                for _ in 0..10 {
                    cl_enqueue_ndrange_kernel(q, k_noop, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), std::ptr::null_mut());
                    cl_finish(q);
                }
                let mut samples: Vec<f64> = Vec::new();
                let n_l = 100;
                let t0 = now_ms();
                for _ in 0..n_l {
                    let s0 = now_ms();
                    cl_enqueue_ndrange_kernel(q, k_noop, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), std::ptr::null_mut());
                    cl_finish(q);
                    samples.push(now_ms() - s0);
                }
                let dt = now_ms() - t0;
                r.record("OpenCL", "cl_kernel_launch_lat", (dt * 1000.0) / n_l as f64, "us/launch", samples, "");
                let _ = &mut gs;
            }

            if !k_mad.is_null() && !out.is_null() {
                let iters: i32 = 2048;
                cl_set_kernel_arg(k_mad, 0, std::mem::size_of::<ClHandle>(), &out as *const _ as *const c_void);
                cl_set_kernel_arg(k_mad, 1, std::mem::size_of::<i32>(), &iters as *const i32 as *const c_void);
                let mut gs: usize = n_wi;
                cl_enqueue_ndrange_kernel(q, k_mad, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), std::ptr::null_mut());
                cl_finish(q);
                let mut samples: Vec<f64> = Vec::new();
                let n_k = 20;
                let t0 = now_ms();
                for _ in 0..n_k {
                    let s0 = now_ms();
                    cl_enqueue_ndrange_kernel(q, k_mad, 1, std::ptr::null(), &gs, std::ptr::null(), 0, std::ptr::null(), std::ptr::null_mut());
                    cl_finish(q);
                    samples.push(now_ms() - s0);
                }
                let dt = now_ms() - t0;
                let total_gflops = n_k as f64 * n_wi as f64 * iters as f64 * 16.0 / 1e9;
                r.record("OpenCL", "cl_fp32_compute", total_gflops / (dt / 1000.0), "GFLOPS", samples, "");
                let _ = &mut gs;
            }
            if !k_noop.is_null() {
                cl_release_kernel(k_noop);
            }
            if !k_mad.is_null() {
                cl_release_kernel(k_mad);
            }
            if !out.is_null() {
                cl_release_mem_object(out);
            }
        }
        if !prog.is_null() {
            cl_release_program(prog);
        }
        cl_release_command_queue(q);
        cl_release_context(ctx);
        let _ = FreeLibrary(cl);
        let _: Option<HMODULE> = None;
        let _: *mut c_void = null_mut();
    }
}
