//! Shared support for the Rust ports of the `src/umd` guest test programs.
//!
//! `util` — Win32 windowing, timers, UTF-16 helpers.
//! `vk`   — runtime `vulkan-1.dll` loader over the bindgen `vgpu3d-vk` types.

#![allow(clippy::missing_safety_doc)]

pub mod cl;
pub mod data;
pub mod tear;
pub mod util;
pub mod vk;
