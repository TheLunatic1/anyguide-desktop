//! Puts the app's icon into the program file. GPUI brings its own manifest,
//! so only the icon goes in here.

fn main() {
    println!("cargo:rerun-if-changed=assets/anyguide.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("assets/anyguide.ico", "1");
        res.compile().expect("the icon resource builds");
    }
}
