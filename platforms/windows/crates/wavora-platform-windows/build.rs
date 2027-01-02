use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    optics_build::relay_rpaths(&["DEP_OPTICS_GFX_RS_RPATHS"], false);
    println!("cargo::rustc-check-cfg=cfg(optics_dxil_kernel)");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    assert!(
        env::var("DEP_OPTICS_GFX_RS_STORAGE_KERNEL").as_deref() == Ok("1"),
        "Windows requires the Optics D3D12 storage kernel API"
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let module = naga::front::wgsl::parse_str(concat!(
        include_str!("src/vfx/storage.wgsl"),
        "\n",
        include_str!("../../../../assets/shaders/builtin_chroma_wave.wgsl")
    ))
    .expect("parse Chroma Wave storage kernel");
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .expect("validate Chroma Wave");
    let options = naga::back::hlsl::Options {
        shader_model: naga::back::hlsl::ShaderModel::V6_0,
        ..Default::default()
    };
    let mut shader = String::new();
    let pipeline = naga::back::hlsl::PipelineOptions::default();
    let reflection = naga::back::hlsl::Writer::new(&mut shader, &options, &pipeline)
        .write(&module, &info, None)
        .expect("lower Chroma Wave to HLSL");
    let entry = reflection.entry_point_names[0]
        .as_ref()
        .expect("bind Chroma Wave");
    fs::write(out.join("chroma.hlsl"), shader).unwrap();
    println!("cargo:rerun-if-env-changed=SLANGC");
    println!("cargo:rerun-if-changed=src/vfx/storage.wgsl");
    println!("cargo:rerun-if-changed=../../../../assets/shaders/builtin_chroma_wave.wgsl");
    let status = Command::new(env::var_os("SLANGC").unwrap_or_else(|| "slangc".into()))
        .current_dir(out)
        .args([
            "chroma.hlsl",
            "-entry",
            entry,
            "-stage",
            "compute",
            "-target",
            "dxil",
            "-profile",
            "sm_6_6",
            "-o",
            "chroma.dxil",
        ])
        .status()
        .expect("SLANGC is required to build the Optics D3D12 kernel");
    assert!(status.success(), "SLANGC failed to compile Chroma Wave");
    println!("cargo::rustc-cfg=optics_dxil_kernel");
}
