fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let def = format!("{dir}/dcomp.def");
    println!("cargo:rustc-link-arg-cdylib={def}");
    println!("cargo:rerun-if-changed=dcomp.def");
}
