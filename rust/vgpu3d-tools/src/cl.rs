//! Minimal runtime OpenCL API loader (same C ABI declarations as `cltest.c`).

use core::ffi::c_void;
use core::ptr::null_mut;

use windows::core::PCSTR;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

pub type ClInt = i32;
pub type ClUint = u32;
pub type ClUlong = u64;
pub type ClHandle = *mut c_void;

pub type FnGetPlatformIDs =
    unsafe extern "system" fn(ClUint, *mut ClHandle, *mut ClUint) -> ClInt;
pub type FnGetPlatformInfo =
    unsafe extern "system" fn(ClHandle, ClUint, usize, *mut c_void, *mut usize) -> ClInt;
pub type FnGetDeviceIDs =
    unsafe extern "system" fn(ClHandle, ClUlong, ClUint, *mut ClHandle, *mut ClUint) -> ClInt;
pub type FnGetDeviceInfo =
    unsafe extern "system" fn(ClHandle, ClUint, usize, *mut c_void, *mut usize) -> ClInt;
pub type FnCreateContext = unsafe extern "system" fn(
    *const c_void,
    ClUint,
    *const ClHandle,
    *const c_void,
    *const c_void,
    *mut ClInt,
) -> ClHandle;
pub type FnCreateCommandQueue =
    unsafe extern "system" fn(ClHandle, ClHandle, ClUlong, *mut ClInt) -> ClHandle;
pub type FnCreateBuffer =
    unsafe extern "system" fn(ClHandle, ClUlong, usize, *mut c_void, *mut ClInt) -> ClHandle;
pub type FnCreateProgramWithSource = unsafe extern "system" fn(
    ClHandle,
    ClUint,
    *const *const i8,
    *const usize,
    *mut ClInt,
) -> ClHandle;
pub type FnBuildProgram = unsafe extern "system" fn(
    ClHandle,
    ClUint,
    *const ClHandle,
    *const i8,
    *const c_void,
    *const c_void,
) -> ClInt;
pub type FnCreateKernel =
    unsafe extern "system" fn(ClHandle, *const i8, *mut ClInt) -> ClHandle;
pub type FnSetKernelArg =
    unsafe extern "system" fn(ClHandle, ClUint, usize, *const c_void) -> ClInt;
pub type FnEnqueueNDRangeKernel = unsafe extern "system" fn(
    ClHandle,
    ClHandle,
    ClUint,
    *const usize,
    *const usize,
    *const usize,
    ClUint,
    *const c_void,
    *mut c_void,
) -> ClInt;
pub type FnEnqueueReadBuffer = unsafe extern "system" fn(
    ClHandle,
    ClHandle,
    ClUint,
    usize,
    usize,
    *mut c_void,
    ClUint,
    *const c_void,
    *mut c_void,
) -> ClInt;
pub type FnEnqueueWriteBuffer = unsafe extern "system" fn(
    ClHandle,
    ClHandle,
    ClUint,
    usize,
    usize,
    *const c_void,
    ClUint,
    *const c_void,
    *mut c_void,
) -> ClInt;
pub type FnEnqueueMapBuffer = unsafe extern "system" fn(
    ClHandle,
    ClHandle,
    ClUint,
    ClUlong,
    usize,
    usize,
    ClUint,
    *const c_void,
    *mut c_void,
    *mut ClInt,
) -> *mut c_void;
pub type FnEnqueueUnmapMemObject = unsafe extern "system" fn(
    ClHandle,
    ClHandle,
    *mut c_void,
    ClUint,
    *const c_void,
    *mut c_void,
) -> ClInt;
pub type FnEnqueueFillBuffer = unsafe extern "system" fn(
    ClHandle,
    ClHandle,
    *const c_void,
    usize,
    usize,
    usize,
    ClUint,
    *const c_void,
    *mut c_void,
) -> ClInt;
pub type FnEnqueueCopyBuffer = unsafe extern "system" fn(
    ClHandle,
    ClHandle,
    ClHandle,
    usize,
    usize,
    usize,
    ClUint,
    *const c_void,
    *mut c_void,
) -> ClInt;
pub type FnCreateSubBuffer = unsafe extern "system" fn(
    ClHandle,
    ClUlong,
    ClUint,
    *const c_void,
    *mut ClInt,
) -> ClHandle;
pub type FnFinish = unsafe extern "system" fn(ClHandle) -> ClInt;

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

