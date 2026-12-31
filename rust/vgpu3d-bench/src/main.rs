mod dx;
mod gdi;
mod gl;
mod opencl;
mod util;
mod vk;
mod win32;

fn main() {
    use util::{init_qpf, Results};
    init_qpf();
    let args: Vec<String> = std::env::args().collect();
    let mut json_path: Option<&str> = None;
    let mut i = 1;
    while i + 1 < args.len() {
        if args[i] == "--json" {
            json_path = Some(args[i + 1].as_str());
        }
        i += 1;
    }
    println!("=== vgpu3d 6-API Baseline Benchmark (GDI, Win32, OpenGL, DirectX, Vulkan, OpenCL) ===");
    let mut r = Results::new();
    gdi::run_gdi_bench(&mut r);
    win32::run_win32_bench(&mut r);
    gl::run_opengl_bench(&mut r);
    dx::run_directx_bench(&mut r);
    vk::run_vulkan_bench(&mut r);
    opencl::run_opencl_bench(&mut r);
    if let Some(p) = json_path {
        r.write_json(p);
    }
    println!("=== Benchmark complete ({} metrics) ===", r.v.len());
}
