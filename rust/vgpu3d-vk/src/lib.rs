//! Bindgen-generated Vulkan 1.4 core types/constants (`vulkan_core.h`), used
//! by the Rust vgpu3d tools with a runtime `vulkan-1.dll` loader.
//!
//! Regenerate from `upstream/triton/mesa/include/vulkan/vulkan_core.h`:
//! `bindgen ... --allowlist-type "Vk.*" --allowlist-var "VK_.*" -- -I...`
//! The file is generated; do not hand-edit.

#![allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code,
    unused,
    clippy::all
)]

include!("vulkan.rs");

// Win32 WSI surface type: `vulkan_core.h` only declares the platform structs
// when `VK_USE_PLATFORM_WIN32_KHR` is defined at bindgen time, so provide the
// two symbols the Vulkan Win32 surface path needs here (ABI matches the C
// definition: sType, pNext, flags, HINSTANCE, HWND).
pub const VK_KHR_WIN32_SURFACE_EXTENSION_NAME: &[u8; 21] = b"VK_KHR_win32_surface\0";

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkWin32SurfaceCreateInfoKHR {
    pub sType: VkStructureType,
    pub pNext: *const core::ffi::c_void,
    pub flags: VkFlags,
    pub hinstance: *mut core::ffi::c_void,
    pub hwnd: *mut core::ffi::c_void,
}
