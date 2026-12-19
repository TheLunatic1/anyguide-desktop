//! Puts the app's icon into the program file. GPUI brings its own manifest,
//! so only the icon and names go in here, and more room for the main thread.

fn main() {
    println!("cargo:rerun-if-changed=assets/anyguide.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("assets/anyguide.ico", "1");
        // Task Manager and the file's details show these.
        res.set("ProductName", "AnyGuide");
        res.set("FileDescription", "AnyGuide");
        res.set("CompanyName", "Salman Toha");
        res.set(
            "LegalCopyright",
            "Copyright 2026 Salman Toha. Apache License 2.0.",
        );
        res.compile().expect("the icon resource builds");
        // Laying out a screen calls many functions inside each other. The
        // usual 1 MB was too little for the keys screen in a debug build.
        let stack = match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => "/STACK:8388608",
            _ => "-Wl,--stack,8388608",
        };
        println!("cargo:rustc-link-arg-bins={stack}");
    }
}
