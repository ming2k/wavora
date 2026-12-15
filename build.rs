fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DEP_OPTICS_APP_RS_RPATHS");

    // Relay the rpaths that `optics-app` publishes via `links = "optics_app_rs"`.
    // These point at the meson build tree (`../optics/build`) during dynamic dev
    // builds so `cargo run` finds `liboptics_*` without an install step. Empty
    // for static-link builds.
    if let Ok(rpaths) = std::env::var("DEP_OPTICS_APP_RS_RPATHS") {
        let dirs = rpaths
            .split(';')
            .filter(|path| !path.is_empty())
            .collect::<Vec<_>>();
        if !dirs.is_empty() {
            if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
                println!("cargo:rustc-link-arg=-Wl,--disable-new-dtags");
            }
            for dir in dirs {
                println!("cargo:rustc-link-arg=-Wl,-rpath,{dir}");
            }
        }
    }
}
