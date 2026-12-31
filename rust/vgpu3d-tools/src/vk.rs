//! Runtime Vulkan loader over the generated `vgpu3d-vk` types.

use core::ffi::{c_char, c_void};

use vgpu3d_vk::*;
use windows::core::PCSTR;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

pub type FnGetInstanceProcAddr =
    unsafe extern "system" fn(VkInstance, *const c_char) -> *const c_void;
pub type FnCreateInstance =
    unsafe extern "system" fn(*const VkInstanceCreateInfo, *const c_void, *mut VkInstance) -> VkResult;
pub type FnDestroyInstance = unsafe extern "system" fn(VkInstance, *const c_void);
pub type FnEnumeratePhysicalDevices =
    unsafe extern "system" fn(VkInstance, *mut u32, *mut VkPhysicalDevice) -> VkResult;
pub type FnGetPhysicalDeviceProperties =
    unsafe extern "system" fn(VkPhysicalDevice, *mut VkPhysicalDeviceProperties);
pub type FnGetPhysicalDeviceMemoryProperties =
    unsafe extern "system" fn(VkPhysicalDevice, *mut VkPhysicalDeviceMemoryProperties);
pub type FnGetPhysicalDeviceFeatures2 =
    unsafe extern "system" fn(VkPhysicalDevice, *mut VkPhysicalDeviceFeatures2);
pub type FnGetPhysicalDeviceFormatProperties = unsafe extern "system" fn(
    VkPhysicalDevice,
    VkFormat,
    *mut VkFormatProperties,
);
pub type FnGetPhysicalDeviceQueueFamilyProperties = unsafe extern "system" fn(
    VkPhysicalDevice,
    *mut u32,
    *mut VkQueueFamilyProperties,
);
pub type FnCreateDevice = unsafe extern "system" fn(
    VkPhysicalDevice,
    *const VkDeviceCreateInfo,
    *const c_void,
    *mut VkDevice,
) -> VkResult;
pub type FnDestroyDevice = unsafe extern "system" fn(VkDevice, *const c_void);
pub type FnGetDeviceQueue =
    unsafe extern "system" fn(VkDevice, u32, u32, *mut VkQueue);
pub type FnCreateCommandPool = unsafe extern "system" fn(
    VkDevice,
    *const VkCommandPoolCreateInfo,
    *const c_void,
    *mut VkCommandPool,
) -> VkResult;
pub type FnDestroyCommandPool =
    unsafe extern "system" fn(VkDevice, VkCommandPool, *const c_void);
pub type FnAllocateCommandBuffers = unsafe extern "system" fn(
    VkDevice,
    *const VkCommandBufferAllocateInfo,
    *mut VkCommandBuffer,
) -> VkResult;
pub type FnBeginCommandBuffer =
    unsafe extern "system" fn(VkCommandBuffer, *const VkCommandBufferBeginInfo) -> VkResult;
pub type FnEndCommandBuffer = unsafe extern "system" fn(VkCommandBuffer) -> VkResult;
pub type FnResetCommandBuffer = unsafe extern "system" fn(VkCommandBuffer, VkFlags) -> VkResult;
pub type FnCreateFence = unsafe extern "system" fn(
    VkDevice,
    *const VkFenceCreateInfo,
    *const c_void,
    *mut VkFence,
) -> VkResult;
pub type FnDestroyFence = unsafe extern "system" fn(VkDevice, VkFence, *const c_void);
pub type FnResetFences = unsafe extern "system" fn(VkDevice, u32, *const VkFence) -> VkResult;
pub type FnWaitForFences =
    unsafe extern "system" fn(VkDevice, u32, *const VkFence, u32, u64) -> VkResult;
pub type FnQueueSubmit =
    unsafe extern "system" fn(VkQueue, u32, *const VkSubmitInfo, VkFence) -> VkResult;
pub type FnCreateBuffer = unsafe extern "system" fn(
    VkDevice,
    *const VkBufferCreateInfo,
    *const c_void,
    *mut VkBuffer,
) -> VkResult;
pub type FnDestroyBuffer = unsafe extern "system" fn(VkDevice, VkBuffer, *const c_void);
pub type FnGetBufferMemoryRequirements =
    unsafe extern "system" fn(VkDevice, VkBuffer, *mut VkMemoryRequirements);
pub type FnAllocateMemory = unsafe extern "system" fn(
    VkDevice,
    *const VkMemoryAllocateInfo,
    *const c_void,
    *mut VkDeviceMemory,
) -> VkResult;
pub type FnFreeMemory = unsafe extern "system" fn(VkDevice, VkDeviceMemory, *const c_void);
pub type FnBindBufferMemory =
    unsafe extern "system" fn(VkDevice, VkBuffer, VkDeviceMemory, VkDeviceSize) -> VkResult;
