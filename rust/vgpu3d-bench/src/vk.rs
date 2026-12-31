use crate::util::*;
use core::ffi::{c_char, c_void, CStr};
use windows::core::PCSTR;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

type VkFlags = u32;
type VkResult = i32;
type VkDeviceSize = u64;
type VkInstance = *mut c_void;
type VkPhysicalDevice = *mut c_void;
type VkDevice = *mut c_void;
type VkQueue = *mut c_void;
type VkCommandPool = u64;
type VkCommandBuffer = *mut c_void;
type VkFence = u64;
type VkBuffer = u64;
type VkDeviceMemory = u64;

#[repr(C)]
struct VkApplicationInfo {
    s_type: u32,
    p_next: *const c_void,
    app: *const c_char,
    app_v: u32,
    eng: *const c_char,
    eng_v: u32,
    api_v: u32,
}
#[repr(C)]
struct VkInstanceCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: VkFlags,
    p_app: *const VkApplicationInfo,
    lc: u32,
    ll: *const *const c_char,
    ec: u32,
    ee: *const *const c_char,
}
#[repr(C)]
struct VkDeviceQueueCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: VkFlags,
    qfi: u32,
    qc: u32,
    qp: *const f32,
}
#[repr(C)]
struct VkDeviceCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: VkFlags,
    qcc: u32,
    qci: *const VkDeviceQueueCreateInfo,
    lc: u32,
    ll: *const *const c_char,
    ec: u32,
    ee: *const *const c_char,
    feat: *const c_void,
}
#[repr(C)]
struct VkCommandPoolCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: VkFlags,
    qfi: u32,
}
#[repr(C)]
struct VkCommandBufferAllocateInfo {
    s_type: u32,
    p_next: *const c_void,
    pool: VkCommandPool,
    level: u32,
    count: u32,
}
#[repr(C)]
struct VkCommandBufferBeginInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: VkFlags,
    inh: *const c_void,
}
#[repr(C)]
struct VkFenceCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: VkFlags,
}
#[repr(C)]
struct VkSubmitInfo {
    s_type: u32,
    p_next: *const c_void,
    wsc: u32,
    ws: *const c_void,
    wsm: *const u32,
    cbc: u32,
    cb: *const VkCommandBuffer,
    ssc: u32,
    ss: *const c_void,
}
#[repr(C)]
struct VkBufferCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: VkFlags,
    size: VkDeviceSize,
    usage: VkFlags,
    sharing: u32,
    qfc: u32,
    qfi: *const u32,
}
#[repr(C)]
#[derive(Default, Copy, Clone)]
struct VkMemoryRequirements {
    size: VkDeviceSize,
    alignment: VkDeviceSize,
    memory_type_bits: u32,
}
#[repr(C)]
#[derive(Default, Copy, Clone)]
struct VkMemoryType {
    property_flags: VkFlags,
    heap_index: u32,
}
#[repr(C)]
#[derive(Default, Copy, Clone)]
struct VkMemoryHeap {
    size: VkDeviceSize,
    flags: VkFlags,
}
#[repr(C)]
struct VkPhysicalDeviceMemoryProperties {
    memory_type_count: u32,
    memory_types: [VkMemoryType; 32],
    memory_heap_count: u32,
    memory_heaps: [VkMemoryHeap; 16],
}
impl Default for VkPhysicalDeviceMemoryProperties {
    fn default() -> Self {
    // SAFETY: Plain C struct of integers/pointers; all-zero is a valid representation.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
struct VkMemoryAllocateInfo {
    s_type: u32,
    p_next: *const c_void,
    allocation_size: VkDeviceSize,
    memory_type_index: u32,
}
#[repr(C)]
struct VkBufferCopy {
    src_offset: VkDeviceSize,
    dst_offset: VkDeviceSize,
    size: VkDeviceSize,
}
#[repr(C)]
struct VkPhysicalDeviceProperties {
    api_version: u32,
    driver_version: u32,
    vendor_id: u32,
    device_id: u32,
    device_type: u32,
    device_name: [c_char; 256],
    rest: [u8; 1024],
}
impl Default for VkPhysicalDeviceProperties {
    fn default() -> Self {
    // SAFETY: Plain C struct of integers/pointers; all-zero is a valid representation.
        unsafe { std::mem::zeroed() }
    }
}

type FnCreateInstance = unsafe extern "system" fn(*const VkInstanceCreateInfo, *const c_void, *mut VkInstance) -> VkResult;
type FnDestroyInstance = unsafe extern "system" fn(VkInstance, *const c_void);
type FnEnumeratePhysicalDevices = unsafe extern "system" fn(VkInstance, *mut u32, *mut VkPhysicalDevice) -> VkResult;
type FnGetPhysicalDeviceProperties = unsafe extern "system" fn(VkPhysicalDevice, *mut VkPhysicalDeviceProperties);
type FnGetPhysicalDeviceMemoryProperties = unsafe extern "system" fn(VkPhysicalDevice, *mut VkPhysicalDeviceMemoryProperties);
type FnCreateDevice = unsafe extern "system" fn(VkPhysicalDevice, *const VkDeviceCreateInfo, *const c_void, *mut VkDevice) -> VkResult;
type FnDestroyDevice = unsafe extern "system" fn(VkDevice, *const c_void);
type FnGetDeviceQueue = unsafe extern "system" fn(VkDevice, u32, u32, *mut VkQueue);
type FnCreateCommandPool = unsafe extern "system" fn(VkDevice, *const VkCommandPoolCreateInfo, *const c_void, *mut VkCommandPool) -> VkResult;
type FnDestroyCommandPool = unsafe extern "system" fn(VkDevice, VkCommandPool, *const c_void);
type FnAllocateCommandBuffers = unsafe extern "system" fn(VkDevice, *const VkCommandBufferAllocateInfo, *mut VkCommandBuffer) -> VkResult;
type FnBeginCommandBuffer = unsafe extern "system" fn(VkCommandBuffer, *const VkCommandBufferBeginInfo) -> VkResult;
type FnEndCommandBuffer = unsafe extern "system" fn(VkCommandBuffer) -> VkResult;
type FnResetCommandBuffer = unsafe extern "system" fn(VkCommandBuffer, VkFlags) -> VkResult;
type FnCreateFence = unsafe extern "system" fn(VkDevice, *const VkFenceCreateInfo, *const c_void, *mut VkFence) -> VkResult;
type FnDestroyFence = unsafe extern "system" fn(VkDevice, VkFence, *const c_void);
type FnResetFences = unsafe extern "system" fn(VkDevice, u32, *const VkFence) -> VkResult;
type FnWaitForFences = unsafe extern "system" fn(VkDevice, u32, *const VkFence, u32, u64) -> VkResult;
type FnQueueSubmit = unsafe extern "system" fn(VkQueue, u32, *const VkSubmitInfo, VkFence) -> VkResult;
type FnCreateBuffer = unsafe extern "system" fn(VkDevice, *const VkBufferCreateInfo, *const c_void, *mut VkBuffer) -> VkResult;
type FnDestroyBuffer = unsafe extern "system" fn(VkDevice, VkBuffer, *const c_void);
type FnGetBufferMemoryRequirements = unsafe extern "system" fn(VkDevice, VkBuffer, *mut VkMemoryRequirements);
type FnAllocateMemory = unsafe extern "system" fn(VkDevice, *const VkMemoryAllocateInfo, *const c_void, *mut VkDeviceMemory) -> VkResult;
type FnFreeMemory = unsafe extern "system" fn(VkDevice, VkDeviceMemory, *const c_void);
type FnBindBufferMemory = unsafe extern "system" fn(VkDevice, VkBuffer, VkDeviceMemory, VkDeviceSize) -> VkResult;
type FnMapMemory = unsafe extern "system" fn(VkDevice, VkDeviceMemory, VkDeviceSize, VkDeviceSize, VkFlags, *mut *mut c_void) -> VkResult;
type FnUnmapMemory = unsafe extern "system" fn(VkDevice, VkDeviceMemory);
type FnCmdCopyBuffer = unsafe extern "system" fn(VkCommandBuffer, VkBuffer, VkBuffer, u32, *const VkBufferCopy);

unsafe fn proc(m: HMODULE, name: &str) -> Option<unsafe extern "system" fn() -> isize> {
    let mut z = name.as_bytes().to_vec();
    z.push(0);
    GetProcAddress(m, PCSTR::from_raw(z.as_ptr()))
}

macro_rules! vkfn {
    ($m:expr, $name:literal, $ty:ty) => {
        proc($m, $name).map(|p| std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p))
    };
}

pub fn run_vulkan_bench(r: &mut Results) {
    // SAFETY: Vulkan entry points are resolved with GetProcAddress and called with matching C ABI structs.
    unsafe {
        let vk = match LoadLibraryA(PCSTR::from_raw(c"vulkan-1.dll".as_ptr() as *const u8)) {
            Ok(m) => m,
            Err(_) => {
                r.record("Vulkan", "vk_init", 0.0, "SKIP", vec![], "vulkan-1.dll not found");
                return;
            }
        };
        let vk_create_instance: FnCreateInstance =
            vkfn!(vk, "vkCreateInstance", FnCreateInstance).unwrap();
        let vk_destroy_instance: FnDestroyInstance =
            vkfn!(vk, "vkDestroyInstance", FnDestroyInstance).unwrap();
        let vk_enumerate_physical_devices: FnEnumeratePhysicalDevices =
            vkfn!(vk, "vkEnumeratePhysicalDevices", FnEnumeratePhysicalDevices).unwrap();
        let vk_get_physical_device_properties: FnGetPhysicalDeviceProperties =
            vkfn!(vk, "vkGetPhysicalDeviceProperties", FnGetPhysicalDeviceProperties).unwrap();
        let vk_get_physical_device_memory_properties: FnGetPhysicalDeviceMemoryProperties =
            vkfn!(vk, "vkGetPhysicalDeviceMemoryProperties", FnGetPhysicalDeviceMemoryProperties).unwrap();
        let vk_create_device: FnCreateDevice = vkfn!(vk, "vkCreateDevice", FnCreateDevice).unwrap();
        let vk_destroy_device: FnDestroyDevice = vkfn!(vk, "vkDestroyDevice", FnDestroyDevice).unwrap();
        let vk_get_device_queue: FnGetDeviceQueue = vkfn!(vk, "vkGetDeviceQueue", FnGetDeviceQueue).unwrap();
        let vk_create_command_pool: FnCreateCommandPool =
            vkfn!(vk, "vkCreateCommandPool", FnCreateCommandPool).unwrap();
        let vk_destroy_command_pool: FnDestroyCommandPool =
            vkfn!(vk, "vkDestroyCommandPool", FnDestroyCommandPool).unwrap();
        let vk_allocate_command_buffers: FnAllocateCommandBuffers =
            vkfn!(vk, "vkAllocateCommandBuffers", FnAllocateCommandBuffers).unwrap();
        let vk_begin_command_buffer: FnBeginCommandBuffer =
            vkfn!(vk, "vkBeginCommandBuffer", FnBeginCommandBuffer).unwrap();
        let vk_end_command_buffer: FnEndCommandBuffer =
            vkfn!(vk, "vkEndCommandBuffer", FnEndCommandBuffer).unwrap();
        let vk_reset_command_buffer: FnResetCommandBuffer =
            vkfn!(vk, "vkResetCommandBuffer", FnResetCommandBuffer).unwrap();
        let vk_create_fence: FnCreateFence = vkfn!(vk, "vkCreateFence", FnCreateFence).unwrap();
        let vk_destroy_fence: FnDestroyFence = vkfn!(vk, "vkDestroyFence", FnDestroyFence).unwrap();
        let vk_reset_fences: FnResetFences = vkfn!(vk, "vkResetFences", FnResetFences).unwrap();
        let vk_wait_for_fences: FnWaitForFences = vkfn!(vk, "vkWaitForFences", FnWaitForFences).unwrap();
        let vk_queue_submit: FnQueueSubmit = vkfn!(vk, "vkQueueSubmit", FnQueueSubmit).unwrap();
        let vk_create_buffer: FnCreateBuffer = vkfn!(vk, "vkCreateBuffer", FnCreateBuffer).unwrap();
        let vk_destroy_buffer: FnDestroyBuffer = vkfn!(vk, "vkDestroyBuffer", FnDestroyBuffer).unwrap();
        let vk_get_buffer_memory_requirements: FnGetBufferMemoryRequirements =
            vkfn!(vk, "vkGetBufferMemoryRequirements", FnGetBufferMemoryRequirements).unwrap();
        let vk_allocate_memory: FnAllocateMemory = vkfn!(vk, "vkAllocateMemory", FnAllocateMemory).unwrap();
        let vk_free_memory: FnFreeMemory = vkfn!(vk, "vkFreeMemory", FnFreeMemory).unwrap();
        let vk_bind_buffer_memory: FnBindBufferMemory =
            vkfn!(vk, "vkBindBufferMemory", FnBindBufferMemory).unwrap();
        let vk_map_memory: FnMapMemory = vkfn!(vk, "vkMapMemory", FnMapMemory).unwrap();
        let vk_unmap_memory: FnUnmapMemory = vkfn!(vk, "vkUnmapMemory", FnUnmapMemory).unwrap();
        let vk_cmd_copy_buffer: FnCmdCopyBuffer =
            vkfn!(vk, "vkCmdCopyBuffer", FnCmdCopyBuffer).unwrap();

        let app = VkApplicationInfo {
            s_type: 0,
            p_next: std::ptr::null(),
            app: c"vgpu_bench".as_ptr(),
            app_v: 1,
            eng: c"vgpu_bench".as_ptr(),
            eng_v: 1,
            api_v: (1u32 << 22) | (2u32 << 12),
        };
        let ici = VkInstanceCreateInfo {
            s_type: 1,
            p_next: std::ptr::null(),
            flags: 0,
            p_app: &app,
            lc: 0,
            ll: std::ptr::null(),
            ec: 0,
            ee: std::ptr::null(),
        };
        let mut inst: VkInstance = std::ptr::null_mut();
        if vk_create_instance(&ici, std::ptr::null(), &mut inst) != 0 {
            r.record("Vulkan", "vk_init", 0.0, "FAIL", vec![], "");
            let _ = FreeLibrary(vk);
            return;
        }
        let mut nphys: u32 = 0;
        vk_enumerate_physical_devices(inst, &mut nphys, std::ptr::null_mut());
        if nphys == 0 {
            r.record("Vulkan", "vk_init", 0.0, "FAIL", vec![], "0 physical devices");
            vk_destroy_instance(inst, std::ptr::null());
            let _ = FreeLibrary(vk);
            return;
        }
        let mut phys: Vec<VkPhysicalDevice> = vec![std::ptr::null_mut(); nphys as usize];
        vk_enumerate_physical_devices(inst, &mut nphys, phys.as_mut_ptr());
        let mut props = VkPhysicalDeviceProperties::default();
        vk_get_physical_device_properties(phys[0], &mut props);
        let mut mp = VkPhysicalDeviceMemoryProperties::default();
        vk_get_physical_device_memory_properties(phys[0], &mut mp);

        let prio = 1.0f32;
        let qci = VkDeviceQueueCreateInfo {
            s_type: 2,
            p_next: std::ptr::null(),
            flags: 0,
            qfi: 0,
            qc: 1,
            qp: &prio,
        };
        let dci = VkDeviceCreateInfo {
            s_type: 3,
            p_next: std::ptr::null(),
            flags: 0,
            qcc: 1,
            qci: &qci,
            lc: 0,
            ll: std::ptr::null(),
            ec: 0,
            ee: std::ptr::null(),
            feat: std::ptr::null(),
        };
        let mut dev: VkDevice = std::ptr::null_mut();
        if vk_create_device(phys[0], &dci, std::ptr::null(), &mut dev) != 0 {
            vk_destroy_instance(inst, std::ptr::null());
            let _ = FreeLibrary(vk);
            return;
        }
        let mut q: VkQueue = std::ptr::null_mut();
        vk_get_device_queue(dev, 0, 0, &mut q);

        let cpci = VkCommandPoolCreateInfo {
            s_type: 39,
            p_next: std::ptr::null(),
            flags: 2,
            qfi: 0,
        };
        let mut pool: VkCommandPool = 0;
        vk_create_command_pool(dev, &cpci, std::ptr::null(), &mut pool);
        let cbai = VkCommandBufferAllocateInfo {
            s_type: 40,
            p_next: std::ptr::null(),
            pool,
            level: 0,
            count: 1,
        };
        let mut cb: VkCommandBuffer = std::ptr::null_mut();
        vk_allocate_command_buffers(dev, &cbai, &mut cb);
        let fci = VkFenceCreateInfo {
            s_type: 8,
            p_next: std::ptr::null(),
            flags: 0,
        };
        let mut fence: VkFence = 0;
        vk_create_fence(dev, &fci, std::ptr::null(), &mut fence);

        // 5a. Empty submit + fence wait latency
        let bi = VkCommandBufferBeginInfo {
            s_type: 42,
            p_next: std::ptr::null(),
            flags: 0,
            inh: std::ptr::null(),
        };
        vk_begin_command_buffer(cb, &bi);
        vk_end_command_buffer(cb);
        let si = VkSubmitInfo {
            s_type: 4,
            p_next: std::ptr::null(),
            wsc: 0,
            ws: std::ptr::null(),
            wsm: std::ptr::null(),
            cbc: 1,
            cb: &cb,
            ssc: 0,
            ss: std::ptr::null(),
        };
        for _ in 0..20 {
            vk_queue_submit(q, 1, &si, fence);
            vk_wait_for_fences(dev, 1, &fence, 1, u64::MAX);
            vk_reset_fences(dev, 1, &fence);
        }
        let mut samples: Vec<f64> = Vec::new();
        let n_sub = 200;
        let mut t0 = now_ms();
        for _ in 0..n_sub {
            let s0 = now_ms();
            vk_queue_submit(q, 1, &si, fence);
            vk_wait_for_fences(dev, 1, &fence, 1, u64::MAX);
            vk_reset_fences(dev, 1, &fence);
            samples.push(now_ms() - s0);
        }
        let mut dt = now_ms() - t0;
        let dev_name = CStr::from_ptr(props.device_name.as_ptr())
            .to_string_lossy()
            .into_owned();
        r.record(
            "Vulkan",
            "vk_submit_fence_lat",
            (dt * 1000.0) / n_sub as f64,
            "us/submit",
            samples,
            &dev_name,
        );

        // 5b & 5c. 4 MB H2D / D2H copy bandwidth
        let find_mem = |bits: u32, req: VkFlags| -> u32 {
            for (i, mt) in mp
                .memory_types
                .iter()
                .enumerate()
                .take((mp.memory_type_count as usize).min(32))
            {
                if (bits & (1u32 << i)) != 0 && (mt.property_flags & req) == req {
                    return i as u32;
                }
            }
            0
        };
        let sz: VkDeviceSize = 4 * 1024 * 1024;
        let mut b_host: VkBuffer = 0;
        let mut b_dev: VkBuffer = 0;
        let mut m_host: VkDeviceMemory = 0;
        let mut m_dev: VkDeviceMemory = 0;
        let bci_h = VkBufferCreateInfo {
            s_type: 12,
            p_next: std::ptr::null(),
            flags: 0,
            size: sz,
            usage: 3,
            sharing: 0,
            qfc: 0,
            qfi: std::ptr::null(),
        };
        vk_create_buffer(dev, &bci_h, std::ptr::null(), &mut b_host);
        vk_create_buffer(dev, &bci_h, std::ptr::null(), &mut b_dev);
        let mut mr_h = VkMemoryRequirements::default();
        let mut mr_d = VkMemoryRequirements::default();
        vk_get_buffer_memory_requirements(dev, b_host, &mut mr_h);
        vk_get_buffer_memory_requirements(dev, b_dev, &mut mr_d);
        let mai_h = VkMemoryAllocateInfo {
            s_type: 5,
            p_next: std::ptr::null(),
            allocation_size: mr_h.size,
            memory_type_index: find_mem(mr_h.memory_type_bits, 0x6),
        };
        let mai_d = VkMemoryAllocateInfo {
            s_type: 5,
            p_next: std::ptr::null(),
            allocation_size: mr_d.size,
            memory_type_index: find_mem(mr_d.memory_type_bits, 0x1),
        };
        if vk_allocate_memory(dev, &mai_h, std::ptr::null(), &mut m_host) == 0
            && vk_allocate_memory(dev, &mai_d, std::ptr::null(), &mut m_dev) == 0
        {
            vk_bind_buffer_memory(dev, b_host, m_host, 0);
            vk_bind_buffer_memory(dev, b_dev, m_dev, 0);
            let mut ptr: *mut c_void = std::ptr::null_mut();
            vk_map_memory(dev, m_host, 0, sz, 0, &mut ptr);
            std::ptr::write_bytes(ptr as *mut u8, 0x3C, sz as usize);

            let region = VkBufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: sz,
            };
            // H2D
            vk_reset_command_buffer(cb, 0);
            vk_begin_command_buffer(cb, &bi);
            vk_cmd_copy_buffer(cb, b_host, b_dev, 1, &region);
            vk_end_command_buffer(cb);
            let mut samples: Vec<f64> = Vec::new();
            let n_cp = 60;
            t0 = now_ms();
            for _ in 0..n_cp {
                let s0 = now_ms();
                vk_queue_submit(q, 1, &si, fence);
                vk_wait_for_fences(dev, 1, &fence, 1, u64::MAX);
                vk_reset_fences(dev, 1, &fence);
                samples.push(now_ms() - s0);
            }
            dt = now_ms() - t0;
            r.record(
                "Vulkan",
                "vk_copy_h2d_4MB",
                (n_cp as f64 * 4.0) / (dt / 1000.0),
                "MB/s",
                samples.clone(),
                "",
            );
            samples.clear();

            // D2H
            vk_reset_command_buffer(cb, 0);
            vk_begin_command_buffer(cb, &bi);
            vk_cmd_copy_buffer(cb, b_dev, b_host, 1, &region);
            vk_end_command_buffer(cb);
            samples.clear();
            t0 = now_ms();
            for _ in 0..n_cp {
                let s0 = now_ms();
                vk_queue_submit(q, 1, &si, fence);
                vk_wait_for_fences(dev, 1, &fence, 1, u64::MAX);
                vk_reset_fences(dev, 1, &fence);
                samples.push(now_ms() - s0);
            }
            dt = now_ms() - t0;
            r.record(
                "Vulkan",
                "vk_copy_d2h_4MB",
                (n_cp as f64 * 4.0) / (dt / 1000.0),
                "MB/s",
                samples,
                "",
            );
            vk_unmap_memory(dev, m_host);
        }
        if m_host != 0 {
            vk_free_memory(dev, m_host, std::ptr::null());
        }
        if m_dev != 0 {
            vk_free_memory(dev, m_dev, std::ptr::null());
        }
        if b_host != 0 {
            vk_destroy_buffer(dev, b_host, std::ptr::null());
        }
        if b_dev != 0 {
            vk_destroy_buffer(dev, b_dev, std::ptr::null());
        }
        vk_destroy_fence(dev, fence, std::ptr::null());
        vk_destroy_command_pool(dev, pool, std::ptr::null());
        vk_destroy_device(dev, std::ptr::null());
        vk_destroy_instance(inst, std::ptr::null());
        let _ = FreeLibrary(vk);
    }
}
