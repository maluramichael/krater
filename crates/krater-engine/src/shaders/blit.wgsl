// Hochskalieren des Low-Res-Ziels aufs Fenster: Vollbild-Dreieck, Nearest-Sampler.
// Die Größe auf dem Schirm legt der Viewport fest. Die Quelle enthält sRGB-Bytes (Palette):
// `fs_raw` gibt sie unverändert an ein Unorm-Ziel, `fs_decode` rechnet sie für ein sRGB-Ziel linear.

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    // Drei Ecken (-1,-1), (3,-1), (-1,3) decken den Viewport ab.
    let x = f32((idx << 1u) & 2u);
    let y = f32(idx & 2u);
    var o: VsOut;
    o.clip = vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, 1.0 - y);
    return o;
}

@fragment
fn fs_raw(i: VsOut) -> @location(0) vec4<f32> {
    return textureSample(src, src_sampler, i.uv);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_decode(i: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(src, src_sampler, i.uv);
    return vec4<f32>(srgb_to_linear(c.rgb), 1.0);
}