pub type FnMapMemory = unsafe extern "system" fn(
    VkDevice,
    VkDeviceMemory,
    VkDeviceSize,
    VkDeviceSize,
    VkFlags,
    *mut *mut c_void,
) -> VkResult;
pub type FnUnmapMemory = unsafe extern "system" fn(VkDevice, VkDeviceMemory);
pub type FnCmdCopyBuffer =
    unsafe extern "system" fn(VkCommandBuffer, VkBuffer, VkBuffer, u32, *const VkBufferCopy);
pub type FnGetDeviceProcAddr = unsafe extern "system" fn(VkDevice, *const c_char) -> *const c_void;
pub type FnGetPhysicalDeviceProperties2 =
    unsafe extern "system" fn(VkPhysicalDevice, *mut VkPhysicalDeviceProperties2);
pub type FnCreateWin32SurfaceKHR = unsafe extern "system" fn(
    VkInstance,
    *const VkWin32SurfaceCreateInfoKHR,
    *const c_void,
    *mut VkSurfaceKHR,
) -> VkResult;
pub type FnGetPhysicalDeviceSurfaceCapabilitiesKHR = unsafe extern "system" fn(
    VkPhysicalDevice,
    VkSurfaceKHR,
    *mut VkSurfaceCapabilitiesKHR,
) -> VkResult;
pub type FnCreateSwapchainKHR = unsafe extern "system" fn(
    VkDevice,
    *const VkSwapchainCreateInfoKHR,
    *const c_void,
    *mut VkSwapchainKHR,
) -> VkResult;
pub type FnDestroySwapchainKHR =
    unsafe extern "system" fn(VkDevice, VkSwapchainKHR, *const c_void);
pub type FnGetSwapchainImagesKHR =
    unsafe extern "system" fn(VkDevice, VkSwapchainKHR, *mut u32, *mut VkImage) -> VkResult;
pub type FnCreateImage = unsafe extern "system" fn(
    VkDevice,
    *const VkImageCreateInfo,
    *const c_void,
    *mut VkImage,
) -> VkResult;
pub type FnGetImageMemoryRequirements =
    unsafe extern "system" fn(VkDevice, VkImage, *mut VkMemoryRequirements);
pub type FnBindImageMemory =
    unsafe extern "system" fn(VkDevice, VkImage, VkDeviceMemory, VkDeviceSize) -> VkResult;
pub type FnCreateSemaphore = unsafe extern "system" fn(
    VkDevice,
    *const VkSemaphoreCreateInfo,
    *const c_void,
    *mut VkSemaphore,
) -> VkResult;
pub type FnAcquireNextImageKHR = unsafe extern "system" fn(
    VkDevice,
    VkSwapchainKHR,
    u64,
    VkSemaphore,
    VkFence,
    *mut u32,
) -> VkResult;
pub type FnCmdClearColorImage = unsafe extern "system" fn(
    VkCommandBuffer,
    VkImage,
    VkImageLayout,
    *const VkClearColorValue,
    u32,
    *const VkImageSubresourceRange,
);
pub type FnQueueWaitIdle = unsafe extern "system" fn(VkQueue) -> VkResult;
pub type FnQueuePresentKHR =
    unsafe extern "system" fn(VkQueue, *const VkPresentInfoKHR) -> VkResult;
pub type FnDeviceWaitIdle = unsafe extern "system" fn(VkDevice) -> VkResult;
pub type FnCreateShaderModule = unsafe extern "system" fn(
    VkDevice,
    *const VkShaderModuleCreateInfo,
    *const c_void,
    *mut VkShaderModule,
) -> VkResult;
pub type FnCreateDescriptorSetLayout = unsafe extern "system" fn(
    VkDevice,
    *const VkDescriptorSetLayoutCreateInfo,
    *const c_void,
    *mut VkDescriptorSetLayout,
) -> VkResult;
pub type FnCreatePipelineLayout = unsafe extern "system" fn(
    VkDevice,
    *const VkPipelineLayoutCreateInfo,
    *const c_void,
    *mut VkPipelineLayout,
) -> VkResult;
pub type FnCreateComputePipelines = unsafe extern "system" fn(
    VkDevice,
    VkPipelineCache,
    u32,
    *const VkComputePipelineCreateInfo,
    *const c_void,
    *mut VkPipeline,
) -> VkResult;
pub type FnCreateDescriptorPool = unsafe extern "system" fn(
    VkDevice,
    *const VkDescriptorPoolCreateInfo,
    *const c_void,
    *mut VkDescriptorPool,
) -> VkResult;
pub type FnAllocateDescriptorSets = unsafe extern "system" fn(
    VkDevice,
    *const VkDescriptorSetAllocateInfo,
    *mut VkDescriptorSet,
) -> VkResult;
pub type FnUpdateDescriptorSets =
    unsafe extern "system" fn(VkDevice, u32, *const VkWriteDescriptorSet, u32, *const c_void);
