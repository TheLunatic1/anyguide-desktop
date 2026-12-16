//! Puts the Windows manifest inside the program.

fn main() {
    println!("cargo:rerun-if-changed=anyguide.manifest");
    let folder = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets this");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{folder}\\anyguide.manifest");
}
