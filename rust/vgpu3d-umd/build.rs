//! Links the pre-compiled Triton C DDI objects (and, while the Rust port is in
//! progress, the C backend glue) into the Rust cdylib.
//!
//! `build/build_rust_umd.sh` compiles the objects into
//! `out/rust-umd-c/` and passes that path via `VGPU_C_OBJ_DIR`.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=VGPU_C_OBJ_DIR");
    println!("cargo:rerun-if-changed={}", env::var("VGPU_C_OBJ_DIR").unwrap_or_default());
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        // Host-side unit tests (simd parity) do not link the Windows objects.
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo = manifest.parent().unwrap().parent().unwrap().to_path_buf();
    let obj_dir = env::var("VGPU_C_OBJ_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo.join("out/rust-umd-c"));

    if !obj_dir.is_dir() {
        panic!(
            "VGPU_C_OBJ_DIR ({}) does not exist; run build/build_rust_umd.sh",
            obj_dir.display()
        );
    }

    let mut objs: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(&obj_dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().map(|e| e == "o").unwrap_or(false) {
            objs.push(p);
        }
    }
    objs.sort();
    if objs.is_empty() {
        panic!("no .o objects in {}", obj_dir.display());
    }
    for o in &objs {
        println!("cargo:rerun-if-changed={}", o.display());
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let archive = out_dir.join("libvgpu_triton.a");
    let _ = std::fs::remove_file(&archive);
    let ar = env::var("AR").unwrap_or_else(|_| "x86_64-w64-mingw32-ar".to_string());
    let mut cmd = Command::new(&ar);
    cmd.arg("rcs").arg(&archive);
    for o in &objs {
        cmd.arg(o);
    }
    let status = cmd.status().expect("failed to run ar");
    if !status.success() {
        panic!("ar failed to create {}", archive.display());
    }
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-search=native={}", obj_dir.display());
    println!("cargo:rustc-link-lib=static=vgpu_triton");
    // MinGW import libs the Triton/backend objects need.
    for lib in ["dxguid", "uuid", "gdi32", "user32", "ole32", "advapi32"] {
        println!("cargo:rustc-link-lib={}", lib);
    }
}
