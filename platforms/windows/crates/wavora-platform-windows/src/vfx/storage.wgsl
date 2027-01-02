// Single UAV, twelve scalar inputs followed by RGBA8.
// Each invocation owns one pixel including its history. No cross-group reads.
@group(0) @binding(0) var<storage, read_write> words: array<u32>;

fn scalar(i: u32) -> f32 { return bitcast<f32>(words[i]); }
fn i_resolution() -> vec4<f32> {
    return vec4<f32>(f32(words[0]), f32(words[1]), scalar(2u), 1.0);
}
fn i_time() -> vec4<f32> { return vec4<f32>(scalar(3u), 0., 0., 0.); }
fn i_loudness_smooth() -> vec4<f32> { return vec4<f32>(0., scalar(4u), scalar(5u), 0.); }
fn i_bands() -> vec4<f32> { return vec4<f32>(scalar(6u), 0., scalar(7u), 0.); }
fn i_pitch() -> vec4<f32> { return vec4<f32>(0., scalar(8u), 0., scalar(9u)); }
fn i_params0() -> vec4<f32> { return vec4<f32>(scalar(10u), scalar(11u), 0., 0.); }
var<private> previous: vec4<f32>;
fn sample_prev_frame(uv: vec2<f32>) -> vec4<f32> { return previous; }

@compute @workgroup_size(8, 8, 1)
fn chroma_wave(@builtin(global_invocation_id) tid: vec3<u32>) {
    if (tid.x >= words[0] || tid.y >= words[1]) { return; }
    let idx = 12u + tid.y * words[0] + tid.x;
    previous = unpack4x8unorm(words[idx]);
    words[idx] = pack4x8unorm(main_image(vec2<f32>(tid.xy) + 0.5));
}
