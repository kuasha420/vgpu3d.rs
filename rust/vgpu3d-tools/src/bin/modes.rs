//! Rust port of `src/umd/modes/modes.c`.
//! Usage: modes              list unique WxH modes (32 bpp) and the current mode
//!        modes W H          switch to WxH (not persisted), print the result

use std::process::exit;
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExA, DEVMODEA, EnumDisplaySettingsA, ENUM_CURRENT_SETTINGS,
    ENUM_DISPLAY_SETTINGS_MODE, DISP_CHANGE_BADMODE, DISP_CHANGE_SUCCESSFUL, DM_BITSPERPEL,
    DM_PELSHEIGHT, DM_PELSWIDTH, CDS_TYPE,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut dm = DEVMODEA {
        dmSize: std::mem::size_of::<DEVMODEA>() as u16,
        ..Default::default()
    };
    let mut setmode = false;
    if args.len() == 3 {
        setmode = true;
        dm.dmPelsWidth = args[1].parse().unwrap_or(0);
        dm.dmPelsHeight = args[2].parse().unwrap_or(0);
        dm.dmBitsPerPel = 32;
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL;
        // SAFETY: ChangeDisplaySettingsExA takes a valid DEVMODEA pointer.
        let r = unsafe { ChangeDisplaySettingsExA(None, Some(&dm as *const _), None, CDS_TYPE(0), None) };
        let rs = if r == DISP_CHANGE_SUCCESSFUL {
            "ok"
        } else if r == DISP_CHANGE_BADMODE {
            "BADMODE"
        } else {
            "failed"
        };
        println!("set {}x{} -> {} ({})", dm.dmPelsWidth, dm.dmPelsHeight, r.0, rs);
        std::thread::sleep(std::time::Duration::from_millis(3000));
    } else {
        let mut last_w = 0u32;
        let mut last_h = 0u32;
        let mut i = 0u32;
        loop {
            // SAFETY: EnumDisplaySettingsA fills the DEVMODEA we pass; i is the mode index.
            let ok = unsafe { EnumDisplaySettingsA(None, ENUM_DISPLAY_SETTINGS_MODE(i), &mut dm) }.as_bool();
            if !ok {
                break;
            }
            if dm.dmBitsPerPel != 32
                || (dm.dmPelsWidth == last_w && dm.dmPelsHeight == last_h)
            {
                i += 1;
                continue;
            }
            println!(
                "mode {}x{} @{}",
                dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency
            );
            last_w = dm.dmPelsWidth;
            last_h = dm.dmPelsHeight;
            i += 1;
        }
    }
    // SAFETY: EnumDisplaySettingsA with ENUM_CURRENT_SETTINGS fills dm.
    if unsafe { EnumDisplaySettingsA(None, ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() {
        println!("current {}x{}", dm.dmPelsWidth, dm.dmPelsHeight);
    }
    let _ = (setmode, exit);
}
