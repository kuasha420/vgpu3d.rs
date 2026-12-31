//! Rust port of `src/umd/vkmapleak/vkmapleak.c` — Vulkan mapped-memory leak
//! check: usage vkmapleak [rounds] [MiB per allocation].

use core::ffi::c_void;

use vgpu3d_vk::*;
use vgpu3d_tools::vk::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::{MEM_RESERVE, MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount, Sleep};

unsafe fn reserved_mib() -> f64 {
    let mut mbi: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
    let mut total: usize = 0;
    let mut p: *const u8 = std::ptr::null();
    let sz = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
    loop {
        let r = VirtualQuery(
            if p.is_null() {
                None
            } else {
                Some(p as *const c_void)
            },
            &mut mbi,
            sz,
        );
        if r != sz {
            break;
        }
        if mbi.State.0 == MEM_RESERVE.0 {
            total += mbi.RegionSize;
        }
        let next = mbi.BaseAddress as usize + mbi.RegionSize;
        if next <= p as usize {
            break;
        }
        p = next as *const u8;
    }
    total as f64 / 1048576.0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rounds: u32 = if args.len() > 1 {
        args[1].parse().unwrap_or(400)
    } else {
        400
    };
    let mib: u32 = if args.len() > 2 {
        args[2].parse().unwrap_or(4)
    } else {
        4
    };
    let size: VkDeviceSize = (mib as u64) << 20;

    // SAFETY: Vulkan calls use bindgen ABI structs and valid handles from this function.
    unsafe {
        let lib = match VkLib::load() {
            Some(l) => l,
            None => return,
        };
        let (inst, destroy_inst) = match create_instance(&lib, "vkmapleak", 1, VK_API_VERSION_1_1) {
            Some(x) => x,
            None => {
                println!("[FAIL] vkCreateInstance");
                let _ = CloseHandle(HANDLE(std::ptr::null_mut()));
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
        let map_mem: FnMapMemory = lib.proc(inst, "vkMapMemory").unwrap();
        let unmap_mem: FnUnmapMemory = lib.proc(inst, "vkUnmapMemory").unwrap();

        let mut n: u32 = 1;
        let mut pd: VkPhysicalDevice = std::ptr::null_mut();
        let r = enumerate(inst, &mut n, &mut pd);
        if (r != VkResult_VK_SUCCESS && r != VkResult_VK_INCOMPLETE) || n == 0 {
            println!("[FAIL] vkEnumeratePhysicalDevices");
            std::process::exit(1);
        }
        let mut props: VkPhysicalDeviceProperties = std::mem::zeroed();
        get_props(pd, &mut props);
        let name = std::ffi::CStr::from_ptr(props.deviceName.as_ptr())
            .to_string_lossy()
            .into_owned();
        println!("[INFO] device: {}", name);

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
            std::process::exit(1);
        }
        let mut mp: VkPhysicalDeviceMemoryProperties = std::mem::zeroed();
        get_mem(pd, &mut mp);
        let mut ty: u32 = u32::MAX;
        for i in 0..mp.memoryTypeCount {
            if (mp.memoryTypes[i as usize].propertyFlags
                & VkMemoryPropertyFlagBits_VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT)
                != 0
            {
                ty = i;
                break;
            }
        }
        if ty == u32::MAX {
            println!("[FAIL] no host-visible memory type");
            std::process::exit(1);
        }

        let mut reserved0 = 0.0f64;
        let mut handles0: u32 = 0;
        let mut handles1: u32 = 0;
        let mut bad: u32 = 0;
        let cur = GetCurrentProcess();
        for i in 0..(rounds + 8) {
            if i == 8 {
                reserved0 = reserved_mib();
                let _ = GetProcessHandleCount(cur, &mut handles0);
            }
            let ai = VkMemoryAllocateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                pNext: std::ptr::null(),
                allocationSize: size,
                memoryTypeIndex: ty,
            };
            let mut mem: VkDeviceMemory = std::ptr::null_mut();
            if alloc_mem(dev, &ai, std::ptr::null(), &mut mem) != VkResult_VK_SUCCESS {
                println!("[FAIL] vkAllocateMemory in round {}", i);
                std::process::exit(1);
            }
            let mut p: *mut c_void = std::ptr::null_mut();
            if map_mem(dev, mem, 0, u64::MAX, 0, &mut p) != VkResult_VK_SUCCESS || p.is_null() {
                println!("[FAIL] vkMapMemory in round {}", i);
                std::process::exit(1);
            }
            std::ptr::write_bytes(p as *mut u8, i as u8, size as usize);
            if *((p as *const u8).add(size as usize - 1)) != i as u8 {
                bad += 1;
            }
            unmap_mem(dev, mem);
            free_mem(dev, mem, std::ptr::null());
        }
        Sleep(500);
        let grown = reserved_mib() - reserved0;
        let _ = GetProcessHandleCount(cur, &mut handles1);
        let total = rounds as f64 * (size >> 20) as f64;
        println!(
            "[{}] {} rounds of {} MiB written and read back",
            if bad != 0 { "FAIL" } else { "PASS" },
            rounds,
            size >> 20
        );
        let leak = grown > total / 10.0 && grown > 64.0;
        println!(
            "[{}] reserved address space grew {:.1} MiB over {:.0} MiB of allocations",
            if leak { "FAIL" } else { "PASS" },
            grown,
            total
        );
        let hleak = handles1 > handles0 + rounds / 10;
        println!(
            "[{}] handles {} -> {}",
            if hleak { "FAIL" } else { "PASS" },
            handles0,
            handles1
        );
        destroy_dev(dev, std::ptr::null());
        destroy_inst(inst, std::ptr::null());
        let ok = bad == 0 && !leak && !hleak;
        println!("RESULT: {}", if ok { "all checks passed" } else { "FAIL" });
        if !ok {
            std::process::exit(1);
        }
    }
}
