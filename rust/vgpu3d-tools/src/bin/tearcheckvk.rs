//! Rust port of `src/umd/tearcheck/tearcheckvk.c` — tear detector using raw
//! Vulkan WSI (VK_KHR_win32_surface + VK_KHR_swapchain): alternating red/blue
//! clears plus optional GPU load clears, capture worker counts mixed frames.
//! Usage: tearcheckvk [seconds [load_clears [present_mode [recreate_every]]]]

use std::ptr::null;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    SetForegroundWindow, SetProcessDPIAware, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

use vgpu3d_tools::tear::{spawn_capture_thread, TearCounters};
use vgpu3d_tools::util::{atoi, make_window_ansi, pump_msgs_any, tick_count64};
use vgpu3d_tools::vk::*;
use vgpu3d_vk::*;

unsafe fn barrier(
    cb: VkCommandBuffer,
    img: VkImage,
    from: VkImageLayout,
    to: VkImageLayout,
    pfn: FnCmdPipelineBarrier,
) {
    let b = VkImageMemoryBarrier {
        sType: VkStructureType_VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
        pNext: null(),
        srcAccessMask: VkAccessFlagBits_VK_ACCESS_TRANSFER_WRITE_BIT
            | VkAccessFlagBits_VK_ACCESS_MEMORY_READ_BIT,
        dstAccessMask: VkAccessFlagBits_VK_ACCESS_TRANSFER_WRITE_BIT
            | VkAccessFlagBits_VK_ACCESS_MEMORY_READ_BIT,
        oldLayout: from,
        newLayout: to,
        srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED as u32,
        dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED as u32,
        image: img,
        subresourceRange: VkImageSubresourceRange {
            aspectMask: VkImageAspectFlagBits_VK_IMAGE_ASPECT_COLOR_BIT,
            baseMipLevel: 0,
            levelCount: 1,
            baseArrayLayer: 0,
            layerCount: 1,
        },
    };
    pfn(
        cb,
        VkPipelineStageFlagBits_VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
        VkPipelineStageFlagBits_VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
        0,
        0,
        null(),
        0,
        null(),
        1,
        &b,
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seconds = if args.len() > 1 { atoi(&args[1]) } else { 20 };
    let load = if args.len() > 2 { atoi(&args[2]) } else { 40 };
    let mode: VkPresentModeKHR = if args.len() > 3 {
        atoi(&args[3]) as u32
    } else {
        VkPresentModeKHR_VK_PRESENT_MODE_IMMEDIATE_KHR
    };
    let recreate = if args.len() > 4 { atoi(&args[4]) } else { 0 };
    let mut recreated = 0i32;

    // SAFETY: Vulkan entry points are resolved from vulkan-1.dll; all
    // allocations stay alive until the process exits and the capture worker
    // is joined after the present loop.
    unsafe {
        let _ = SetProcessDPIAware();
        let hwnd = make_window_ansi(
            "tearcheckvk",
            "tearcheckvk (Vulkan WSI)",
            Default::default(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            1600,
            900,
            true,
        );
        let _ = SetForegroundWindow(hwnd);
        let hinst = GetModuleHandleW(None).unwrap();

        let lib = match VkLib::load() {
            Some(l) => l,
            None => {
                println!("[FAIL] load vulkan-1.dll");
                std::process::exit(1);
            }
        };
        let (inst, destroy_inst) = match create_instance_with_ext(
            &lib,
            "tearcheckvk",
            1,
            VK_API_VERSION_1_1,
            &["VK_KHR_surface", "VK_KHR_win32_surface"],
        ) {
            Some(v) => v,
            None => {
                println!("[FAIL] vkCreateInstance(&ici, NULL, &inst) = -1");
                std::process::exit(1);
            }
        };
        let _ = destroy_inst;

        let create_surface: FnCreateWin32SurfaceKHR =
            lib.proc(inst, "vkCreateWin32SurfaceKHR").unwrap();
        let sci = VkWin32SurfaceCreateInfoKHR {
            sType: VkStructureType_VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR,
            pNext: null(),
            flags: 0,
            hinstance: hinst.0,
            hwnd: hwnd.0,
        };
        let mut surf: VkSurfaceKHR = null_mut();
        let r = create_surface(inst, &sci, null(), &mut surf);
        if r != VkResult_VK_SUCCESS {
            println!("[FAIL] vkCreateWin32SurfaceKHR(inst, &sci, NULL, &surf) = {}", r);
            std::process::exit(1);
        }

        let enumerate: FnEnumeratePhysicalDevices =
            lib.proc(inst, "vkEnumeratePhysicalDevices").unwrap();
        let mut n = 1u32;
        let mut pd: VkPhysicalDevice = null_mut();
        let _ = enumerate(inst, &mut n, &mut pd);
        if n == 0 {
            println!("[FAIL] no Vulkan device");
            std::process::exit(1);
        }

        let prio: f32 = 1.0;
        let qci = VkDeviceQueueCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            queueFamilyIndex: 0,
            queueCount: 1,
            pQueuePriorities: &prio,
        };
        let dext = [VK_KHR_SWAPCHAIN_EXTENSION_NAME.as_ptr() as *const i8];
        let dci = VkDeviceCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            queueCreateInfoCount: 1,
            pQueueCreateInfos: &qci,
            enabledLayerCount: 0,
            ppEnabledLayerNames: null(),
            enabledExtensionCount: 1,
            ppEnabledExtensionNames: dext.as_ptr(),
            pEnabledFeatures: null(),
        };
        let create_device: FnCreateDevice = lib.proc(inst, "vkCreateDevice").unwrap();
        let mut dev: VkDevice = null_mut();
        let r = create_device(pd, &dci, null(), &mut dev);
        if r != VkResult_VK_SUCCESS {
            println!("[FAIL] vkCreateDevice(pd, &dci, NULL, &dev) = {}", r);
            std::process::exit(1);
        }
        let get_queue: FnGetDeviceQueue = lib.proc(inst, "vkGetDeviceQueue").unwrap();
        let mut q: VkQueue = null_mut();
        get_queue(dev, 0, 0, &mut q);

        let get_caps: FnGetPhysicalDeviceSurfaceCapabilitiesKHR =
            lib.proc(inst, "vkGetPhysicalDeviceSurfaceCapabilitiesKHR").unwrap();
        let mut caps: VkSurfaceCapabilitiesKHR = std::mem::zeroed();
        let _ = get_caps(pd, surf, &mut caps);
        let mut swi = VkSwapchainCreateInfoKHR {
            sType: VkStructureType_VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR,
            pNext: null(),
            flags: 0,
            surface: surf,
            minImageCount: if caps.minImageCount < 3 { 3 } else { caps.minImageCount },
            imageFormat: VkFormat_VK_FORMAT_B8G8R8A8_UNORM,
            imageColorSpace: VkColorSpaceKHR_VK_COLOR_SPACE_SRGB_NONLINEAR_KHR,
            imageExtent: caps.currentExtent,
            imageArrayLayers: 1,
            imageUsage: VkImageUsageFlagBits_VK_IMAGE_USAGE_TRANSFER_DST_BIT
                | VkImageUsageFlagBits_VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT,
            imageSharingMode: VkSharingMode_VK_SHARING_MODE_EXCLUSIVE,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: null(),
            preTransform: VkSurfaceTransformFlagBitsKHR_VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
            compositeAlpha: VkCompositeAlphaFlagBitsKHR_VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR,
            presentMode: mode,
            clipped: VK_TRUE,
            oldSwapchain: null_mut(),
        };
        let create_sc: FnCreateSwapchainKHR = lib.proc(inst, "vkCreateSwapchainKHR").unwrap();
        let mut sc: VkSwapchainKHR = null_mut();
        let r = create_sc(dev, &swi, null(), &mut sc);
        if r != VkResult_VK_SUCCESS {
            println!("[FAIL] vkCreateSwapchainKHR(dev, &swi, NULL, &sc) = {}", r);
            std::process::exit(1);
        }
        let get_imgs: FnGetSwapchainImagesKHR =
            lib.proc(inst, "vkGetSwapchainImagesKHR").unwrap();
        let mut nimg = 8u32;
        let mut imgs: [VkImage; 8] = [null_mut(); 8];
        let _ = get_imgs(dev, sc, &mut nimg, imgs.as_mut_ptr());

        let create_image: FnCreateImage = lib.proc(inst, "vkCreateImage").unwrap();
        let lci = VkImageCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            imageType: VkImageType_VK_IMAGE_TYPE_2D,
            format: VkFormat_VK_FORMAT_R16G16B16A16_SFLOAT,
            extent: VkExtent3D {
                width: 3840,
                height: 2160,
                depth: 1,
            },
            mipLevels: 1,
            arrayLayers: 1,
            samples: VkSampleCountFlagBits_VK_SAMPLE_COUNT_1_BIT,
            tiling: VkImageTiling_VK_IMAGE_TILING_OPTIMAL,
            usage: VkImageUsageFlagBits_VK_IMAGE_USAGE_TRANSFER_DST_BIT,
            sharingMode: VkSharingMode_VK_SHARING_MODE_EXCLUSIVE,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: null(),
            initialLayout: VkImageLayout_VK_IMAGE_LAYOUT_UNDEFINED,
        };
        let mut loadimg: VkImage = null_mut();
        let r = create_image(dev, &lci, null(), &mut loadimg);
        if r != VkResult_VK_SUCCESS {
            println!("[FAIL] vkCreateImage(dev, &lci, NULL, &loadimg) = {}", r);
            std::process::exit(1);
        }
        let img_req: FnGetImageMemoryRequirements =
            lib.proc(inst, "vkGetImageMemoryRequirements").unwrap();
        let mut mr: VkMemoryRequirements = std::mem::zeroed();
        img_req(dev, loadimg, &mut mr);
        let get_mp: FnGetPhysicalDeviceMemoryProperties =
            lib.proc(inst, "vkGetPhysicalDeviceMemoryProperties").unwrap();
        let mut mp: VkPhysicalDeviceMemoryProperties = std::mem::zeroed();
        get_mp(pd, &mut mp);
        let mut mt = 0u32;
        for i in 0..mp.memoryTypeCount {
            if (mr.memoryTypeBits & (1u32 << i)) != 0
                && (mp.memoryTypes[i as usize].propertyFlags
                    & VkMemoryPropertyFlagBits_VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)
                    != 0
            {
                mt = i;
                break;
            }
        }
        let alloc_mem: FnAllocateMemory = lib.proc(inst, "vkAllocateMemory").unwrap();
        let mai = VkMemoryAllocateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
            pNext: null(),
            allocationSize: mr.size,
            memoryTypeIndex: mt,
        };
        let mut loadmem: VkDeviceMemory = null_mut();
        let r = alloc_mem(dev, &mai, null(), &mut loadmem);
        if r != VkResult_VK_SUCCESS {
            println!("[FAIL] vkAllocateMemory(dev, &mai, NULL, &loadmem) = {}", r);
            std::process::exit(1);
        }
        let bind_img: FnBindImageMemory = lib.proc(inst, "vkBindImageMemory").unwrap();
        let _ = bind_img(dev, loadimg, loadmem, 0);

        let create_pool: FnCreateCommandPool = lib.proc(inst, "vkCreateCommandPool").unwrap();
        let pci = VkCommandPoolCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
            pNext: null(),
            flags: VkCommandPoolCreateFlagBits_VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
            queueFamilyIndex: 0,
        };
        let mut pool: VkCommandPool = null_mut();
        let _ = create_pool(dev, &pci, null(), &mut pool);
        let alloc_cb: FnAllocateCommandBuffers =
            lib.proc(inst, "vkAllocateCommandBuffers").unwrap();
        let cai = VkCommandBufferAllocateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
            pNext: null(),
            commandPool: pool,
            level: VkCommandBufferLevel_VK_COMMAND_BUFFER_LEVEL_PRIMARY,
            commandBufferCount: 2,
        };
        let mut cbs: [VkCommandBuffer; 2] = [null_mut(); 2];
        let _ = alloc_cb(dev, &cai, cbs.as_mut_ptr());
        let create_fence: FnCreateFence = lib.proc(inst, "vkCreateFence").unwrap();
        let create_sem: FnCreateSemaphore = lib.proc(inst, "vkCreateSemaphore").unwrap();
        let mut fences: [VkFence; 2] = [null_mut(); 2];
        let mut acq: [VkSemaphore; 2] = [null_mut(); 2];
        let mut done: [VkSemaphore; 2] = [null_mut(); 2];
        for i in 0..2 {
            let fci = VkFenceCreateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
                pNext: null(),
                flags: VkFenceCreateFlagBits_VK_FENCE_CREATE_SIGNALED_BIT,
            };
            let _ = create_fence(dev, &fci, null(), &mut fences[i]);
            let sei = VkSemaphoreCreateInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
                pNext: null(),
                flags: 0,
            };
            let _ = create_sem(dev, &sei, null(), &mut acq[i]);
            let _ = create_sem(dev, &sei, null(), &mut done[i]);
        }

        let wait_fences: FnWaitForFences = lib.proc(inst, "vkWaitForFences").unwrap();
        let reset_fences: FnResetFences = lib.proc(inst, "vkResetFences").unwrap();
        let acquire: FnAcquireNextImageKHR = lib.proc(inst, "vkAcquireNextImageKHR").unwrap();
        let reset_cb: FnResetCommandBuffer = lib.proc(inst, "vkResetCommandBuffer").unwrap();
        let begin_cb: FnBeginCommandBuffer = lib.proc(inst, "vkBeginCommandBuffer").unwrap();
        let end_cb: FnEndCommandBuffer = lib.proc(inst, "vkEndCommandBuffer").unwrap();
        let pipeline_barrier: FnCmdPipelineBarrier = lib.proc(inst, "vkCmdPipelineBarrier").unwrap();
        let clear_image: FnCmdClearColorImage = lib.proc(inst, "vkCmdClearColorImage").unwrap();
        let submit: FnQueueSubmit = lib.proc(inst, "vkQueueSubmit").unwrap();
        let present: FnQueuePresentKHR = lib.proc(inst, "vkQueuePresentKHR").unwrap();
        let queue_wait_idle: FnQueueWaitIdle = lib.proc(inst, "vkQueueWaitIdle").unwrap();
        let device_wait_idle: FnDeviceWaitIdle = lib.proc(inst, "vkDeviceWaitIdle").unwrap();
        let destroy_sc: FnDestroySwapchainKHR = lib.proc(inst, "vkDestroySwapchainKHR").unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(TearCounters::default());
        let cap = spawn_capture_thread(hwnd, "tearcheckvk", stop.clone(), stats.clone());

        let start = tick_count64();
        let end = start + seconds as u64 * 1000;
        let mut frame: u32 = 0;
        while tick_count64() < end {
            pump_msgs_any();
            if recreate > 0 && frame > 0 && frame.is_multiple_of(recreate as u32) {
                let _ = queue_wait_idle(q);
                swi.oldSwapchain = sc;
                let mut nsc: VkSwapchainKHR = null_mut();
                if create_sc(dev, &swi, null(), &mut nsc) != VkResult_VK_SUCCESS {
                    println!("recreate failed");
                    break;
                }
                destroy_sc(dev, sc, null());
                sc = nsc;
                let mut n8 = 8u32;
                let _ = get_imgs(dev, sc, &mut n8, imgs.as_mut_ptr());
                recreated += 1;
            }
            let s = (frame & 1) as usize;
            let mut vr = wait_fences(dev, 1, &fences[s], VK_TRUE, u64::MAX);
            if vr < 0 {
                println!("device lost: wait {}", vr);
                break;
            }
            let _ = reset_fences(dev, 1, &fences[s]);
            let mut idx = 0u32;
            vr = acquire(dev, sc, u64::MAX, acq[s], null_mut(), &mut idx);
            if vr < 0 {
                println!("device lost: acquire {}", vr);
                break;
            }
            let cb = cbs[s];
            let _ = reset_cb(cb, 0);
            let bi = VkCommandBufferBeginInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
                pNext: null(),
                flags: 0,
                pInheritanceInfo: null(),
            };
            let _ = begin_cb(cb, &bi);
            barrier(
                cb,
                loadimg,
                VkImageLayout_VK_IMAGE_LAYOUT_UNDEFINED,
                VkImageLayout_VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                pipeline_barrier,
            );
            let rng = VkImageSubresourceRange {
                aspectMask: VkImageAspectFlagBits_VK_IMAGE_ASPECT_COLOR_BIT,
                baseMipLevel: 0,
                levelCount: 1,
                baseArrayLayer: 0,
                layerCount: 1,
            };
            for i in 0..load {
                let lc = VkClearColorValue {
                    float32: [i as f32, 0.0, 0.0, 1.0],
                };
                clear_image(
                    cb,
                    loadimg,
                    VkImageLayout_VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    &lc,
                    1,
                    &rng,
                );
                barrier(
                    cb,
                    loadimg,
                    VkImageLayout_VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    VkImageLayout_VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    pipeline_barrier,
                );
            }
            let img = imgs[idx as usize];
            barrier(
                cb,
                img,
                VkImageLayout_VK_IMAGE_LAYOUT_UNDEFINED,
                VkImageLayout_VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                pipeline_barrier,
            );
            let cc = VkClearColorValue {
                float32: [
                    if s != 0 { 0.0 } else { 1.0 },
                    0.0,
                    if s != 0 { 1.0 } else { 0.0 },
                    1.0,
                ],
            };
            clear_image(
                cb,
                img,
                VkImageLayout_VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                &cc,
                1,
                &rng,
            );
            barrier(
                cb,
                img,
                VkImageLayout_VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                VkImageLayout_VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
                pipeline_barrier,
            );
            let _ = end_cb(cb);
            let ws: VkPipelineStageFlags = VkPipelineStageFlagBits_VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
            let si = VkSubmitInfo {
                sType: VkStructureType_VK_STRUCTURE_TYPE_SUBMIT_INFO,
                pNext: null(),
                waitSemaphoreCount: 1,
                pWaitSemaphores: &acq[s],
                pWaitDstStageMask: &ws,
                commandBufferCount: 1,
                pCommandBuffers: &cb,
                signalSemaphoreCount: 1,
                pSignalSemaphores: &done[s],
            };
            vr = submit(q, 1, &si, fences[s]);
            if vr < 0 {
                println!("device lost: submit {}", vr);
                break;
            }
            let pi = VkPresentInfoKHR {
                sType: VkStructureType_VK_STRUCTURE_TYPE_PRESENT_INFO_KHR,
                pNext: null(),
                waitSemaphoreCount: 1,
                pWaitSemaphores: &done[s],
                swapchainCount: 1,
                pSwapchains: &sc,
                pImageIndices: &idx,
                pResults: null_mut(),
            };
            vr = present(q, &pi);
            if vr < 0 && vr != VkResult_VK_ERROR_OUT_OF_DATE_KHR {
                println!("device lost: present {}", vr);
                break;
            }
            frame += 1;
        }
        let _ = device_wait_idle(dev);
        stop.store(true, Ordering::SeqCst);
        let _ = cap.join();
        let secs = (tick_count64() - start) as f64 / 1000.0;
        println!(
            "frames {} ({:.1} fps, {} load clears, present mode {}, {} images)",
            frame,
            frame as f64 / secs,
            load,
            mode,
            nimg
        );
        if recreate > 0 {
            println!("swapchain recreated {} times", recreated);
        }
        let (captures, red, blue, mixed, other) = stats.read();
        println!(
            "captures {}: red {}, blue {}, mixed {}, mostly-other {}",
            captures, red, blue, mixed, other
        );
        println!(
            "[{}] mixed-frame captures: {} of {}",
            if mixed != 0 { "FAIL" } else { "PASS" },
            mixed,
            captures
        );
        std::process::exit(if mixed != 0 { 2 } else { 0 });
    }
}
