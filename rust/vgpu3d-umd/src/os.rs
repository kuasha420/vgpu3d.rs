//! RAII Win32 handles and stack-buffered registry/environment reads.
//!
//! `OwnedHandle` closes its handle on `Drop`; `WaitableTimer`,
//! `AutoResetEvent` and `ThreadHandle` wrap the handle types the framebuffer
//! presenter owns.
//! `reg_dword`, `reg_sz` and `getenv_a` write into fixed stack buffers from
//! `const N` so the common config path performs zero heap allocations.

use core::ffi::{c_void, CStr};
#[cfg(target_os = "windows")]
use core::ffi::c_char;
use core::ptr::NonNull;

use crate::winapi;

/// Owned Win32 handle: `Drop` calls `CloseHandle`.
pub struct OwnedHandle(NonNull<c_void>);

// SAFETY: a Win32 handle value may be moved between threads and `CloseHandle`
// is thread-safe; ownership is unique to the `OwnedHandle`.
unsafe impl Send for OwnedHandle {}
// SAFETY: see above; `as_raw` only reads the immutable handle value.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// Takes ownership of `handle`. Returns `None` for `NULL` or
    /// `INVALID_HANDLE_VALUE` (both mean "no handle" from Win32 creators).
    ///
    /// # Safety
    /// `handle` must be a valid owned Win32 handle when it is neither `NULL`
    /// nor `INVALID_HANDLE_VALUE`; it is closed exactly once on drop.
    pub unsafe fn from_raw(handle: winapi::HANDLE) -> Option<Self> {
        if handle.is_null() || handle == winapi::INVALID_HANDLE_VALUE {
            return None;
        }
        NonNull::new(handle).map(Self)
    }

    pub fn as_raw(&self) -> winapi::HANDLE {
        self.0.as_ptr()
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        {
            // SAFETY: `self.0` is a non-null handle we own (not INVALID_HANDLE_VALUE).
            unsafe {
                winapi::CloseHandle(self.0.as_ptr());
            }
        }
    }
}

/// High-resolution waitable timer owning its handle.
pub struct WaitableTimer(OwnedHandle);

impl WaitableTimer {
    /// Creates a high-resolution waitable timer, or `None` on failure.
    pub fn new() -> Option<Self> {
        #[cfg(target_os = "windows")]
        {
            // SAFETY: null attributes/name and valid flag/access constants; the
            // returned handle is checked for null by `OwnedHandle::from_raw`.
            let handle = unsafe {
                winapi::CreateWaitableTimerExW(
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    winapi::CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    winapi::TIMER_ALL_ACCESS,
                )
            };
            // SAFETY: a fresh timer handle from CreateWaitableTimerExW is owned by us.
            unsafe { OwnedHandle::from_raw(handle) }.map(Self)
        }
        #[cfg(not(target_os = "windows"))]
        {
            None
        }
    }

