//! Relay Optics GFX development rpaths to this crate's test binaries.
//! Installed system libraries and static builds need no entry; custom prefixes
//! and sibling Meson build trees are published by `optics-gfx` as `links`
//! metadata.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DEP_OPTICS_GFX_RS_RPATHS");
    let Ok(rpaths) = std::env::var("DEP_OPTICS_GFX_RS_RPATHS") else {
        return;
    };
    let dirs: Vec<&str> = rpaths.split(';').filter(|path| !path.is_empty()).collect();
    if dirs.is_empty() {
        return;
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,--disable-new-dtags");
    }
    for dir in dirs {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{dir}");
    }
}
