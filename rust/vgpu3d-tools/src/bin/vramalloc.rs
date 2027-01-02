//! Guest VRAM allocation probe.
//!
//! Prints the DXGI adapter's reported memory, the Venus Vulkan device-local
//! heap, then allocates large device-local memory in chunks up to the target.
//! Keeps all allocations live until the end so the driver must hold the full
//! amount.  usage: vramalloc [target_mib] [chunk_mib] (default 65536, 1024).

use vgpu3d_vk::*;
use vgpu3d_tools::vk::*;
use vgpu3d_tools::util::wide_str;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

fn contains_venus(name: &[core::ffi::c_char; 256]) -> bool {
    let bytes: Vec<u8> = name
        .iter()
        .map(|&c| c as u8)
        .take_while(|&b| b != 0)
        .collect();
    String::from_utf8_lossy(&bytes).contains("Venus")
}

unsafe fn print_dxgi() {
    let mut n = 0u32;
    if let Ok(fac) = CreateDXGIFactory1::<IDXGIFactory1>() {
        loop {
            match fac.EnumAdapters1(n) {
                Ok(ad) => {
                    if let Ok(d) = ad.GetDesc1() {
                        println!(
                            "[INFO] DXGI adapter {}: {} | dedicated={} MiB dedicated_system={} MiB shared_system={} MiB",
                            n,
                            wide_str(&d.Description),
                            d.DedicatedVideoMemory >> 20,
                            d.DedicatedSystemMemory >> 20,
                            d.SharedSystemMemory >> 20
                        );
                    }
                }
                Err(_) => break,
            }
            n += 1;
            if n > 16 {
                break;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let target_mib: u64 = if args.len() > 1 {
        args[1].parse().unwrap_or(65536)
    } else {
        65536
    };
    let chunk_mib: u64 = if args.len() > 2 {
        args[2].parse::<u64>().unwrap_or(1024).max(1)
    } else {
        1024
    };
    let target = target_mib << 20;
    let chunk = chunk_mib << 20;

    // SAFETY: Vulkan calls use bindgen ABI structs and handles owned by this function.
    unsafe {
        print_dxgi();

        let lib = match VkLib::load() {
            Some(l) => l,
            None => {
                println!("[FAIL] vulkan-1.dll not available");
                std::process::exit(1);
            }
        };
        let (inst, destroy_inst) = match create_instance(&lib, "vramalloc", 1, VK_API_VERSION_1_1) {
            Some(x) => x,
            None => {
                println!("[FAIL] vkCreateInstance");
                std::process::exit(1);
            }
        };
        let enumerate: FnEnumeratePhysicalDevices =
            lib.proc(inst, "vkEnumeratePhysicalDevices").unwrap();
        let get_props: FnGetPhysicalDeviceProperties =
            lib.proc(inst, "vkGetPhysicalDeviceProperties").unwrap();
        let get_mem: FnGetPhysicalDeviceMemoryProperties =
            lib.proc(inst, "vkGetPhysicalDeviceMemoryProperties").unwrap();
        let create_dev: FnCreateDevice = lib.proc(inst, "vkCreateDevice").unwrap();
        let destroy_dev: FnDestroyDevice = lib.proc(inst, "vkDestroyDevice").unwrap();
        let alloc_mem: FnAllocateMemory = lib.proc(inst, "vkAllocateMemory").unwrap();
        let free_mem: FnFreeMemory = lib.proc(inst, "vkFreeMemory").unwrap();

        let mut pds: [VkPhysicalDevice; 8] = [std::ptr::null_mut(); 8];
        let mut n: u32 = 8;
        let r = enumerate(inst, &mut n, pds.as_mut_ptr());
        if r != VkResult_VK_SUCCESS || n == 0 {
            println!("[FAIL] vkEnumeratePhysicalDevices -> {}", r);
            destroy_inst(inst, std::ptr::null());
            lib.unload();
            std::process::exit(1);
        }

        let mut venus: Option<VkPhysicalDevice> = None;
        let mut mp: VkPhysicalDeviceMemoryProperties = std::mem::zeroed();
        for &pd in pds.iter().take(n as usize) {
            let mut props: VkPhysicalDeviceProperties = std::mem::zeroed();
            get_props(pd, &mut props);
            if contains_venus(&props.deviceName) {
                venus = Some(pd);
                get_mem(pd, &mut mp);
                let name = std::ffi::CStr::from_ptr(props.deviceName.as_ptr())
                    .to_string_lossy()
                    .into_owned();
                println!(
                    "[INFO] Venus device: {} | deviceType={} | api={}.{}.{}",
                    name,
                    props.deviceType,
                    props.apiVersion >> 22,
                    (props.apiVersion >> 12) & 0x3ff,
                    props.apiVersion & 0xfff
                );
                break;
            }
        }
        let pd = match venus {
            Some(p) => p,
            None => {
                println!("[FAIL] no Venus device found");
                destroy_inst(inst, std::ptr::null());
                lib.unload();
                std::process::exit(1);
            }
        };

        let mut heap_count = 0usize;
        for h in 0..mp.memoryHeapCount as usize {
            let heap = &mp.memoryHeaps[h];
            if heap.size > 0 {
                println!(
                    "[INFO] heap {} size={} MiB flags=0x{:x}",
                    h,
                    heap.size >> 20,
                    heap.flags
                );
                if (heap.flags & VkMemoryHeapFlagBits_VK_MEMORY_HEAP_DEVICE_LOCAL_BIT) != 0 {
                    heap_count += 1;
                }
            }
        }
        if heap_count == 0 {
            println!("[FAIL] no DEVICE_LOCAL heap");
            destroy_inst(inst, std::ptr::null());
            lib.unload();
            std::process::exit(1);
        }

        let prio: f32 = 1.0;
        let qci = VkDeviceQueueCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            queueFamilyIndex: 0,
            queueCount: 1,
            pQueuePriorities: &prio,
        };
        let dci = VkDeviceCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            queueCreateInfoCount: 1,
            pQueueCreateInfos: &qci,
            enabledLayerCount: 0,
            ppEnabledLayerNames: std::ptr::null(),
            enabledExtensionCount: 0,
            ppEnabledExtensionNames: std::ptr::null(),
            pEnabledFeatures: std::ptr::null(),
        };
        let mut dev: VkDevice = std::ptr::null_mut();
        if create_dev(pd, &dci, std::ptr::null(), &mut dev) != VkResult_VK_SUCCESS {
            println!("[FAIL] vkCreateDevice");
            destroy_inst(inst, std::ptr::null());
            lib.unload();
            std::process::exit(1);
        }

        // Pick a device-local memory type whose heap is the largest.
        let mut best_type = u32::MAX;
        let mut best_heap_size: u64 = 0;
        for i in 0..mp.memoryTypeCount as usize {
            let mt = &mp.memoryTypes[i];
            if (mt.propertyFlags & VkMemoryPropertyFlagBits_VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT) == 0 {
                continue;
            }
            let heap_size = mp.memoryHeaps[mt.heapIndex as usize].size;
            if heap_size > best_heap_size {
                best_heap_size = heap_size;
                best_type = i as u32;
            }
        }
        if best_type == u32::MAX {
            println!("[FAIL] no DEVICE_LOCAL memory type");
            destroy_dev(dev, std::ptr::null());
            destroy_inst(inst, std::ptr::null());
            lib.unload();
            std::process::exit(1);
        }
        println!(
            "[INFO] using memory type {} (device-local heap {} MiB), target {} MiB in {} MiB chunks",
            best_type,
            best_heap_size >> 20,
            target_mib,
            chunk_mib
        );

        let mut allocations: Vec<VkDeviceMemory> = Vec::new();
        let mut total: u64 = 0;
        while total < target {
            let want = (target - total).min(chunk);
            let ai = VkMemoryAllocateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                pNext: std::ptr::null(),
                allocationSize: want,
                memoryTypeIndex: best_type,
            };
            let mut mem: VkDeviceMemory = std::ptr::null_mut();
            let r = alloc_mem(dev, &ai, std::ptr::null(), &mut mem);
            if r != VkResult_VK_SUCCESS {
                println!(
                    "[FAIL] vkAllocateMemory at {} MiB (+{} MiB) -> {}",
                    total >> 20,
                    want >> 20,
                    r
                );
                break;
            }
            allocations.push(mem);
            total += want;
            println!("[INFO] allocated {} MiB (total {} MiB)", want >> 20, total >> 20);
        }

        println!(
            "[INFO] allocated_total={} MiB allocations={} target={} MiB",
            total >> 20,
            allocations.len(),
            target_mib
        );
        for mem in allocations {
            free_mem(dev, mem, std::ptr::null());
        }
        // SAFETY: frees and destroys only handles created above.
        destroy_dev(dev, std::ptr::null());
        // SAFETY: instance created above and no handles remain.
        destroy_inst(inst, std::ptr::null());
        // SAFETY: library loaded and unloaded exactly once above.
        lib.unload();

        let ok = total >= target;
        println!("RESULT: {}", if ok { "all checks passed" } else { "FAIL" });
        std::process::exit(if ok { 0 } else { 1 });
    }
}
