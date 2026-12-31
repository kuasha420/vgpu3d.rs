//! Rust port of `src/umd/vkprops/vkprops.c` — Vulkan features/format
//! capabilities DXVK relies on, as the guest's Venus device reports them.

use core::ffi::c_void;

use vgpu3d_vk::*;
use vgpu3d_tools::vk::*;

fn f(name: &str, val: u32) {
    println!("  {:<40} {}", name, val);
}

unsafe fn fmt(pd: VkPhysicalDevice, lib: &VkLib, inst: VkInstance, fmt: VkFormat, name: &str) {
    let get_fmt: FnGetPhysicalDeviceFormatProperties =
        lib.proc(inst, "vkGetPhysicalDeviceFormatProperties").unwrap();
    let mut p: VkFormatProperties = std::mem::zeroed();
    get_fmt(pd, fmt, &mut p);
    let o = p.optimalTilingFeatures;
    println!(
        "  {:<28} sampled={} filter={} storage={} color={} blend={} (optimal 0x{:08x})",
        name,
        u32::from((o & VkFormatFeatureFlagBits_VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT) != 0),
        u32::from((o & VkFormatFeatureFlagBits_VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT) != 0),
        u32::from((o & VkFormatFeatureFlagBits_VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT) != 0),
        u32::from((o & VkFormatFeatureFlagBits_VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT) != 0),
        u32::from((o & VkFormatFeatureFlagBits_VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT) != 0),
        o
    );
}

