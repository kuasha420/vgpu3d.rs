//! Rust port of `src/umd/gltest/dsbtest.c` — OpenGL dual-source blending
//! (ARB_blend_func_extended) check: draws a full-window quad with a fragment
//! shader that writes index 0 and index 1 outputs under several blend modes and
//! compares the read-back pixel with the expected value.

use core::ffi::{c_char, c_void};

use windows::core::PCSTR;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::GetDC;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::Win32::Graphics::OpenGL as gl;
use windows::Win32::Graphics::OpenGL::{
    ChoosePixelFormat, HGLRC, PIXELFORMATDESCRIPTOR, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW,
    PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA, SetPixelFormat,
};

use vgpu3d_tools::util::{cstr, make_window};

const GL_FRAGMENT_SHADER: u32 = 0x8B30;
const GL_VERTEX_SHADER: u32 = 0x8B31;
const GL_COMPILE_STATUS: u32 = 0x8B81;
const GL_LINK_STATUS: u32 = 0x8B82;
const GL_SRC1_COLOR: u32 = 0x88F9;
const GL_ONE_MINUS_SRC1_COLOR: u32 = 0x88FA;
const GL_SRC1_ALPHA: u32 = 0x8589;
const GL_ONE_MINUS_SRC1_ALPHA: u32 = 0x88FB;
const GL_ARRAY_BUFFER: u32 = 0x8892;
const GL_STATIC_DRAW: u32 = 0x88E4;
const WGL_CONTEXT_MAJOR_VERSION_ARB: i32 = 0x2091;
const WGL_CONTEXT_MINOR_VERSION_ARB: i32 = 0x2092;
const WGL_CONTEXT_PROFILE_MASK_ARB: i32 = 0x9126;
const WGL_CONTEXT_COMPATIBILITY_PROFILE_BIT_ARB: i32 = 0x2;

type FnCreateShader = unsafe extern "system" fn(u32) -> u32;
type FnShaderSource =
    unsafe extern "system" fn(u32, i32, *const *const c_char, *const i32);
type FnShaderiv = unsafe extern "system" fn(u32, u32, *mut i32);
type FnInfoLog = unsafe extern "system" fn(u32, i32, *mut i32, *mut c_char);
type FnCreateProgram = unsafe extern "system" fn() -> u32;
type FnAttachShader = unsafe extern "system" fn(u32, u32);
type FnProgramiv = unsafe extern "system" fn(u32, u32, *mut i32);
type FnUseProgram = unsafe extern "system" fn(u32);
type FnBindFragData =
    unsafe extern "system" fn(u32, u32, u32, *const c_char);
type FnGen = unsafe extern "system" fn(i32, *mut u32);
type FnBindBuffer = unsafe extern "system" fn(u32, u32);
type FnBufferData = unsafe extern "system" fn(u32, isize, *const c_void, u32);
type FnVertexAttribPointer =
    unsafe extern "system" fn(u32, i32, u32, u8, i32, *const c_void);
type FnEnableVertexAttribArray = unsafe extern "system" fn(u32);
type FnBindVertexArray = unsafe extern "system" fn(u32);
type FnBlendFuncSeparate = unsafe extern "system" fn(u32, u32, u32, u32);
type FnWglCreateContextAttribs = unsafe extern "system" fn(*mut c_void, *mut c_void, *const i32) -> *mut c_void;

struct Gl33 {
    create_shader: FnCreateShader,
    shader_source: FnShaderSource,
    compile_shader: unsafe extern "system" fn(u32),
    get_shaderiv: FnShaderiv,
    get_shader_info_log: FnInfoLog,
    create_program: FnCreateProgram,
    attach_shader: FnAttachShader,
    link_program: unsafe extern "system" fn(u32),
    get_programiv: FnProgramiv,
    get_program_info_log: FnInfoLog,
    use_program: FnUseProgram,
    bind_frag_data_location_indexed: FnBindFragData,
    gen_buffers: FnGen,
    bind_buffer: FnBindBuffer,
    buffer_data: FnBufferData,
    vertex_attrib_pointer: FnVertexAttribPointer,
    enable_vertex_attrib_array: FnEnableVertexAttribArray,
    gen_vertex_arrays: FnGen,
    bind_vertex_array: FnBindVertexArray,
    blend_func_separate: FnBlendFuncSeparate,
}

