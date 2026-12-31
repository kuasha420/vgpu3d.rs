use crate::util::*;
use windows::core::PCSTR;
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows::Win32::Graphics::OpenGL as gl;
use windows::Win32::Graphics::OpenGL::{
    ChoosePixelFormat, PIXELFORMATDESCRIPTOR, SetPixelFormat, HGLRC, PFD_DOUBLEBUFFER,
    PFD_DRAW_TO_WINDOW, PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA,
};

#[repr(C)]
struct GlVert {
    px: f32,
    py: f32,
    pz: f32,
    r: f32,
    g: f32,
    b: f32,
}

fn build_verts() -> Vec<GlVert> {
    const CUBE_POS: [[[f32; 3]; 4]; 6] = [
        [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]],
        [[1.0, -1.0, -1.0], [-1.0, -1.0, -1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, -1.0]],
        [[1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0]],
        [[-1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [-1.0, 1.0, -1.0]],
        [[-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]],
        [[-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0]],
    ];
    const FACE_SHADE: [f32; 6] = [1.0, 0.55, 0.85, 0.65, 0.95, 0.45];
    const TRI_IDX: [usize; 6] = [0, 1, 2, 0, 2, 3];
    let mut verts = Vec::with_capacity(256 * 6 * 6);
    for gx in -4..4 {
        for gy in -2..2 {
            for gz in -4..4 {
                let cx = gx as f32 * 2.4f32;
                let cy = gy as f32 * 2.4f32;
                let cz = gz as f32 * 2.4f32;
                let cr = 0.25f32 + 0.7f32 * ((gx + 4) as f32 / 7.0f32);
                let cg = 0.25f32 + 0.7f32 * ((gy + 2) as f32 / 3.0f32);
                let cb = 0.25f32 + 0.7f32 * ((gz + 4) as f32 / 7.0f32);
                for f in 0..6 {
                    let sh = FACE_SHADE[f];
                    for k in 0..6 {
                        let p = CUBE_POS[f][TRI_IDX[k]];
                        verts.push(GlVert {
                            px: cx + p[0] * 0.75f32,
                            py: cy + p[1] * 0.75f32,
                            pz: cz + p[2] * 0.75f32,
                            r: cr * sh,
                            g: cg * sh,
                            b: cb * sh,
                        });
                    }
                }
            }
        }
    }
    verts
}

