//! Rust port of `src/umd/rttest/rttest.c` — Vulkan ray tracing smoke test
//! (VK_KHR_acceleration_structure, ray_query, ray_tracing_pipeline).
//!
//! Builds a BLAS (one quad) and a TLAS (two instances of it at different
//! depths) on the GPU, then shoots a 64x64 grid of rays along +Z twice: from a
//! compute shader with ray queries, and through a ray tracing pipeline
//! (raygen/miss/closest-hit with a shader binding table). Every ray's hit
//! instance and distance are compared with the CPU's answer.
//!
//! usage: rttest.exe    exit 0 = both paths correct, 1 = mismatch, 2 = setup failure

use core::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};

use vgpu3d_tools::data::rttest_spv::{SPV_RQ_COMP, SPV_RT_RCHIT, SPV_RT_RGEN, SPV_RT_RMISS};
use vgpu3d_tools::vk::*;
use vgpu3d_vk::*;

const N: u32 = 64;

macro_rules! check {
    ($r:expr, $what:literal) => {
        let r_ = $r;
        if r_ != VkResult_VK_SUCCESS {
            println!("[FAIL] {} = {} (line {})", $what, r_, line!());
            std::process::exit(2);
        }
    };
}

struct Buf {
    b: VkBuffer,
    m: VkDeviceMemory,
    addr: VkDeviceAddress,
    map: *mut c_void,
}

struct Ctx {
    dev: VkDevice,
    memprops: VkPhysicalDeviceMemoryProperties,
    f_create_buf: FnCreateBuffer,
    f_buf_req: FnGetBufferMemoryRequirements,
    f_alloc: FnAllocateMemory,
    f_bind: FnBindBufferMemory,
    f_map: FnMapMemory,
    f_get_addr: FnGetBufferDeviceAddress,
}

// Instance layout: the quad [-0.5,0.5]^2 at z=0, placed at these offsets.
const INST_OFF: [[f32; 3]; 2] = [[-0.4, -0.4, 1.0], [0.4, 0.4, 2.0]];
const INST_ID: [u32; 2] = [7, 9];

unsafe fn mem_type(
    memprops: &VkPhysicalDeviceMemoryProperties,
    bits: u32,
    want: VkMemoryPropertyFlags,
) -> u32 {
    for (i, mt) in memprops
        .memoryTypes
        .iter()
        .enumerate()
        .take(memprops.memoryTypeCount as usize)
    {
        if (bits & (1u32 << i)) != 0 && (mt.propertyFlags & want) == want {
            return i as u32;
        }
    }
    println!("[FAIL] no memory type for 0x{:x}", want);
    std::process::exit(2);
}

impl Ctx {
    unsafe fn make_buf(&self, size: VkDeviceSize, usage: VkBufferUsageFlags, host: bool) -> Buf {
        let mut r = Buf {
            b: null_mut(),
            m: null_mut(),
            addr: 0,
            map: null_mut(),
        };
        let bi = VkBufferCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,
            pNext: null(),
            flags: 0,
            size,
            usage: usage | VkBufferUsageFlagBits_VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT,
            sharingMode: VkSharingMode_VK_SHARING_MODE_EXCLUSIVE,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: null(),
        };
        check!(
            (self.f_create_buf)(self.dev, &bi, null(), &mut r.b),
            "vkCreateBuffer"
        );
        let mut req: VkMemoryRequirements = std::mem::zeroed();
        (self.f_buf_req)(self.dev, r.b, &mut req);
        let fi = VkMemoryAllocateFlagsInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO,
            pNext: null(),
            flags: VkMemoryAllocateFlagBits_VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT,
            deviceMask: 0,
        };
        let want = if host {
            VkMemoryPropertyFlagBits_VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VkMemoryPropertyFlagBits_VK_MEMORY_PROPERTY_HOST_COHERENT_BIT
        } else {
            VkMemoryPropertyFlagBits_VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT
        };
        let ai = VkMemoryAllocateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
            pNext: &fi as *const _ as *const c_void,
            allocationSize: req.size,
            memoryTypeIndex: mem_type(&self.memprops, req.memoryTypeBits, want),
        };
        check!((self.f_alloc)(self.dev, &ai, null(), &mut r.m), "vkAllocateMemory");
        check!(
            (self.f_bind)(self.dev, r.b, r.m, 0),
            "vkBindBufferMemory"
        );
        if host {
            check!((self.f_map)(self.dev, r.m, 0, u64::MAX, 0, &mut r.map), "vkMapMemory");
        }
        let da = VkBufferDeviceAddressInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_BUFFER_DEVICE_ADDRESS_INFO,
            pNext: null(),
            buffer: r.b,
        };
        r.addr = (self.f_get_addr)(self.dev, &da);
        r
    }
}

unsafe fn module(dev: VkDevice, f_create_sm: FnCreateShaderModule, code: &[u32]) -> VkShaderModule {
    let ci = VkShaderModuleCreateInfo {
        sType: VkStructureType_VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,
        pNext: null(),
        flags: 0,
        codeSize: std::mem::size_of_val(code),
        pCode: code.as_ptr(),
    };
    let mut m: VkShaderModule = null_mut();
    check!(f_create_sm(dev, &ci, null(), &mut m), "vkCreateShaderModule");
    m
}

