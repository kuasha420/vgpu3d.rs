//! Win32 helpers shared by the tools (window, message pump, QPC timing).

use core::ffi::c_void;
use std::sync::OnceLock;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, MEM_RESERVE, VirtualQuery};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::SystemInformation::{GetTickCount, GetTickCount64};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExA, CreateWindowExW, DefWindowProcA, DefWindowProcW, DestroyWindow,
    DispatchMessageA, DispatchMessageW, GetClientRect, LoadCursorW, PeekMessageA, PeekMessageW,
    PostQuitMessage, RegisterClassA, RegisterClassW, ShowWindow, TranslateMessage, WNDCLASSA,
    WNDCLASSW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY, WM_ERASEBKGND, IDC_ARROW, PM_REMOVE,
    SW_SHOW, WS_OVERLAPPEDWINDOW,
};

static QPF: OnceLock<i64> = OnceLock::new();

pub fn qpf() -> i64 {
    *QPF.get_or_init(|| {
        let mut f = 0i64;
        // SAFETY: QueryPerformanceFrequency writes through a valid stack pointer.
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        if f == 0 {
            1
        } else {
            f
        }
    })
}

pub fn qpc() -> i64 {
    let mut t = 0i64;
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
    }
    t
}

pub fn now_ms() -> f64 {
    let mut t = 0i64;
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
    }
    t as f64 * 1000.0 / qpf() as f64
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_str(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn make_window(title: &str, w: i32, h: i32) -> HWND {
    static REG: OnceLock<()> = OnceLock::new();
    let title_z = wide(title);
    // SAFETY: registers the window class and creates the tool window via Win32; handles are checked.
    unsafe {
        let _ = REG.get_or_init(|| {
            let cls = wide("VgpuToolsWnd");
            let hm = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
                .unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: HINSTANCE(hm.0),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });
        let cls = wide("VgpuToolsWnd");
        let hm = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
            .unwrap_or_default();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls.as_ptr()),
            PCWSTR(title_z.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            w,
            h,
            None,
            None,
            Some(HINSTANCE(hm.0)),
            None,
        )
        .unwrap_or_default();
        let _ = ShowWindow(hwnd, SW_SHOW);
        hwnd
    }
}