unsafe fn load_proc(name: &str) -> Option<*const c_void> {
    let mut z = name.as_bytes().to_vec();
    z.push(0);
    gl::wglGetProcAddress(PCSTR::from_raw(z.as_ptr()))
        .map(|p| p as *const c_void)
}

macro_rules! load {
    ($lib:expr, $name:literal, $ty:ty) => {
        std::mem::transmute::<*const c_void, $ty>(load_proc($name).expect(concat!("missing ", $name)))
    };
}

const VS: &str = "#version 330\nlayout(location = 0) in vec2 pos;\nvoid main() { gl_Position = vec4(pos, 0.0, 1.0); }\n";
const FS_LAYOUT: &str = "#version 330\nlayout(location = 0, index = 0) out vec4 c0;\nlayout(location = 0, index = 1) out vec4 c1;\nvoid main() { c0 = vec4(1.0, 0.5, 0.25, 1.0); c1 = vec4(0.5, 0.25, 0.75, 0.5); }\n";
const FS_API: &str = "#version 330\nout vec4 c0;\nout vec4 c1;\nvoid main() { c0 = vec4(1.0, 0.5, 0.25, 1.0); c1 = vec4(0.5, 0.25, 0.75, 0.5); }\n";

const CLEAR: [f32; 4] = [0.2, 0.4, 0.6, 1.0];
const C0: [f32; 4] = [1.0, 0.5, 0.25, 1.0];
const C1: [f32; 4] = [0.5, 0.25, 0.75, 0.5];

unsafe fn cptr(s: &str) -> *const c_char {
    s.as_ptr() as *const c_char
}

unsafe fn shader(g: &Gl33, ty: u32, src: &str) -> u32 {
    let s = (g.create_shader)(ty);
    let p: *const c_char = cptr(src);
    let len = src.len() as i32;
    (g.shader_source)(s, 1, &p, &len);
    (g.compile_shader)(s);
    let mut ok: i32 = 0;
    (g.get_shaderiv)(s, GL_COMPILE_STATUS, &mut ok);
    if ok == 0 {
        let mut log = [0u8; 1024];
        (g.get_shader_info_log)(s, 1024, std::ptr::null_mut(), log.as_mut_ptr() as *mut c_char);
        println!("[FAIL] shader compile: {}", cstr(log.as_ptr()));
    }
    s
}

unsafe fn program(g: &Gl33, fs: &str, api_bind: bool) -> u32 {
    let p = (g.create_program)();
    (g.attach_shader)(p, shader(g, GL_VERTEX_SHADER, VS));
    (g.attach_shader)(p, shader(g, GL_FRAGMENT_SHADER, fs));
    if api_bind {
        (g.bind_frag_data_location_indexed)(p, 0, 0, c"c0".as_ptr());
        (g.bind_frag_data_location_indexed)(p, 0, 1, c"c1".as_ptr());
    }
    (g.link_program)(p);
    let mut ok: i32 = 0;
    (g.get_programiv)(p, GL_LINK_STATUS, &mut ok);
    if ok == 0 {
        let mut log = [0u8; 1024];
        (g.get_program_info_log)(p, 1024, std::ptr::null_mut(), log.as_mut_ptr() as *mut c_char);
        println!("[FAIL] link: {}", cstr(log.as_ptr()));
    }
    p
}

unsafe fn check(name: &str, expect: &[f32; 4], w: i32, h: i32) -> bool {
    let mut px = [0u8; 4];
    gl::glReadPixels(
        w / 2,
        h / 2,
        1,
        1,
        gl::GL_RGBA,
        gl::GL_UNSIGNED_BYTE,
        px.as_mut_ptr() as *mut c_void,
    );
    let mut ok = true;
    for i in 0..4 {
        if (px[i] as f32 - expect[i] * 255.0).abs() > 3.0 {
            ok = false;
        }
    }
    println!(
        "[{}] {:<40} got {:3} {:3} {:3} {:3} expect {:3.0} {:3.0} {:3.0} {:3.0}",
        if ok { "PASS" } else { "FAIL" },
        name,
        px[0],
        px[1],
        px[2],
        px[3],
        expect[0] * 255.0,
        expect[1] * 255.0,
        expect[2] * 255.0,
        expect[3] * 255.0
    );
    ok
}