pub fn run_opengl_bench(r: &mut Results) {
    let (w, h) = (1280i32, 720i32);
    let hwnd = create_bench_window("vgpu_bench - OpenGL", w, h);
    // SAFETY: WGL calls on the live window DC; the context is deleted at the end of the function.
    unsafe {
        let hdc = GetDC(Some(hwnd));
        let mut pfd: PIXELFORMATDESCRIPTOR = std::mem::zeroed();
        pfd.nSize = std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16;
        pfd.nVersion = 1;
        pfd.dwFlags = PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER;
        pfd.iPixelType = PFD_TYPE_RGBA;
        pfd.cColorBits = 32;
        pfd.cDepthBits = 24;
        let pf = ChoosePixelFormat(hdc, &pfd);
        let _ = SetPixelFormat(hdc, pf, &pfd);
        let rc = gl::wglCreateContext(hdc);
        let rc = match rc {
            Ok(rc) if gl::wglMakeCurrent(hdc, rc).is_ok() => rc,
            _ => {
                r.record(
                    "OpenGL",
                    "gl_init",
                    0.0,
                    "FAIL",
                    vec![],
                    "wglMakeCurrent failed",
                );
                let _ = ReleaseDC(Some(hwnd), hdc);
                destroy_window(hwnd);
                return;
            }
        };

        let rend = gl::glGetString(gl::GL_RENDERER);
        let rstr = if rend.is_null() {
            "unknown".to_string()
        } else {
            cstr_ptr(rend)
        };
        gl::glViewport(0, 0, w, h);

        // Disable vsync if wglSwapIntervalEXT is available
        let sp = gl::wglGetProcAddress(PCSTR::from_raw(c"wglSwapIntervalEXT".as_ptr() as *const u8));
        if let Some(p) = sp {
            type SwapIntervalFn = unsafe extern "system" fn(i32) -> i32;
            let f: SwapIntervalFn = std::mem::transmute(p);
            let _ = f(0);
        }

        // 3a. Real 3D lit rotating multi-cube scene
        gl::glViewport(0, 0, w, h);
        gl::glEnable(gl::GL_DEPTH_TEST);
        gl::glDepthFunc(gl::GL_LEQUAL);
        gl::glEnable(gl::GL_CULL_FACE);

        let verts = build_verts();
        gl::glMatrixMode(gl::GL_PROJECTION);
        gl::glLoadIdentity();
        {
            let aspect = w as f32 / h as f32;
            let f = 1.0f32 / (45.0f32 * core::f32::consts::PI / 360.0f32).tan();
            let znear = 0.5f32;
            let zfar = 120.0f32;
            let proj: [f32; 16] = [
                f / aspect, 0.0, 0.0, 0.0,
                0.0, f, 0.0, 0.0,
                0.0, 0.0, (zfar + znear) / (znear - zfar), -1.0,
                0.0, 0.0, (2.0 * zfar * znear) / (znear - zfar), 0.0,
            ];
            gl::glLoadMatrixf(proj.as_ptr());
        }
        gl::glMatrixMode(gl::GL_MODELVIEW);
        gl::glEnableClientState(gl::GL_VERTEX_ARRAY);
        gl::glEnableClientState(gl::GL_COLOR_ARRAY);
        gl::glVertexPointer(
            3,
            gl::GL_FLOAT,
            std::mem::size_of::<GlVert>() as i32,
            &verts[0].px as *const f32 as *const core::ffi::c_void,
        );
        gl::glColorPointer(
            3,
            gl::GL_FLOAT,
            std::mem::size_of::<GlVert>() as i32,
            &verts[0].r as *const f32 as *const core::ffi::c_void,
        );

        let draw_frame = |frame: i32| {
            gl::glClearColor(0.06, 0.08, 0.13, 1.0);
            gl::glClear(gl::GL_COLOR_BUFFER_BIT | gl::GL_DEPTH_BUFFER_BIT);
            gl::glLoadIdentity();
            gl::glTranslatef(0.0, 0.0, -26.0);
            gl::glRotatef(frame as f32 * 1.8, 0.35, 1.0, 0.15);
            gl::glDrawArrays(gl::GL_TRIANGLES, 0, verts.len() as i32);
        };

        for i in 0..10 {
            draw_frame(i);
            let _ = gl::SwapBuffers(hdc);
        }
        gl::glFinish();
        let mut samples: Vec<f64> = Vec::new();
        let n_clr = 180;
        let mut t0 = now_ms();
        for i in 0..n_clr {
            let s0 = now_ms();
            draw_frame(i);
            let _ = gl::SwapBuffers(hdc);
            pump_msgs(hwnd);
            samples.push(now_ms() - s0);
        }
        gl::glFinish();
        let mut dt = now_ms() - t0;
        gl::glDisableClientState(gl::GL_COLOR_ARRAY);
        gl::glDisable(gl::GL_DEPTH_TEST);
        gl::glDisable(gl::GL_CULL_FACE);
        gl::glMatrixMode(gl::GL_PROJECTION);
        gl::glLoadIdentity();
        gl::glMatrixMode(gl::GL_MODELVIEW);
        gl::glLoadIdentity();
        r.record("OpenGL", "gl_3d_scene_720p", n_clr as f64 / (dt / 1000.0), "FPS", samples, &rstr);

        // 3b. Draw-call rate
        const TRI: [f32; 6] = [-0.03, -0.03, 0.03, -0.03, 0.0, 0.03];
        gl::glVertexPointer(2, gl::GL_FLOAT, 0, TRI.as_ptr() as *const core::ffi::c_void);
        samples = Vec::new();
        let n_dfr = 60;
        let draws_per_frame = 2000;
        t0 = now_ms();
        for f in 0..n_dfr {
            let s0 = now_ms();
            gl::glClearColor(0.05, 0.06, 0.10, 1.0);
            gl::glClear(gl::GL_COLOR_BUFFER_BIT);
            for d in 0..draws_per_frame {
                let gx = -0.92f32 + 1.84f32 * ((d % 50) as f32 / 49.0f32);
                let gy = -0.92f32 + 1.84f32 * (((d / 50) % 40) as f32 / 39.0f32);
                gl::glLoadIdentity();
                gl::glTranslatef(gx, gy, 0.0);
                gl::glRotatef(((f * 6 + d) % 360) as f32, 0.0, 0.0, 1.0);
                gl::glColor3f(
                    0.2f32 + 0.8f32 * ((d % 50) as f32 / 49.0f32),
                    0.7,
                    0.9f32 - 0.7f32 * (((d / 50) % 40) as f32 / 39.0f32),
                );
                gl::glDrawArrays(gl::GL_TRIANGLES, 0, 3);
            }
            let _ = gl::SwapBuffers(hdc);
            pump_msgs(hwnd);
            samples.push(now_ms() - s0);
        }
        gl::glFinish();
        dt = now_ms() - t0;
        gl::glDisableClientState(gl::GL_VERTEX_ARRAY);
        r.record(
            "OpenGL",
            "gl_drawcalls_2k",
            (n_dfr * draws_per_frame) as f64 / 1000.0 / (dt / 1000.0),
            "kDraws/s",
            samples,
            "",
        );

        // 3c. Texture upload 1024x1024 RGBA8 (4 MB)
        let mut tex: u32 = 0;
        gl::glGenTextures(1, &mut tex);
        gl::glBindTexture(gl::GL_TEXTURE_2D, tex);
        let mut pixels: Vec<u8> = vec![0xABu8; 1024 * 1024 * 4];
        gl::glTexImage2D(
            gl::GL_TEXTURE_2D,
            0,
            gl::GL_RGBA as i32,
            1024,
            1024,
            0,
            gl::GL_RGBA,
            gl::GL_UNSIGNED_BYTE,
            pixels.as_ptr() as *const core::ffi::c_void,
        );
        gl::glFinish();
        samples = Vec::new();
        let n_up = 60;
        t0 = now_ms();
        for _ in 0..n_up {
            let s0 = now_ms();
            gl::glTexSubImage2D(
                gl::GL_TEXTURE_2D,
                0,
                0,
                0,
                1024,
                1024,
                gl::GL_RGBA,
                gl::GL_UNSIGNED_BYTE,
                pixels.as_ptr() as *const core::ffi::c_void,
            );
            gl::glFinish();
            samples.push(now_ms() - s0);
        }
        dt = now_ms() - t0;
        r.record(
            "OpenGL",
            "gl_tex_upload_4MB",
            (n_up as f64 * 4.0) / (dt / 1000.0),
            "MB/s",
            samples,
            "",
        );
        gl::glDeleteTextures(1, &tex);

        // 3d. glReadPixels 1024x720
        samples = Vec::new();
        let n_rd = 40;
        t0 = now_ms();
        for _ in 0..n_rd {
            let s0 = now_ms();
            gl::glReadPixels(
                0,
                0,
                1024,
                720,
                gl::GL_RGBA,
                gl::GL_UNSIGNED_BYTE,
                pixels.as_mut_ptr() as *mut core::ffi::c_void,
            );
            samples.push(now_ms() - s0);
        }
        dt = now_ms() - t0;
        let mbs = (n_rd as f64 * 1024.0 * 720.0 * 4.0 / (1024.0 * 1024.0)) / (dt / 1000.0);
        r.record("OpenGL", "gl_readpixels_720p", mbs, "MB/s", samples, "");

        let _ = gl::wglMakeCurrent(HDC(null_mut()), HGLRC(null_mut()));
        let _ = gl::wglDeleteContext(rc);
        let _ = ReleaseDC(Some(hwnd), hdc);
        destroy_window(hwnd);
    }
}

use windows::Win32::Graphics::Gdi::HDC;
use core::ptr::null_mut;
