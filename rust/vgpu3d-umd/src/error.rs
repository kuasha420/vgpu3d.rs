//! Typed `HRESULT` (`Hr`) and `NTSTATUS` (`NtStatus`) wrappers.
//!
//! Small zero-cost newtypes over the raw Win32 status integers so COM, DXGI
//! and D3DKMT calls can be checked with `Hr::check(...)?` / `?` instead of
//! ad-hoc `failed(hr)` / `nt_success(st)` tests. The raw constants stay in
//! `winapi` for the existing call sites.

use core::fmt;

use crate::winapi;

/// `HRESULT`: `>= 0` is success (including `S_FALSE`), `< 0` is failure.
#[repr(transparent)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Hr(pub i32);

impl Hr {
    pub const OK: Self = Self(0);
    pub const S_OK: Self = Self(winapi::S_OK);
    pub const S_FALSE: Self = Self(winapi::S_FALSE);
    pub const E_NOTIMPL: Self = Self(winapi::E_NOTIMPL);
    pub const E_NOINTERFACE: Self = Self(winapi::E_NOINTERFACE);
    pub const E_POINTER: Self = Self(winapi::E_POINTER);
    pub const E_FAIL: Self = Self(winapi::E_FAIL);
    pub const E_UNEXPECTED: Self = Self(winapi::E_UNEXPECTED);
    pub const E_OUTOFMEMORY: Self = Self(winapi::E_OUTOFMEMORY);
    pub const E_INVALIDARG: Self = Self(winapi::E_INVALIDARG);

    pub const fn new(raw: i32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> i32 {
        self.0
    }

    pub const fn is_ok(self) -> bool {
        self.0 >= 0
    }

    pub const fn is_err(self) -> bool {
        self.0 < 0
    }

    /// `Ok(())` for any success code, `Err(Hr)` for a failure code.
    pub fn check(raw: i32) -> Result<(), Self> {
        if raw >= 0 {
            Ok(())
        } else {
            Err(Self(raw))
        }
    }

    /// `HRESULT_FROM_WIN32(code)`.
    pub const fn from_win32(code: u32) -> Self {
        Self(winapi::hresult_from_win32(code))
    }
}

impl From<i32> for Hr {
    fn from(raw: i32) -> Self {
        Self(raw)
    }
}

impl From<Hr> for i32 {
    fn from(hr: Hr) -> i32 {
        hr.0
    }
}

impl fmt::Display for Hr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:08x}", self.0 as u32)
    }
}

/// `NTSTATUS`: `>= 0` is success.
#[repr(transparent)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NtStatus(pub i32);

impl NtStatus {
    pub const SUCCESS: Self = Self(0);
    /// `STATUS_DEVICE_REMOVED` (0xC00002B6): the device was removed / reset.
    pub const DEVICE_REMOVED: Self = Self(0xC000_02B6u32 as i32);
    /// `STATUS_GRAPHICS_PRESENT_OCCLUDED` (0xC01E0006): display device lost.
    pub const GRAPHICS_PRESENT_OCCLUDED: Self = Self(0xC01E_0006u32 as i32);

    pub const fn new(raw: i32) -> Self {
        Self(raw)
    }

    /// True when this status says the D3DKMT adapter/device was lost.
    pub const fn is_device_lost(self) -> bool {
        self.0 == Self::DEVICE_REMOVED.0 || self.0 == Self::GRAPHICS_PRESENT_OCCLUDED.0
    }

    pub const fn raw(self) -> i32 {
        self.0
    }

    pub const fn is_success(self) -> bool {
        self.0 >= 0
    }

    pub const fn is_err(self) -> bool {
        self.0 < 0
    }

    pub fn check(raw: i32) -> Result<(), Self> {
        if raw >= 0 {
            Ok(())
        } else {
            Err(Self(raw))
        }
    }
}

impl fmt::Display for NtStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:08x}", self.0 as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hr_check_classifies_success_codes() {
        assert_eq!(Hr::check(0), Ok(()));
        assert_eq!(Hr::check(1), Ok(())); // S_FALSE
        assert_eq!(Hr::check(winapi::S_OK), Ok(()));
        assert_eq!(Hr::check(winapi::E_FAIL), Err(Hr::E_FAIL));
        assert_eq!(Hr::check(winapi::E_NOINTERFACE), Err(Hr::E_NOINTERFACE));
    }

    #[test]
    fn hr_ok_and_error_predicates_and_roundtrip() {
        assert!(Hr::OK.is_ok() && !Hr::OK.is_err());
        assert!(Hr::E_POINTER.is_err() && !Hr::E_POINTER.is_ok());
        assert_eq!(i32::from(Hr::E_FAIL), winapi::E_FAIL);
        assert_eq!(Hr::from(0x8000_4005u32 as i32), Hr::E_FAIL);
        assert_eq!(Hr::OK, Hr(0));
        assert_eq!(Hr::from_win32(5), Hr(0x8007_0005u32 as i32));
    }

    #[test]
    fn hr_display_is_hex() {
        assert_eq!(format!("{}", Hr::E_FAIL), "0x80004005");
        assert_eq!(format!("{}", Hr::OK), "0x00000000");
    }

    #[test]
    fn ntstatus_success_is_non_negative() {
        assert!(NtStatus::SUCCESS.is_success());
        assert!(NtStatus(0x4000_0000u32 as i32).is_success());
        assert!(NtStatus(0xC000_0022u32 as i32).is_err());
        assert_eq!(NtStatus::check(0), Ok(()));
        assert_eq!(
            NtStatus::check(0xC000_0022u32 as i32),
            Err(NtStatus(0xC000_0022u32 as i32))
        );
        assert!(NtStatus::check(1).is_ok());
        assert!(NtStatus::check(-1).is_err());
    }

    #[test]
    fn ntstatus_device_lost_classifies_removed_and_occluded() {
        assert!(NtStatus::DEVICE_REMOVED.is_device_lost());
        assert!(NtStatus::GRAPHICS_PRESENT_OCCLUDED.is_device_lost());
        assert!(!NtStatus::SUCCESS.is_device_lost());
        assert!(!NtStatus(0xC000_0008u32 as i32).is_device_lost()); // INVALID_HANDLE
    }
}