fn main() {
    // SAFETY: WGL/GL entry points are resolved from the live driver and called with
    // ABI-correct descriptions; the window DC stays live for the whole run.
    unsafe {
        let wnd = make_window("dsbtest", 256, 256);
        let dc = GetDC(Some(wnd));
        let mut pfd: PIXELFORMATDESCRIPTOR = std::mem::zeroed();
        pfd.nSize = std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16;
        pfd.nVersion = 1;
        pfd.dwFlags = PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER;
        pfd.iPixelType = PFD_TYPE_RGBA;
        pfd.cColorBits = 32;
        pfd.cAlphaBits = 8;
        let pf = ChoosePixelFormat(dc, &pfd);
        let _ = SetPixelFormat(dc, pf, &pfd);
        let legacy = match gl::wglCreateContext(dc) {
            Ok(c) => c,
            Err(_) => {
                println!("[FAIL] wglCreateContext");
                std::process::exit(1);
            }
        };
        let _ = gl::wglMakeCurrent(dc, legacy);
        let create: Option<FnWglCreateContextAttribs> =
            load_proc("wglCreateContextAttribsARB").map(|p| std::mem::transmute(p));
        let attrs = [
            WGL_CONTEXT_MAJOR_VERSION_ARB,
            3,
            WGL_CONTEXT_MINOR_VERSION_ARB,
            3,
            WGL_CONTEXT_PROFILE_MASK_ARB,
            WGL_CONTEXT_COMPATIBILITY_PROFILE_BIT_ARB,
            0,
        ];
        let rc = create.map(|f| f(dc.0, std::ptr::null_mut(), attrs.as_ptr()));
        if let Some(rc) = rc.filter(|r| !r.is_null()) {
            let _ = gl::wglMakeCurrent(dc, HGLRC(rc));
            let _ = gl::wglDeleteContext(legacy);
        }

        let glstr = |name: u32| -> String {
            let p = gl::glGetString(name);
            if p.is_null() {
                "?".to_string()
            } else {
                cstr(p)
            }
        };
        println!("[INFO] GL_RENDERER = {}", glstr(gl::GL_RENDERER));
        println!("[INFO] GL_VERSION  = {}", glstr(gl::GL_VERSION));
        let ext = glstr(gl::GL_EXTENSIONS);
        println!(
            "[INFO] ARB_blend_func_extended: {}",
            if ext.contains("GL_ARB_blend_func_extended") {
                "yes"
            } else {
                "no"
            }
        );

        let g = Gl33 {
            create_shader: load!(load, "glCreateShader", FnCreateShader),
            shader_source: load!(load, "glShaderSource", FnShaderSource),
            compile_shader: load!(load, "glCompileShader", unsafe extern "system" fn(u32)),
            get_shaderiv: load!(load, "glGetShaderiv", FnShaderiv),
            get_shader_info_log: load!(load, "glGetShaderInfoLog", FnInfoLog),
            create_program: load!(load, "glCreateProgram", FnCreateProgram),
            attach_shader: load!(load, "glAttachShader", FnAttachShader),
            link_program: load!(load, "glLinkProgram", unsafe extern "system" fn(u32)),
            get_programiv: load!(load, "glGetProgramiv", FnProgramiv),
            get_program_info_log: load!(load, "glGetProgramInfoLog", FnInfoLog),
            use_program: load!(load, "glUseProgram", FnUseProgram),
            bind_frag_data_location_indexed: load!(
                load,
                "glBindFragDataLocationIndexed",
                FnBindFragData
            ),
            gen_buffers: load!(load, "glGenBuffers", FnGen),
            bind_buffer: load!(load, "glBindBuffer", FnBindBuffer),
            buffer_data: load!(load, "glBufferData", FnBufferData),
            vertex_attrib_pointer: load!(load, "glVertexAttribPointer", FnVertexAttribPointer),
            enable_vertex_attrib_array: load!(
                load,
                "glEnableVertexAttribArray",
                FnEnableVertexAttribArray
            ),
            gen_vertex_arrays: load!(load, "glGenVertexArrays", FnGen),
            bind_vertex_array: load!(load, "glBindVertexArray", FnBindVertexArray),
            blend_func_separate: load!(load, "glBlendFuncSeparate", FnBlendFuncSeparate),
        };

        let mut r = RECT::default();
        let _ = GetClientRect(wnd, &mut r);
        let (w, h) = (r.right, r.bottom);
        gl::glViewport(0, 0, w, h);
        let mut vao: u32 = 0;
        let mut vbo: u32 = 0;
        const QUAD: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
        (g.gen_vertex_arrays)(1, &mut vao);
        (g.bind_vertex_array)(vao);
        (g.gen_buffers)(1, &mut vbo);
        (g.bind_buffer)(GL_ARRAY_BUFFER, vbo);
        (g.buffer_data)(
            GL_ARRAY_BUFFER,
            std::mem::size_of_val(&QUAD) as isize,
            QUAD.as_ptr() as *const c_void,
            GL_STATIC_DRAW,
        );
        (g.vertex_attrib_pointer)(0, 2, gl::GL_FLOAT, gl::GL_FALSE as u8, 0, std::ptr::null());
        (g.enable_vertex_attrib_array)(0);

        let progs = [program(&g, FS_LAYOUT, false), program(&g, FS_API, true)];
        let pname = ["layout(index)", "BindFragDataLocationIndexed"];
        let mut fails = 0i32;
        for k in 0..2usize {
            (g.use_program)(progs[k]);
            let mut e = [0f32; 4];

            // A: blending off -> index 0 output
            gl::glClearColor(CLEAR[0], CLEAR[1], CLEAR[2], CLEAR[3]);
            gl::glClear(gl::GL_COLOR_BUFFER_BIT);
            gl::glDisable(gl::GL_BLEND);
            gl::glDrawArrays(gl::GL_TRIANGLE_STRIP, 0, 4);
            let name = format!("{}, no blend", pname[k]);
            if !check(&name, &C0, w, h) {
                fails += 1;
            }

            // B: ordinary alpha blend
            gl::glClear(gl::GL_COLOR_BUFFER_BIT);
            gl::glEnable(gl::GL_BLEND);
            gl::glBlendFunc(gl::GL_SRC_ALPHA, gl::GL_ONE_MINUS_SRC_ALPHA);
            gl::glDrawArrays(gl::GL_TRIANGLE_STRIP, 0, 4);
            let name = format!("{}, SRC_ALPHA blend", pname[k]);
            if !check(&name, &C0, w, h) {
                fails += 1;
            }

            // C: dual-source colour blend
            gl::glClear(gl::GL_COLOR_BUFFER_BIT);
            (g.blend_func_separate)(
                GL_SRC1_COLOR,
                GL_ONE_MINUS_SRC1_COLOR,
                gl::GL_ONE,
                gl::GL_ZERO,
            );
            gl::glDrawArrays(gl::GL_TRIANGLE_STRIP, 0, 4);
            for i in 0..3 {
                e[i] = C0[i] * C1[i] + CLEAR[i] * (1.0 - C1[i]);
            }
            e[3] = C0[3];
            let name = format!("{}, SRC1_COLOR blend", pname[k]);
            if !check(&name, &e, w, h) {
                fails += 1;
            }

            // D: dual-source alpha blend
            gl::glClear(gl::GL_COLOR_BUFFER_BIT);
            (g.blend_func_separate)(
                GL_SRC1_ALPHA,
                GL_ONE_MINUS_SRC1_ALPHA,
                gl::GL_ONE,
                gl::GL_ZERO,
            );
            gl::glDrawArrays(gl::GL_TRIANGLE_STRIP, 0, 4);
            for i in 0..3 {
                e[i] = C0[i] * C1[3] + CLEAR[i] * (1.0 - C1[3]);
            }
            e[3] = C0[3];
            let name = format!("{}, SRC1_ALPHA blend", pname[k]);
            if !check(&name, &e, w, h) {
                fails += 1;
            }
        }
        println!(
            "[{}] {} failures, GL error 0x{:x}",
            if fails != 0 { "FAIL" } else { "PASS" },
            fails,
            gl::glGetError()
        );
        std::process::exit(if fails != 0 { 1 } else { 0 });
    }
}
