//! Rust port of `src/umd/vkcompute/vkcompute.c` — headless Vulkan smoke test:
//! compute shader writes `out[i] = i*3+7`, fence wait + mapped check, repeated
//! submit/wait round trips, then a timeline-semaphore + `vkQueueSubmit2` loop.

use core::ffi::{c_char, c_void};
use std::ptr::null_mut;

use vgpu3d_tools::data::vkcompute_spv::FILL_SPV;
use vgpu3d_tools::util::{qpc, qpf};
use vgpu3d_tools::vk::*;
use vgpu3d_vk::*;
use windows::Win32::Foundation::GetLastError;

const N: u32 = 1 << 20; // 1M uints = 4 MiB
const LOOPS: i32 = 200;
const VK_WHOLE: u64 = u64::MAX;

macro_rules! check_vk {
    ($r:expr, $what:literal) => {
        if $r != VkResult_VK_SUCCESS {
            println!("[FAIL] {} -> VkResult {}", $what, $r);
            std::process::exit(1);
        }
    };
}

#[cfg(target_arch = "x86_64")]
unsafe fn cflush(p: *const c_void, n: usize, enabled: bool) {
    if !enabled {
        return;
    }
    let mut o = 0usize;
    while o < n {
        std::arch::x86_64::_mm_clflush((p as *const u8).add(o));
        o += 64;
    }
    std::arch::x86_64::_mm_mfence();
}