pub struct ClApi {
    pub module: HMODULE,
    pub get_platform_ids: FnGetPlatformIDs,
    pub get_platform_info: FnGetPlatformInfo,
    pub get_device_ids: FnGetDeviceIDs,
    pub get_device_info: FnGetDeviceInfo,
    pub create_context: FnCreateContext,
    pub create_command_queue: FnCreateCommandQueue,
    pub create_buffer: FnCreateBuffer,
    pub create_program_with_source: FnCreateProgramWithSource,
    pub build_program: FnBuildProgram,
    pub create_kernel: FnCreateKernel,
    pub set_kernel_arg: FnSetKernelArg,
    pub enqueue_ndrange_kernel: FnEnqueueNDRangeKernel,
    pub enqueue_read_buffer: FnEnqueueReadBuffer,
    pub enqueue_write_buffer: FnEnqueueWriteBuffer,
    pub enqueue_map_buffer: FnEnqueueMapBuffer,
    pub enqueue_unmap_mem_object: FnEnqueueUnmapMemObject,
    pub enqueue_fill_buffer: FnEnqueueFillBuffer,
    pub enqueue_copy_buffer: FnEnqueueCopyBuffer,
    pub create_sub_buffer: FnCreateSubBuffer,
    pub finish: FnFinish,
}

impl ClApi {
    // SAFETY: loads OpenCL.dll and resolves the exported OpenCL 1.x entry points.
    pub unsafe fn load(name: &str) -> Option<ClApi> {
        let mut z = name.as_bytes().to_vec();
        z.push(0);
        let m = LoadLibraryA(PCSTR::from_raw(z.as_ptr())).ok()?;
        macro_rules! g {
            ($field:ident, $lit:literal, $ty:ty) => {
                clfn!(m, $lit, $ty)?
            };
        }
        Some(ClApi {
            module: m,
            get_platform_ids: g!(get_platform_ids, "clGetPlatformIDs", FnGetPlatformIDs),
            get_platform_info: g!(get_platform_info, "clGetPlatformInfo", FnGetPlatformInfo),
            get_device_ids: g!(get_device_ids, "clGetDeviceIDs", FnGetDeviceIDs),
            get_device_info: g!(get_device_info, "clGetDeviceInfo", FnGetDeviceInfo),
            create_context: g!(create_context, "clCreateContext", FnCreateContext),
            create_command_queue: g!(create_command_queue, "clCreateCommandQueue", FnCreateCommandQueue),
            create_buffer: g!(create_buffer, "clCreateBuffer", FnCreateBuffer),
            create_program_with_source: g!(
                create_program_with_source,
                "clCreateProgramWithSource",
                FnCreateProgramWithSource
            ),
            build_program: g!(build_program, "clBuildProgram", FnBuildProgram),
            create_kernel: g!(create_kernel, "clCreateKernel", FnCreateKernel),
            set_kernel_arg: g!(set_kernel_arg, "clSetKernelArg", FnSetKernelArg),
            enqueue_ndrange_kernel: g!(
                enqueue_ndrange_kernel,
                "clEnqueueNDRangeKernel",
                FnEnqueueNDRangeKernel
            ),
            enqueue_read_buffer: g!(enqueue_read_buffer, "clEnqueueReadBuffer", FnEnqueueReadBuffer),
            enqueue_write_buffer: g!(enqueue_write_buffer, "clEnqueueWriteBuffer", FnEnqueueWriteBuffer),
            enqueue_map_buffer: g!(enqueue_map_buffer, "clEnqueueMapBuffer", FnEnqueueMapBuffer),
            enqueue_unmap_mem_object: g!(
                enqueue_unmap_mem_object,
                "clEnqueueUnmapMemObject",
                FnEnqueueUnmapMemObject
            ),
            enqueue_fill_buffer: g!(enqueue_fill_buffer, "clEnqueueFillBuffer", FnEnqueueFillBuffer),
            enqueue_copy_buffer: g!(enqueue_copy_buffer, "clEnqueueCopyBuffer", FnEnqueueCopyBuffer),
            create_sub_buffer: g!(create_sub_buffer, "clCreateSubBuffer", FnCreateSubBuffer),
            finish: g!(finish, "clFinish", FnFinish),
        })
    }

    pub unsafe fn unload(&self) {
        let _ = FreeLibrary(self.module);
    }
}

pub const CL_DEVICE_TYPE_GPU: ClUlong = 1 << 2;
pub const CL_DEVICE_TYPE_ALL: ClUlong = 0xFFFF_FFFF;
pub const CL_PLATFORM_NAME: ClUint = 0x0902;
pub const CL_DEVICE_NAME: ClUint = 0x102B;
pub const CL_MEM_READ_WRITE: ClUlong = 1;
pub const CL_MEM_COPY_HOST_PTR: ClUlong = 1 << 5;
pub const CL_MAP_READ: ClUlong = 1;
pub const CL_MAP_WRITE: ClUlong = 2;
/// `cl_buffer_create_type` is a `cl_uint` in the OpenCL ABI (pass to
/// `clCreateSubBuffer`'s third argument).
pub const CL_BUFFER_CREATE_TYPE_REGION: ClUint = 0x1220;

pub fn null_handle() -> ClHandle {
    null_mut()
}
