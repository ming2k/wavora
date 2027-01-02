//! External GPU VFX Pack runtime: manifest discovery, `naga` SPIR-V
//! compilation & caching, crash sentinel, and Optics bindless compute execution
//! (ADR-0010).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap
)]

pub mod abi;
pub mod backend;
pub mod compiler;
pub mod conditioning;
pub mod lyrics_raster;
pub mod manager;
pub mod manifest;
pub mod sentinel;

pub use abi::{
    VFX_ACCUM_CHANNELS, VFX_AUDIO_TEX_HEIGHT, VFX_AUDIO_TEX_WIDTH, VFX_CLICK_DRAG_THRESHOLD_PX,
    VFX_CLICK_INITIAL_AGE_SEC, VFX_CLICK_SETTLE_SEC, VFX_FLAG_HAS_BACKDROP,
    VFX_FLAG_HAS_TRACK_INFO, VFX_PARTICLE_DEFAULT_COUNT, VFX_PARTICLE_MAX_COUNT,
    VFX_PARTICLE_MIN_COUNT, VFX_PARTICLE_STRIDE_WORDS, VFX_UNIFORM_TEX_WIDTH,
    VFX_UNIFORM_VEC4_COUNT, VfxLyricCue, VfxLyricFrame, VfxLyricSegment, VfxPointerInput,
    VfxPointerTracker, VfxPushConstants, VfxTrackMeta, VfxUniforms, normalize_frequency_hz,
    normalize_loudness_db, normalize_pitch_hz, pack_audio_texture, pack_conditioned_audio_texture,
    pack_smoothed_audio_texture, srgb_to_linear_vec4,
};
pub use backend::{
    BUILTIN_CHROMA_WAVE_ID, BUILTIN_CHROMA_WAVE_WGSL, CompiledPackShaders, UnsupportedVfxBackend,
    VfxBackendCapabilities, VfxFrameInput, VfxFrameOutput, VfxGpuBackend, VfxRenderPass,
    compile_pack_shaders,
};
pub use compiler::{
    CompiledVfxShader, SPIRV_MAGIC, VFX_COMPILER_ABI_VERSION, VFX_PARTICLE_WORKGROUP_SIZE,
    VFX_WORKGROUP_SIZE, compile_vfx_particle_wgsl, compile_vfx_wgsl, prepare_vfx_particle_shader,
    prepare_vfx_shader, validate_vfx_particle_spirv, validate_vfx_spirv,
};
pub use conditioning::{
    AudioConditioner, AudioConditioningConfig, ConditionedAudio, DEFAULT_ONSET_SENSITIVITY,
    DEFAULT_SMOOTHING, DEFAULT_SPECTRUM_SPATIAL_SMOOTH, DEFAULT_SPECTRUM_TILT, PitchVisualTracker,
    VfxConditioningOverrides, condition_spectrum, condition_spectrum_for_vfx,
};
pub use lyrics_raster::{
    AsyncLyricRasterizer, LYRIC_TEX_HEIGHT, LYRIC_TEX_WIDTH, RasterizedLyric, RasterizedTrackInfo,
    TRACK_INFO_TEX_HEIGHT, TRACK_INFO_TEX_WIDTH, VfxLyricRasterizer,
};
pub use manager::{
    BUILTIN_DEFAULT_PARAMS, BUILTIN_PACK_PARAMS_KEY, BUILTIN_PARAM_MAX, BUILTIN_PARAM_MIN,
    VfxFailureStage, VfxInstallOutcome, VfxLoadFailure, VfxLoadState, VfxManager, VfxStartupNotice,
};
pub use manifest::{
    AiryDeckConfig, AlignX, AlignY, DOCK_DECK_DEFAULT_OPACITY, DOCK_DECK_MIN_OPACITY, DeckSpec,
    DeckStyle, DockDeckConfig, LyricsSpec, LyricsStyle, MAX_SHADER_SOURCE_BYTES,
    MAX_SHADER_SPIRV_BYTES, MAX_VFX_PARAMS, PRESENTATION_DEFAULT_AIRY_WIDTH,
    PRESENTATION_DEFAULT_COMPACT_DOCK_WIDTH, PRESENTATION_DEFAULT_DETACHED_LYRICS_WIDTH,
    PRESENTATION_DEFAULT_DOCK_WIDTH, PRESENTATION_MAX_OFFSET_X, PRESENTATION_MAX_OFFSET_Y,
    PRESENTATION_MAX_WIDTH, PRESENTATION_MIN_WIDTH, PlacementSpec, PresentationLayout,
    ResolvedPresentation, ResolvedSlot, ShaderFormat, SlotPlacement, VFX_MANIFEST_SCHEMA,
    VFX_SHADER_ABI_VERSION, VfxConfig, VfxDiagnostic, VfxManifest, VfxPack, VfxPackOrigin,
    VfxPackSource, VfxParamSpec, VfxParticlesSpec, VfxPaths, VfxPresentationSpec, VfxShaderAsset,
    WAVORA_VFX_DIR_ENV, discover_packs, expand_import_path,
};
pub use sentinel::{STABLE_FRAME_THRESHOLD, VfxSentinel};

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    struct StubBackend(VfxBackendCapabilities);

    impl VfxGpuBackend for StubBackend {
        fn capabilities(&self) -> VfxBackendCapabilities {
            self.0
        }
    }

    #[test]
    fn manifest_parses_valid_v1_toml_and_clamps_bounds() {
        let toml = r#"
schema = 1
id = "lyric-stardust-3d"
name = "Lyric Stardust 3D"
author = "Wavora"
license = "MIT"
entry = "main.wgsl"
uses_lyrics = true
uses_feedback = true
default_scale = 2.0

[[params]]
id = "drift"
label = "Particle Drift"
default = 5.0
min = 0.0
max = 1.0
"#;
        let m = VfxManifest::parse_toml(toml).expect("valid manifest");
        assert_eq!(m.id, "lyric-stardust-3d");
        assert!(m.uses_lyrics);
        assert!(m.uses_feedback);
        assert!((m.default_scale - 1.0).abs() < f32::EPSILON);
        assert_eq!(m.params.len(), 1);
        assert!((m.params[0].default - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn manifest_rejects_path_traversal_and_bad_schema() {
        let bad_traversal = r#"
schema = 1
id = "evil"
name = "Evil"
entry = "../secret.wgsl"
"#;
        assert!(VfxManifest::parse_toml(bad_traversal).is_err());

        let bad_schema = r#"
schema = 99
id = "future"
name = "Future"
entry = "main.wgsl"
"#;
        assert!(VfxManifest::parse_toml(bad_schema).is_err());

        let bad_abi = r#"
schema = 1
abi = 99
id = "future-abi"
name = "Future ABI"
entry = "main.spv"
"#;
        assert!(VfxManifest::parse_toml(bad_abi).is_err());

        let legacy_glsl = r#"
schema = 1
id = "legacy-glsl"
name = "Legacy GLSL"
entry = "main.frag"
"#;
        assert!(VfxManifest::parse_toml(legacy_glsl).is_err());
    }

    #[test]
    fn discovery_loads_directory_and_wvfx_zip_with_dev_precedence() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut paths = VfxPaths::isolated(dir.path());
        let dev = dir.path().join("dev");
        paths.dev_dir = Some(dev.clone());

        // 1. Pack in data_dir as .wvfx zip
        fs::create_dir_all(&paths.data_dir).expect("mkdir data_dir");
        let zip_path = paths.data_dir.join("aurora.wvfx");
        {
            let file = fs::File::create(&zip_path).expect("create zip");
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            writer
                .start_file("manifest.toml", opts)
                .expect("start manifest");
            writer
                .write_all(
                    b"schema = 1\nid = \"aurora\"\nname = \"Aurora Zip\"\nentry = \"main.wgsl\"\n",
                )
                .expect("write manifest");
            writer.start_file("main.wgsl", opts).expect("start shader");
            writer
                .write_all(
                    b"fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return vec4<f32>(1.0); }",
                )
                .expect("write shader");
            writer.finish().expect("finish zip");
        }

        // 2. Override same ID in dev_dir
        let dev_pack = dev.join("aurora");
        fs::create_dir_all(&dev_pack).expect("mkdir dev pack");
        fs::write(
            dev_pack.join("manifest.toml"),
            "schema = 1\nid = \"aurora\"\nname = \"Aurora Dev\"\nentry = \"main.wgsl\"\n",
        )
        .expect("write dev manifest");
        fs::write(
            dev_pack.join("main.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.5); }",
        )
        .expect("write dev shader");

        let (packs, diagnostics) = discover_packs(&paths);
        assert!(
            diagnostics.is_empty(),
            "unexpected diagnostics: {diagnostics:?}"
        );
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].manifest.name, "Aurora Dev");
        assert!(packs[0].hot_reload_stamp().is_some());
    }

    #[test]
    fn compiler_compiles_wgsl_and_hits_blake3_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = dir.path().join("spirv-cache");
        let wgsl = r"
fn main_image(frag_coord: vec2<f32>) -> vec4<f32> {
    let res = i_resolution();
    let uv = frag_coord / max(res.xy, vec2<f32>(1.0));
    let pitch = i_pitch().y;
    let loud = i_loudness_smooth().y;
    let lyric = sample_lyric_current(uv);
    let accent = i_accent().rgb * (0.4 + 0.6 * loud);
    return vec4<f32>(mix(accent, vec3<f32>(1.0, pitch, 0.8), lyric.a), 1.0);
}
";
        let first =
            compile_vfx_wgsl(wgsl, Some(&cache)).expect("WGSL should compile to valid SPIR-V");
        assert!(!first.from_cache);
        assert_eq!(first.spirv.first().copied(), Some(SPIRV_MAGIC));

        let second = compile_vfx_wgsl(wgsl, Some(&cache)).expect("second compile should hit cache");
        assert!(second.from_cache);
        assert_eq!(first.spirv, second.spirv);
        assert_eq!(first.cache_hash, second.cache_hash);
    }

    #[test]
    fn runtime_descriptor_arrays_require_a_capability_even_on_cache_hits() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = BUILTIN_CHROMA_WAVE_WGSL;
        let original = compile_vfx_wgsl(source, Some(dir.path())).unwrap();
        let mut words = original.spirv.clone();
        assert_eq!(words[1], 0x0001_0300);
        let declarations: Vec<_> = words[5..]
            .as_chunks::<2>()
            .0
            .iter()
            .take_while(|op| op[0] == (2 << 16) | 0x0011)
            .enumerate()
            .filter_map(|(index, op)| (op[1] == 5302).then_some(5 + index * 2))
            .collect();
        assert_eq!(declarations.len(), 1, "OpCapability RuntimeDescriptorArray");
        let mut missing_extension = words.clone();
        let mut pos = 5;
        while missing_extension[pos] == (2 << 16) | 0x0011 {
            pos += 2;
        }
        while missing_extension[pos] & 0xffff == 0x000a {
            let count = (missing_extension[pos] >> 16) as usize;
            missing_extension.drain(pos..pos + count);
        }
        let bytes: Vec<u8> = missing_extension
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect();
        let error = validate_vfx_spirv(&bytes).expect_err("missing extension");
        assert!(error.contains("SPV_EXT_descriptor_indexing"), "{error}");
        let offset = declarations[0];
        words.drain(offset..offset + 2);
        let invalid: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        let error = validate_vfx_spirv(&invalid).expect_err("missing capability");
        assert!(error.contains("RuntimeDescriptorArray"), "{error}");

        let cache = dir
            .path()
            .join(&original.cache_hash[..2])
            .join(format!("{}.spv", original.cache_hash));
        fs::write(cache, invalid).unwrap();
        let recovered = compile_vfx_wgsl(source, Some(dir.path())).unwrap();
        assert!(!recovered.from_cache);
        assert_eq!(recovered.spirv, original.spirv);
        assert!(
            compile_vfx_wgsl(source, Some(dir.path()))
                .unwrap()
                .from_cache
        );
    }

    #[test]
    fn spirv_validator_accepts_valid_abi_v1_module_and_rejects_violations() {
        // Round-trip our built-in WGSL → SPIR-V bytes → universal `.spv` validator.
        let compiled =
            compile_vfx_wgsl(BUILTIN_CHROMA_WAVE_WGSL, None).expect("built-in WGSL must compile");
        let mut spv_bytes = Vec::with_capacity(compiled.spirv.len() * 4);
        for word in &compiled.spirv {
            spv_bytes.extend_from_slice(&word.to_le_bytes());
        }

        let validated =
            validate_vfx_spirv(&spv_bytes).expect("ABI-compliant SPIR-V must pass validation");
        assert_eq!(validated.spirv, compiled.spirv);
        assert!(!validated.from_cache);

        // Reject corrupt/non-SPIR-V bytes.
        assert!(validate_vfx_spirv(b"not spirv").is_err());

        // Reject wrong workgroup size (4x4x1 instead of 8x8x1).
        let wrong_wg_spv = compile_raw_wgsl_to_spv_bytes(
            r"
@compute @workgroup_size(4, 4, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {}
",
        );
        let err = validate_vfx_spirv(&wrong_wg_spv).expect_err("wrong workgroup size must fail");
        assert!(err.contains("workgroup size"), "unexpected error: {err}");

        // Reject wrong entry point name.
        let wrong_ep_spv = compile_raw_wgsl_to_spv_bytes(
            r"
@compute @workgroup_size(8, 8, 1)
fn render(@builtin(global_invocation_id) gid: vec3<u32>) {}
",
        );
        let err = validate_vfx_spirv(&wrong_ep_spv).expect_err("wrong entry point must fail");
        assert!(err.contains("entry point"), "unexpected error: {err}");

        // Reject out-of-contract descriptor set binding.
        let bad_binding_spv = compile_raw_wgsl_to_spv_bytes(
            r"
@group(1) @binding(0) var<uniform> extra: vec4<f32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let _x = extra.x;
}
",
        );
        let err =
            validate_vfx_spirv(&bad_binding_spv).expect_err("out-of-contract binding must fail");
        assert!(err.contains("ABI violation"), "unexpected error: {err}");

        // Reject a push-constant block one word over the ABI limit.
        let big_pc_spv = compile_raw_wgsl_to_spv_bytes(
            r"
struct BigPc { a: vec4<u32>, b: vec4<u32>, c: vec4<u32>, d: vec4<u32>, e: vec4<u32> };
var<immediate> pc: BigPc;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let _x = pc.a.x;
}
",
        );
        let err = validate_vfx_spirv(&big_pc_spv).expect_err("oversized push constants must fail");
        assert!(
            err.contains("push-constant size"),
            "unexpected error: {err}"
        );

        // Reject truncated SPIR-V instruction.
        let mut truncated = spv_bytes[..24].to_vec();
        // Overwrite first instruction word count to 9999.
        truncated[20..24].copy_from_slice(&((9999_u32 << 16) | 0x0011).to_le_bytes());
        assert!(validate_vfx_spirv(&truncated).is_err());

        // Reject unsupported SPIR-V version (2.0).
        let mut bad_ver = spv_bytes.clone();
        bad_ver[4..8].copy_from_slice(&0x0002_0000_u32.to_le_bytes());
        assert!(validate_vfx_spirv(&bad_ver).is_err());

        let spv_op = |wc: u32, op: u32| (wc << 16) | op;

        // Reject disallowed capability (PhysicalStorageBufferAddresses = 5347).
        let bad_cap_words: Vec<u32> = vec![
            SPIRV_MAGIC,
            0x0001_0300,
            0,
            10,
            0,
            spv_op(2, 17),
            1, // OpCapability Shader
            spv_op(2, 17),
            5347, // OpCapability PhysicalStorageBufferAddresses
        ];
        let bad_cap_bytes: Vec<u8> = bad_cap_words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let err = validate_vfx_spirv(&bad_cap_bytes)
            .expect_err("PhysicalStorageBufferAddresses must be rejected");
        assert!(err.contains("disallowed"), "unexpected error: {err}");

        // Reject OpExecutionModeId with wrong LocalSizeId, accept [8, 8, 1].
        let local_size_id_words = |x: u32, y: u32, z: u32| -> Vec<u8> {
            let words: Vec<u32> = vec![
                SPIRV_MAGIC,
                0x0001_0300,
                0,
                20,
                0,
                spv_op(2, 17),
                1, // OpCapability Shader
                spv_op(5, 15),
                5, // GLCompute
                1, // entry_id
                u32::from_le_bytes(*b"main"),
                0, // null terminator
                spv_op(6, 331),
                1,  // entry_id
                38, // LocalSizeId
                3,
                4,
                5,
                spv_op(4, 21),
                2, // u32 type id
                32,
                0,
                spv_op(4, 43),
                2,
                3,
                x,
                spv_op(4, 43),
                2,
                4,
                y,
                spv_op(4, 43),
                2,
                5,
                z,
            ];
            words.iter().flat_map(|w| w.to_le_bytes()).collect()
        };
        assert!(validate_vfx_spirv(&local_size_id_words(8, 8, 1)).is_ok());
        assert!(validate_vfx_spirv(&local_size_id_words(16, 8, 1)).is_err());

        // Reject PushConstant with unsized RuntimeArray (fail-closed size check).
        let unsized_pc_words: Vec<u32> = vec![
            SPIRV_MAGIC,
            0x0001_0300,
            0,
            20,
            0,
            spv_op(2, 17),
            1, // OpCapability Shader
            spv_op(5, 15),
            5,
            1,
            u32::from_le_bytes(*b"main"),
            0,
            spv_op(6, 16),
            1,
            17,
            8,
            8,
            1,
            spv_op(4, 21),
            2,
            32,
            0, // u32
            spv_op(3, 29),
            3,
            2, // OpTypeRuntimeArray<u32>
            spv_op(3, 30),
            4,
            3, // OpTypeStruct { RuntimeArray<u32> }
            spv_op(4, 32),
            5,
            9, // PushConstant
            4,
            spv_op(4, 59),
            5,
            6,
            9, // OpVariable PushConstant
        ];
        let unsized_pc_bytes: Vec<u8> = unsized_pc_words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let err = validate_vfx_spirv(&unsized_pc_bytes)
            .expect_err("unsized push constant block must fail closed");
        assert!(err.contains("push-constant"), "unexpected error: {err}");
    }

    #[test]
    fn spirv_pack_loads_from_directory_and_wvfx_archive() {
        let compiled = compile_vfx_wgsl(
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return i_accent(); }",
            None,
        )
        .expect("compile helper WGSL");
        let mut spv_bytes = Vec::with_capacity(compiled.spirv.len() * 4);
        for word in &compiled.spirv {
            spv_bytes.extend_from_slice(&word.to_le_bytes());
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let paths = VfxPaths::isolated(dir.path());
        fs::create_dir_all(&paths.data_dir).expect("mkdir data_dir");

        // 1. Directory pack with `.spv` entry.
        let dir_pack = paths.data_dir.join("slang-nebula");
        fs::create_dir_all(&dir_pack).expect("mkdir dir pack");
        fs::write(
            dir_pack.join("manifest.toml"),
            "schema = 1\nabi = 1\nid = \"slang-nebula\"\nname = \"Slang Nebula\"\nentry = \"main.spv\"\n",
        )
        .expect("write manifest");
        fs::write(dir_pack.join("main.spv"), &spv_bytes).expect("write spv");

        // 2. `.wvfx` zip archive with `.spv` entry.
        let zip_path = paths.data_dir.join("hlsl-prism.wvfx");
        {
            let file = fs::File::create(&zip_path).expect("create zip");
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            writer
                .start_file("manifest.toml", opts)
                .expect("start manifest");
            writer
                .write_all(
                    b"schema = 1\nabi = 1\nid = \"hlsl-prism\"\nname = \"HLSL Prism\"\nentry = \"main.spv\"\n",
                )
                .expect("write manifest");
            writer.start_file("main.spv", opts).expect("start spv");
            writer.write_all(&spv_bytes).expect("write spv");
            writer.finish().expect("finish zip");
        }

        let (packs, diagnostics) = discover_packs(&paths);
        assert!(diagnostics.is_empty(), "diagnostics: {diagnostics:?}");
        assert_eq!(packs.len(), 2);

        for pack in &packs {
            assert_eq!(pack.manifest.entry_format(), Some(ShaderFormat::Spirv));
            let asset = pack.read_entry_asset().expect("read .spv asset");
            assert!(matches!(asset, VfxShaderAsset::Spirv(_)));
            let ready =
                prepare_vfx_shader(&asset, Some(&paths.cache_dir)).expect("validate .spv pack");
            assert_eq!(ready.spirv, compiled.spirv);
        }
    }

    fn compile_raw_wgsl_to_spv_bytes(source: &str) -> Vec<u8> {
        let module = naga::front::wgsl::parse_str(source).expect("parse raw WGSL");
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("validate raw WGSL");
        let words = naga::back::spv::write_vec(
            &module,
            &info,
            &naga::back::spv::Options {
                lang_version: (1, 3),
                ..Default::default()
            },
            None,
        )
        .expect("emit SPIR-V");
        let mut bytes = Vec::with_capacity(words.len() * 4);
        for word in words {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn sentinel_quarantines_crashed_pack_and_clears_after_stable_frames() {
        let dir = tempfile::tempdir().expect("tempdir");

        // Simulate crash: begin_activation without surviving 3 frames.
        {
            let (mut s, crashed) = VfxSentinel::open(dir.path());
            assert!(crashed.is_none());
            s.begin_activation("broken-shader");
            s.note_frame_submitted();
            // Process crashes here!
        }

        // Next boot: broken-shader must be quarantined.
        let (mut s, crashed) = VfxSentinel::open(dir.path());
        assert_eq!(crashed.as_deref(), Some("broken-shader"));
        assert!(s.is_quarantined("broken-shader"));

        // Healthy shader survives 3 frames and clears pending sentinel.
        s.begin_activation("healthy-shader");
        for _ in 0..STABLE_FRAME_THRESHOLD {
            s.note_frame_submitted();
        }
        let (s2, crashed2) = VfxSentinel::open(dir.path());
        assert!(crashed2.is_none());
        assert!(!s2.is_quarantined("healthy-shader"));
    }

    #[test]
    fn uniforms_byte_packing_preserves_exact_f32_bits() {
        let u = VfxUniforms {
            i_time: [1234.5678, 0.016_666_7, 42.0, 98.75],
            i_pitch: [
                440.0,
                normalize_pitch_hz(440.0),
                0.92,
                normalize_frequency_hz(1800.0),
            ],
            ..Default::default()
        };
        let bytes = u.to_rgba8_bytes();
        // Row 1 (i_time) starts at byte offset 16.
        let t0 = f32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        assert_eq!(t0.to_bits(), 1234.5678_f32.to_bits());
    }

    #[test]
    fn lyric_rasterizer_encodes_syllable_timing_and_coverage() {
        let mut rasterizer = VfxLyricRasterizer::new();
        let cue = VfxLyricCue {
            key: 1,
            text: "Hello World".to_owned(),
            translation: Some("你好世界".to_owned()),
            segments: vec![
                VfxLyricSegment {
                    text: "Hello ".to_owned(),
                    start_norm: 0.0,
                    end_norm: 0.45,
                },
                VfxLyricSegment {
                    text: "World".to_owned(),
                    start_norm: 0.5,
                    end_norm: 1.0,
                },
            ],
            role: 0.0,
        };
        let out = rasterizer.rasterize(&cue);
        assert_eq!(out.width, LYRIC_TEX_WIDTH);
        assert_eq!(out.height, LYRIC_TEX_HEIGHT);
        assert_eq!(
            out.rgba.len(),
            (LYRIC_TEX_WIDTH * LYRIC_TEX_HEIGHT * 4) as usize
        );
        let lit_pixels = out
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 16)
            .count();
        assert!(
            lit_pixels > 100,
            "expected rasterized glyph pixels, got {lit_pixels}"
        );
    }

    #[test]
    fn pitch_visual_tracker_rejects_glitches_bridges_unvoiced_and_holds_silence() {
        let mut tracker = PitchVisualTracker::new(0.40);
        // Settle around A4 (440 Hz -> ~0.55 normalized).
        let a4_norm = normalize_pitch_hz(440.0);
        for _ in 0..90 {
            tracker.update(440.0, 0.9, 0.9, 0.45, true, 1.0 / 60.0, 1.0);
        }
        let settled = tracker.value();
        assert!(
            (settled - a4_norm).abs() < 0.03,
            "expected tracker to settle near A4 ({a4_norm}), got {settled}"
        );

        // Single-frame octave jump glitch (880 Hz) must not cause a sharp spike.
        let after_glitch = tracker.update(880.0, 0.55, 0.85, 0.45, true, 1.0 / 60.0, 1.0);
        assert!(
            (after_glitch - settled).abs() < 0.01,
            "single-frame octave glitch should be rejected: {settled} -> {after_glitch}"
        );

        // Unvoiced/polyphonic passage with active audio: confidence drops to 0,
        // centroid shifts to 0.75. Tracker must never snap to 0 and glides smoothly.
        let mut prev = after_glitch;
        for _ in 0..120 {
            let next = tracker.update(0.0, 0.0, 0.0, 0.75, true, 1.0 / 60.0, 1.0);
            assert!(
                next > 0.35 && (next - prev).abs() < 0.02,
                "unvoiced glide must stay continuous without snapping: {prev} -> {next}"
            );
            prev = next;
        }
        assert!(
            prev > settled + 0.05,
            "expected tracker to bridge toward brighter centroid, ended at {prev}"
        );

        // Pause / silence: centroid collapses to 0, but tracker must hold near
        // its melodic anchor instead of drifting down toward 0.10.
        for _ in 0..120 {
            tracker.update(0.0, 0.0, 0.0, 0.0, false, 1.0 / 60.0, 1.0);
        }
        assert!(
            (tracker.value() - settled).abs() < 0.05,
            "silence/pause should hold near melodic anchor ({settled}), got {}",
            tracker.value()
        );
    }

    #[test]
    fn spectrum_conditioning_balances_tilt_and_smooths_spikes() {
        let mut flat = [0.5_f32; wavora_audio_analysis::SPECTRUM_BANDS];
        let conditioned = condition_spectrum_for_vfx(&flat);
        assert!(
            conditioned[wavora_audio_analysis::SPECTRUM_BANDS - 1] > conditioned[0],
            "tilt compensation should lift treble relative to sub-bass"
        );

        let raw_flat = condition_spectrum(&flat, 0.0, 0.0);
        assert!((raw_flat[0] - 0.5).abs() < 1e-5);
        assert!((raw_flat[wavora_audio_analysis::SPECTRUM_BANDS - 1] - 0.5).abs() < 1e-5);

        flat.fill(0.0);
        flat[10] = 1.0;
        let smoothed = condition_spectrum_for_vfx(&flat);
        assert!(
            smoothed[10] < 0.8 && smoothed[9] > 0.1 && smoothed[11] > 0.1,
            "3-tap spatial kernel should soften single-bin spikes"
        );
        let crisp = condition_spectrum(&flat, 0.0, 0.0);
        assert!((crisp[10] - 1.0).abs() < 1e-5 && crisp[9] == 0.0 && crisp[11] == 0.0);
    }

    #[test]
    fn audio_conditioner_respects_onset_sensitivity_and_manifest_overrides() {
        let toml = r#"
schema = 1
id = "rhythm-pack"
name = "Rhythm Pack"
entry = "main.wgsl"
smoothing = 0.4

[conditioning]
spectrum_tilt = 0.2
spectrum_spatial_smooth = 0.1
onset_sensitivity = 1.8
"#;
        let m = VfxManifest::parse_toml(toml).expect("valid manifest with conditioning");
        let cfg = m.effective_conditioning();
        assert!((cfg.smoothing - 0.4).abs() < 1e-5);
        assert!((cfg.spectrum_tilt - 0.2).abs() < 1e-5);
        assert!((cfg.spectrum_spatial_smooth - 0.1).abs() < 1e-5);
        assert!((cfg.onset_sensitivity - 1.8).abs() < 1e-5);

        let features = wavora_audio_analysis::AudioFeatures {
            onset: 0.4,
            energy: 0.5,
            rms: 0.2,
            ..Default::default()
        };
        let mut low_sens = AudioConditioner::default();
        let mut high_sens = AudioConditioner::default();
        let out_low = low_sens.update(
            &features,
            true,
            1.0 / 60.0,
            AudioConditioningConfig {
                onset_sensitivity: 0.4,
                ..Default::default()
            },
        );
        let out_high = high_sens.update(
            &features,
            true,
            1.0 / 60.0,
            AudioConditioningConfig {
                onset_sensitivity: 1.8,
                ..Default::default()
            },
        );
        assert!(
            out_high.onset > out_low.onset * 2.0,
            "higher onset_sensitivity should produce stronger transient pulse: low={} high={}",
            out_low.onset,
            out_high.onset
        );
    }

    #[test]
    fn audio_conditioner_decouples_fast_attack_from_fluid_release() {
        let hit = wavora_audio_analysis::AudioFeatures {
            onset: 1.0,
            bass: 1.0,
            energy: 1.0,
            rms: 0.5,
            ..Default::default()
        };
        let silence = wavora_audio_analysis::AudioFeatures::default();
        let fluid_cfg = AudioConditioningConfig {
            smoothing: 1.0,
            ..Default::default()
        };
        let snappy_cfg = AudioConditioningConfig {
            smoothing: 0.0,
            ..Default::default()
        };

        let mut fluid = AudioConditioner::default();
        let mut snappy = AudioConditioner::default();
        let dt = 1.0 / 60.0;

        // Even at maximum fluid smoothing, attack on a single 16.6 ms frame must be immediate.
        let hit_fluid = fluid.update(&hit, true, dt, fluid_cfg);
        let hit_snappy = snappy.update(&hit, true, dt, snappy_cfg);
        assert!(
            hit_fluid.onset > 0.95 && hit_fluid.bass > 0.70,
            "attack must stay fast even at smoothing=1.0: onset={} bass={}",
            hit_fluid.onset,
            hit_fluid.bass
        );
        assert!(
            (hit_fluid.bass - hit_snappy.bass).abs() < 1e-5,
            "rhythmic attack must be decoupled from smoothing"
        );

        // On release to silence, fluid smoothing must decay noticeably slower than snappy.
        let mut decay_fluid = hit_fluid;
        let mut decay_snappy = hit_snappy;
        for _ in 0..6 {
            decay_fluid = fluid.update(&silence, true, dt, fluid_cfg);
            decay_snappy = snappy.update(&silence, true, dt, snappy_cfg);
        }
        assert!(
            decay_fluid.bass > decay_snappy.bass + 0.3,
            "release should remain fluid at smoothing=1.0: fluid={} snappy={}",
            decay_fluid.bass,
            decay_snappy.bass
        );
    }

    #[test]
    fn async_lyric_rasterizer_produces_cues_off_thread_and_bounds_staging_cache() {
        let mut async_raster = AsyncLyricRasterizer::new();
        let cue1 = VfxLyricCue {
            key: 101,
            text: "Hello World".to_owned(),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };
        let cue2 = VfxLyricCue {
            key: 102,
            text: "Next Line".to_owned(),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };

        async_raster.request(&cue1);
        async_raster.request(&cue1); // duplicate must be ignored
        async_raster.request(&cue2);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut got1 = None;
        while std::time::Instant::now() < deadline {
            async_raster.poll_ready();
            if got1.is_none() {
                got1 = async_raster.take_ready(101);
            }
            if got1.is_some() {
                // Wait briefly until cue2 is also staged so we can verify retain_keys.
                if async_raster.take_ready(102).is_some() {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let r1 = got1.expect("cue1 should rasterize on background thread");
        assert_eq!((r1.width, r1.height), (LYRIC_TEX_WIDTH, LYRIC_TEX_HEIGHT));
        assert_eq!(
            r1.rgba.len(),
            (LYRIC_TEX_WIDTH * LYRIC_TEX_HEIGHT * 4) as usize
        );

        // Evicting stale keys must keep staging memory bounded.
        async_raster.retain_keys(&[999]);
        assert!(async_raster.take_ready(101).is_none());
        assert!(!async_raster.has_pending());
    }

    #[test]
    fn async_lyric_rasterizer_sync_requests_preempts_stale_scrub_keys_and_prioritizes_current() {
        let mut async_raster = AsyncLyricRasterizer::new();
        let stale: Vec<VfxLyricCue> = (1..=8)
            .map(|k| VfxLyricCue {
                key: k,
                text: format!("Stale scrub line {k}"),
                translation: None,
                segments: Vec::new(),
                role: 0.0,
            })
            .collect();
        for c in &stale {
            async_raster.request(c);
        }

        // Immediately jump to a new scrub target [curr=900, next=901].
        let curr = VfxLyricCue {
            key: 900,
            text: "Target Current".to_owned(),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };
        let next = VfxLyricCue {
            key: 901,
            text: "Target Next".to_owned(),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };
        async_raster.sync_requests(&[&curr, &next], &[900, 901]);
        assert!(async_raster.has_pending());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut got_curr = false;
        let mut got_next = false;
        while std::time::Instant::now() < deadline && !(got_curr && got_next) {
            async_raster.poll_ready();
            async_raster.retain_keys(&[900, 901]);
            if async_raster.take_ready(900).is_some() {
                got_curr = true;
            }
            if async_raster.take_ready(901).is_some() {
                got_next = true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            got_curr && got_next,
            "target window cues must complete promptly"
        );
        assert!(!async_raster.has_pending());
    }

    #[test]
    fn builtin_chroma_wave_wgsl_compiles_to_valid_spirv() {
        let compiled = compile_vfx_wgsl(BUILTIN_CHROMA_WAVE_WGSL, None)
            .expect("built-in Chroma Wave WGSL must compile cleanly");
        assert_eq!(compiled.spirv.first().copied(), Some(SPIRV_MAGIC));
    }

    #[test]
    fn vfx_manager_round_trips_persisted_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = VfxPaths::isolated(dir.path());
        let neon = paths.data_dir.join("neon");
        let rain = paths.data_dir.join("rain");
        fs::create_dir_all(&neon).expect("mkdir neon");
        fs::create_dir_all(&rain).expect("mkdir rain");
        fs::write(
            neon.join("manifest.toml"),
            "schema = 1\nid = \"neon\"\nname = \"Neon\"\nentry = \"main.wgsl\"\nlyrics_pass = \"lyrics.wgsl\"\n\n[[params]]\nid = \"speed\"\nlabel = \"Speed\"\ndefault = 0.5\nmin = 0.0\nmax = 1.0\n",
        )
        .expect("write neon manifest");
        fs::write(
            neon.join("main.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }",
        )
        .expect("write neon shader");
        fs::write(
            neon.join("lyrics.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return sample_backdrop(vec2<f32>(0.5)); }",
        )
        .expect("write neon lyrics shader");

        fs::write(
            rain.join("manifest.toml"),
            "schema = 1\nid = \"rain\"\nname = \"Rain\"\nentry = \"main.wgsl\"\noverlay_pass = \"overlay.wgsl\"\n\n[[params]]\nid = \"mist\"\nlabel = \"Mist\"\ndefault = 0.5\nmin = 0.0\nmax = 1.0\n",
        )
        .expect("write rain manifest");
        fs::write(
            rain.join("main.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }",
        )
        .expect("write rain shader");
        fs::write(
            rain.join("overlay.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return sample_backdrop(vec2<f32>(0.5)); }",
        )
        .expect("write rain overlay shader");

        let full_caps = VfxBackendCapabilities {
            builtin_gpu: true,
            external_packs: true,
            multipass_overlay: true,
        };

        let mut mgr = VfxManager::with_backend(paths.clone(), Box::new(StubBackend(full_caps)));
        mgr.select_pack(Some("neon")).expect("select neon");
        assert!(mgr.active_uses_lyrics());
        assert!(!mgr.has_active_overlay());
        mgr.set_param(0, 0.88);
        mgr.set_render_scale(1.0);
        mgr.set_conditioning(AudioConditioningConfig {
            smoothing: 0.25,
            spectrum_tilt: 0.9,
            spectrum_spatial_smooth: 0.2,
            onset_sensitivity: 1.5,
        });
        let exported = mgr.export_config();

        // Backends without external pack support ignore persisted active_pack_id
        // while keeping saved pack_params intact.
        let mut restricted = VfxManager::new(paths.clone());
        restricted.apply_config(&exported);
        assert_eq!(restricted.active_pack_id(), None);
        assert_eq!(restricted.take_startup_notices(), []);
        assert_eq!(
            restricted.export_config().pack_params["neon"],
            exported.pack_params["neon"]
        );

        let mut mgr2 = VfxManager::with_backend(paths, Box::new(StubBackend(full_caps)));
        mgr2.apply_config(&exported);
        assert!((mgr2.render_scale() - 1.0).abs() < f32::EPSILON);
        assert!((mgr2.smoothing() - 0.25).abs() < f32::EPSILON);
        assert!((mgr2.conditioning().spectrum_tilt - 0.9).abs() < f32::EPSILON);
        assert!((mgr2.conditioning().spectrum_spatial_smooth - 0.2).abs() < f32::EPSILON);
        assert!((mgr2.conditioning().onset_sensitivity - 1.5).abs() < f32::EPSILON);
        assert_eq!(mgr2.active_pack_id(), Some("neon"));
        assert_eq!(
            mgr2.resolved_presentation().lyrics.style,
            LyricsStyle::Custom
        );
        assert!((mgr2.params()[0] - 0.88).abs() < f32::EPSILON);

        mgr2.select_pack(Some("rain")).expect("select rain");
        assert_eq!(
            mgr2.active_pack().unwrap().manifest.overlay_pass.as_deref(),
            Some("overlay.wgsl")
        );
        assert!(mgr2.has_active_overlay());
        assert!(!mgr2.active_uses_lyrics());
        mgr2.select_pack(None).expect("clear pack");
        assert!(!mgr2.has_active_overlay());

        // Legacy persisted configs containing removed multi-layer or presentation
        // keys must still deserialize cleanly without error.
        let legacy_toml = "active_pack_id = \"neon\"\nactive_lyrics_id = \"old\"\nactive_overlay_id = \"rain\"\n[presentation]\nlayout = \"cinema\"\n";
        let parsed: VfxConfig =
            toml::from_str(legacy_toml).expect("legacy config should deserialize");
        assert_eq!(parsed.active_pack_id.as_deref(), Some("neon"));
    }

    #[test]
    fn manifest_parses_and_clamps_deck_and_lyrics_presentation() {
        let dock_toml = r#"
schema = 1
id = "custom-dock"
name = "Custom Dock"
entry = "main.wgsl"

[presentation]
layout = "overlay"

[presentation.deck]
style = "dock"
cover = true
track = true
progress = false
opacity = 1.5
align_x = "center"
align_y = "end"
offset_x = 999.0
offset_y = -999.0
max_width = 1200.0

[presentation.lyrics]
style = "scroll"
align_x = "end"
align_y = "center"
max_width = 480.0
"#;
        let m = VfxManifest::parse_toml(dock_toml).expect("valid dock presentation manifest");
        let r = m.effective_presentation().resolve();
        assert_eq!(r.layout, PresentationLayout::Overlay);
        assert_eq!(
            r.deck.style,
            DeckStyle::Dock(DockDeckConfig {
                cover: true,
                track: true,
                progress: false,
                controls: true,
                opacity: 1.0,
            })
        );
        let dp = r.resolved_deck_placement();
        assert_eq!(dp.align_x, AlignX::Center);
        assert_eq!(dp.align_y, AlignY::End);
        assert!((dp.offset_x - PRESENTATION_MAX_OFFSET_X).abs() < f32::EPSILON);
        assert!((dp.offset_y + PRESENTATION_MAX_OFFSET_Y).abs() < f32::EPSILON);
        assert_eq!(dp.max_width, Some(PRESENTATION_MAX_WIDTH));

        assert_eq!(r.lyrics.style, LyricsStyle::Scroll);
        let lp = r.lyrics.placement.expect("detached lyrics placement");
        assert_eq!(lp.align_x, AlignX::End);
        assert_eq!(lp.align_y, AlignY::Center);
        assert_eq!(lp.max_width, Some(480.0));

        // Airy deck with style-private options.
        let airy_toml = r#"
schema = 1
id = "custom-airy"
name = "Custom Airy"
entry = "main.wgsl"

[presentation]
layout = "split"
lyrics = "custom"

[presentation.deck]
style = "airy"
cover = false
serif = false
progress = true
controls = true
"#;
        let m_airy = VfxManifest::parse_toml(airy_toml).expect("valid airy presentation manifest");
        let r_airy = m_airy.effective_presentation().resolve();
        assert_eq!(
            r_airy.deck.style,
            DeckStyle::Airy(AiryDeckConfig {
                cover: false,
                track: true,
                progress: true,
                controls: true,
                serif: false,
            })
        );
        assert_eq!(r_airy.lyrics.style, LyricsStyle::Custom);

        // Shorthand deck styles.
        let short_toml = r#"
schema = 1
id = "short-dock"
name = "Short Dock"
entry = "main.wgsl"

[presentation]
deck = "dock"
"#;
        let r_short = VfxManifest::parse_toml(short_toml)
            .expect("valid shorthand deck")
            .effective_presentation()
            .resolve();
        assert_eq!(
            r_short.deck.style,
            DeckStyle::Dock(DockDeckConfig::default())
        );
        assert!(
            matches!(r_short.deck.style, DeckStyle::Dock(cfg) if cfg.cover),
            "default dock deck must support cover thumbnail out of the box"
        );

        // Deck configuration never alters shader-facing properties (entry, passes, lyrics mode).
        let deck_cover_off_toml = r#"
schema = 1
id = "short-dock"
name = "Short Dock"
entry = "main.wgsl"

[presentation.deck]
style = "dock"
cover = false
"#;
        let m_on = VfxManifest::parse_toml(short_toml).expect("valid dock cover-on manifest");
        let m_off =
            VfxManifest::parse_toml(deck_cover_off_toml).expect("valid dock cover-off manifest");
        assert_eq!(m_on.entry, m_off.entry);
        assert_eq!(m_on.uses_lyrics, m_off.uses_lyrics);
        assert_eq!(m_on.uses_feedback, m_off.uses_feedback);
        assert_eq!(
            m_on.effective_presentation().resolve().lyrics,
            m_off.effective_presentation().resolve().lyrics
        );

        // Mismatched style-private options are rejected.
        let mismatched = r#"
schema = 1
id = "bad-airy"
name = "Bad Airy"
entry = "main.wgsl"

[presentation.deck]
style = "airy"
opacity = 0.5
"#;
        assert!(VfxManifest::parse_toml(mismatched).is_err());

        // Removed legacy slot keys are rejected (clean break).
        let legacy = r#"
schema = 1
id = "legacy-pres"
name = "Legacy"
entry = "main.wgsl"

[presentation]
cover = "custom"
controls = "pill"
"#;
        assert!(VfxManifest::parse_toml(legacy).is_err());

        // Partial placement override on a dock preserves its default Center × End anchor.
        let partial_dock = r#"
schema = 1
id = "partial-dock"
name = "Partial Dock"
entry = "main.wgsl"

[presentation]
layout = "overlay"

[presentation.deck]
style = "dock"
max_width = 480.0
offset_y = -16.0
"#;
        let r_partial = VfxManifest::parse_toml(partial_dock)
            .expect("valid partial dock placement")
            .effective_presentation()
            .resolve();
        let pdp = r_partial.resolved_deck_placement();
        assert_eq!(pdp.align_x, AlignX::Center);
        assert_eq!(pdp.align_y, AlignY::End);
        assert!((pdp.offset_y + 16.0).abs() < f32::EPSILON);
        assert_eq!(pdp.max_width, Some(480.0));

        // Unknown / legacy fields in `[presentation.lyrics]` are rejected.
        let bad_lyrics = r#"
schema = 1
id = "bad-lyrics"
name = "Bad Lyrics"
entry = "main.wgsl"

[presentation.lyrics]
style = "scroll"
placement = "group"
"#;
        assert!(VfxManifest::parse_toml(bad_lyrics).is_err());

        // Non-positive max_width is rejected by validate().
        let bad_width = r#"
schema = 1
id = "bad-pres"
name = "Bad"
entry = "main.wgsl"

[presentation.deck]
style = "dock"
max_width = -10.0
"#;
        assert!(VfxManifest::parse_toml(bad_width).is_err());
    }

    #[test]
    fn audio_texture_waveform_is_continuous_across_tau_and_long_sessions() {
        let spectrum = [0.4_f32; wavora_audio_analysis::SPECTRUM_BANDS];
        let dt = 1.0_f64 / 60.0;
        // Check continuity across the TAU boundary (where an f32 TAU-wrapped
        // clock previously snapped non-integer harmonics 5.2 and 8.7) as well
        // as after 100 hours of continuous playback.
        for &anchor in &[std::f64::consts::TAU - 0.5, 360_000.0_f64] {
            let mut prev = pack_smoothed_audio_texture(&spectrum, 0.8, 0.7, 0.6, anchor);
            for step in 1..=60 {
                let phase = anchor + f64::from(step) * dt;
                let curr = pack_smoothed_audio_texture(&spectrum, 0.8, 0.7, 0.6, phase);
                // Row 1 starts at SPECTRUM_BANDS * 4 bytes.
                let row1_start = wavora_audio_analysis::SPECTRUM_BANDS * 4;
                for i in 0..wavora_audio_analysis::SPECTRUM_BANDS {
                    let prev_val = prev[row1_start + i * 4];
                    let curr_val = curr[row1_start + i * 4];
                    let delta = prev_val.abs_diff(curr_val);
                    assert!(
                        delta <= 16,
                        "waveform jumped at phase={phase} bin={i}: {prev_val} -> {curr_val} (delta={delta})"
                    );
                }
                prev = curr;
            }
        }
    }

    #[test]
    fn shader_time_sec_anchors_per_pack_and_stays_continuous_across_tau() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = VfxPaths::isolated(dir.path());
        let bg = paths.data_dir.join("backdrop/aurora");
        fs::create_dir_all(&bg).expect("mkdir bg");
        fs::write(
            bg.join("manifest.toml"),
            "schema = 1\nid = \"aurora\"\nname = \"Aurora\"\nentry = \"main.wgsl\"\n",
        )
        .expect("write manifest");
        fs::write(
            bg.join("main.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }",
        )
        .expect("write shader");

        let mut mgr = VfxManager::new(paths);
        // Even if the app has been running for 3 days (259,200 s), a newly
        // activated pack must start at iTime.x == 0.0 in the high-precision
        // range of f32 and advance continuously across TAU without wrapping.
        let base_uptime = 259_200.0_f64;
        let dt = 1.0_f64 / 60.0;
        let t0 = mgr.shader_time_sec(base_uptime);
        assert!(t0.abs() < f32::EPSILON, "expected 0.0, got {t0}");

        let mut prev = t0;
        for frame in 1..=(60 * 15) {
            let t = mgr.shader_time_sec(base_uptime + f64::from(frame) * dt);
            let step = t - prev;
            assert!(
                (step - dt as f32).abs() < 1e-4,
                "shader_time_sec jumped or quantized at frame={frame}: prev={prev} t={t} step={step}"
            );
            prev = t;
        }
        assert!(prev > 14.9);

        // Switching to another pack re-anchors shader time cleanly at 0.0.
        mgr.select_pack(Some("aurora")).expect("select aurora");
        let switched_t0 = mgr.shader_time_sec(base_uptime + 15.0);
        assert!(
            switched_t0.abs() < f32::EPSILON,
            "switching pack should re-anchor iTime.x to 0.0, got {switched_t0}"
        );
    }

    #[test]
    fn validate_external_vfx_dir_when_set() {
        let Ok(dev_dir) = std::env::var(WAVORA_VFX_DIR_ENV) else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let mut paths = VfxPaths::isolated(dir.path());
        paths.dev_dir = Some(std::path::PathBuf::from(dev_dir));
        let (packs, diagnostics) = discover_packs(&paths);
        assert!(diagnostics.is_empty(), "VFX diagnostics: {diagnostics:?}");
        assert!(
            !packs.is_empty(),
            "expected at least one pack in {WAVORA_VFX_DIR_ENV}"
        );
        for pack in &packs {
            let asset = pack.read_entry_asset().expect("read entry shader");
            let compiled =
                prepare_vfx_shader(&asset, Some(&paths.cache_dir)).unwrap_or_else(|err| {
                    panic!("pack `{}` failed to prepare: {err}", pack.manifest.id)
                });
            assert_eq!(compiled.spirv.first().copied(), Some(SPIRV_MAGIC));
            if let Some(lyrics_asset) = pack
                .read_lyrics_pass_asset()
                .expect("read lyrics_pass shader")
            {
                let l_compiled = prepare_vfx_shader(&lyrics_asset, Some(&paths.cache_dir))
                    .unwrap_or_else(|err| {
                        panic!(
                            "pack `{}` lyrics_pass shader failed to prepare: {err}",
                            pack.manifest.id
                        )
                    });
                assert_eq!(l_compiled.spirv.first().copied(), Some(SPIRV_MAGIC));
            }
            if let Some(overlay_asset) = pack
                .read_overlay_pass_asset()
                .expect("read overlay_pass shader")
            {
                let ov_compiled = prepare_vfx_shader(&overlay_asset, Some(&paths.cache_dir))
                    .unwrap_or_else(|err| {
                        panic!(
                            "pack `{}` overlay_pass shader failed to prepare: {err}",
                            pack.manifest.id
                        )
                    });
                assert_eq!(ov_compiled.spirv.first().copied(), Some(SPIRV_MAGIC));
            }
            if let Some((particle_asset, count)) =
                pack.read_particles_asset().expect("read particles shader")
            {
                assert!(
                    (VFX_PARTICLE_MIN_COUNT..=VFX_PARTICLE_MAX_COUNT).contains(&count),
                    "pack `{}` particle count out of range: {count}",
                    pack.manifest.id
                );
                let p_compiled =
                    prepare_vfx_particle_shader(&particle_asset, Some(&paths.cache_dir))
                        .unwrap_or_else(|err| {
                            panic!(
                                "pack `{}` particles shader failed to prepare: {err}",
                                pack.manifest.id
                            )
                        });
                assert_eq!(p_compiled.spirv.first().copied(), Some(SPIRV_MAGIC));
            }
            let pres = pack.manifest.effective_presentation().resolve();
            if pack.manifest.id == "vinyl-halo" {
                assert_eq!(pres.layout, PresentationLayout::Overlay);
                assert!(
                    matches!(
                        pres.deck.style,
                        DeckStyle::Dock(cfg)
                            if !cfg.cover && cfg.track && cfg.progress && cfg.controls
                    ),
                    "vinyl-halo should use dock with cover explicitly hidden: {:?}",
                    pres.deck.style
                );
                assert_eq!(pres.lyrics.style, LyricsStyle::Hidden);
            } else if pack.manifest.id == "nocturne-glass" || pack.manifest.id == "stardust-lyrics"
            {
                assert_eq!(pres.layout, PresentationLayout::Overlay);
                assert!(
                    matches!(pres.deck.style, DeckStyle::Dock(cfg) if cfg.cover),
                    "nocturne-glass default dock should enable cover thumbnail: {:?}",
                    pres.deck.style
                );
                assert_eq!(pres.lyrics.style, LyricsStyle::Custom);
            } else if pack.manifest.id == "holo-card" {
                assert_eq!(pres.layout, PresentationLayout::Overlay);
                assert_eq!(pres.lyrics.style, LyricsStyle::Hidden);
            }
        }
    }

    #[test]
    fn particle_manifest_and_wgsl_spirv_pipeline_round_trip() {
        let toml = r#"
schema = 1
id = "stardust-test"
name = "Stardust Test"
role = "lyrics"
entry = "main.wgsl"
uses_lyrics = true

[particles]
shader = "particles.wgsl"
count = 999999
"#;
        let m = VfxManifest::parse_toml(toml).expect("valid particle manifest");
        let pspec = m.particles.expect("particles spec");
        assert_eq!(pspec.shader, "particles.wgsl");
        assert_eq!(pspec.count, VFX_PARTICLE_MAX_COUNT);

        // Reject path traversal in particles.shader.
        let bad = r#"
schema = 1
id = "evil-particles"
name = "Evil"
entry = "main.wgsl"

[particles]
shader = "../escape.wgsl"
"#;
        assert!(VfxManifest::parse_toml(bad).is_err());

        // Compile a real WGSL particle shader and round-trip validate its SPIR-V.
        let particle_wgsl = r"
fn main_particle(id: u32) {
    if (!has_particles()) { return; }
    var p = particle_load(id);
    p.pos_age.x = p.pos_age.x + 0.01;
    p.pos_age.w = p.pos_age.w + i_time().y;
    particle_store(id, p);
    let res = i_resolution().xy;
    let px = (p.pos_age.xy * 0.5 + vec2<f32>(0.5)) * res;
    splat_particle_disc(px, 1.5, i_accent().rgb * f32(i_lyric_cue_gen() > 0u));
}
";
        let compiled = compile_vfx_particle_wgsl(particle_wgsl, None)
            .expect("particle WGSL must compile to SPIR-V");
        let mut spv_bytes = Vec::with_capacity(compiled.spirv.len() * 4);
        for word in &compiled.spirv {
            spv_bytes.extend_from_slice(&word.to_le_bytes());
        }
        // Must pass 1D particle validator ([64, 1, 1] + binding 3) and fail 2D validator ([8, 8, 1]).
        let validated = validate_vfx_particle_spirv(&spv_bytes)
            .expect("compiled particle SPIR-V must pass ABI validation");
        assert_eq!(validated.spirv, compiled.spirv);
        assert!(
            validate_vfx_spirv(&spv_bytes).is_err(),
            "2D image validator must reject [64, 1, 1] particle compute shader"
        );

        // Composite shader reading sample_particles_and_decay must also compile & validate.
        let composite_wgsl = r"
fn main_image(frag_coord: vec2<f32>) -> vec4<f32> {
    let p_col = sample_particles_and_decay(frag_coord, 0.85);
    return vec4<f32>(p_col, 1.0);
}
";
        let comp = compile_vfx_wgsl(composite_wgsl, None).expect("composite WGSL must compile");
        let mut comp_bytes = Vec::with_capacity(comp.spirv.len() * 4);
        for word in &comp.spirv {
            comp_bytes.extend_from_slice(&word.to_le_bytes());
        }
        validate_vfx_spirv(&comp_bytes).expect("composite SPIR-V with binding 3 must validate");
    }

    #[test]
    fn pointer_tracker_detects_clean_clicks_rejects_drags_and_settles() {
        let mut tracker = VfxPointerTracker::default();
        assert_eq!(tracker.pointer_vec4(), [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(
            tracker.click_vec4(),
            [0.5, 0.5, 0.0, VFX_CLICK_INITIAL_AGE_SEC]
        );
        assert!(!tracker.needs_redraw());

        // Hover move inside viewport marks dirty.
        tracker.update(VfxPointerInput {
            norm_x: 0.25,
            norm_y: 0.75,
            is_hover: true,
            is_down: false,
            pressed: false,
            released: false,
            local_px: (100.0, 300.0),
        });
        assert!(tracker.needs_redraw());
        assert_eq!(tracker.pointer_vec4(), [0.25, 0.75, 1.0, 0.0]);
        tracker.clear_dirty();
        assert!(!tracker.needs_redraw());

        // Drag (> 8 px travel) must NOT increment click_count.
        tracker.update(VfxPointerInput {
            norm_x: 0.25,
            norm_y: 0.75,
            is_hover: true,
            is_down: true,
            pressed: true,
            released: false,
            local_px: (100.0, 300.0),
        });
        tracker.update(VfxPointerInput {
            norm_x: 0.45,
            norm_y: 0.75,
            is_hover: true,
            is_down: false,
            pressed: false,
            released: true,
            local_px: (140.0, 300.0),
        });
        assert_eq!(tracker.click_vec4()[2], 0.0);

        // Clean click (<= 8 px travel) increments click_count and enters settle window.
        tracker.update(VfxPointerInput {
            norm_x: 0.6,
            norm_y: 0.4,
            is_hover: true,
            is_down: true,
            pressed: true,
            released: false,
            local_px: (240.0, 160.0),
        });
        tracker.update(VfxPointerInput {
            norm_x: 0.61,
            norm_y: 0.41,
            is_hover: true,
            is_down: false,
            pressed: false,
            released: true,
            local_px: (243.0, 162.0),
        });
        let click = tracker.click_vec4();
        assert!((click[0] - 0.61).abs() < 1e-5);
        assert!((click[1] - 0.41).abs() < 1e-5);
        assert_eq!(click[2], 1.0);
        assert_eq!(click[3], 0.0);
        assert!(tracker.is_settling());
        tracker.clear_dirty();
        assert!(tracker.needs_redraw());

        // Advancing past settle window stops paused-mode redraw requests.
        tracker.advance(VFX_CLICK_SETTLE_SEC + 0.1);
        assert!(!tracker.is_settling());
        assert!(!tracker.needs_redraw());

        // Resetting clicks (e.g., on pack switch) returns to initial front-side state.
        tracker.reset_clicks();
        assert_eq!(tracker.click_vec4()[2], 0.0);
        assert_eq!(tracker.click_vec4()[3], VFX_CLICK_INITIAL_AGE_SEC);
    }

    #[test]
    fn uniforms_pack_pointer_and_click_rows_losslessly() {
        let u = VfxUniforms {
            i_pointer: [0.33, 0.66, 1.0, 0.0],
            i_pointer_click: [0.42, 0.58, 3.0, 0.25],
            i_lyric_durations: [1.5, 0.35, 0.40, 1.25],
            ..Default::default()
        };
        let bytes = u.to_rgba8_bytes();
        assert_eq!(bytes.len(), VFX_UNIFORM_VEC4_COUNT * 16);
        let read_f32 = |row: usize, lane: usize| -> f32 {
            let off = row * 16 + lane * 4;
            f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
        };
        assert_eq!(read_f32(13, 0).to_bits(), 0.33_f32.to_bits());
        assert_eq!(read_f32(13, 2).to_bits(), 1.0_f32.to_bits());
        assert_eq!(read_f32(14, 2).to_bits(), 3.0_f32.to_bits());
        assert_eq!(read_f32(14, 3).to_bits(), 0.25_f32.to_bits());
        assert_eq!(read_f32(15, 0).to_bits(), 1.5_f32.to_bits());
        assert_eq!(read_f32(15, 1).to_bits(), 0.35_f32.to_bits());
        assert_eq!(read_f32(15, 2).to_bits(), 0.40_f32.to_bits());
        assert_eq!(read_f32(15, 3).to_bits(), 1.25_f32.to_bits());
    }

    #[test]
    fn async_lyric_rasterizer_prefetches_lookahead_without_spinning_paused_idle() {
        let mut async_raster = AsyncLyricRasterizer::new();
        let look1 = VfxLyricCue {
            key: 501,
            text: "Lookahead 1".to_owned(),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };
        let look2 = VfxLyricCue {
            key: 502,
            text: "Lookahead 2".to_owned(),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };
        // Visible slots are all resident (`visible_missing` is empty); only
        // lookahead cues are prefetched.
        async_raster.sync_window(&[], &[&look1, &look2], &[500, 501, 502]);
        assert!(
            !async_raster.has_pending_lyrics(),
            "pure lookahead cues must not keep paused-mode animation frames awake"
        );
        assert!(async_raster.has_staged_lyrics());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            async_raster.poll_ready();
            if let Some(r1) = async_raster.take_ready(501) {
                assert_eq!((r1.width, r1.height), (LYRIC_TEX_WIDTH, LYRIC_TEX_HEIGHT));
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("lookahead cue should rasterize in background");
    }

    #[test]
    fn wgsl_lyric_durations_helper_compiles_cleanly() {
        let src = r"
            fn main_image(frag_coord: vec2<f32>) -> vec4<f32> {
                let d = i_lyric_durations();
                return vec4<f32>(d.x, d.y, d.z, d.w);
            }
        ";
        let compiled = compile_vfx_wgsl(src, None).expect("i_lyric_durations WGSL");
        assert_eq!(compiled.spirv.first().copied(), Some(SPIRV_MAGIC));
    }

    #[test]
    fn track_info_rasterizer_encodes_title_artist_album_channels_and_compiles_wgsl() {
        let mut rasterizer = VfxLyricRasterizer::new();
        let meta = VfxTrackMeta::new("晴天", "周杰伦", Some("叶惠美".to_owned()));
        let out = rasterizer.rasterize_track_info(&meta);
        assert_eq!(
            (out.width, out.height),
            (TRACK_INFO_TEX_WIDTH, TRACK_INFO_TEX_HEIGHT)
        );
        assert_eq!(
            out.rgba.len(),
            (TRACK_INFO_TEX_WIDTH * TRACK_INFO_TEX_HEIGHT * 4) as usize
        );
        let (mut r_lit, mut g_lit, mut b_lit) = (0usize, 0usize, 0usize);
        for px in out.rgba.as_chunks::<4>().0 {
            if px[3] > 16 {
                if px[0] > 16 {
                    r_lit += 1;
                }
                if px[1] > 16 {
                    g_lit += 1;
                }
                if px[2] > 16 {
                    b_lit += 1;
                }
            }
        }
        assert!(
            r_lit > 50,
            "expected title pixels in R channel, got {r_lit}"
        );
        assert!(
            g_lit > 30,
            "expected artist pixels in G channel, got {g_lit}"
        );
        assert!(
            b_lit > 20,
            "expected album pixels in B channel, got {b_lit}"
        );

        // Verify off-thread AsyncLyricRasterizer produces track info cleanly.
        let mut async_raster = AsyncLyricRasterizer::new();
        async_raster.request_track_info(&meta);
        assert!(async_raster.has_pending());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut ready = None;
        while std::time::Instant::now() < deadline {
            async_raster.poll_ready();
            if let Some(r) = async_raster.take_ready_track_info(meta.key) {
                ready = Some(r);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let async_out = ready.expect("async track info raster should complete");
        assert_eq!(
            (async_out.width, async_out.height),
            (TRACK_INFO_TEX_WIDTH, TRACK_INFO_TEX_HEIGHT)
        );

        // Verify WGSL shader using i_pointer(), i_pointer_click(), sample_track_info(), has_track_info() compiles & validates.
        let holo_wgsl = r"
fn main_image(frag_coord: vec2<f32>) -> vec4<f32> {
    let uv = frag_coord / max(i_resolution().xy, vec2<f32>(1.0));
    let ptr = i_pointer();
    let click = i_pointer_click();
    let flipped = (u32(click.z) & 1u) == 1u;
    let front = sample_cover(uv);
    let back_txt = sample_track_info(uv);
    let back = vec4<f32>(
        i_accent().rgb * back_txt.r + i_secondary().rgb * back_txt.g + vec3<f32>(0.7) * back_txt.b,
        1.0
    );
    let show_back = flipped && has_track_info();
    return select(front, back, show_back) * (0.85 + 0.15 * ptr.z);
}
";
        let compiled = compile_vfx_wgsl(holo_wgsl, None)
            .expect("interactive holographic card WGSL must compile");
        let mut spv_bytes = Vec::with_capacity(compiled.spirv.len() * 4);
        for word in &compiled.spirv {
            spv_bytes.extend_from_slice(&word.to_le_bytes());
        }
        validate_vfx_spirv(&spv_bytes)
            .expect("interactive holographic card SPIR-V must pass ABI v1 validation");
    }

    #[test]
    fn manager_installs_validates_replaces_and_uninstalls_packs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = VfxPaths::isolated(dir.path());
        let staging = dir.path().join("staging");
        fs::create_dir_all(&staging).expect("mkdir staging");

        // 1. Broken pack (invalid WGSL) must be rejected before touching data_dir.
        let broken_dir = staging.join("broken");
        fs::create_dir_all(&broken_dir).expect("mkdir broken");
        fs::write(
            broken_dir.join("manifest.toml"),
            "schema = 1\nid = \"broken-pack\"\nname = \"Broken\"\nentry = \"main.wgsl\"\n",
        )
        .expect("write broken manifest");
        fs::write(broken_dir.join("main.wgsl"), "fn main_image( -> broken {}")
            .expect("write broken wgsl");

        let mut mgr = VfxManager::new(paths.clone());
        let err = mgr
            .install_pack(&broken_dir)
            .expect_err("broken WGSL must be rejected on install");
        assert!(err.contains("WGSL"), "unexpected install error: {err}");
        assert!(
            !paths.data_dir.join("broken-pack").exists(),
            "failed install must not leave artifacts in data_dir"
        );

        // 2. Valid .wvfx archive installs cleanly and activates immediately.
        let wvfx_path = staging.join("neon.wvfx");
        {
            let file = fs::File::create(&wvfx_path).expect("create zip");
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            writer
                .start_file("manifest.toml", opts)
                .expect("start manifest");
            writer
                .write_all(
                    b"schema = 1\nid = \"neon-pulse\"\nname = \"Neon Pulse\"\nentry = \"main.wgsl\"\n",
                )
                .expect("write manifest");
            writer.start_file("main.wgsl", opts).expect("start shader");
            writer
                .write_all(
                    b"fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return i_accent(); }",
                )
                .expect("write shader");
            writer.finish().expect("finish zip");
        }

        let installed = mgr
            .install_pack(&wvfx_path)
            .expect("valid .wvfx should install");
        assert_eq!(installed.pack_id, "neon-pulse");
        assert_eq!(installed.pack_name, "Neon Pulse");
        assert!(!installed.replaced);
        assert_eq!(mgr.active_pack_id(), Some("neon-pulse"));
        assert!(mgr.active_pack().is_some_and(VfxPack::is_uninstallable));

        // 3. Re-installing same ID replaces cleanly and clears any quarantine.
        let replaced = mgr
            .install_pack(&wvfx_path)
            .expect("re-install should replace");
        assert!(replaced.replaced);

        // 4. Uninstall removes from data_dir and falls back to built-in Chroma Wave.
        mgr.uninstall_pack("neon-pulse")
            .expect("user pack should uninstall");
        assert_eq!(mgr.active_pack_id(), None);
        assert_eq!(mgr.packs(), []);
        assert!(!paths.data_dir.join("neon-pulse.wvfx").exists());
    }

    #[test]
    fn manager_surfaces_structured_quarantine_missing_and_discovery_diagnostics() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut paths = VfxPaths::isolated(dir.path());
        let dev = dir.path().join("dev");
        paths.dev_dir = Some(dev.clone());
        fs::create_dir_all(&paths.data_dir).expect("mkdir data_dir");
        fs::create_dir_all(&dev).expect("mkdir dev");

        // Corrupt manifest in data_dir produces a structured VfxDiagnostic.
        let bad_dir = paths.data_dir.join("corrupt-pack");
        fs::create_dir_all(&bad_dir).expect("mkdir bad_dir");
        fs::write(bad_dir.join("manifest.toml"), "schema = 999\n").expect("write bad manifest");

        // Valid dev pack (non-uninstallable).
        let dev_pack = dev.join("dev-aurora");
        fs::create_dir_all(&dev_pack).expect("mkdir dev_pack");
        fs::write(
            dev_pack.join("manifest.toml"),
            "schema = 1\nid = \"dev-aurora\"\nname = \"Dev Aurora\"\nentry = \"main.wgsl\"\n",
        )
        .expect("write dev manifest");
        fs::write(
            dev_pack.join("main.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return vec4<f32>(1.0); }",
        )
        .expect("write dev shader");

        // Simulate crash on dev-aurora before opening VfxManager.
        {
            let (mut sentinel, _) = VfxSentinel::open(&paths.state_dir);
            sentinel.begin_activation("dev-aurora");
        }

        let mut mgr = VfxManager::with_backend(
            paths,
            Box::new(StubBackend(VfxBackendCapabilities {
                builtin_gpu: true,
                external_packs: true,
                multipass_overlay: false,
            })),
        );
        assert_eq!(mgr.diagnostics().len(), 1);
        assert_eq!(mgr.diagnostics()[0].path, bad_dir);
        assert!(mgr.is_quarantined("dev-aurora"));

        // Dev pack cannot be uninstalled from UI.
        assert!(mgr.uninstall_pack("dev-aurora").is_err());

        // Applying config referencing missing pack falls back and queues MissingFallback notice.
        mgr.apply_config(&VfxConfig {
            active_pack_id: Some("ghost-pack".to_owned()),
            ..VfxConfig::default()
        });
        assert_eq!(mgr.active_pack_id(), None);
        let notices = mgr.take_startup_notices();
        assert!(notices.contains(&VfxStartupNotice::Quarantined {
            pack_id: "dev-aurora".to_owned()
        }));
        assert!(notices.contains(&VfxStartupNotice::MissingFallback {
            pack_id: "ghost-pack".to_owned()
        }));

        // Selecting quarantined pack populates structured VfxLoadFailure(Quarantined).
        assert!(mgr.select_pack(Some("dev-aurora")).is_err());
        let failure = mgr.load_failure().expect("quarantine failure recorded");
        assert_eq!(failure.stage, VfxFailureStage::Quarantined);
        assert_eq!(failure.pack_id, "dev-aurora");
        assert!(mgr.failure_seq() >= 1);

        // One-click clear_quarantine_and_select recovers cleanly.
        mgr.clear_quarantine_and_select("dev-aurora")
            .expect("clear quarantine and select should succeed");
        assert!(!mgr.is_quarantined("dev-aurora"));
        assert_eq!(mgr.active_pack_id(), Some("dev-aurora"));
        assert_eq!(mgr.load_state(), &VfxLoadState::Ready);
    }

    #[test]
    fn manager_tracks_state_revision_ignores_hidden_tmp_and_isolates_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = VfxPaths::isolated(dir.path());
        fs::create_dir_all(&paths.data_dir).expect("mkdir data_dir");

        // Hidden temp files left behind by an abrupt crash must not surface as diagnostics.
        fs::write(
            paths.data_dir.join(".tmp-install-leftover.wvfx"),
            b"partial",
        )
        .expect("write hidden tmp");

        let pack_dir = paths.data_dir.join("calm-prism");
        fs::create_dir_all(&pack_dir).expect("mkdir pack");
        fs::write(
            pack_dir.join("manifest.toml"),
            "schema = 1\nid = \"calm-prism\"\nname = \"Calm Prism\"\nentry = \"main.wgsl\"\n\n[[params]]\nid = \"gain\"\nlabel = \"Gain\"\ndefault = 0.5\nmin = 0.0\nmax = 1.0\n",
        )
        .expect("write manifest");
        fs::write(
            pack_dir.join("main.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return i_accent(); }",
        )
        .expect("write shader");

        // Crash sentinel quarantines calm-prism.
        {
            let (mut s, _) = VfxSentinel::open(&paths.state_dir);
            s.begin_activation("calm-prism");
        }

        let mut mgr = VfxManager::new(paths.clone());
        assert_eq!(mgr.diagnostics(), []);
        let r0 = mgr.state_revision();

        // Selecting quarantined pack updates active_pack_id + revision + Quarantined state.
        assert!(mgr.select_pack(Some("calm-prism")).is_err());
        assert_eq!(mgr.active_pack_id(), Some("calm-prism"));
        assert_eq!(
            mgr.load_failure().map(|f| f.stage),
            Some(VfxFailureStage::Quarantined)
        );
        let r1 = mgr.state_revision();
        assert!(r1 > r0);

        // Switching back to built-in default clears failure cleanly and advances revision.
        mgr.select_pack(None).expect("fallback to builtin");
        assert_eq!(mgr.active_pack_id(), None);
        assert_eq!(mgr.load_state(), &VfxLoadState::Ready);
        let r2 = mgr.state_revision();
        assert!(r2 > r1);

        // Clear quarantine, activate, tune param & scale -> revision advances every time.
        mgr.clear_quarantine_and_select("calm-prism")
            .expect("clear and select");
        let r3 = mgr.state_revision();
        assert!(r3 > r2);

        mgr.set_param(0, 0.85);
        let r4 = mgr.state_revision();
        assert!(r4 > r3);

        mgr.set_render_scale(0.5);
        let r5 = mgr.state_revision();
        assert!(r5 > r4);

        // Nested directory install (subdirectory inside installed pack) must be rejected.
        let nested = pack_dir.join("nested");
        fs::create_dir_all(&nested).expect("mkdir nested");
        fs::write(
            nested.join("manifest.toml"),
            "schema = 1\nid = \"calm-prism\"\nname = \"Nested\"\nentry = \"main.wgsl\"\n",
        )
        .expect("write nested manifest");
        fs::write(
            nested.join("main.wgsl"),
            "fn main_image(frag_coord: vec2<f32>) -> vec4<f32> { return i_accent(); }",
        )
        .expect("write nested shader");
        assert!(
            mgr.install_pack(&nested).is_err(),
            "installing a nested subdirectory into its parent pack must be rejected"
        );
    }

    #[test]
    fn expand_import_path_handles_single_pack_and_collection_directories() {
        let dir = tempfile::tempdir().expect("tempdir");

        // 1. Archive collection directory (like `wavora-vfx/dist`).
        let dist = dir.path().join("dist");
        fs::create_dir_all(&dist).expect("mkdir dist");
        let a = dist.join("a.wvfx");
        let b = dist.join("b.zip");
        fs::write(&a, b"zip").expect("write a");
        fs::write(&b, b"zip").expect("write b");
        fs::write(dist.join("README.md"), b"doc").expect("write readme");
        fs::write(dist.join(".hidden.wvfx"), b"hidden").expect("write hidden");
        assert_eq!(expand_import_path(&dist), vec![a, b]);

        // 2. Effects collection directory (like `wavora-vfx/effects`).
        let effects = dir.path().join("effects");
        let p1 = effects.join("holo-card");
        let p2 = effects.join("vinyl-halo");
        let empty = effects.join("notes");
        fs::create_dir_all(&p1).expect("mkdir p1");
        fs::create_dir_all(&p2).expect("mkdir p2");
        fs::create_dir_all(&empty).expect("mkdir empty");
        fs::write(p1.join("manifest.toml"), "schema = 1\n").expect("write m1");
        fs::write(p2.join("manifest.toml"), "schema = 1\n").expect("write m2");
        assert_eq!(expand_import_path(&effects), vec![p1.clone(), p2]);

        // 3. Single pack directory returns itself without expanding.
        assert_eq!(expand_import_path(&p1), vec![p1]);

        // 4. Empty unrelated directory returns itself so installer surfaces a clear error.
        assert_eq!(expand_import_path(&empty), vec![empty]);
    }
}
