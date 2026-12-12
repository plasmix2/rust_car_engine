@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var atlas_s: sampler;
@group(1) @binding(2) var pics: texture_2d<f32>;

struct HIn {
    @location(0) p: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) c: vec4<f32>,
    @location(3) bias: f32,
};
struct HOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) c: vec4<f32>,
    @location(2) bias: f32,
};

@vertex
fn vs_hud(i: HIn) -> HOut {
    var o: HOut;
    o.clip = vec4<f32>(i.p.x / g.screen.x * 2.0 - 1.0, 1.0 - i.p.y / g.screen.y * 2.0, 0.0, 1.0);
    o.uv = i.uv;
    var rgb = i.c.rgb;
    if (g.screen.z > 0.5) { rgb = pow(rgb, vec3<f32>(2.2)); }
    o.c = vec4<f32>(rgb, i.c.a);
    o.bias = i.bias;
    return o;
}

@fragment
fn fs_hud(in: HOut) -> @location(0) vec4<f32> {
    // glyph bitmaps hold coverage; plain shapes sample the solid block (1.0)
    let cov = textureSample(atlas, atlas_s, in.uv).r;
    // stage pictures (bias < 0) come from their own texture, tinted by the vertex colour
    var pic = textureSample(pics, atlas_s, in.uv).rgb;
    if (g.screen.z > 0.5) { pic = pow(pic, vec3<f32>(2.2)); }
    if (in.bias < -0.5) {
        let a = in.c.a;
        return vec4<f32>(pic * in.c.rgb * a, a);
    }
    let a = in.c.a * pow(cov, 0.85);
    return vec4<f32>(in.c.rgb * a, a);
}
