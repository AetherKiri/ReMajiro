fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/desktop_actions.m");
        cc::Build::new()
            .file("src/desktop_actions.m")
            .flag("-fobjc-arc")
            .compile("majiro_desktop_actions");
        println!("cargo:rustc-link-lib=framework=ApplicationServices");
        println!("cargo:rustc-link-lib=framework=AppKit");
    }
}
