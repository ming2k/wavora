fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        optics_build::relay_rpaths(&["DEP_OPTICS_GFX_RS_RPATHS"], false);
    }
}
