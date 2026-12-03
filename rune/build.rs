fn main() {
    println!("cargo:rerun-if-changed=assets/oryx-rune.rc");
    println!("cargo:rerun-if-changed=assets/oryx.ico");
    println!("cargo:rerun-if-changed=assets/oryx-rune.manifest.xml");
    println!("cargo:rerun-if-env-changed=BUILD_NUMBER");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let number = std::env::var("BUILD_NUMBER").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "dev".into());
    println!("cargo:rustc-env=ORYX_VERSION={version}-{number}");
    // Oryx's icon in the exe (resource 1): Explorer, the Start menu, the tray and the window use it.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/oryx-rune.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
