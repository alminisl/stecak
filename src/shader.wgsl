// One instanced quad per background rect, glyph, emoji, or the background image.
// Output is straight alpha; the blend state accumulates it into the framebuffer so the
// compositor can blend the terminal over the desktop (transparency).

struct Globals {
    screen: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var mask_tex: texture_2d<f32>;   // R8 glyph coverage
@group(0) @binding(2) var nearest: sampler;
@group(0) @binding(3) var color_tex: texture_2d<f32>;  // RGBA color glyphs (emoji)
@group(0) @binding(4) var image_tex: texture_2d<f32>;  // background image
@group(0) @binding(5) var linear: sampler;
@group(0) @binding(6) var sixel_tex: texture_2d<f32>;  // sixel image atlas

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv_pos: vec2<f32>,
    @location(3) uv_size: vec2<f32>,
    @location(4) color: vec4<f32>,
    @location(5) kind: u32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
    // UI shapes (kinds 5-7): pixel position inside the quad, and (size, radius, softness).
    @location(3) local: vec2<f32>,
    @location(4) @interpolate(flat) shape: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let px = inst.pos + corner * inst.size;
    var out: VsOut;
    out.clip = vec4<f32>(px.x / globals.screen.x * 2.0 - 1.0, 1.0 - px.y / globals.screen.y * 2.0, 0.0, 1.0);
    out.uv = inst.uv_pos + corner * inst.uv_size; // already normalized 0..1
    out.color = inst.color;
    out.kind = inst.kind;
    out.local = corner * inst.size;
    out.shape = vec4<f32>(inst.size, inst.uv_size);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Sample unconditionally: WGSL requires uniform control flow for textureSample.
    let coverage = textureSample(mask_tex, nearest, in.uv).r;
    let emoji = textureSample(color_tex, linear, in.uv);
    let image = textureSample(image_tex, linear, in.uv);
    var out = in.color;                                        // 0: solid rect
    if (in.kind == 1u) { out = vec4<f32>(in.color.rgb, in.color.a * coverage); }
    if (in.kind == 2u) { out = vec4<f32>(emoji.rgb, emoji.a * in.color.a); }
    if (in.kind == 3u) { out = vec4<f32>(image.rgb, image.a * in.color.a); }
    // Explicit LOD is allowed in a branch, so glyph and rect pixels skip this fetch.
    if (in.kind == 4u) { out = textureSampleLevel(sixel_tex, linear, in.uv, 0.0); }
    if (in.kind >= 5u) {
        let t = in.local / max(in.shape.xy, vec2<f32>(1.0));
        var rgb = in.color.rgb;                                // 5: rounded rect / shadow
        if (in.kind == 6u) { rgb = mix(vec3<f32>(1.0), in.color.rgb, t.x) * (1.0 - t.y); } // saturation x value
        if (in.kind == 7u) { rgb = clamp(abs((t.x * 6.0 + vec3<f32>(0.0, 4.0, 2.0)) % 6.0 - 3.0) - 1.0, vec3<f32>(0.0), vec3<f32>(1.0)); } // hue
        // Rounded-box signed distance: anti-aliased edge, or a soft falloff for shadows.
        let half = in.shape.xy * 0.5;
        let radius = min(in.shape.z, min(half.x, half.y));
        let q = abs(in.local - half) - (half - vec2<f32>(radius));
        let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
        let edge = select(clamp(0.5 - d, 0.0, 1.0), smoothstep(0.0, in.shape.w, -d), in.shape.w > 1.0);
        out = vec4<f32>(rgb, in.color.a * edge);
    }
    return out;
}