pub fn pump_msgs(hwnd: HWND) {
    // SAFETY: pumps messages for a live HWND with a valid MSG buffer.
    unsafe {
        let mut msg = std::mem::zeroed();
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
}

pub fn destroy_window(hwnd: HWND) {
    // SAFETY: destroys the window created by make_window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// `DefWindowProcW` re-export so callers can keep a message handler if needed.
pub fn def_window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: forwards the message to the default window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn cstr(ptr: *const u8) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: caller passes a NUL-terminated byte string.
    unsafe { std::ffi::CStr::from_ptr(ptr as *const core::ffi::c_char) }
        .to_string_lossy()
        .into_owned()
}

/// Empty ignore for raw handle types.
pub fn _void_use(_: *mut c_void) {}

fn narrow(s: &str) -> Vec<u8> {
    s.bytes().chain(std::iter::once(0)).collect()
}

/// ANSI window procedure that only defers to `DefWindowProcA` (d3d9test).
unsafe extern "system" fn plain_wnd_proc_a(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcA(hwnd, msg, wparam, lparam)
}

/// ANSI window procedure that posts WM_QUIT on WM_DESTROY (tearcheck family).
unsafe extern "system" fn quit_wnd_proc_a(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    DefWindowProcA(hwnd, msg, wparam, lparam)
}

/// Register an ANSI window class and create/show one window, like the C
/// `RegisterClassA` + `CreateWindowExA` pattern used by the windowed tools.
#[allow(clippy::too_many_arguments)]
pub fn make_window_ansi(
    class_name: &str,
    title: &str,
    ex_style: WINDOW_EX_STYLE,
    style: WINDOW_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    quit_on_destroy: bool,
) -> HWND {
    let cls = narrow(class_name);
    let title_z = narrow(title);
    // SAFETY: registers a fresh ANSI window class and creates the window via Win32
    // with NUL-terminated class/title buffers that stay alive for the calls.
    unsafe {
        let hm = GetModuleHandleW(None).unwrap_or_default();
        let inst = HINSTANCE(hm.0);
        let wc = WNDCLASSA {
            lpfnWndProc: Some(if quit_on_destroy {
                quit_wnd_proc_a
            } else {
                plain_wnd_proc_a
            }),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCSTR::from_raw(cls.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassA(&wc);
        CreateWindowExA(
            ex_style,
            PCSTR::from_raw(cls.as_ptr()),
            PCSTR::from_raw(title_z.as_ptr()),
            style,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(inst),
            None,
        )
        .unwrap_or_default()
    }
}

/// Process all pending window messages for this thread (ANSI, all windows).
pub fn pump_msgs_any() {
    // SAFETY: pumps messages into a valid stack MSG buffer.
    unsafe {
        let mut msg = std::mem::zeroed();
        while PeekMessageA(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageA(&msg);
        }
    }
}

pub fn tick_count() -> u32 {
    // SAFETY: GetTickCount has no arguments and no failure mode.
    unsafe { GetTickCount() }
}

pub fn tick_count64() -> u64 {
    // SAFETY: GetTickCount64 has no arguments and no failure mode.
    unsafe { GetTickCount64() }
}

pub fn process_handle_count() -> u32 {
    let mut n: u32 = 0;
    // SAFETY: GetProcessHandleCount writes to a valid stack DWORD and the
    // pseudo-handle from GetCurrentProcess is always valid.
    unsafe {
        if GetProcessHandleCount(GetCurrentProcess(), &mut n).is_err() {
            0
        } else {
            n
        }
    }
}

/// Address space reserved but not committed, in MiB.
pub fn reserved_mib() -> f64 {
    // SAFETY: VirtualQuery walks the process address space with a valid
    // MEMORY_BASIC_INFORMATION buffer; the region end check stops at the top.
    unsafe {
        let mut mbi: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        let mut total: usize = 0;
        let mut p: *const u8 = std::ptr::null();
        let sz = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
        loop {
            let r = VirtualQuery(
                if p.is_null() {
                    None
                } else {
                    Some(p as *const c_void)
                },
                &mut mbi,
                sz,
            );
            if r != sz {
                break;
            }
            if mbi.State.0 == MEM_RESERVE.0 {
                total += mbi.RegionSize;
            }
            let next = mbi.BaseAddress as usize + mbi.RegionSize;
            if next <= p as usize {
                break;
            }
            p = next as *const u8;
        }
        total as f64 / 1048576.0
    }
}

/// Compile one HLSL shader with the system D3DCompile, matching the C
/// `D3DCompile(src, strlen(src), name, NULL, NULL, entry, target, 0, 0, &blob, NULL)`.
pub fn compile_shader(
    src: &str,
    entry: &str,
    target: &str,
    source_name: &str,
) -> Option<ID3DBlob> {
    let e = narrow(entry);
    let t = narrow(target);
    let name = narrow(source_name);
    let mut blob: Option<ID3DBlob> = None;
    // SAFETY: D3DCompile reads `src` of the given length and NUL-terminated
    // strings; the returned blob is owned by the Option on success.
    let r = unsafe {
        D3DCompile(
            src.as_ptr() as *const c_void,
            src.len(),
            PCSTR::from_raw(name.as_ptr()),
            None,
            None::<&ID3DInclude>,
            PCSTR::from_raw(e.as_ptr()),
            PCSTR::from_raw(t.as_ptr()),
            0,
            0,
            &mut blob,
            None,
        )
    };
    if r.is_ok() {
        blob
    } else {
        None
    }
}

/// C `atoi` semantics: skip whitespace, optional sign, then leading digits.
pub fn atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut sign: i64 = 1;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v * 10 + (b[i] - b'0') as i64;
        i += 1;
    }
    (v * sign) as i32
}

/// `GetClientRect` convenience for windowed tools.
pub fn client_rect(hwnd: HWND) -> windows::Win32::Foundation::RECT {
    let mut rc = windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: GetClientRect writes to a valid stack RECT.
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    rc
}