pub type FnCmdBindPipeline =
    unsafe extern "system" fn(VkCommandBuffer, VkPipelineBindPoint, VkPipeline);
pub type FnCmdBindDescriptorSets = unsafe extern "system" fn(
    VkCommandBuffer,
    VkPipelineBindPoint,
    VkPipelineLayout,
    u32,
    u32,
    *const VkDescriptorSet,
    u32,
    *const u32,
);
pub type FnCmdPushConstants = unsafe extern "system" fn(
    VkCommandBuffer,
    VkPipelineLayout,
    VkShaderStageFlags,
    u32,
    u32,
    *const c_void,
);
pub type FnCmdPipelineBarrier = unsafe extern "system" fn(
    VkCommandBuffer,
    VkPipelineStageFlags,
    VkPipelineStageFlags,
    VkDependencyFlags,
    u32,
    *const VkMemoryBarrier,
    u32,
    *const VkBufferMemoryBarrier,
    u32,
    *const VkImageMemoryBarrier,
);
pub type FnCmdDispatch = unsafe extern "system" fn(VkCommandBuffer, u32, u32, u32);
pub type FnCreateAccelerationStructureKHR = unsafe extern "system" fn(
    VkDevice,
    *const VkAccelerationStructureCreateInfoKHR,
    *const c_void,
    *mut VkAccelerationStructureKHR,
) -> VkResult;
pub type FnGetAccelerationStructureBuildSizesKHR = unsafe extern "system" fn(
    VkDevice,
    VkAccelerationStructureBuildTypeKHR,
    *const VkAccelerationStructureBuildGeometryInfoKHR,
    *const u32,
    *mut VkAccelerationStructureBuildSizesInfoKHR,
);
pub type FnCmdBuildAccelerationStructuresKHR = unsafe extern "system" fn(
    VkCommandBuffer,
    u32,
    *const VkAccelerationStructureBuildGeometryInfoKHR,
    *const *const VkAccelerationStructureBuildRangeInfoKHR,
);
pub type FnGetAccelerationStructureDeviceAddressKHR = unsafe extern "system" fn(
    VkDevice,
    *const VkAccelerationStructureDeviceAddressInfoKHR,
) -> VkDeviceAddress;
pub type FnCreateRayTracingPipelinesKHR = unsafe extern "system" fn(
    VkDevice,
    VkDeferredOperationKHR,
    VkPipelineCache,
    u32,
    *const VkRayTracingPipelineCreateInfoKHR,
    *const c_void,
    *mut VkPipeline,
) -> VkResult;
pub type FnGetRayTracingShaderGroupHandlesKHR = unsafe extern "system" fn(
    VkDevice,
    VkPipeline,
    u32,
    u32,
    usize,
    *mut c_void,
) -> VkResult;
pub type FnCmdTraceRaysKHR = unsafe extern "system" fn(
    VkCommandBuffer,
    *const VkStridedDeviceAddressRegionKHR,
    *const VkStridedDeviceAddressRegionKHR,
    *const VkStridedDeviceAddressRegionKHR,
    *const VkStridedDeviceAddressRegionKHR,
    u32,
    u32,
    u32,
);
pub type FnGetBufferDeviceAddress =
    unsafe extern "system" fn(VkDevice, *const VkBufferDeviceAddressInfo) -> VkDeviceAddress;
pub type FnQueueSubmit2 =
    unsafe extern "system" fn(VkQueue, u32, *const VkSubmitInfo2, VkFence) -> VkResult;
pub type FnWaitSemaphores =
    unsafe extern "system" fn(VkDevice, *const VkSemaphoreWaitInfo, u64) -> VkResult;
pub type FnGetSemaphoreCounterValue =
    unsafe extern "system" fn(VkDevice, VkSemaphore, *mut u64) -> VkResult;

pub struct VkLib {
    pub module: HMODULE,
    pub gipa: FnGetInstanceProcAddr,
}

impl VkLib {
    /// Load `vulkan-1.dll` and resolve `vkGetInstanceProcAddr`.
    // SAFETY: loads a system DLL and resolves its documented export.
    pub unsafe fn load() -> Option<VkLib> {
        let module = LoadLibraryA(PCSTR::from_raw(c"vulkan-1.dll".as_ptr() as *const u8)).ok()?;
        let p = GetProcAddress(
            module,
            PCSTR::from_raw(c"vkGetInstanceProcAddr".as_ptr() as *const u8),
        )?;
        // SAFETY: GetProcAddress returns a pointer to the requested function.
        let gipa: FnGetInstanceProcAddr = std::mem::transmute_copy(&p);
        Some(VkLib { module, gipa })
    }

