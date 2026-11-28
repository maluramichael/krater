// Post-Pass: lineares Szenenbild in sRGB umrechnen, optional Ordered Dithering (Bayer 4x4),
// dann auf die nächste der 64 Palettenfarben runden. Ausgabe in ein Rgba8Unorm-Ziel, das die
// sRGB-Bytes der Palette exakt enthält (PNG und Blit übernehmen sie unverändert).
// Das HUD (gleiche Auflösung, Farben aus der Palette) überdeckt das Bild, wo es deckend ist.

struct Post {
    // sRGB 0..255 je Farbe
    palette: array<vec4<f32>, 64>,
    // x: Dithering an (1) oder aus (0), y: Streuung in sRGB-Stufen
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var hud: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let x = f32((idx << 1u) & 2u);
    let y = f32(idx & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let l = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = l * 12.92;
    let hi = 1.055 * pow(l, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, l <= vec3<f32>(0.0031308));
}

const BAYER: array<f32, 16> = array<f32, 16>(
    0.0, 8.0, 2.0, 10.0,
    12.0, 4.0, 14.0, 6.0,
    3.0, 11.0, 1.0, 9.0,
    15.0, 7.0, 13.0, 5.0,
);

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(pos.xy);
    let h = textureLoad(hud, px, 0);
    if (h.a > 0.5) {
        return vec4<f32>(h.rgb, 1.0);
    }
    var c = linear_to_srgb(textureLoad(scene, px, 0).rgb) * 255.0;
    if (post.params.x > 0.5) {
        let b = BAYER[(px.y & 3) * 4 + (px.x & 3)];
        c += (b / 16.0 - 0.46875) * post.params.y;
    }
    var best = post.palette[0].rgb;
    var best_d = 1e30;
    for (var i = 0u; i < 64u; i++) {
        let p = post.palette[i].rgb;
        let d = p - c;
        // Gewichtet wie in tools/texgen: Grün zählt am meisten.
        let dist = 2.0 * d.r * d.r + 4.0 * d.g * d.g + 3.0 * d.b * d.b;
        if (dist < best_d) {
            best_d = dist;
            best = p;
        }
    }
    return vec4<f32>(best / 255.0, 1.0);
}