#[cfg(not(target_arch = "x86_64"))]
unsafe fn cflush(_p: *const c_void, _n: usize, _enabled: bool) {}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let use_clflush = args.len() > 1 && args[1] == "--clflush";

    // SAFETY: Vulkan entry points are loaded at runtime and invoked with the
    // bindgen ABI structs; every allocation is used before exit.
    unsafe {
        let lib = match VkLib::load() {
            Some(l) => l,
            None => {
                println!("[FAIL] LoadLibrary(vulkan-1.dll) {}", GetLastError().0);
                std::process::exit(1);
            }
        };

        let create_instance: FnCreateInstance =
            lib.proc(null_mut(), "vkCreateInstance").unwrap();
        let app = VkApplicationInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_APPLICATION_INFO,
            pNext: std::ptr::null(),
            pApplicationName: c"vkcompute".as_ptr() as *const c_char,
            applicationVersion: 1,
            pEngineName: c"none".as_ptr() as *const c_char,
            engineVersion: 1,
            apiVersion: VK_API_VERSION_1_3,
        };
        let mut f13: VkPhysicalDeviceVulkan13Features = std::mem::zeroed();
        f13.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES;
        f13.synchronization2 = 1;
        let mut f12: VkPhysicalDeviceVulkan12Features = std::mem::zeroed();
        f12.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES;
        f12.pNext = &mut f13 as *mut _ as *mut c_void;
        f12.timelineSemaphore = 1;
        let ici = VkInstanceCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            pApplicationInfo: &app,
            enabledLayerCount: 0,
            ppEnabledLayerNames: std::ptr::null(),
            enabledExtensionCount: 0,
            ppEnabledExtensionNames: std::ptr::null(),
        };
        let mut inst: VkInstance = null_mut();
        check_vk!(create_instance(&ici, std::ptr::null(), &mut inst), "vkCreateInstance");
        println!("[PASS] vkCreateInstance");
        let destroy_instance: FnDestroyInstance =
            lib.proc(inst, "vkDestroyInstance").unwrap();

        let enumerate: FnEnumeratePhysicalDevices =
            lib.proc(inst, "vkEnumeratePhysicalDevices").unwrap();
        let get_props: FnGetPhysicalDeviceProperties =
            lib.proc(inst, "vkGetPhysicalDeviceProperties").unwrap();
        let get_qf: FnGetPhysicalDeviceQueueFamilyProperties = lib
            .proc(inst, "vkGetPhysicalDeviceQueueFamilyProperties")
            .unwrap();
        let get_mp: FnGetPhysicalDeviceMemoryProperties = lib
            .proc(inst, "vkGetPhysicalDeviceMemoryProperties")
            .unwrap();
        let create_device: FnCreateDevice = lib.proc(inst, "vkCreateDevice").unwrap();
        let get_dpa: FnGetDeviceProcAddr = lib.proc(inst, "vkGetDeviceProcAddr").unwrap();

        let mut n: u32 = 1;
        let mut pd: VkPhysicalDevice = null_mut();
        let er = enumerate(inst, &mut n, &mut pd);
        if (er != VkResult_VK_SUCCESS && er != VkResult_VK_INCOMPLETE) || n == 0 {
            println!("[FAIL] no physical device ({})", er);
            std::process::exit(1);
        }
        let mut props: VkPhysicalDeviceProperties = std::mem::zeroed();
        get_props(pd, &mut props);
        let dev_name = std::ffi::CStr::from_ptr(props.deviceName.as_ptr())
            .to_string_lossy()
            .into_owned();
        println!(
            "[PASS] device: {} (api {}.{}.{})",
            dev_name,
            vk_major(props.apiVersion),
            vk_minor(props.apiVersion),
            vk_patch(props.apiVersion)
        );

        let mut qn: u32 = 0;
        get_qf(pd, &mut qn, null_mut());
        let mut qf: [VkQueueFamilyProperties; 16] = std::mem::zeroed();
        if qn > 16 {
            qn = 16;
        }
        get_qf(pd, &mut qn, qf.as_mut_ptr());
        let mut qfi = u32::MAX;
        for (i, fam) in qf.iter().enumerate().take(qn as usize) {
            if fam.queueFlags & VkQueueFlagBits_VK_QUEUE_COMPUTE_BIT != 0 {
                qfi = i as u32;
                break;
            }
        }
        if qfi == u32::MAX {
            println!("[FAIL] no compute queue");
            std::process::exit(1);
        }

        let prio = 1.0f32;
        let qci = VkDeviceQueueCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            queueFamilyIndex: qfi,
            queueCount: 1,
            pQueuePriorities: &prio,
        };
        let dci = VkDeviceCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
            pNext: &f12 as *const _ as *const c_void,
            flags: 0,
            queueCreateInfoCount: 1,
            pQueueCreateInfos: &qci,
            enabledLayerCount: 0,
            ppEnabledLayerNames: std::ptr::null(),
            enabledExtensionCount: 0,
            ppEnabledExtensionNames: std::ptr::null(),
            pEnabledFeatures: std::ptr::null(),
        };
        let mut dev: VkDevice = null_mut();
        check_vk!(
            create_device(pd, &dci, std::ptr::null(), &mut dev),
            "vkCreateDevice"
        );
        println!("[PASS] vkCreateDevice (queue family {})", qfi);

        let get_queue: FnGetDeviceQueue =
            device_proc(get_dpa, dev, "vkGetDeviceQueue").unwrap();
        let create_buffer: FnCreateBuffer =
            device_proc(get_dpa, dev, "vkCreateBuffer").unwrap();
        let get_buf_req: FnGetBufferMemoryRequirements =
            device_proc(get_dpa, dev, "vkGetBufferMemoryRequirements").unwrap();
        let alloc_mem: FnAllocateMemory =
            device_proc(get_dpa, dev, "vkAllocateMemory").unwrap();
        let bind_buf: FnBindBufferMemory =
            device_proc(get_dpa, dev, "vkBindBufferMemory").unwrap();
        let map_mem: FnMapMemory = device_proc(get_dpa, dev, "vkMapMemory").unwrap();
        let create_sm: FnCreateShaderModule =
            device_proc(get_dpa, dev, "vkCreateShaderModule").unwrap();
        let create_dsl: FnCreateDescriptorSetLayout =
            device_proc(get_dpa, dev, "vkCreateDescriptorSetLayout").unwrap();
        let create_pl: FnCreatePipelineLayout =
            device_proc(get_dpa, dev, "vkCreatePipelineLayout").unwrap();
        let create_cp: FnCreateComputePipelines =
            device_proc(get_dpa, dev, "vkCreateComputePipelines").unwrap();
        let create_dp: FnCreateDescriptorPool =
            device_proc(get_dpa, dev, "vkCreateDescriptorPool").unwrap();
        let alloc_ds: FnAllocateDescriptorSets =
            device_proc(get_dpa, dev, "vkAllocateDescriptorSets").unwrap();
        let update_ds: FnUpdateDescriptorSets =
            device_proc(get_dpa, dev, "vkUpdateDescriptorSets").unwrap();
        let create_cp_pool: FnCreateCommandPool =
            device_proc(get_dpa, dev, "vkCreateCommandPool").unwrap();
        let alloc_cb: FnAllocateCommandBuffers =
            device_proc(get_dpa, dev, "vkAllocateCommandBuffers").unwrap();
        let begin_cb: FnBeginCommandBuffer =
            device_proc(get_dpa, dev, "vkBeginCommandBuffer").unwrap();
        let bind_pipeline: FnCmdBindPipeline =
            device_proc(get_dpa, dev, "vkCmdBindPipeline").unwrap();
        let bind_ds: FnCmdBindDescriptorSets =
            device_proc(get_dpa, dev, "vkCmdBindDescriptorSets").unwrap();
        let push_consts: FnCmdPushConstants =
            device_proc(get_dpa, dev, "vkCmdPushConstants").unwrap();
        let dispatch: FnCmdDispatch = device_proc(get_dpa, dev, "vkCmdDispatch").unwrap();
        let pipeline_barrier: FnCmdPipelineBarrier =
            device_proc(get_dpa, dev, "vkCmdPipelineBarrier").unwrap();
        let end_cb: FnEndCommandBuffer =
            device_proc(get_dpa, dev, "vkEndCommandBuffer").unwrap();
        let create_fence: FnCreateFence =
            device_proc(get_dpa, dev, "vkCreateFence").unwrap();
        let queue_submit: FnQueueSubmit =
            device_proc(get_dpa, dev, "vkQueueSubmit").unwrap();
        let wait_fences: FnWaitForFences =
            device_proc(get_dpa, dev, "vkWaitForFences").unwrap();
        let reset_fences: FnResetFences =
            device_proc(get_dpa, dev, "vkResetFences").unwrap();
        let device_wait_idle: FnDeviceWaitIdle =
            device_proc(get_dpa, dev, "vkDeviceWaitIdle").unwrap();
        let destroy_device: FnDestroyDevice =
            device_proc(get_dpa, dev, "vkDestroyDevice").unwrap();

        let mut q: VkQueue = null_mut();
        get_queue(dev, qfi, 0, &mut q);

        let bci = VkBufferCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            size: N as u64 * 4,
            usage: VkBufferUsageFlagBits_VK_BUFFER_USAGE_STORAGE_BUFFER_BIT,
            sharingMode: VkSharingMode_VK_SHARING_MODE_EXCLUSIVE,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: std::ptr::null(),
        };
        let mut buf: VkBuffer = null_mut();
        check_vk!(create_buffer(dev, &bci, std::ptr::null(), &mut buf), "vkCreateBuffer");
        let mut mr: VkMemoryRequirements = std::mem::zeroed();
        get_buf_req(dev, buf, &mut mr);
        let mut mp: VkPhysicalDeviceMemoryProperties = std::mem::zeroed();
        get_mp(pd, &mut mp);
        let mut mti = u32::MAX;
        const WANT: u32 = VkMemoryPropertyFlagBits_VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT
            | VkMemoryPropertyFlagBits_VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
        for (i, mt) in mp
            .memoryTypes
            .iter()
            .enumerate()
            .take(mp.memoryTypeCount as usize)
        {
            if (mr.memoryTypeBits & (1u32 << i)) != 0 && (mt.propertyFlags & WANT) == WANT {
                mti = i as u32;
                break;
            }
        }
        if mti == u32::MAX {
            println!("[FAIL] no host visible coherent memory type");
            std::process::exit(1);
        }
        let mai = VkMemoryAllocateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
            pNext: std::ptr::null(),
            allocationSize: mr.size,
            memoryTypeIndex: mti,
        };
        let mut mem: VkDeviceMemory = null_mut();
        check_vk!(
            alloc_mem(dev, &mai, std::ptr::null(), &mut mem),
            "vkAllocateMemory (host visible)"
        );
        check_vk!(bind_buf(dev, buf, mem, 0), "vkBindBufferMemory");
        let mut ptr: *mut u32 = null_mut();
        check_vk!(
            map_mem(
                dev,
                mem,
                0,
                VK_WHOLE,
                0,
                &mut ptr as *mut _ as *mut *mut c_void
            ),
            "vkMapMemory"
        );
        std::ptr::write_bytes(ptr, 0xCD, N as usize);
        cflush(ptr as *const c_void, N as usize * 4, use_clflush);
        println!(
            "[PASS] host visible buffer {} KiB mapped at {:016x} (type {}, flags 0x{:x}, heap {})",
            mr.size / 1024,
            ptr as usize,
            mti,
            mp.memoryTypes[mti as usize].propertyFlags,
            mp.memoryTypes[mti as usize].heapIndex
        );
        for (i, mt) in mp
            .memoryTypes
            .iter()
            .enumerate()
            .take(mp.memoryTypeCount as usize)
        {
            println!(
                "       memory type {}: flags 0x{:x} heap {}",
                i, mt.propertyFlags, mt.heapIndex
            );
        }

        let smci = VkShaderModuleCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            codeSize: FILL_SPV.len() * 4,
            pCode: FILL_SPV.as_ptr(),
        };
        let mut sm: VkShaderModule = null_mut();
        check_vk!(create_sm(dev, &smci, std::ptr::null(), &mut sm), "vkCreateShaderModule");
        let b = VkDescriptorSetLayoutBinding {
            binding: 0,
            descriptorType: VkDescriptorType_VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
            descriptorCount: 1,
            stageFlags: VkShaderStageFlagBits_VK_SHADER_STAGE_COMPUTE_BIT,
            pImmutableSamplers: std::ptr::null(),
        };
        let dslci = VkDescriptorSetLayoutCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            bindingCount: 1,
            pBindings: &b,
        };
        let mut dsl: VkDescriptorSetLayout = null_mut();
        check_vk!(
            create_dsl(dev, &dslci, std::ptr::null(), &mut dsl),
            "vkCreateDescriptorSetLayout"
        );
        let pcr = VkPushConstantRange {
            stageFlags: VkShaderStageFlagBits_VK_SHADER_STAGE_COMPUTE_BIT,
            offset: 0,
            size: 4,
        };
        let plci = VkPipelineLayoutCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            setLayoutCount: 1,
            pSetLayouts: &dsl,
            pushConstantRangeCount: 1,
            pPushConstantRanges: &pcr,
        };
        let mut pl: VkPipelineLayout = null_mut();
        check_vk!(
            create_pl(dev, &plci, std::ptr::null(), &mut pl),
            "vkCreatePipelineLayout"
        );
        let cpci = VkComputePipelineCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            stage: VkPipelineShaderStageCreateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                pNext: std::ptr::null(),
                flags: 0,
                stage: VkShaderStageFlagBits_VK_SHADER_STAGE_COMPUTE_BIT,
                module: sm,
                pName: c"main".as_ptr() as *const c_char,
                pSpecializationInfo: std::ptr::null(),
            },
            layout: pl,
            basePipelineHandle: null_mut(),
            basePipelineIndex: 0,
        };
        let mut pipe: VkPipeline = null_mut();
        check_vk!(
            create_cp(dev, null_mut(), 1, &cpci, std::ptr::null(), &mut pipe),
            "vkCreateComputePipelines"
        );
        println!("[PASS] compute pipeline created (shader compiled on the host)");

        let ps = VkDescriptorPoolSize {
            type_: VkDescriptorType_VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
            descriptorCount: 1,
        };
        let dpci = VkDescriptorPoolCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            maxSets: 1,
            poolSizeCount: 1,
            pPoolSizes: &ps,
        };
        let mut dp: VkDescriptorPool = null_mut();
        check_vk!(create_dp(dev, &dpci, std::ptr::null(), &mut dp), "vkCreateDescriptorPool");
        let dsai = VkDescriptorSetAllocateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,
            pNext: std::ptr::null(),
            descriptorPool: dp,
            descriptorSetCount: 1,
            pSetLayouts: &dsl,
        };
        let mut ds: VkDescriptorSet = null_mut();
        check_vk!(alloc_ds(dev, &dsai, &mut ds), "vkAllocateDescriptorSets");
        let dbi = VkDescriptorBufferInfo {
            buffer: buf,
            offset: 0,
            range: VK_WHOLE,
        };
        let w = VkWriteDescriptorSet {
            sType: VkStructureType_VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
            pNext: std::ptr::null(),
            dstSet: ds,
            dstBinding: 0,
            dstArrayElement: 0,
            descriptorCount: 1,
            descriptorType: VkDescriptorType_VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
            pImageInfo: std::ptr::null(),
            pBufferInfo: &dbi,
            pTexelBufferView: std::ptr::null(),
        };
        update_ds(dev, 1, &w, 0, std::ptr::null());

        let cpi = VkCommandPoolCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            queueFamilyIndex: qfi,
        };
        let mut cp: VkCommandPool = null_mut();
        check_vk!(create_cp_pool(dev, &cpi, std::ptr::null(), &mut cp), "vkCreateCommandPool");
        let cbai = VkCommandBufferAllocateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
            pNext: std::ptr::null(),
            commandPool: cp,
            level: VkCommandBufferLevel_VK_COMMAND_BUFFER_LEVEL_PRIMARY,
            commandBufferCount: 1,
        };
        let mut cb: VkCommandBuffer = null_mut();
        check_vk!(alloc_cb(dev, &cbai, &mut cb), "vkAllocateCommandBuffers");
        let cbbi = VkCommandBufferBeginInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            pInheritanceInfo: std::ptr::null(),
        };
        check_vk!(begin_cb(cb, &cbbi), "vkBeginCommandBuffer");
        bind_pipeline(
            cb,
            VkPipelineBindPoint_VK_PIPELINE_BIND_POINT_COMPUTE,
            pipe,
        );
        bind_ds(
            cb,
            VkPipelineBindPoint_VK_PIPELINE_BIND_POINT_COMPUTE,
            pl,
            0,
            1,
            &ds,
            0,
            std::ptr::null(),
        );
        let count = N;
        push_consts(
            cb,
            pl,
            VkShaderStageFlagBits_VK_SHADER_STAGE_COMPUTE_BIT,
            0,
            4,
            &count as *const _ as *const c_void,
        );
        dispatch(cb, N / 64, 1, 1);
        let mb = VkMemoryBarrier {
            sType: VkStructureType_VK_STRUCTURE_TYPE_MEMORY_BARRIER,
            pNext: std::ptr::null(),
            srcAccessMask: VkAccessFlagBits_VK_ACCESS_SHADER_WRITE_BIT,
            dstAccessMask: VkAccessFlagBits_VK_ACCESS_HOST_READ_BIT,
        };
        pipeline_barrier(
            cb,
            VkPipelineStageFlagBits_VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,
            VkPipelineStageFlagBits_VK_PIPELINE_STAGE_HOST_BIT,
            0,
            1,
            &mb,
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
        );
        check_vk!(end_cb(cb), "vkEndCommandBuffer");

        let fci = VkFenceCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
        };
        let mut fence: VkFence = null_mut();
        check_vk!(create_fence(dev, &fci, std::ptr::null(), &mut fence), "vkCreateFence");
        let si = VkSubmitInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_SUBMIT_INFO,
            pNext: std::ptr::null(),
            waitSemaphoreCount: 0,
            pWaitSemaphores: std::ptr::null(),
            pWaitDstStageMask: std::ptr::null(),
            commandBufferCount: 1,
            pCommandBuffers: &cb,
            signalSemaphoreCount: 0,
            pSignalSemaphores: std::ptr::null(),
        };

        let mut fails = 0i32;
        let t0 = qpc();
        let f = qpf();
        check_vk!(queue_submit(q, 1, &si, fence), "vkQueueSubmit");
        check_vk!(
            wait_fences(dev, 1, &fence, 1, 5_000_000_000),
            "vkWaitForFences"
        );
        let t1 = qpc();
        println!(
            "[PASS] dispatch + fence wait: {:.2} ms",
            (t1 - t0) as f64 * 1000.0 / f as f64
        );

        cflush(ptr as *const c_void, N as usize * 4, use_clflush);
        let mut bad: u32 = 0;
        let mut first_bad: u32 = 0;
        for i in 0..N {
            let v = *ptr.add(i as usize);
            if v != i * 3 + 7 {
                if bad == 0 {
                    first_bad = i;
                }
                bad += 1;
            }
        }
        if bad != 0 {
            println!(
                "[FAIL] {} of {} values wrong (first at {}: 0x{:08x})",
                bad,
                N,
                first_bad,
                *ptr.add(first_bad as usize)
            );
            fails += 1;
        } else {
            println!("[PASS] all {} GPU results correct", N);
        }

        // repeated submit/wait to exercise fences and the timeline emulation
        std::ptr::write_bytes(ptr, 0, N as usize);
        let t0 = qpc();
        for _ in 0..LOOPS {
            check_vk!(reset_fences(dev, 1, &fence), "vkResetFences");
            check_vk!(queue_submit(q, 1, &si, fence), "vkQueueSubmit (loop)");
            check_vk!(
                wait_fences(dev, 1, &fence, 1, 5_000_000_000),
                "vkWaitForFences (loop)"
            );
        }
        let t1 = qpc();
        let ms = (t1 - t0) as f64 * 1000.0 / f as f64;
        let ok = *ptr.add((N - 1) as usize) == (N - 1) * 3 + 7
            && *ptr.add(12345) == 12345 * 3 + 7;
        println!(
            "[{}] {} submit+wait round trips: {:.1} ms total, {:.3} ms each",
            if ok { "PASS" } else { "FAIL" },
            LOOPS,
            ms,
            ms / LOOPS as f64
        );
        if !ok {
            fails += 1;
        }

        // DXVK pattern: vkQueueSubmit2 signalling a timeline semaphore + fence
        {
            let create_semaphore: FnCreateSemaphore =
                device_proc(get_dpa, dev, "vkCreateSemaphore").unwrap();
            let queue_submit2: FnQueueSubmit2 =
                device_proc(get_dpa, dev, "vkQueueSubmit2").unwrap();
            let wait_semaphores: FnWaitSemaphores =
                device_proc(get_dpa, dev, "vkWaitSemaphores").unwrap();
            let get_counter: FnGetSemaphoreCounterValue =
                device_proc(get_dpa, dev, "vkGetSemaphoreCounterValue").unwrap();
            let stci = VkSemaphoreTypeCreateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_SEMAPHORE_TYPE_CREATE_INFO,
                pNext: std::ptr::null(),
                semaphoreType: VkSemaphoreType_VK_SEMAPHORE_TYPE_TIMELINE,
                initialValue: 0,
            };
            let sci = VkSemaphoreCreateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
                pNext: &stci as *const _ as *const c_void,
                flags: 0,
            };
            let mut tl: VkSemaphore = null_mut();
            check_vk!(
                create_semaphore(dev, &sci, std::ptr::null(), &mut tl),
                "vkCreateSemaphore (timeline)"
            );
            let mut ok2 = true;
            let mut v: u64 = 1;
            while v <= 100 && ok2 {
                let cbsi = VkCommandBufferSubmitInfo {
                    sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_BUFFER_SUBMIT_INFO,
                    pNext: std::ptr::null(),
                    commandBuffer: cb,
                    deviceMask: 0,
                };
                let ssi = VkSemaphoreSubmitInfo {
                    sType: VkStructureType_VK_STRUCTURE_TYPE_SEMAPHORE_SUBMIT_INFO,
                    pNext: std::ptr::null(),
                    semaphore: tl,
                    value: v,
                    stageMask: VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT,
                    deviceIndex: 0,
                };
                let wsi = VkSemaphoreSubmitInfo {
                    sType: VkStructureType_VK_STRUCTURE_TYPE_SEMAPHORE_SUBMIT_INFO,
                    pNext: std::ptr::null(),
                    semaphore: tl,
                    value: v - 1,
                    stageMask: VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT,
                    deviceIndex: 0,
                };
                let si2 = VkSubmitInfo2 {
                    sType: VkStructureType_VK_STRUCTURE_TYPE_SUBMIT_INFO_2,
                    pNext: std::ptr::null(),
                    flags: 0,
                    waitSemaphoreInfoCount: if v > 1 { 1 } else { 0 },
                    pWaitSemaphoreInfos: &wsi,
                    commandBufferInfoCount: 1,
                    pCommandBufferInfos: &cbsi,
                    signalSemaphoreInfoCount: 1,
                    pSignalSemaphoreInfos: &ssi,
                };
                check_vk!(reset_fences(dev, 1, &fence), "vkResetFences (submit2)");
                check_vk!(
                    queue_submit2(q, 1, &si2, if !v.is_multiple_of(3) { fence } else { null_mut() }),
                    "vkQueueSubmit2 (timeline + fence)"
                );
                let swi = VkSemaphoreWaitInfo {
                    sType: VkStructureType_VK_STRUCTURE_TYPE_SEMAPHORE_WAIT_INFO,
                    pNext: std::ptr::null(),
                    flags: 0,
                    semaphoreCount: 1,
                    pSemaphores: &tl,
                    pValues: &v,
                };
                check_vk!(wait_semaphores(dev, &swi, 5_000_000_000), "vkWaitSemaphores");
                let mut cur: u64 = 0;
                check_vk!(
                    get_counter(dev, tl, &mut cur),
                    "vkGetSemaphoreCounterValue"
                );
                if cur < v {
                    ok2 = false;
                }
                v += 1;
            }
            println!(
                "[{}] 100 x vkQueueSubmit2 with timeline semaphore (+fence)",
                if ok2 { "PASS" } else { "FAIL" }
            );
            if !ok2 {
                fails += 1;
            }
        }

        check_vk!(device_wait_idle(dev), "vkDeviceWaitIdle");
        destroy_device(dev, std::ptr::null());
        destroy_instance(inst, std::ptr::null());
        println!(
            "RESULT: {}",
            if fails != 0 {
                "FAILED"
            } else {
                "all checks passed"
            }
        );
        std::process::exit(if fails != 0 { 1 } else { 0 });
    }
}
