//! Rust port of `src/umd/vgpuvram/vgpuvram.c` — print the host GPU's local
//! memory (largest DEVICE_LOCAL heap of the Venus Vulkan device) and the host
//! memory coherency mapping.

use core::ffi::{c_char, c_void};

use vgpu3d_vk::*;
use vgpu3d_tools::vk::*;
use windows::core::PCSTR;
use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::Environment::GetEnvironmentVariableA;

fn contains_venus(name: &[c_char; 256]) -> bool {
    let bytes: Vec<u8> = name
        .iter()
        .map(|&c| c as u8)
        .take_while(|&b| b != 0)
        .collect();
    String::from_utf8_lossy(&bytes).contains("Venus")
}

fn main() {
    // SAFETY: loads vulkan-1.dll and calls the Vulkan commands with ABI structs.
    unsafe {
        let lib = match VkLib::load() {
            Some(l) => l,
            None => return,
        };
        let (inst, destroy_inst) = match create_instance(&lib, "vgpuvram", 1, VK_API_VERSION_1_1) {
            Some(x) => x,
            None => return,
        };
        let enumerate: FnEnumeratePhysicalDevices =
            lib.proc(inst, "vkEnumeratePhysicalDevices").unwrap();
        let get_props: FnGetPhysicalDeviceProperties =
            lib.proc(inst, "vkGetPhysicalDeviceProperties").unwrap();
        let get_mem: FnGetPhysicalDeviceMemoryProperties =
            lib.proc(inst, "vkGetPhysicalDeviceMemoryProperties").unwrap();
        let create_dev: FnCreateDevice = lib.proc(inst, "vkCreateDevice").unwrap();
        let destroy_dev: FnDestroyDevice = lib.proc(inst, "vkDestroyDevice").unwrap();

        let mut pds: [VkPhysicalDevice; 8] = [std::ptr::null_mut(); 8];
        let mut n: u32 = 8;
        let r = enumerate(inst, &mut n, pds.as_mut_ptr());
        if r != VkResult_VK_SUCCESS {
            destroy_inst(inst, std::ptr::null());
            lib.unload();
            std::process::exit(1);
        }
        let mut best: u64 = 0;
        let mut vendor: u32 = 0;
        let mut venus: VkPhysicalDevice = std::ptr::null_mut();
        for &dev in pds.iter().take(n as usize) {
            let mut props: VkPhysicalDeviceProperties = std::mem::zeroed();
            get_props(dev, &mut props);
            if !contains_venus(&props.deviceName) {
                continue;
            }
            vendor = props.vendorID;
            venus = dev;
            let mut mp: VkPhysicalDeviceMemoryProperties = std::mem::zeroed();
            get_mem(dev, &mut mp);
            for &heap in mp.memoryHeaps.iter().take(mp.memoryHeapCount as usize) {
                if (heap.flags & VkMemoryHeapFlagBits_VK_MEMORY_HEAP_DEVICE_LOCAL_BIT) != 0
                    && heap.size > best
                {
                    best = heap.size;
                }
            }
        }
        let mut memory = "coherent".to_string();
        if !venus.is_null() {
            let prio: f32 = 1.0;
            let qi = VkDeviceQueueCreateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
                pNext: std::ptr::null(),
                flags: 0,
                queueFamilyIndex: 0,
                queueCount: 1,
                pQueuePriorities: &prio,
            };
            let di = VkDeviceCreateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
                pNext: std::ptr::null(),
                flags: 0,
                queueCreateInfoCount: 1,
                pQueueCreateInfos: &qi,
                enabledLayerCount: 0,
                ppEnabledLayerNames: std::ptr::null(),
                enabledExtensionCount: 0,
                ppEnabledExtensionNames: std::ptr::null(),
                pEnabledFeatures: std::ptr::null(),
            };
            let mut dev: VkDevice = std::ptr::null_mut();
            if create_dev(venus, &di, std::ptr::null(), &mut dev) == VkResult_VK_SUCCESS {
                let mut buf = [0u8; 32];
                buf[..9].copy_from_slice(b"coherent\0");
                let len = GetEnvironmentVariableA(
                    PCSTR::from_raw(c"VGPU_HOST_MEMORY".as_ptr() as *const u8),
                    Some(&mut buf),
                );
                if len > 0 && (len as usize) < buf.len() {
                    let s = std::ffi::CStr::from_ptr(buf.as_ptr() as *const c_char);
                    memory = s.to_string_lossy().into_owned();
                }
                destroy_dev(dev, std::ptr::null());
            } else {
                memory = "unknown".to_string();
            }
        }
        destroy_inst(inst, std::ptr::null());
        let _ = FreeLibrary(lib.module);
        if best == 0 {
            std::process::exit(1);
        }
        println!("{}", best >> 20);
        println!("host vendor=0x{:04x} memory={}", vendor, memory);
        let _: *mut c_void = std::ptr::null_mut();
    }
}