unsafe fn verify(name: &str, px: *const u32) -> i32 {
    let mut bad = 0i32;
    let mut hits = 0i32;
    let mut misses = 0i32;
    for y in 0..N {
        for x in 0..N {
            let ox = -1.0f32 + (x as f32 + 0.5) / 32.0;
            let oy = -1.0f32 + (y as f32 + 0.5) / 32.0;
            let mut want_id = 0xFFFFu32;
            let mut want_t = 0.0f32;
            for i in 0..2usize {
                if (ox - INST_OFF[i][0]).abs() <= 0.5 && (oy - INST_OFF[i][1]).abs() <= 0.5 {
                    want_id = INST_ID[i];
                    want_t = INST_OFF[i][2];
                    break; // instance 0 is nearer
                }
            }
            let id = *px.add(((y * N + x) * 2) as usize);
            let tf = f32::from_bits(*px.add(((y * N + x) * 2 + 1) as usize));
            let ok = id == want_id && (want_id == 0xFFFF || (tf - want_t).abs() < 1e-3f32);
            if !ok {
                if bad < 5 {
                    println!(
                        "  {} ray ({},{}): got id {} t {}, want id {} t {}",
                        name, x, y, id, tf, want_id, want_t
                    );
                }
                bad += 1;
            }
            if want_id == 0xFFFF {
                misses += 1;
            } else {
                hits += 1;
            }
        }
    }
    println!(
        "[{}] {}: {} of {} rays correct ({} expected hits, {} misses)",
        if bad != 0 { "FAIL" } else { "PASS" },
        name,
        N * N - bad as u32,
        N * N,
        hits,
        misses
    );
    bad
}

