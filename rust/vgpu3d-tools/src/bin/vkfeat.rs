//! Rust port of `src/umd/vkfeat/vkfeat.c` — find advertised-but-unusable Vulkan
//! features.

use core::ffi::{c_char, c_void};

use vgpu3d_vk::*;
use vgpu3d_tools::vk::*;

#[repr(C)]
struct Feats {
    f2: VkPhysicalDeviceFeatures2,
    v11: VkPhysicalDeviceVulkan11Features,
    v12: VkPhysicalDeviceVulkan12Features,
    v13: VkPhysicalDeviceVulkan13Features,
    v14: VkPhysicalDeviceVulkan14Features,
}

unsafe fn chain(f: *mut Feats, api: u32) {
    std::ptr::write_bytes(f as *mut u8, 0, std::mem::size_of::<Feats>());
    let ff = &mut *f;
    ff.f2.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2;
    ff.v11.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_FEATURES;
    ff.v12.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES;
    ff.v13.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES;
    ff.v14.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_4_FEATURES;
    ff.f2.pNext = &mut ff.v11 as *mut _ as *mut c_void;
    ff.v11.pNext = &mut ff.v12 as *mut _ as *mut c_void;
    ff.v12.pNext = if api >= VK_API_VERSION_1_3 {
        &mut ff.v13 as *mut _ as *mut c_void
    } else {
        std::ptr::null_mut()
    };
    ff.v13.pNext = if api >= VK_API_VERSION_1_4 {
        &mut ff.v14 as *mut _ as *mut c_void
    } else {
        std::ptr::null_mut()
    };
}

struct Range {
    name: &'static str,
    /// Byte offset of the first VkBool32 inside Feats.
    off: usize,
    count: usize,
}

fn ranges(api: u32) -> Vec<Range> {
    let mut r = Vec::new();
    r.push(Range {
        name: "1.0",
        off: std::mem::offset_of!(Feats, f2)
            + std::mem::offset_of!(VkPhysicalDeviceFeatures2, features),
        count: std::mem::size_of::<VkPhysicalDeviceFeatures>() / 4,
    });
    r.push(Range {
        name: "1.1",
        off: std::mem::offset_of!(Feats, v11)
            + std::mem::offset_of!(VkPhysicalDeviceVulkan11Features, storageBuffer16BitAccess),
        count: (std::mem::size_of::<VkPhysicalDeviceVulkan11Features>()
            - std::mem::offset_of!(
                VkPhysicalDeviceVulkan11Features,
                storageBuffer16BitAccess
            )) / 4,
    });
    r.push(Range {
        name: "1.2",
        off: std::mem::offset_of!(Feats, v12)
            + std::mem::offset_of!(VkPhysicalDeviceVulkan12Features, samplerMirrorClampToEdge),
        count: (std::mem::size_of::<VkPhysicalDeviceVulkan12Features>()
            - std::mem::offset_of!(
                VkPhysicalDeviceVulkan12Features,
                samplerMirrorClampToEdge
            )) / 4,
    });
    if api >= VK_API_VERSION_1_3 {
        r.push(Range {
            name: "1.3",
            off: std::mem::offset_of!(Feats, v13)
                + std::mem::offset_of!(VkPhysicalDeviceVulkan13Features, robustImageAccess),
            count: (std::mem::size_of::<VkPhysicalDeviceVulkan13Features>()
                - std::mem::offset_of!(VkPhysicalDeviceVulkan13Features, robustImageAccess))
                / 4,
        });
    }
    if api >= VK_API_VERSION_1_4 {
        r.push(Range {
            name: "1.4",
            off: std::mem::offset_of!(Feats, v14)
                + std::mem::offset_of!(VkPhysicalDeviceVulkan14Features, globalPriorityQuery),
            count: (std::mem::size_of::<VkPhysicalDeviceVulkan14Features>()
                - std::mem::offset_of!(VkPhysicalDeviceVulkan14Features, globalPriorityQuery))
                / 4,
        });
    }
    r
}

unsafe fn bool_at(f: *const Feats, off: usize) -> u32 {
    std::ptr::read_unaligned((f as *const u8).add(off) as *const u32)
}

unsafe fn set_bool_at(f: *mut Feats, off: usize) {
    std::ptr::write_unaligned((f as *mut u8).add(off) as *mut u32, 1);
}

