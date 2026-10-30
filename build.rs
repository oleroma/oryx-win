fn main() {
    println!("cargo:rerun-if-changed=assets/oryx.rc");
    println!("cargo:rerun-if-changed=assets/oryx.ico");
    // The app icon, for the exe and the tray. GPUI embeds the manifest (per-monitor DPI aware).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/oryx.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