fn main() {
    // SAFETY: Vulkan entry points are loaded from vulkan-1.dll and invoked with
    // the bindgen ABI structs; every buffer/memory allocation stays alive until
    // the process exits.
    unsafe {
        let lib = match VkLib::load() {
            Some(l) => l,
            None => {
                println!("[FAIL] LoadLibrary(vulkan-1.dll)");
                std::process::exit(2);
            }
        };
        let create_instance: FnCreateInstance =
            lib.proc(null_mut(), "vkCreateInstance").unwrap();
        let app = VkApplicationInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_APPLICATION_INFO,
            pNext: null(),
            pApplicationName: c"rttest".as_ptr() as *const c_char,
            applicationVersion: 1,
            pEngineName: null(),
            engineVersion: 0,
            apiVersion: VK_API_VERSION_1_3,
        };
        let ici = VkInstanceCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            pApplicationInfo: &app,
            enabledLayerCount: 0,
            ppEnabledLayerNames: null(),
            enabledExtensionCount: 0,
            ppEnabledExtensionNames: null(),
        };
        let mut inst: VkInstance = null_mut();
        check!(create_instance(&ici, null(), &mut inst), "vkCreateInstance");

        let enumerate: FnEnumeratePhysicalDevices =
            lib.proc(inst, "vkEnumeratePhysicalDevices").unwrap();
        let get_props: FnGetPhysicalDeviceProperties =
            lib.proc(inst, "vkGetPhysicalDeviceProperties").unwrap();
        let get_props2: FnGetPhysicalDeviceProperties2 =
            lib.proc(inst, "vkGetPhysicalDeviceProperties2").unwrap();
        let get_mp: FnGetPhysicalDeviceMemoryProperties = lib
            .proc(inst, "vkGetPhysicalDeviceMemoryProperties")
            .unwrap();
        let get_qf: FnGetPhysicalDeviceQueueFamilyProperties = lib
            .proc(inst, "vkGetPhysicalDeviceQueueFamilyProperties")
            .unwrap();
        let create_device: FnCreateDevice = lib.proc(inst, "vkCreateDevice").unwrap();
        let get_dpa: FnGetDeviceProcAddr = lib.proc(inst, "vkGetDeviceProcAddr").unwrap();

        let mut n: u32 = 1;
        let mut pd: VkPhysicalDevice = null_mut();
        let er = enumerate(inst, &mut n, &mut pd);
        if (er != VkResult_VK_SUCCESS && er != VkResult_VK_INCOMPLETE) || n == 0 {
            println!("[FAIL] no Vulkan device");
            std::process::exit(2);
        }
        let mut props: VkPhysicalDeviceProperties = std::mem::zeroed();
        get_props(pd, &mut props);
        let mut memprops: VkPhysicalDeviceMemoryProperties = std::mem::zeroed();
        get_mp(pd, &mut memprops);
        let dev_name = std::ffi::CStr::from_ptr(props.deviceName.as_ptr())
            .to_string_lossy()
            .into_owned();
        println!("device: {}", dev_name);

        let mut rtp: VkPhysicalDeviceRayTracingPipelinePropertiesKHR = std::mem::zeroed();
        rtp.sType =
            VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_RAY_TRACING_PIPELINE_PROPERTIES_KHR;
        let mut p2: VkPhysicalDeviceProperties2 = std::mem::zeroed();
        p2.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2;
        p2.pNext = &mut rtp as *mut _ as *mut c_void;
        get_props2(pd, &mut p2);

        let mut qf = 0u32;
        let mut nq: u32 = 8;
        let mut qp: [VkQueueFamilyProperties; 8] = std::mem::zeroed();
        get_qf(pd, &mut nq, qp.as_mut_ptr());
        for (i, fam) in qp.iter().enumerate().take(nq.min(8) as usize) {
            if fam.queueFlags & VkQueueFlagBits_VK_QUEUE_COMPUTE_BIT != 0 {
                qf = i as u32;
                break;
            }
        }

        let mut rq: VkPhysicalDeviceRayQueryFeaturesKHR = std::mem::zeroed();
        rq.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_RAY_QUERY_FEATURES_KHR;
        rq.rayQuery = 1;
        let mut rtf: VkPhysicalDeviceRayTracingPipelineFeaturesKHR = std::mem::zeroed();
        rtf.sType =
            VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_RAY_TRACING_PIPELINE_FEATURES_KHR;
        rtf.rayTracingPipeline = 1;
        rtf.pNext = &mut rq as *mut _ as *mut c_void;
        let mut asf: VkPhysicalDeviceAccelerationStructureFeaturesKHR = std::mem::zeroed();
        asf.sType =
            VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ACCELERATION_STRUCTURE_FEATURES_KHR;
        asf.accelerationStructure = 1;
        asf.pNext = &mut rtf as *mut _ as *mut c_void;
        let mut v12: VkPhysicalDeviceVulkan12Features = std::mem::zeroed();
        v12.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES;
        v12.bufferDeviceAddress = 1;
        v12.pNext = &mut asf as *mut _ as *mut c_void;

        let exts_names = [
            "VK_KHR_acceleration_structure",
            "VK_KHR_ray_tracing_pipeline",
            "VK_KHR_ray_query",
            "VK_KHR_deferred_host_operations",
        ];
        let exts_z: Vec<Vec<u8>> = exts_names
            .iter()
            .map(|s| {
                let mut v = s.as_bytes().to_vec();
                v.push(0);
                v
            })
            .collect();
        let exts: Vec<*const c_char> = exts_z.iter().map(|z| z.as_ptr() as *const c_char).collect();
        let prio = 1.0f32;
        let qci = VkDeviceQueueCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            queueFamilyIndex: qf,
            queueCount: 1,
            pQueuePriorities: &prio,
        };
        let mut dci: VkDeviceCreateInfo = std::mem::zeroed();
        dci.sType = VkStructureType_VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO;
        dci.pNext = &mut v12 as *mut _ as *mut c_void;
        dci.queueCreateInfoCount = 1;
        dci.pQueueCreateInfos = &qci;
        dci.enabledLayerCount = 0;
        dci.ppEnabledLayerNames = null();
        dci.enabledExtensionCount = 4;
        dci.ppEnabledExtensionNames = exts.as_ptr();
        dci.pEnabledFeatures = null();
        let mut dev: VkDevice = null_mut();
        check!(
            create_device(pd, &dci, null(), &mut dev),
            "vkCreateDevice"
        );
        let mut q: VkQueue = null_mut();
        let get_queue: FnGetDeviceQueue = device_proc(get_dpa, dev, "vkGetDeviceQueue").unwrap();
        get_queue(dev, qf, 0, &mut q);

        let p_get_addr: FnGetBufferDeviceAddress =
            device_proc(get_dpa, dev, "vkGetBufferDeviceAddress").unwrap();
        let p_create_as: FnCreateAccelerationStructureKHR =
            device_proc(get_dpa, dev, "vkCreateAccelerationStructureKHR").unwrap();
        let p_get_sizes: FnGetAccelerationStructureBuildSizesKHR = device_proc(
            get_dpa,
            dev,
            "vkGetAccelerationStructureBuildSizesKHR",
        )
        .unwrap();
        let p_cmd_build_as: FnCmdBuildAccelerationStructuresKHR = device_proc(
            get_dpa,
            dev,
            "vkCmdBuildAccelerationStructuresKHR",
        )
        .unwrap();
        let p_get_as_addr: FnGetAccelerationStructureDeviceAddressKHR = device_proc(
            get_dpa,
            dev,
            "vkGetAccelerationStructureDeviceAddressKHR",
        )
        .unwrap();
        let p_create_rtp: FnCreateRayTracingPipelinesKHR = device_proc(
            get_dpa,
            dev,
            "vkCreateRayTracingPipelinesKHR",
        )
        .unwrap();
        let p_group_handles: FnGetRayTracingShaderGroupHandlesKHR = device_proc(
            get_dpa,
            dev,
            "vkGetRayTracingShaderGroupHandlesKHR",
        )
        .unwrap();
        let p_cmd_trace: FnCmdTraceRaysKHR =
            device_proc(get_dpa, dev, "vkCmdTraceRaysKHR").unwrap();

        let create_buf: FnCreateBuffer = lib.proc(inst, "vkCreateBuffer").unwrap();
        let buf_req: FnGetBufferMemoryRequirements =
            lib.proc(inst, "vkGetBufferMemoryRequirements").unwrap();
        let alloc_mem: FnAllocateMemory = lib.proc(inst, "vkAllocateMemory").unwrap();
        let bind_buf: FnBindBufferMemory = lib.proc(inst, "vkBindBufferMemory").unwrap();
        let map_mem: FnMapMemory = lib.proc(inst, "vkMapMemory").unwrap();
        let ctx = Ctx {
            dev,
            memprops,
            f_create_buf: create_buf,
            f_buf_req: buf_req,
            f_alloc: alloc_mem,
            f_bind: bind_buf,
            f_map: map_mem,
            f_get_addr: p_get_addr,
        };

        let create_pool: FnCreateCommandPool = lib.proc(inst, "vkCreateCommandPool").unwrap();
        let alloc_cb: FnAllocateCommandBuffers =
            lib.proc(inst, "vkAllocateCommandBuffers").unwrap();
        let begin_cb: FnBeginCommandBuffer = lib.proc(inst, "vkBeginCommandBuffer").unwrap();
        let end_cb: FnEndCommandBuffer = lib.proc(inst, "vkEndCommandBuffer").unwrap();
        let reset_cb: FnResetCommandBuffer = lib.proc(inst, "vkResetCommandBuffer").unwrap();
        let submit: FnQueueSubmit = lib.proc(inst, "vkQueueSubmit").unwrap();
        let wait_idle: FnQueueWaitIdle = lib.proc(inst, "vkQueueWaitIdle").unwrap();
        let barrier: FnCmdPipelineBarrier = lib.proc(inst, "vkCmdPipelineBarrier").unwrap();
        let create_sm: FnCreateShaderModule = lib.proc(inst, "vkCreateShaderModule").unwrap();
        let create_dsl: FnCreateDescriptorSetLayout =
            lib.proc(inst, "vkCreateDescriptorSetLayout").unwrap();
        let create_pl: FnCreatePipelineLayout =
            lib.proc(inst, "vkCreatePipelineLayout").unwrap();
        let create_cp: FnCreateComputePipelines =
            lib.proc(inst, "vkCreateComputePipelines").unwrap();
        let create_dp: FnCreateDescriptorPool = lib.proc(inst, "vkCreateDescriptorPool").unwrap();
        let alloc_ds: FnAllocateDescriptorSets =
            lib.proc(inst, "vkAllocateDescriptorSets").unwrap();
        let update_ds: FnUpdateDescriptorSets = lib.proc(inst, "vkUpdateDescriptorSets").unwrap();
        let bind_pipeline: FnCmdBindPipeline = lib.proc(inst, "vkCmdBindPipeline").unwrap();
        let bind_ds: FnCmdBindDescriptorSets = lib.proc(inst, "vkCmdBindDescriptorSets").unwrap();
        let dispatch: FnCmdDispatch = lib.proc(inst, "vkCmdDispatch").unwrap();
        let device_wait_idle: FnDeviceWaitIdle = lib.proc(inst, "vkDeviceWaitIdle").unwrap();

        let cpi = VkCommandPoolCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
            pNext: null(),
            flags: VkCommandPoolCreateFlagBits_VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
            queueFamilyIndex: qf,
        };
        let mut pool: VkCommandPool = null_mut();
        check!(create_pool(dev, &cpi, null(), &mut pool), "vkCreateCommandPool");
        let cai = VkCommandBufferAllocateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
            pNext: null(),
            commandPool: pool,
            level: VkCommandBufferLevel_VK_COMMAND_BUFFER_LEVEL_PRIMARY,
            commandBufferCount: 1,
        };
        let mut cb: VkCommandBuffer = null_mut();
        check!(alloc_cb(dev, &cai, &mut cb), "vkAllocateCommandBuffers");
        let begin = VkCommandBufferBeginInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
            pNext: null(),
            flags: VkCommandBufferUsageFlagBits_VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
            pInheritanceInfo: null(),
        };
        let si = VkSubmitInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_SUBMIT_INFO,
            pNext: null(),
            waitSemaphoreCount: 0,
            pWaitSemaphores: null(),
            pWaitDstStageMask: null(),
            commandBufferCount: 1,
            pCommandBuffers: &cb,
            signalSemaphoreCount: 0,
            pSignalSemaphores: null(),
        };

        // --- BLAS: one quad (two triangles) ---
        let verts: [f32; 18] = [
            -0.5, -0.5, 0.0, 0.5, -0.5, 0.0, 0.5, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, 0.5, 0.0, -0.5,
            0.5, 0.0,
        ];
        let as_input =
            VkBufferUsageFlagBits_VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_BIT_KHR;
        let vb = ctx.make_buf(std::mem::size_of_val(&verts) as u64, as_input, true);
        std::ptr::copy_nonoverlapping(
            verts.as_ptr() as *const u8,
            vb.map as *mut u8,
            std::mem::size_of_val(&verts),
        );

        let mut geo: VkAccelerationStructureGeometryKHR = std::mem::zeroed();
        geo.sType = VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_GEOMETRY_KHR;
        geo.geometryType = VkGeometryTypeKHR_VK_GEOMETRY_TYPE_TRIANGLES_KHR;
        geo.flags = VkGeometryFlagBitsKHR_VK_GEOMETRY_OPAQUE_BIT_KHR;
        let mut tri: VkAccelerationStructureGeometryTrianglesDataKHR = std::mem::zeroed();
        tri.sType =
            VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_GEOMETRY_TRIANGLES_DATA_KHR;
        tri.vertexFormat = VkFormat_VK_FORMAT_R32G32B32_SFLOAT;
        tri.vertexData = VkDeviceOrHostAddressConstKHR {
            deviceAddress: vb.addr,
        };
        tri.vertexStride = 12;
        tri.maxVertex = 5;
        tri.indexType = VkIndexType_VK_INDEX_TYPE_NONE_KHR;
        tri.indexData = VkDeviceOrHostAddressConstKHR { deviceAddress: 0 };
        tri.transformData = VkDeviceOrHostAddressConstKHR { deviceAddress: 0 };
        geo.geometry = VkAccelerationStructureGeometryDataKHR { triangles: tri };

        let mut bgi: VkAccelerationStructureBuildGeometryInfoKHR = std::mem::zeroed();
        bgi.sType =
            VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_GEOMETRY_INFO_KHR;
        bgi.type_ = VkAccelerationStructureTypeKHR_VK_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL_KHR;
        bgi.flags =
            VkBuildAccelerationStructureFlagBitsKHR_VK_BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_TRACE_BIT_KHR;
        bgi.mode = VkBuildAccelerationStructureModeKHR_VK_BUILD_ACCELERATION_STRUCTURE_MODE_BUILD_KHR;
        bgi.geometryCount = 1;
        bgi.pGeometries = &geo;
        let prims: u32 = 2;
        let mut bsz: VkAccelerationStructureBuildSizesInfoKHR = std::mem::zeroed();
        bsz.sType =
            VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_SIZES_INFO_KHR;
        p_get_sizes(
            dev,
            VkAccelerationStructureBuildTypeKHR_VK_ACCELERATION_STRUCTURE_BUILD_TYPE_DEVICE_KHR,
            &bgi,
            &prims,
            &mut bsz,
        );
        let blas_buf = ctx.make_buf(
            bsz.accelerationStructureSize,
            VkBufferUsageFlagBits_VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_STORAGE_BIT_KHR,
            false,
        );
        let mut aci: VkAccelerationStructureCreateInfoKHR = std::mem::zeroed();
        aci.sType = VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_CREATE_INFO_KHR;
        aci.buffer = blas_buf.b;
        aci.size = bsz.accelerationStructureSize;
        aci.type_ =
            VkAccelerationStructureTypeKHR_VK_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL_KHR;
        let mut blas: VkAccelerationStructureKHR = null_mut();
        check!(
            p_create_as(dev, &aci, null(), &mut blas),
            "vkCreateAccelerationStructureKHR"
        );
        let scratch1 = ctx.make_buf(
            bsz.buildScratchSize + 256,
            VkBufferUsageFlagBits_VK_BUFFER_USAGE_STORAGE_BUFFER_BIT,
            false,
        );
        bgi.dstAccelerationStructure = blas;
        bgi.scratchData = VkDeviceOrHostAddressKHR {
            deviceAddress: (scratch1.addr + 255) & !255u64,
        };
        let range = VkAccelerationStructureBuildRangeInfoKHR {
            primitiveCount: prims,
            primitiveOffset: 0,
            firstVertex: 0,
            transformOffset: 0,
        };
        let pr: *const VkAccelerationStructureBuildRangeInfoKHR = &range;

        // --- TLAS: two instances ---
        let mut adi: VkAccelerationStructureDeviceAddressInfoKHR = std::mem::zeroed();
        adi.sType =
            VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_DEVICE_ADDRESS_INFO_KHR;
        adi.accelerationStructure = blas;
        let mut insts: [VkAccelerationStructureInstanceKHR; 2] = std::mem::zeroed();
        for i in 0..2usize {
            insts[i].transform.matrix[0][0] = 1.0;
            insts[i].transform.matrix[1][1] = 1.0;
            insts[i].transform.matrix[2][2] = 1.0;
            insts[i].transform.matrix[0][3] = INST_OFF[i][0];
            insts[i].transform.matrix[1][3] = INST_OFF[i][1];
            insts[i].transform.matrix[2][3] = INST_OFF[i][2];
            insts[i].set_instanceCustomIndex(INST_ID[i]);
            insts[i].set_mask(0xFF);
            insts[i].set_flags(
                VkGeometryInstanceFlagBitsKHR_VK_GEOMETRY_INSTANCE_TRIANGLE_FACING_CULL_DISABLE_BIT_KHR,
            );
            insts[i].accelerationStructureReference = p_get_as_addr(dev, &adi);
        }
        let ib = ctx.make_buf(std::mem::size_of_val(&insts) as u64, as_input, true);
        std::ptr::copy_nonoverlapping(
            insts.as_ptr() as *const u8,
            ib.map as *mut u8,
            std::mem::size_of_val(&insts),
        );
        let mut tgeo: VkAccelerationStructureGeometryKHR = std::mem::zeroed();
        tgeo.sType = VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_GEOMETRY_KHR;
        tgeo.geometryType = VkGeometryTypeKHR_VK_GEOMETRY_TYPE_INSTANCES_KHR;
        let mut idata: VkAccelerationStructureGeometryInstancesDataKHR = std::mem::zeroed();
        idata.sType =
            VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_GEOMETRY_INSTANCES_DATA_KHR;
        idata.arrayOfPointers = 0;
        idata.data = VkDeviceOrHostAddressConstKHR {
            deviceAddress: ib.addr,
        };
        tgeo.geometry = VkAccelerationStructureGeometryDataKHR { instances: idata };
        let mut tbgi = bgi;
        tbgi.type_ = VkAccelerationStructureTypeKHR_VK_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL_KHR;
        tbgi.pGeometries = &tgeo;
        let ninst: u32 = 2;
        let mut tsz: VkAccelerationStructureBuildSizesInfoKHR = std::mem::zeroed();
        tsz.sType =
            VkStructureType_VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_SIZES_INFO_KHR;
        p_get_sizes(
            dev,
            VkAccelerationStructureBuildTypeKHR_VK_ACCELERATION_STRUCTURE_BUILD_TYPE_DEVICE_KHR,
            &tbgi,
            &ninst,
            &mut tsz,
        );
        let tlas_buf = ctx.make_buf(
            tsz.accelerationStructureSize,
            VkBufferUsageFlagBits_VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_STORAGE_BIT_KHR,
            false,
        );
        aci.buffer = tlas_buf.b;
        aci.size = tsz.accelerationStructureSize;
        aci.type_ = VkAccelerationStructureTypeKHR_VK_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL_KHR;
        let mut tlas: VkAccelerationStructureKHR = null_mut();
        check!(
            p_create_as(dev, &aci, null(), &mut tlas),
            "vkCreateAccelerationStructureKHR"
        );
        let scratch2 = ctx.make_buf(
            tsz.buildScratchSize + 256,
            VkBufferUsageFlagBits_VK_BUFFER_USAGE_STORAGE_BUFFER_BIT,
            false,
        );
        tbgi.dstAccelerationStructure = tlas;
        tbgi.scratchData = VkDeviceOrHostAddressKHR {
            deviceAddress: (scratch2.addr + 255) & !255u64,
        };
        let trange = VkAccelerationStructureBuildRangeInfoKHR {
            primitiveCount: ninst,
            primitiveOffset: 0,
            firstVertex: 0,
            transformOffset: 0,
        };
        let ptr: *const VkAccelerationStructureBuildRangeInfoKHR = &trange;

        check!(begin_cb(cb, &begin), "vkBeginCommandBuffer");
        p_cmd_build_as(cb, 1, &bgi, &pr);
        let mb = VkMemoryBarrier {
            sType: VkStructureType_VK_STRUCTURE_TYPE_MEMORY_BARRIER,
            pNext: null(),
            srcAccessMask: VkAccessFlagBits_VK_ACCESS_ACCELERATION_STRUCTURE_WRITE_BIT_KHR,
            dstAccessMask: VkAccessFlagBits_VK_ACCESS_ACCELERATION_STRUCTURE_READ_BIT_KHR,
        };
        barrier(
            cb,
            VkPipelineStageFlagBits_VK_PIPELINE_STAGE_ACCELERATION_STRUCTURE_BUILD_BIT_KHR,
            VkPipelineStageFlagBits_VK_PIPELINE_STAGE_ACCELERATION_STRUCTURE_BUILD_BIT_KHR,
            0,
            1,
            &mb,
            0,
            null(),
            0,
            null(),
        );
        p_cmd_build_as(cb, 1, &tbgi, &ptr);
        check!(end_cb(cb), "vkEndCommandBuffer");
        check!(submit(q, 1, &si, null_mut()), "vkQueueSubmit");
        check!(wait_idle(q), "vkQueueWaitIdle");
        println!(
            "acceleration structures built: BLAS {} bytes, TLAS {} bytes",
            bsz.accelerationStructureSize, tsz.accelerationStructureSize
        );

        // --- shared descriptor set: TLAS + output buffer ---
        let out = ctx.make_buf(
            (N * N * 8) as u64,
            VkBufferUsageFlagBits_VK_BUFFER_USAGE_STORAGE_BUFFER_BIT,
            true,
        );
        let lb = [
            VkDescriptorSetLayoutBinding {
                binding: 0,
                descriptorType: VkDescriptorType_VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR,
                descriptorCount: 1,
                stageFlags: VkShaderStageFlagBits_VK_SHADER_STAGE_COMPUTE_BIT
                    | VkShaderStageFlagBits_VK_SHADER_STAGE_RAYGEN_BIT_KHR,
                pImmutableSamplers: null(),
            },
            VkDescriptorSetLayoutBinding {
                binding: 1,
                descriptorType: VkDescriptorType_VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
                descriptorCount: 1,
                stageFlags: VkShaderStageFlagBits_VK_SHADER_STAGE_COMPUTE_BIT
                    | VkShaderStageFlagBits_VK_SHADER_STAGE_RAYGEN_BIT_KHR,
                pImmutableSamplers: null(),
            },
        ];
        let dli = VkDescriptorSetLayoutCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
            pNext: null(),
            flags: 0,
            bindingCount: 2,
            pBindings: lb.as_ptr(),
        };
        let mut dsl: VkDescriptorSetLayout = null_mut();
        check!(create_dsl(dev, &dli, null(), &mut dsl), "vkCreateDescriptorSetLayout");
        let ps = [
            VkDescriptorPoolSize {
                type_: VkDescriptorType_VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR,
                descriptorCount: 1,
            },
            VkDescriptorPoolSize {
                type_: VkDescriptorType_VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
                descriptorCount: 1,
            },
        ];
        let dpi = VkDescriptorPoolCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO,
            pNext: null(),
            flags: 0,
            maxSets: 1,
            poolSizeCount: 2,
            pPoolSizes: ps.as_ptr(),
        };
        let mut dp: VkDescriptorPool = null_mut();
        check!(create_dp(dev, &dpi, null(), &mut dp), "vkCreateDescriptorPool");
        let dai = VkDescriptorSetAllocateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,
            pNext: null(),
            descriptorPool: dp,
            descriptorSetCount: 1,
            pSetLayouts: &dsl,
        };
        let mut ds: VkDescriptorSet = null_mut();
        check!(alloc_ds(dev, &dai, &mut ds), "vkAllocateDescriptorSets");
        let was = VkWriteDescriptorSetAccelerationStructureKHR {
            sType:
                VkStructureType_VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET_ACCELERATION_STRUCTURE_KHR,
            pNext: null(),
            accelerationStructureCount: 1,
            pAccelerationStructures: &tlas,
        };
        let dbi = VkDescriptorBufferInfo {
            buffer: out.b,
            offset: 0,
            range: u64::MAX,
        };
        let w = [
            VkWriteDescriptorSet {
                sType: VkStructureType_VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
                pNext: &was as *const _ as *const c_void,
                dstSet: ds,
                dstBinding: 0,
                dstArrayElement: 0,
                descriptorCount: 1,
                descriptorType: VkDescriptorType_VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR,
                pImageInfo: null(),
                pBufferInfo: null(),
                pTexelBufferView: null(),
            },
            VkWriteDescriptorSet {
                sType: VkStructureType_VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
                pNext: null(),
                dstSet: ds,
                dstBinding: 1,
                dstArrayElement: 0,
                descriptorCount: 1,
                descriptorType: VkDescriptorType_VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
                pImageInfo: null(),
                pBufferInfo: &dbi,
                pTexelBufferView: null(),
            },
        ];
        update_ds(dev, 2, w.as_ptr(), 0, null());
        let pli = VkPipelineLayoutCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,
            pNext: null(),
            flags: 0,
            setLayoutCount: 1,
            pSetLayouts: &dsl,
            pushConstantRangeCount: 0,
            pPushConstantRanges: null(),
        };
        let mut pl: VkPipelineLayout = null_mut();
        check!(create_pl(dev, &pli, null(), &mut pl), "vkCreatePipelineLayout");

        let mut bad = 0i32;

        // --- 1: ray query from a compute shader ---
        let mut cpci: VkComputePipelineCreateInfo = std::mem::zeroed();
        cpci.sType = VkStructureType_VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO;
        cpci.stage = VkPipelineShaderStageCreateInfo {
            sType: VkStructureType_VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            stage: VkShaderStageFlagBits_VK_SHADER_STAGE_COMPUTE_BIT,
            module: module(dev, create_sm, &SPV_RQ_COMP),
            pName: c"main".as_ptr() as *const c_char,
            pSpecializationInfo: null(),
        };
        cpci.layout = pl;
        let mut cp: VkPipeline = null_mut();
        check!(
            create_cp(dev, null_mut(), 1, &cpci, null(), &mut cp),
            "vkCreateComputePipelines"
        );
        std::ptr::write_bytes(out.map as *mut u8, 0xAB, (N * N * 8) as usize);
        check!(reset_cb(cb, 0), "vkResetCommandBuffer");
        check!(begin_cb(cb, &begin), "vkBeginCommandBuffer");
        bind_pipeline(cb, VkPipelineBindPoint_VK_PIPELINE_BIND_POINT_COMPUTE, cp);
        bind_ds(
            cb,
            VkPipelineBindPoint_VK_PIPELINE_BIND_POINT_COMPUTE,
            pl,
            0,
            1,
            &ds,
            0,
            null(),
        );
        dispatch(cb, N / 8, N / 8, 1);
        check!(end_cb(cb), "vkEndCommandBuffer");
        check!(submit(q, 1, &si, null_mut()), "vkQueueSubmit");
        check!(wait_idle(q), "vkQueueWaitIdle");
        bad += verify("ray query (compute)", out.map as *const u32);

        // --- 2: ray tracing pipeline ---
        let mut st: [VkPipelineShaderStageCreateInfo; 3] = std::mem::zeroed();
        for s in &mut st {
            s.sType = VkStructureType_VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO;
            s.pName = c"main".as_ptr() as *const c_char;
        }
        st[0].stage = VkShaderStageFlagBits_VK_SHADER_STAGE_RAYGEN_BIT_KHR;
        st[0].module = module(dev, create_sm, &SPV_RT_RGEN);
        st[1].stage = VkShaderStageFlagBits_VK_SHADER_STAGE_MISS_BIT_KHR;
        st[1].module = module(dev, create_sm, &SPV_RT_RMISS);
        st[2].stage = VkShaderStageFlagBits_VK_SHADER_STAGE_CLOSEST_HIT_BIT_KHR;
        st[2].module = module(dev, create_sm, &SPV_RT_RCHIT);
        let unused = VK_SHADER_UNUSED_KHR as u32;
        let mut g: [VkRayTracingShaderGroupCreateInfoKHR; 3] = std::mem::zeroed();
        for grp in &mut g {
            grp.sType =
                VkStructureType_VK_STRUCTURE_TYPE_RAY_TRACING_SHADER_GROUP_CREATE_INFO_KHR;
            grp.generalShader = unused;
            grp.closestHitShader = unused;
            grp.anyHitShader = unused;
            grp.intersectionShader = unused;
            grp.pShaderGroupCaptureReplayHandle = null();
        }
        g[0].type_ = VkRayTracingShaderGroupTypeKHR_VK_RAY_TRACING_SHADER_GROUP_TYPE_GENERAL_KHR;
        g[0].generalShader = 0;
        g[1].type_ = VkRayTracingShaderGroupTypeKHR_VK_RAY_TRACING_SHADER_GROUP_TYPE_GENERAL_KHR;
        g[1].generalShader = 1;
        g[2].type_ =
            VkRayTracingShaderGroupTypeKHR_VK_RAY_TRACING_SHADER_GROUP_TYPE_TRIANGLES_HIT_GROUP_KHR;
        g[2].closestHitShader = 2;
        let mut rpci: VkRayTracingPipelineCreateInfoKHR = std::mem::zeroed();
        rpci.sType = VkStructureType_VK_STRUCTURE_TYPE_RAY_TRACING_PIPELINE_CREATE_INFO_KHR;
        rpci.stageCount = 3;
        rpci.pStages = st.as_ptr();
        rpci.groupCount = 3;
        rpci.pGroups = g.as_ptr();
        rpci.maxPipelineRayRecursionDepth = 1;
        rpci.layout = pl;
        let mut rp: VkPipeline = null_mut();
        check!(
            p_create_rtp(dev, null_mut(), null_mut(), 1, &rpci, null(), &mut rp),
            "vkCreateRayTracingPipelinesKHR"
        );

        let hs = rtp.shaderGroupHandleSize;
        let ba = rtp.shaderGroupBaseAlignment;
        let align = rtp.shaderGroupHandleAlignment;
        let stride = (hs + align - 1) & !(align - 1);
        let region = (stride + ba - 1) & !(ba - 1);
        let mut handles = [0u8; 3 * 64];
        check!(
            p_group_handles(
                dev,
                rp,
                0,
                3,
                (3 * hs) as usize,
                handles.as_mut_ptr() as *mut c_void
            ),
            "vkGetRayTracingShaderGroupHandlesKHR"
        );
        let sbt = ctx.make_buf(
            (3 * region + ba) as u64,
            VkBufferUsageFlagBits_VK_BUFFER_USAGE_SHADER_BINDING_TABLE_BIT_KHR,
            true,
        );
        let sbt_base = (sbt.addr + ba as u64 - 1) & !((ba as u64) - 1);
        for i in 0..3usize {
            let off = ((sbt_base - sbt.addr) + i as u64 * region as u64) as usize;
            std::ptr::copy_nonoverlapping(
                handles.as_ptr().add(i * hs as usize),
                (sbt.map as *mut u8).add(off),
                hs as usize,
            );
        }
        let rgen = VkStridedDeviceAddressRegionKHR {
            deviceAddress: sbt_base,
            stride: region as u64,
            size: region as u64,
        };
        let miss = VkStridedDeviceAddressRegionKHR {
            deviceAddress: sbt_base + region as u64,
            stride: stride as u64,
            size: stride as u64,
        };
        let hit = VkStridedDeviceAddressRegionKHR {
            deviceAddress: sbt_base + 2 * region as u64,
            stride: stride as u64,
            size: stride as u64,
        };
        let callable = VkStridedDeviceAddressRegionKHR {
            deviceAddress: 0,
            stride: 0,
            size: 0,
        };

        std::ptr::write_bytes(out.map as *mut u8, 0xAB, (N * N * 8) as usize);
        check!(reset_cb(cb, 0), "vkResetCommandBuffer");
        check!(begin_cb(cb, &begin), "vkBeginCommandBuffer");
        bind_pipeline(cb, VkPipelineBindPoint_VK_PIPELINE_BIND_POINT_RAY_TRACING_KHR, rp);
        bind_ds(
            cb,
            VkPipelineBindPoint_VK_PIPELINE_BIND_POINT_RAY_TRACING_KHR,
            pl,
            0,
            1,
            &ds,
            0,
            null(),
        );
        p_cmd_trace(cb, &rgen, &miss, &hit, &callable, N, N, 1);
        check!(end_cb(cb), "vkEndCommandBuffer");
        check!(submit(q, 1, &si, null_mut()), "vkQueueSubmit");
        check!(wait_idle(q), "vkQueueWaitIdle");
        bad += verify("ray tracing pipeline", out.map as *const u32);

        device_wait_idle(dev);
        println!("{}", if bad != 0 { "RESULT: FAIL" } else { "RESULT: PASS" });
        std::process::exit(if bad != 0 { 1 } else { 0 });
    }
}