unsafe fn try_create(lib: &VkLib, inst: VkInstance, pd: VkPhysicalDevice, f: *mut Feats) -> i32 {
    let cd: FnCreateDevice = lib.proc(inst, "vkCreateDevice").unwrap();
    let dd: FnDestroyDevice = lib.proc(inst, "vkDestroyDevice").unwrap();
    let prio: f32 = 1.0;
    let q = VkDeviceQueueCreateInfo {
        sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
        pNext: std::ptr::null(),
        flags: 0,
        queueFamilyIndex: 0,
        queueCount: 1,
        pQueuePriorities: &prio,
    };
    let ci = VkDeviceCreateInfo {
        sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
        pNext: &(*f).f2 as *const _ as *const c_void,
        flags: 0,
        queueCreateInfoCount: 1,
        pQueueCreateInfos: &q,
        enabledLayerCount: 0,
        ppEnabledLayerNames: std::ptr::null(),
        enabledExtensionCount: 0,
        ppEnabledExtensionNames: std::ptr::null(),
        pEnabledFeatures: std::ptr::null(),
    };
    let mut dev: VkDevice = std::ptr::null_mut();
    let r = cd(pd, &ci, std::ptr::null(), &mut dev);
    if r == VkResult_VK_SUCCESS {
        dd(dev, std::ptr::null());
    }
    r
}

fn main() {
    // SAFETY: Vulkan calls use bindgen ABI structs and resolved entry points.
    unsafe {
        let lib = match VkLib::load() {
            Some(l) => l,
            None => {
                println!("[FAIL] vulkan-1.dll 0");
                std::process::exit(1);
            }
        };
        let (inst, destroy_inst) = match create_instance(&lib, "vkfeat", 1, VK_API_VERSION_1_4) {
            Some(x) => x,
            None => {
                println!("[FAIL] instance");
                std::process::exit(1);
            }
        };
        let enumerate: FnEnumeratePhysicalDevices =
            lib.proc(inst, "vkEnumeratePhysicalDevices").unwrap();
        let get_props: FnGetPhysicalDeviceProperties =
            lib.proc(inst, "vkGetPhysicalDeviceProperties").unwrap();
        let get_f2: FnGetPhysicalDeviceFeatures2 =
            lib.proc(inst, "vkGetPhysicalDeviceFeatures2").unwrap();
        let mut n: u32 = 1;
        let mut pd: VkPhysicalDevice = std::ptr::null_mut();
        enumerate(inst, &mut n, &mut pd);
        let mut props: VkPhysicalDeviceProperties = std::mem::zeroed();
        get_props(pd, &mut props);
        let api = props.apiVersion;
        let name = std::ffi::CStr::from_ptr(props.deviceName.as_ptr())
            .to_string_lossy()
            .into_owned();
        println!(
            "device: {}, Vulkan {}.{}",
            name,
            vk_major(api),
            vk_minor(api)
        );

        let mut all: Feats = std::mem::zeroed();
        chain(&mut all, api);
        get_f2(pd, &mut all.f2);
        let r = try_create(&lib, inst, pd, &mut all);
        println!("all advertised features: {}", r);
        if r == VkResult_VK_SUCCESS {
            println!("RESULT: every advertised feature can be enabled");
            destroy_inst(inst, std::ptr::null());
            lib.unload();
            return;
        }
        let ra = ranges(api);
        let mut bad = 0usize;
        for (i, ri) in ra.iter().enumerate() {
            for j in 0..ri.count {
                let off = ri.off + j * 4;
                if bool_at(&all, off) == 0 {
                    continue;
                }
                let mut one: Feats = std::mem::zeroed();
                chain(&mut one, api);
                let ro = ranges(api);
                let off_o = ro[i].off + j * 4;
                set_bool_at(&mut one, off_o);
                let rr = try_create(&lib, inst, pd, &mut one);
                if rr != VkResult_VK_SUCCESS {
                    println!(
                        "[BAD] Vulkan {} feature #{} advertised but vkCreateDevice -> {}",
                        ri.name, j, rr
                    );
                    bad += 1;
                }
            }
        }
        println!("RESULT: {} advertised feature(s) cannot be enabled", bad);
        destroy_inst(inst, std::ptr::null());
        lib.unload();
        if bad != 0 {
            std::process::exit(2);
        }
        let _: *const c_char = std::ptr::null();
    }
}