    /// Sets the timer to expire after `us` microseconds and blocks until it
    /// fires. Returns `false` if scheduling the timer failed.
    pub fn wait_us(&self, _us: u32) -> bool {
        #[cfg(target_os = "windows")]
        {
            let due: i64 = -(i64::from(_us) * 10); // relative time in 100 ns units
            // SAFETY: `self.0` is a valid timer handle, `due` is a valid stack
            // pointer and the completion args are null.
            unsafe {
                if winapi::SetWaitableTimer(
                    self.0.as_raw(),
                    &due,
                    0,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    0,
                ) != 0
                {
                    // SAFETY: `self.0` is the timer handle just armed above.
                    winapi::WaitForSingleObject(self.0.as_raw(), winapi::INFINITE) == 0
                } else {
                    false
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self.0.as_raw();
            false
        }
    }
}

/// Auto-reset Windows event owning its handle; used by the framebuffer worker
/// to sleep until a fence `SetEventOnCompletion` signals completion.
pub struct AutoResetEvent(OwnedHandle);

impl AutoResetEvent {
    /// Creates an unnamed auto-reset event, initially non-signalled, or `None`
    /// on failure.
    pub fn new() -> Option<Self> {
        #[cfg(target_os = "windows")]
        {
            // SAFETY: null attributes/name, manual-reset off (auto-reset) and
            // non-signalled initial state; the returned handle is checked by
            // `OwnedHandle::from_raw`.
            let handle = unsafe {
                winapi::CreateEventW(
                    core::ptr::null_mut(),
                    0, // manual reset off: auto-reset event
                    0, // initial state: non-signalled
                    core::ptr::null(),
                )
            };
            // SAFETY: a fresh event handle from CreateEventW is owned by us.
            unsafe { OwnedHandle::from_raw(handle) }.map(Self)
        }
        #[cfg(not(target_os = "windows"))]
        {
            None
        }
    }

    /// Raw Win32 event handle for `SetEventOnCompletion`.
    pub fn as_raw(&self) -> winapi::HANDLE {
        self.0.as_raw()
    }

    /// Blocks until the event is signalled or `ms` milliseconds elapse; returns
    /// the `WaitForSingleObject` result (`WAIT_OBJECT_0` / `WAIT_TIMEOUT` / ...).
    pub fn wait_ms(&self, _ms: u32) -> u32 {
        #[cfg(target_os = "windows")]
        {
            // SAFETY: `self.0` is a valid event handle and `ms` is a bounded ms
            // timeout.
            unsafe { winapi::WaitForSingleObject(self.0.as_raw(), _ms) }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self.0.as_raw();
            winapi::WAIT_FAILED
        }
    }
}

/// Owning wrapper around a worker thread handle: `join` waits for exit and
/// `Drop` closes the handle.
pub struct ThreadHandle(OwnedHandle);

impl ThreadHandle {
    /// Takes ownership of a thread handle returned by `CreateThread`.
    ///
    /// # Safety
    /// `handle` must be a valid thread handle owned by the caller.
    pub unsafe fn from_raw(handle: winapi::HANDLE) -> Option<Self> {
        // SAFETY: forwarded from the caller; null/invalid become None.
        unsafe { OwnedHandle::from_raw(handle) }.map(Self)
    }

    /// Blocks until the thread terminates.
    pub fn join(&self) {
        #[cfg(target_os = "windows")]
        {
            // SAFETY: `self.0` is a valid thread handle; INFINITE wait takes no
            // pointer arguments.
            unsafe {
                winapi::WaitForSingleObject(self.0.as_raw(), winapi::INFINITE);
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self.0.as_raw();
        }
    }
}

/// UTF-8 text (or raw bytes) held in a fixed-size stack buffer.
pub struct FixedStr<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> FixedStr<N> {
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    pub fn as_str(&self) -> Option<&str> {
        core::str::from_utf8(self.as_bytes()).ok()
    }
}

/// `GetEnvironmentVariableA(name)` into a stack buffer of `N` bytes.
/// `None` when unset or too long for the buffer (zero heap allocation).
pub fn getenv_a<const N: usize>(name: &CStr) -> Option<FixedStr<N>> {
    #[cfg(target_os = "windows")]
    {
        let mut buf = [0u8; N];
        // SAFETY: `name` is NUL-terminated and `buf` is N writable bytes.
        let n = unsafe {
            winapi::GetEnvironmentVariableA(name.as_ptr(), buf.as_mut_ptr() as *mut c_char, N as u32)
        };
        if n == 0 || n as usize > N {
            return None;
        }
        let end = buf[..n as usize]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(n as usize);
        Some(FixedStr { buf, len: end })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = name;
        None
    }
}

/// Reads `HKLM\SOFTWARE\vgpu\<name>` as a `REG_DWORD`, `None` if absent.
pub fn reg_dword_opt(name: &CStr) -> Option<u32> {
    #[cfg(target_os = "windows")]
    {
        let mut v: u32 = 0;
        let mut n: u32 = 4;
        // SAFETY: `name` is NUL-terminated, the subkey is a static literal and
        // `&mut v` / `&mut n` are valid out-pointers.
        let st = unsafe {
            winapi::RegGetValueA(
                winapi::HKEY_LOCAL_MACHINE,
                c"SOFTWARE\\vgpu".as_ptr(),
                name.as_ptr(),
                winapi::RRF_RT_REG_DWORD | winapi::RRF_SUBKEY_WOW6464KEY,
                core::ptr::null_mut(),
                &mut v as *mut u32 as *mut c_void,
                &mut n,
            )
        };
        if st == winapi::ERROR_SUCCESS {
            Some(v)
        } else {
            None
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = name;
        None
    }
}

/// Reads `HKLM\SOFTWARE\vgpu\<name>` as a `REG_DWORD`, returning `def` if
/// missing (mirrors `vgpu_reg_dword`). Zero heap allocation.
pub fn reg_dword(name: &CStr, def: u32) -> u32 {
    reg_dword_opt(name).unwrap_or(def)
}

/// Reads `HKLM\SOFTWARE\vgpu\<name>` as a `REG_SZ` into a stack buffer of `N`
/// bytes; `None` when missing, empty, or too long for the buffer.
pub fn reg_sz<const N: usize>(name: &CStr) -> Option<FixedStr<N>> {
    #[cfg(target_os = "windows")]
    {
        let mut buf = [0u8; N];
        let mut n: u32 = N as u32;
        // SAFETY: `name` is NUL-terminated, the subkey is a static literal, `buf`
        // is N writable bytes and `&mut n` is a valid size out-pointer.
        let st = unsafe {
            winapi::RegGetValueA(
                winapi::HKEY_LOCAL_MACHINE,
                c"SOFTWARE\\vgpu".as_ptr(),
                name.as_ptr(),
                winapi::RRF_RT_REG_SZ | winapi::RRF_SUBKEY_WOW6464KEY,
                core::ptr::null_mut(),
                buf.as_mut_ptr() as *mut c_void,
                &mut n,
            )
        };
        if st != winapi::ERROR_SUCCESS || buf[0] == 0 {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(N);
        Some(FixedStr { buf, len: end })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = name;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_handle_rejects_null_and_invalid() {
        // SAFETY: null and INVALID_HANDLE_VALUE are rejected before any wrap,
        // so nothing is ever closed here.
        unsafe {
            assert!(OwnedHandle::from_raw(core::ptr::null_mut()).is_none());
            assert!(OwnedHandle::from_raw(winapi::INVALID_HANDLE_VALUE).is_none());
        }
        // SAFETY: same rejection contract for the thread wrapper.
        unsafe {
            assert!(ThreadHandle::from_raw(core::ptr::null_mut()).is_none());
            assert!(ThreadHandle::from_raw(winapi::INVALID_HANDLE_VALUE).is_none());
        }
    }

    #[test]
    fn fixed_str_bounds_and_utf8() {
        let bytes = FixedStr::<8> { buf: [b'a', b'b', 0, 0, 0, 0, 0, 0], len: 2 };
        assert_eq!(bytes.as_bytes(), b"ab");
        assert_eq!(bytes.as_str(), Some("ab"));
        let bad = FixedStr::<4> { buf: [0xff, 0, 0, 0], len: 1 };
        assert_eq!(bad.as_str(), None);
    }
}