    /// Resolve a Vulkan entry point (`inst` may be null for global commands).
    // SAFETY: the returned pointer is the loader's entry point for `name`, cast
    // to the caller-supplied function-pointer type with a matching C signature.
    pub unsafe fn proc<T: Copy>(&self, inst: VkInstance, name: &str) -> Option<T> {
        let mut z = name.as_bytes().to_vec();
        z.push(0);
        let p = (self.gipa)(inst, z.as_ptr() as *const c_char);
        if p.is_null() {
            None
        } else {
            // SAFETY: p is a valid function pointer for this Vulkan command.
            Some(std::mem::transmute_copy(&p))
        }
    }

    pub unsafe fn unload(&self) {
        let _ = FreeLibrary(self.module);
    }
}

/// Resolve a device-level Vulkan entry point through `vkGetDeviceProcAddr`.
// SAFETY: the returned pointer is the loader's entry point for `name`, cast to
// the caller-supplied function-pointer type with a matching C signature.
pub unsafe fn device_proc<T: Copy>(gdpa: FnGetDeviceProcAddr, dev: VkDevice, name: &str) -> Option<T> {
    let mut z = name.as_bytes().to_vec();
    z.push(0);
    let p = gdpa(dev, z.as_ptr() as *const c_char);
    if p.is_null() {
        None
    } else {
        // SAFETY: p is a valid function pointer for this Vulkan command.
        Some(std::mem::transmute_copy(&p))
    }
}

pub const VK_API_VERSION_1_0: u32 = 1 << 22;
pub const VK_API_VERSION_1_1: u32 = (1 << 22) | (1 << 12);
pub const VK_API_VERSION_1_2: u32 = (1 << 22) | (2 << 12);
pub const VK_API_VERSION_1_3: u32 = (1 << 22) | (3 << 12);
pub const VK_API_VERSION_1_4: u32 = (1 << 22) | (4 << 12);

pub const fn vk_major(v: u32) -> u32 {
    v >> 22
}
pub const fn vk_minor(v: u32) -> u32 {
    (v >> 12) & 0x3ff
}
pub const fn vk_patch(v: u32) -> u32 {
    v & 0xfff
}

/// Create a default Vulkan instance with the given application name/version.
// SAFETY: caller owns the returned instance (destroy with FnDestroyInstance).
pub unsafe fn create_instance(
    lib: &VkLib,
    app_name: &str,
    app_v: u32,
    api_v: u32,
) -> Option<(VkInstance, FnDestroyInstance)> {
    create_instance_with_ext(lib, app_name, app_v, api_v, &[])
}

/// Like `create_instance` but enables the given instance extensions (by name).
// SAFETY: caller owns the returned instance (destroy with FnDestroyInstance).
pub unsafe fn create_instance_with_ext(
    lib: &VkLib,
    app_name: &str,
    app_v: u32,
    api_v: u32,
    ext_names: &[&str],
) -> Option<(VkInstance, FnDestroyInstance)> {
    let create: FnCreateInstance = lib.proc(std::ptr::null_mut(), "vkCreateInstance")?;
    let name_z = {
        let mut z = app_name.as_bytes().to_vec();
        z.push(0);
        z
    };
    let exts: Vec<Vec<u8>> = ext_names
        .iter()
        .map(|s| {
            let mut z = s.as_bytes().to_vec();
            z.push(0);
            z
        })
        .collect();
    let ext_ptrs: Vec<*const c_char> = exts.iter().map(|z| z.as_ptr() as *const c_char).collect();
    let app = VkApplicationInfo {
        sType: VkStructureType_VK_STRUCTURE_TYPE_APPLICATION_INFO,
        pNext: std::ptr::null_mut(),
        pApplicationName: name_z.as_ptr() as *const c_char,
        applicationVersion: app_v,
        pEngineName: std::ptr::null(),
        engineVersion: 0,
        apiVersion: api_v,
    };
    let here: &VkInstanceCreateInfo = &VkInstanceCreateInfo {
        sType: VkStructureType_VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
        pNext: std::ptr::null(),
        flags: 0,
        pApplicationInfo: &app,
        enabledLayerCount: 0,
        ppEnabledLayerNames: std::ptr::null(),
        enabledExtensionCount: ext_ptrs.len() as u32,
        ppEnabledExtensionNames: if ext_ptrs.is_empty() {
            std::ptr::null()
        } else {
            ext_ptrs.as_ptr()
        },
    };
    let mut inst: VkInstance = std::ptr::null_mut();
    let r = create(here, std::ptr::null(), &mut inst);
    if r != VkResult_VK_SUCCESS {
        return None;
    }
    let destroy: FnDestroyInstance = lib.proc(inst, "vkDestroyInstance")?;
    Some((inst, destroy))
}
