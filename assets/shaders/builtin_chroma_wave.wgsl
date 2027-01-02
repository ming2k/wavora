// Chroma Wave — Wavora Built-in Classic "Hello World" Shader (WGSL)
// Driven cleanly by the 3 acoustic elements of music (+ beat onset):
//   1. Loudness (energy/loudness) -> brightness, radial bloom & wave scale
//   2. Pitch (pitch_midi * confidence) -> color hue phase & vertical lift
//   3. Timbre (spectral centroid + bass/treble) -> spatial wave frequency & sharpness
//   4. Onset (transient beat) -> smooth center breathing pulse

fn main_image(frag_coord: vec2<f32>) -> vec4<f32> {
    let res = i_resolution();
    let uv = frag_coord / max(res.xy, vec2<f32>(1.0));
    let p = (uv - 0.5) * vec2<f32>(res.z, 1.0);
    let r = length(p);

    let time = i_time().x;
    let loud = i_loudness_smooth().y;
    let onset = i_loudness_smooth().z;
    let bands = i_bands();
    let pitch = i_pitch();
    let params = i_params0();

    let response = clamp(select(params.x, 1.0, params.x <= 0.01), 0.2, 1.6);
    let glow = clamp(select(params.y, 1.0, params.y <= 0.01), 0.2, 1.6);

    // 1. Loudness: overall acoustic presence (0..1.4)
    let loudness = clamp((loud * 0.72 + bands.x * 0.28) * response, 0.0, 1.4);
    // 2. Pitch: smoothly held musical pitch (0..1, glides without snapping to 0)
    let pitch_norm = pitch.y;
    // 3. Timbre: smoothed spectral brightness (0..1)
    let timbre = clamp(pitch.w * 0.7 + bands.z * 0.3, 0.0, 1.0);

    // Gentle radial breathing from Loudness + Onset
    let zoom = 1.0 - 0.14 * loudness - 0.06 * onset;
    let warped_uv = (uv - 0.5) * zoom + 0.5 + vec2<f32>(0.0, -0.06 * pitch_norm);

    // Spatial frequency expands smoothly with Timbre; phase glides gently with Pitch + Time
    let freq = 1.8 + 1.4 * timbre;
    let phase = time * 0.34 + pitch_norm * 1.15 + loudness * 0.45;
    let chroma = 0.5 + 0.5 * cos(
        phase + warped_uv.xyx * freq + vec3<f32>(0.0, 2.094, 4.188)
    );

    // Smooth harmonic radial wave ring responding to Loudness + Onset
    let pulse = exp(-abs(r - (0.24 + 0.20 * loudness + 0.10 * onset)) * (8.5 - 2.5 * timbre));
    let center_bloom = exp(-r * r * (2.6 - 0.8 * clamp(loudness, 0.0, 1.0)));

    // Keep the wave visible at rest without boosting loud passages or transients.
    let quiet = max(1.0 - loudness, 0.0);
    let base = vec3<f32>(0.022, 0.025, 0.044) + quiet * vec3<f32>(0.026, 0.030, 0.048);
    let body = chroma * (0.14 + 0.16 * quiet + 0.38 * loudness) * (0.65 + 0.55 * center_bloom);
    let accent_pulse = mix(chroma, vec3<f32>(1.0), 0.22) * pulse *
        (0.08 + 0.10 * quiet + 0.26 * loudness + 0.22 * onset);

    let vignette = mix(1.0, 0.58, smoothstep(0.18, 1.5, r));
    var col = (base + (body + accent_pulse) * glow) * vignette;
    // Soft filmic tone rolloff + subtle frame-to-frame smoothing eliminates any abrupt flash.
    col = col / (vec3<f32>(1.0) + col * 0.45);
    let prev = sample_prev_frame(uv).rgb;
    col = mix(col, prev, 0.22);

    return vec4<f32>(col, 1.0);
}
