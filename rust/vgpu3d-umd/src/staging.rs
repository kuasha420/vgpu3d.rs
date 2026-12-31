//! Host-gated LINEAR present back buffers (P3): whether the host Vulkan driver
//! can render into a pitch-linear (DRM_FORMAT_MOD_LINEAR) shared 2D colour
//! image. AMD RADV can; NVIDIA raises a graphics-class error (Xid 69) on linear
//! colour render targets, so the gate stays off there and the private optimal
//! back buffer + shared LINEAR companion path is kept.
//!
//! `HKLM\SOFTWARE\vgpu LinearBackbuffer` (REG_DWORD) overrides the auto probe:
//! 0 = never, 1 = always, absent = probe the host Vulkan physical device
//! through the in-process DXVK device's IDXGIVkInteropDevice1.
//!
//! Port of `vgpuHostCanRenderLinear` from `vgpu_triton_backend.c`.

use core::ffi::c_void;
use core::mem::zeroed;
use std::sync::OnceLock;

use vgpu3d_abi::triton as tr;

use crate::com;
use crate::tr_log;
use crate::winapi;

/// Leading part of `VkPhysicalDeviceProperties`; the tail is reserved so the
/// ICD's full write stays inside the buffer (fields after `deviceName` are not
/// read here).
#[repr(C)]
struct VkPhysicalDevicePropertiesHead {
    api_version: u32,
    driver_version: u32,
    vendor_id: u32,
    device_id: u32,
    device_type: u32,
    device_name: [u8; 256],
    pipeline_cache_uuid: [u8; 16],
    rest: [u8; 1024],
}

type PfnGetPhysicalDeviceProperties =
    unsafe extern "system" fn(*mut c_void, *mut VkPhysicalDevicePropertiesHead);

/// Cached per-process answer; `OnceLock::get_or_init` blocks concurrent
/// callers until the probe completes, so no thread ever observes an interim
/// "not yet" value while another is probing Vulkan.
static CAN: OnceLock<bool> = OnceLock::new();

/// AMD's RADV is the only host driver known to render into a pitch-linear
/// colour image without raising a graphics-class error (Xid 69 on NVIDIA).
fn is_linear_capable_host(vendor_id: u32, device_name: &str) -> bool {
    vendor_id == 0x1002
        && (device_name.contains("AMD")
            || device_name.contains("RADV")
            || device_name.contains("Radeon"))
}

unsafe fn probe_linear(p_d: *mut tr::TRITON_DEVICE) -> bool {
    if let Some(on) = crate::config::config().linear_backbuffer {
        // Forced via HKLM\SOFTWARE\vgpu LinearBackbuffer; the override is
        // logged once from `config::load`.
        return on;
    }
    let mut can = false;
    if !p_d.is_null() {
        // SAFETY: p_d is non-null and points to the caller's live device.
        let dev1_raw = unsafe { (*p_d).pDev1 };
        if !dev1_raw.is_null() {
            // SAFETY: dev1_raw is a live COM device pointer; QI returns an
            // owning reference to IDXGIVkInteropDevice1.
            if let Ok(interop) = unsafe {
                com::query_interface::<com::VkInteropDevice1>(dev1_raw as *mut c_void)
            } {
                // SAFETY: interop is the live IDXGIVkInteropDevice1 object.
                let ivtbl = unsafe { interop.as_vtbl() };
                let mut inst: *mut c_void = core::ptr::null_mut();
                let mut pd: *mut c_void = core::ptr::null_mut();
                let mut vkdev: *mut c_void = core::ptr::null_mut();
                // SAFETY: reads the get_vulkan_handles slot from the live
                // interop object.
                if let Some(gvh) = ivtbl.get_vulkan_handles {
                    // SAFETY: writes the Vulkan handles to valid local
                    // out-pointers.
                    unsafe { gvh(interop.raw(), &mut inst, &mut pd, &mut vkdev) };
                }
                let gpd: Option<PfnGetPhysicalDeviceProperties> =
                    crate::bridge::vk_get_instance_proc_addr().and_then(|f| {
                        if !inst.is_null() && !pd.is_null() {
                            // SAFETY: f is the resolved vkGetInstanceProcAddr
                            // entry point and inst is the live Vulkan instance.
                            unsafe {
                                winapi::pfn_from_addr::<PfnGetPhysicalDeviceProperties>(
                                    f(inst, c"vkGetPhysicalDeviceProperties".as_ptr()),
                                )
                            }
                        } else {
                            None
                        }
                    });
                if let Some(gpd) = gpd {
                    // SAFETY: zero-initialises this POD C struct/stack buffer.
                    let mut props: VkPhysicalDevicePropertiesHead = unsafe { zeroed() };
                    // SAFETY: gpd is the resolved Vulkan entry point and pd
                    // is the physical-device handle from the DXVK interop.
                    unsafe { gpd(pd, &mut props) };
                    let end = props
                        .device_name
                        .iter()
                        .position(|&b| b == 0)
                        .unwrap_or(props.device_name.len());
                    let name = String::from_utf8_lossy(props.device_name.get(..end).unwrap_or(&[]));
                    if is_linear_capable_host(props.vendor_id, &name) {
                        can = true;
                    }
                    tr_log!(
                        "vgpu: host vulkan vendor=0x{:04x} device=\"{}\" linear={}",
                        props.vendor_id,
                        name,
                        if can { 1 } else { 0 }
                    );
                } else {
                    tr_log!(
                        "vgpu: linear probe unavailable (inst={:p} pd={:p})",
                        inst,
                        pd
                    );
                }
                // `interop` drops here, releasing the QueryInterface reference.
            }
        }
    }
    can
}

#[no_mangle]
pub unsafe extern "C" fn vgpuHostCanRenderLinear(p_d: *mut tr::TRITON_DEVICE) -> i32 {
    // SAFETY: get_or_init runs the probe exactly once and blocks concurrent
    // callers until it finishes; p_d validity is the FFI caller's contract.
    if *CAN.get_or_init(|| unsafe { probe_linear(p_d) }) {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn linear_capable_host_matches_amd_only() {
        assert!(is_linear_capable_host(0x1002, "AMD Radeon RX 7900"));
        assert!(is_linear_capable_host(0x1002, "RADV Rembrandt"));
        assert!(is_linear_capable_host(0x1002, "Radeon 780M"));
        assert!(!is_linear_capable_host(0x1002, "NVIDIA GeForce"));
        assert!(!is_linear_capable_host(0x10de, "AMD Radeon"));
    }

    #[test]
    fn once_lock_runs_probe_once_and_blocks_callers() {
        static SLOT: OnceLock<bool> = OnceLock::new();
        static CALLS: AtomicU32 = AtomicU32::new(0);
        let handles: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    *SLOT.get_or_init(|| {
                        CALLS.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        true
                    })
                })
            })
            .collect();
        for h in handles {
            assert!(h.join().unwrap(), "every caller must see the completed result");
        }
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }
}