fn main() {
    // SAFETY: Vulkan loader entry points are resolved and called with ABI structs.
    unsafe {
        let lib = match VkLib::load() {
            Some(l) => l,
            None => {
                println!("[FAIL] vkCreateInstance");
                std::process::exit(1);
            }
        };
        let (inst, destroy_inst) = match create_instance(&lib, "vkprops", 1, VK_API_VERSION_1_3) {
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
        let get_mp: FnGetPhysicalDeviceMemoryProperties =
            lib.proc(inst, "vkGetPhysicalDeviceMemoryProperties").unwrap();
        let get_f2: FnGetPhysicalDeviceFeatures2 =
            lib.proc(inst, "vkGetPhysicalDeviceFeatures2").unwrap();

        let mut n: u32 = 1;
        let mut pd: VkPhysicalDevice = std::ptr::null_mut();
        enumerate(inst, &mut n, &mut pd);
        if n == 0 {
            println!("[FAIL] no device");
            std::process::exit(1);
        }
        let mut props: VkPhysicalDeviceProperties = std::mem::zeroed();
        get_props(pd, &mut props);
        let dev_name = std::ffi::CStr::from_ptr(props.deviceName.as_ptr())
            .to_string_lossy()
            .into_owned();
        println!(
            "{} api {}.{}.{}",
            dev_name,
            vk_major(props.apiVersion),
            vk_minor(props.apiVersion),
            vk_patch(props.apiVersion)
        );

        let mut cbc: VkPhysicalDeviceCustomBorderColorFeaturesEXT = std::mem::zeroed();
        cbc.sType =
            VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CUSTOM_BORDER_COLOR_FEATURES_EXT;
        let mut rb2: VkPhysicalDeviceRobustness2FeaturesEXT = std::mem::zeroed();
        rb2.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_EXT;
        rb2.pNext = &mut cbc as *mut _ as *mut c_void;
        let mut dce: VkPhysicalDeviceDepthClipEnableFeaturesEXT = std::mem::zeroed();
        dce.sType =
            VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_CLIP_ENABLE_FEATURES_EXT;
        dce.pNext = &mut rb2 as *mut _ as *mut c_void;
        let mut v13: VkPhysicalDeviceVulkan13Features = std::mem::zeroed();
        v13.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES;
        v13.pNext = &mut dce as *mut _ as *mut c_void;
        let mut v12: VkPhysicalDeviceVulkan12Features = std::mem::zeroed();
        v12.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES;
        v12.pNext = &mut v13 as *mut _ as *mut c_void;
        let mut f2: VkPhysicalDeviceFeatures2 = std::mem::zeroed();
        f2.sType = VkStructureType_VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2;
        f2.pNext = &mut v12 as *mut _ as *mut c_void;
        get_f2(pd, &mut f2);
        let feats = f2.features;
        println!("core:");
        f("robustBufferAccess", feats.robustBufferAccess as u32);
        f("imageCubeArray", feats.imageCubeArray as u32);
        f("independentBlend", feats.independentBlend as u32);
        f("geometryShader", feats.geometryShader as u32);
        f("tessellationShader", feats.tessellationShader as u32);
        f("sampleRateShading", feats.sampleRateShading as u32);
        f("dualSrcBlend", feats.dualSrcBlend as u32);
        f("depthClamp", feats.depthClamp as u32);
        f("depthBiasClamp", feats.depthBiasClamp as u32);
        f("samplerAnisotropy", feats.samplerAnisotropy as u32);
        f("textureCompressionBC", feats.textureCompressionBC as u32);
        f("occlusionQueryPrecise", feats.occlusionQueryPrecise as u32);
        f("vertexPipelineStoresAndAtomics", feats.vertexPipelineStoresAndAtomics as u32);
        f("fragmentStoresAndAtomics", feats.fragmentStoresAndAtomics as u32);
        f("shaderImageGatherExtended", feats.shaderImageGatherExtended as u32);
        f("shaderStorageImageExtendedFormats", feats.shaderStorageImageExtendedFormats as u32);
        f("shaderStorageImageReadWithoutFormat", feats.shaderStorageImageReadWithoutFormat as u32);
        f("shaderStorageImageWriteWithoutFormat", feats.shaderStorageImageWriteWithoutFormat as u32);
        f("shaderClipDistance", feats.shaderClipDistance as u32);
        f("shaderCullDistance", feats.shaderCullDistance as u32);
        f("shaderFloat64", feats.shaderFloat64 as u32);
        f("shaderInt64", feats.shaderInt64 as u32);
        f("shaderInt16", feats.shaderInt16 as u32);
        f("variableMultisampleRate", feats.variableMultisampleRate as u32);
        println!("1.2/1.3:");
        f("shaderFloat16", v12.shaderFloat16 as u32);
        f("descriptorIndexing", v12.descriptorIndexing as u32);
        f("samplerMirrorClampToEdge", v12.samplerMirrorClampToEdge as u32);
        f("timelineSemaphore", v12.timelineSemaphore as u32);
        f("bufferDeviceAddress", v12.bufferDeviceAddress as u32);
        f("vulkanMemoryModel", v12.vulkanMemoryModel as u32);
        f("shaderDemoteToHelperInvocation", v13.shaderDemoteToHelperInvocation as u32);
        f("robustImageAccess", v13.robustImageAccess as u32);
        f("maintenance4", v13.maintenance4 as u32);
        println!("ext:");
        f("depthClipEnable", dce.depthClipEnable as u32);
        f("robustBufferAccess2", rb2.robustBufferAccess2 as u32);
        f("robustImageAccess2", rb2.robustImageAccess2 as u32);
        f("nullDescriptor", rb2.nullDescriptor as u32);
        f("customBorderColors", cbc.customBorderColors as u32);
        f("customBorderColorWithoutFormat", cbc.customBorderColorWithoutFormat as u32);
        println!("formats:");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_B10G11R11_UFLOAT_PACK32, "R11G11B10_FLOAT");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_R16G16B16A16_SFLOAT, "R16G16B16A16_FLOAT");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_R32G32B32A32_SFLOAT, "R32G32B32A32_FLOAT");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_A2B10G10R10_UNORM_PACK32, "R10G10B10A2_UNORM");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_R16G16_SFLOAT, "R16G16_FLOAT");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_R32_UINT, "R32_UINT");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_BC6H_UFLOAT_BLOCK, "BC6H_UF16");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_BC6H_SFLOAT_BLOCK, "BC6H_SF16");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_BC7_UNORM_BLOCK, "BC7_UNORM");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_BC5_UNORM_BLOCK, "BC5_UNORM");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_E5B9G9R9_UFLOAT_PACK32, "R9G9B9E5_SHAREDEXP");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_D32_SFLOAT, "D32_FLOAT");
        fmt(pd, &lib, inst, VkFormat_VK_FORMAT_D24_UNORM_S8_UINT, "D24S8");

        let mut mp: VkPhysicalDeviceMemoryProperties = std::mem::zeroed();
        get_mp(pd, &mut mp);
        println!("memory heaps:");
        for (i, h) in mp
            .memoryHeaps
            .iter()
            .enumerate()
            .take(mp.memoryHeapCount as usize)
        {
            println!(
                "  heap {}: {} MiB flags 0x{:x}",
                i,
                h.size >> 20,
                h.flags
            );
        }
        println!("memory types (DL=device-local HV=host-visible HC=coherent CA=cached):");
        for (i, t) in mp
            .memoryTypes
            .iter()
            .enumerate()
            .take(mp.memoryTypeCount as usize)
        {
            let fl = t.propertyFlags;
            println!(
                "  type {} heap {}:{}{}{}{}",
                i,
                t.heapIndex,
                if fl & 1 != 0 { " DL" } else { "" },
                if fl & 2 != 0 { " HV" } else { "" },
                if fl & 4 != 0 { " HC" } else { "" },
                if fl & 8 != 0 { " CA" } else { "" }
            );
        }
        let l = props.limits;
        println!("limits:");
        f("maxImageDimension3D", l.maxImageDimension3D);
        f("maxImageArrayLayers", l.maxImageArrayLayers);
        f("maxSamplerAllocationCount", l.maxSamplerAllocationCount);
        f("maxPerStageDescriptorSampledImages", l.maxPerStageDescriptorSampledImages);
        f("maxPerStageDescriptorStorageImages", l.maxPerStageDescriptorStorageImages);
        f("maxComputeSharedMemorySize", l.maxComputeSharedMemorySize);
        f("maxSamplerAnisotropy", l.maxSamplerAnisotropy as u32);
        destroy_inst(inst, std::ptr::null());
        lib.unload();
    }
}
