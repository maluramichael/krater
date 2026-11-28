// Szene ins Low-Res-Ziel (linear, Rgba16Float).
// Albedo: Triplanar nach der dominanten Achse der Flächennormale, eine Kachel auf `tile_m` Meter,
// Nearest-Sampler. Licht pro Eckpunkt: Umgebung mal AO, Sonne, Punktlichter. Danach linearer Nebel.
// Die Palette kommt erst im Post-Pass (post.wgsl).
// Partikel (Material 100 leuchtend, 101 beleuchtet, siehe particles.rs) tragen ihre Deckung im AO-Feld
// und werden per Bayer-Raster ausgestanzt statt geblendet.

const MAX_LIGHTS: u32 = 16u;

struct Globals {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    ambient: vec4<f32>,
    // xyz: Richtung zur Sonne (normiert)
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    fog_color: vec4<f32>,
    // x: Nebelbeginn, y: Nebelende, z: Anzahl Punktlichter, w: Kachelgröße in Metern
    params: vec4<f32>,
    // je Licht zwei Einträge: (Position, Radius), (Farbe, 0)
    lights: array<vec4<f32>, 32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var tex: texture_2d_array<f32>;
@group(0) @binding(2) var tex_sampler: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) material: u32,
    @location(4) ao: f32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) @interpolate(flat) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) light: vec3<f32>,
    @location(4) @interpolate(flat) material: u32,
    @location(5) alpha: f32,
};

const MAT_GLOW: u32 = 100u;
const MAT_SMOKE: u32 = 101u;

const BAYER: array<f32, 16> = array<f32, 16>(
    0.0, 8.0, 2.0, 10.0,
    12.0, 4.0, 14.0, 6.0,
    3.0, 11.0, 1.0, 9.0,
    15.0, 7.0, 13.0, 5.0,
);

fn attenuation(d: f32, radius: f32) -> f32 {
    let x = clamp(d / radius, 0.0, 1.0);
    let f = 1.0 - x * x;
    return f * f;
}

@vertex
fn vs_main(v: VsIn) -> VsOut {
    let n = normalize(v.normal);
    let particle = v.material >= MAT_GLOW;
    let ao = select(v.ao, 1.0, particle);
    var light = g.ambient.rgb * ao;
    light += g.sun_color.rgb * max(dot(n, g.sun_dir.xyz), 0.0) * (0.5 + 0.5 * ao);
    let count = min(u32(g.params.z), MAX_LIGHTS);
    for (var i = 0u; i < count; i++) {
        let pr = g.lights[i * 2u];
        let col = g.lights[i * 2u + 1u].rgb;
        let to_light = pr.xyz - v.position;
        let d = length(to_light);
        let lambert = max(dot(n, to_light / max(d, 1e-4)), 0.0);
        // Partikel nehmen Licht von allen Seiten, sonst wäre Rauch auf der Rückseite der Blitze schwarz.
        let facing = select(lambert, 1.0, particle);
        light += col * facing * attenuation(d, pr.w) * (0.6 + 0.4 * ao);
    }

    var o: VsOut;
    o.clip = g.view_proj * vec4<f32>(v.position, 1.0);
    o.world = v.position;
    o.normal = n;
    o.color = v.color;
    o.light = light;
    o.material = v.material;
    o.alpha = select(1.0, v.ao, particle);
    return o;
}

// Muss zu material::texture_layer passen: Material 1 bis 8 nutzt Layer Material - 1, 0 hat keine Textur.
fn layer_of(material: u32) -> i32 {
    if (material >= 1u && material <= 8u) {
        return i32(material) - 1;
    }
    return -1;
}

// Box-Projektion: die Achse mit dem größten Normalenanteil bestimmt die Ebene.
fn triplanar_uv(p: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    let a = abs(n);
    var uv: vec2<f32>;
    if (a.x >= a.y && a.x >= a.z) {
        uv = vec2<f32>(-p.z * sign(n.x), -p.y);
    } else if (a.y >= a.z) {
        uv = vec2<f32>(p.x, p.z * sign(n.y));
    } else {
        uv = vec2<f32>(p.x * sign(n.z), -p.y);
    }
    return uv / g.params.w;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    if (i.material >= MAT_GLOW) {
        let px = vec2<u32>(i.clip.xy);
        if (i.alpha < (BAYER[(px.y & 3u) * 4u + (px.x & 3u)] + 0.5) / 16.0) {
            discard;
        }
    }
    var albedo = i.color;
    let layer = layer_of(i.material);
    if (layer >= 0) {
        // Level 0 explizit: kein Mip-Mapping (Retro-Look), und erlaubt im nicht-uniformen Zweig.
        albedo = textureSampleLevel(tex, tex_sampler, triplanar_uv(i.world, i.normal), layer, 0.0).rgb;
    }
    let lit = select(albedo * i.light, albedo, i.material == MAT_GLOW);
    let dist = distance(i.world, g.camera_pos.xyz);
    let fog = clamp((dist - g.params.x) / max(g.params.y - g.params.x, 1e-3), 0.0, 1.0);
    return vec4<f32>(mix(lit, g.fog_color.rgb, fog), 1.0);
}
