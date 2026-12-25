//! Puts the icon into the Windows program, where Explorer and the taskbar look for it.

fn main() {
    println!("cargo:rerun-if-changed=assets/crosshair.res");
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        println!("cargo:rustc-link-arg-bins={folder}/assets/crosshair.res");
    }
}
