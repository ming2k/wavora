use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    optics_build::relay_rpaths(&["DEP_WAVORA_UI_RPATHS"], false);
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for resource in ["app.rc", "app.manifest", "wavora.ico"] {
        println!("cargo:rerun-if-changed=platforms/windows/{resource}");
    }
    let version = env!("CARGO_PKG_VERSION");
    let numbers = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        "0",
    ]
    .join(",");
    fs::write(out.join("version.rc"), format!(
        "#define WAVORA_VERSION_NUM {numbers}\n#define WAVORA_VERSION_STR \"{version}\"\n#include \"app.rc\"\n"
    )).expect("write Windows version resource");
    let gnu = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    let object = out.join(if gnu { "app.o" } else { "app.res" });
    let mut compiler = if gnu {
        println!("cargo:rerun-if-env-changed=WINDRES");
        let mut cmd = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        cmd.args(["-I", ".", "-O", "coff", "-o"]).arg(&object);
        cmd
    } else {
        let mut cmd = Command::new("rc.exe");
        cmd.args(["/nologo", "/fo"]).arg(&object);
        cmd
    };
    let status = compiler
        .current_dir("platforms/windows")
        .arg(out.join("version.rc"))
        .status()
        .expect("run Windows resource compiler");
    assert!(status.success(), "compile Windows resources");
    println!("cargo:rustc-link-arg-bin=wavora={}", object.display());
}
