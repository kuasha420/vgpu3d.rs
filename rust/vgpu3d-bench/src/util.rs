use std::ffi::CStr;
use std::sync::OnceLock;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::Graphics::Gdi::UpdateWindow;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    PeekMessageW, RegisterClassW, ShowWindow, TranslateMessage,
    WNDCLASSW, WM_ERASEBKGND, PM_REMOVE, SW_SHOW, WS_OVERLAPPEDWINDOW,
};

static QPF: OnceLock<i64> = OnceLock::new();

pub fn init_qpf() {
    let mut f = 0i64;
    // SAFETY: QueryPerformanceFrequency writes through a valid stack pointer.
    unsafe {
        let _ = QueryPerformanceFrequency(&mut f);
    }
    let _ = QPF.set(f);
}

pub fn now_ms() -> f64 {
    let mut t = 0i64;
    // SAFETY: QueryPerformanceCounter writes through a valid stack pointer.
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
    }
    (t as f64) * 1000.0 / (*QPF.get().unwrap() as f64)
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_str(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
}

pub fn cstr_ptr(p: *const u8) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: Caller passes a non-null NUL-terminated byte string.
    unsafe { CStr::from_ptr(p as *const i8) }
        .to_string_lossy()
        .into_owned()
}

#[derive(Clone, Debug)]
pub struct BenchResult {
    pub api: String,
    pub name: String,
    pub value: f64,
    pub unit: String,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub note: String,
}

pub struct Results {
    pub v: Vec<BenchResult>,
}

impl Results {
    pub fn new() -> Self {
        Results { v: Vec::new() }
    }

    pub fn record(
        &mut self,
        api: &str,
        name: &str,
        val: f64,
        unit: &str,
        mut samples_ms: Vec<f64>,
        note: &str,
    ) {
        let (p50, p95, p99) = if !samples_ms.is_empty() {
            samples_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let at = |q: f64| -> f64 {
                let idx = (q * (samples_ms.len() - 1) as f64) as usize;
                samples_ms[idx.min(samples_ms.len() - 1)]
            };
            (at(0.50), at(0.95), at(0.99))
        } else {
            (0.0, 0.0, 0.0)
        };
        self.v.push(BenchResult {
            api: api.to_string(),
            name: name.to_string(),
            value: val,
            unit: unit.to_string(),
            p50_ms: p50,
            p95_ms: p95,
            p99_ms: p99,
            note: note.to_string(),
        });
        if !samples_ms.is_empty() {
            println!(
                "[{:<7}] {:<28} : {:>10.2} {:<12} (p50={:.3} p95={:.3} p99={:.3} ms) {}",
                api, name, val, unit, p50, p95, p99, note
            );
        } else {
            println!(
                "[{:<7}] {:<28} : {:>10.2} {:<12} {}",
                api, name, val, unit, note
            );
        }
    }

    pub fn write_json(&self, path: &str) {
        use std::io::Write;
        let mut f = match std::fs::File::create(path) {
            Ok(f) => f,
            Err(_) => return,
        };
        let _ = f.write_all(b"[\n");
        for (i, r) in self.v.iter().enumerate() {
            let _ = writeln!(
                f,
                "  {{\"api\":\"{}\",\"name\":\"{}\",\"value\":{:.3},\"unit\":\"{}\",\"p50_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},\"note\":\"{}\"}}{}",
                r.api,
                r.name,
                r.value,
                r.unit,
                r.p50_ms,
                r.p95_ms,
                r.p99_ms,
                r.note,
                if i + 1 < self.v.len() { "," } else { "" }
            );
        }
        let _ = f.write_all(b"]\n");
    }
}

unsafe extern "system" fn bench_wndproc(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    if m == WM_ERASEBKGND {
        return LRESULT(1);
    }
    DefWindowProcW(h, m, w, l)
}

static REG: OnceLock<()> = OnceLock::new();

pub fn create_bench_window(title: &str, w: i32, h: i32) -> HWND {
    // SAFETY: Registers the window class and creates the benchmark window via Win32; handles are checked.
    unsafe {
        let _ = REG.get_or_init(|| {
            let cls = wide("VgpuBenchWnd");
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.style = windows::Win32::UI::WindowsAndMessaging::CS_OWNDC
                | windows::Win32::UI::WindowsAndMessaging::CS_HREDRAW
                | windows::Win32::UI::WindowsAndMessaging::CS_VREDRAW;
            wc.lpfnWndProc = Some(bench_wndproc);
            wc.hInstance = GetModuleHandleW(None).unwrap().into();
            wc.lpszClassName = PCWSTR::from_raw(cls.as_ptr());
            RegisterClassW(&wc);
        });
        let mut rc = windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let _ = AdjustWindowRect(&mut rc, WS_OVERLAPPEDWINDOW, false);
        let wt = wide(title);
        let cls = wide("VgpuBenchWnd");
        let hwnd = CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            PCWSTR::from_raw(cls.as_ptr()),
            PCWSTR::from_raw(wt.as_ptr()),
            WS_OVERLAPPEDWINDOW | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0x10000000), // WS_VISIBLE
            40,
            40,
            rc.right - rc.left,
            rc.bottom - rc.top,
            None,
            None,
            Some(GetModuleHandleW(None).unwrap().into()),
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        pump_msgs(hwnd);
        hwnd
    }
}

pub fn pump_msgs(hwnd: HWND) {
    // SAFETY: Pumps messages for a live HWND with a valid MSG buffer.
    unsafe {
        let mut msg = std::mem::zeroed();
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn destroy_window(hwnd: HWND) {
    // SAFETY: Destroys the benchmark window created by create_bench_window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
