//! Rust port of `src/umd/gltest/gltest.c` — OpenGL smoke test: creates a WGL
//! context on a hidden window, prints the renderer, draws a triangle into the
//! back buffer and checks pixels with glReadPixels.

use core::ffi::c_void;

use windows::core::PCSTR;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::GetDC;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::Win32::Graphics::OpenGL as gl;
use windows::Win32::Graphics::OpenGL::{
    ChoosePixelFormat, HGLRC, PIXELFORMATDESCRIPTOR, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW,
    PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA, SetPixelFormat,
};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameA, GetModuleHandleA};

use vgpu3d_tools::util::{cstr, destroy_window, make_window, qpc, qpf};

fn main() {
    // SAFETY: WGL calls run on a live window DC; the context is deleted before exit.
    unsafe {
        let mut path = [0u8; 260];
        let glmod = GetModuleHandleA(PCSTR::from_raw(c"opengl32.dll".as_ptr() as *const u8));
        if let Ok(m) = glmod {
            let _ = GetModuleFileNameA(Some(m), &mut path);
        }
        let shown = if path[0] != 0 {
            cstr(path.as_ptr())
        } else {
            "?".to_string()
        };
        println!("[INFO] opengl32.dll: {}", shown);

        let hwnd = make_window("gltest", 256, 256);
        let dc = GetDC(Some(hwnd));
        let mut pfd: PIXELFORMATDESCRIPTOR = std::mem::zeroed();
        pfd.nSize = std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16;
        pfd.nVersion = 1;
        pfd.dwFlags = PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER;
        pfd.iPixelType = PFD_TYPE_RGBA;
        pfd.cColorBits = 32;
        pfd.cDepthBits = 24;
        let pf = ChoosePixelFormat(dc, &pfd);
        if pf == 0 || SetPixelFormat(dc, pf, &pfd).is_err() {
            println!(
                "[FAIL] pixel format ({}) err {}",
                pf,
                windows::Win32::Foundation::GetLastError().0
            );
            std::process::exit(1);
        }
        let rc = match gl::wglCreateContext(dc) {
            Ok(rc) => rc,
            Err(_) => {
                println!(
                    "[FAIL] wglCreateContext/MakeCurrent err {}",
                    windows::Win32::Foundation::GetLastError().0
                );
                std::process::exit(1);
            }
        };
        if gl::wglMakeCurrent(dc, rc).is_err() {
            println!(
                "[FAIL] wglCreateContext/MakeCurrent err {}",
                windows::Win32::Foundation::GetLastError().0
            );
            std::process::exit(1);
        }
        let glstr = |name: u32| -> String {
            let p = gl::glGetString(name);
            if p.is_null() {
                "?" .to_string()
            } else {
                cstr(p)
            }
        };
        println!("[INFO] GL_VENDOR   = {}", glstr(gl::GL_VENDOR));
        println!("[INFO] GL_RENDERER = {}", glstr(gl::GL_RENDERER));
        println!("[INFO] GL_VERSION  = {}", glstr(gl::GL_VERSION));

        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let (w, h) = (r.right, r.bottom);
        gl::glViewport(0, 0, w, h);
        gl::glClearColor(0.0, 0.25, 1.0, 1.0);
        gl::glClear(gl::GL_COLOR_BUFFER_BIT);
        gl::glBegin(gl::GL_TRIANGLES);
        gl::glColor3f(1.0, 0.5, 0.0);
        gl::glVertex2f(-0.5, -0.5);
        gl::glVertex2f(0.0, 0.5);
        gl::glVertex2f(0.5, -0.5);
        gl::glEnd();
        gl::glFinish();
        let mut c = [0u8; 4];
        let mut e = [0u8; 4];
        gl::glReadPixels(w / 2, h / 2, 1, 1, gl::GL_RGBA, gl::GL_UNSIGNED_BYTE, c.as_mut_ptr() as *mut c_void);
        gl::glReadPixels(2, 2, 1, 1, gl::GL_RGBA, gl::GL_UNSIGNED_BYTE, e.as_mut_ptr() as *mut c_void);
        println!(
            "[INFO] center {:02x} {:02x} {:02x}, corner {:02x} {:02x} {:02x}",
            c[0], c[1], c[2], e[0], e[1], e[2]
        );
        let ok = c[0] == 0xff
            && (0x7e..=0x81).contains(&c[1])
            && c[2] == 0
            && e[0] == 0
            && (0x3f..=0x41).contains(&e[1])
            && e[2] == 0xff;
        println!(
            "[{}] triangle and clear colour read back correctly",
            if ok { "PASS" } else { "FAIL" }
        );

        let f = qpf();
        let t0 = qpc();
        for _ in 0..200 {
            gl::glClear(gl::GL_COLOR_BUFFER_BIT);
            gl::glBegin(gl::GL_TRIANGLES);
            gl::glVertex2f(-1.0, -1.0);
            gl::glVertex2f(0.0, 1.0);
            gl::glVertex2f(1.0, -1.0);
            gl::glEnd();
            let _ = gl::SwapBuffers(dc);
        }
        gl::glFinish();
        let t1 = qpc();
        println!(
            "[INFO] 200 frames (clear+draw+SwapBuffers): {:.2} ms/frame",
            (t1 - t0) as f64 * 1000.0 / f as f64 / 200.0
        );
        let _ = gl::wglMakeCurrent(dc, HGLRC(std::ptr::null_mut()));
        let _ = gl::wglDeleteContext(rc);
        destroy_window(hwnd);
        println!(
            "RESULT: {}",
            if ok { "all checks passed" } else { "FAILED" }
        );
        std::process::exit(if ok { 0 } else { 1 });
    }
}
