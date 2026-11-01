fn main() {
    println!("cargo:rerun-if-changed=assets/oryx.rc");
    println!("cargo:rerun-if-changed=assets/oryx.ico");
    // The version Oryx logs: Cargo.toml's version plus the pipeline's build number
    // (`<version>-<n>`, as the build hook names the build), or `-dev` for a local build.
    println!("cargo:rerun-if-env-changed=BUILD_NUMBER");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let number = std::env::var("BUILD_NUMBER").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "dev".into());
    println!("cargo:rustc-env=ORYX_VERSION={version}-{number}");
    // The app icon, for the exe and the tray. GPUI embeds the manifest (per-monitor DPI aware).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/oryx.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
