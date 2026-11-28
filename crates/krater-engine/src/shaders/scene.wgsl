// Szene ins Low-Res-Ziel: flache Normalen, ein Richtungslicht plus Umgebungslicht, linearer Nebel.

struct Globals {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    // xyz: Richtung zum Licht (normiert), w: Umgebungsanteil
    light: vec4<f32>,
    // rgb: Nebelfarbe (linear), a ungenutzt
    fog_color: vec4<f32>,
    // x: Nebelbeginn, y: Nebelende (Meter)
    fog_range: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = g.view_proj * vec4<f32>(v.position, 1.0);
    o.world = v.position;
    o.normal = v.normal;
    o.color = v.color;
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    let ambient = g.light.w;
    let diffuse = max(dot(normalize(i.normal), g.light.xyz), 0.0);
    let lit = i.color * (ambient + (1.0 - ambient) * diffuse);
    let dist = distance(i.world, g.camera_pos.xyz);
    let fog = clamp((dist - g.fog_range.x) / (g.fog_range.y - g.fog_range.x), 0.0, 1.0);
    return vec4<f32>(mix(lit, g.fog_color.rgb, fog), 1.0);
}
