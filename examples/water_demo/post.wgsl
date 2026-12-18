// Bloom and tone mapping.
struct PP {
    texel: vec4<f32>,   // 1/w, 1/h of the source, blur direction xy
    params: vec4<f32>,  // exposure, bloom strength, srgb target (1) or not, vignette
};
@group(0) @binding(0) var<uniform> pp: PP;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var bloom: texture_2d<f32>;

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> VOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var o: VOut;
    o.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    o.clip = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    return o;
}

// bright parts only, at half size
@fragment
fn fs_bright(in: VOut) -> @location(0) vec4<f32> {
    let t = pp.texel.xy;
    var c = vec3<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let o = vec2<f32>(f32(k & 1), f32(k >> 1u)) - 0.5;
        c += textureSampleLevel(src, samp, in.uv + o * t, 0.0).rgb;
    }
    c *= 0.25 * pp.params.x;
    let l = max(c.r, max(c.g, c.b));
    let k = max(l - 1.0, 0.0) / max(l, 1e-4);
    return vec4<f32>(min(c * k, vec3<f32>(30.0)), 1.0);
}

@fragment
fn fs_blur(in: VOut) -> @location(0) vec4<f32> {
    let d = pp.texel.zw * pp.texel.xy;
    let w = array<f32, 5>(0.227, 0.194, 0.121, 0.054, 0.016);
    var c = textureSampleLevel(src, samp, in.uv, 0.0).rgb * w[0];
    for (var i = 1; i < 5; i++) {
        let o = d * f32(i) * 1.5;
        c += (textureSampleLevel(src, samp, in.uv + o, 0.0).rgb + textureSampleLevel(src, samp, in.uv - o, 0.0).rgb) * w[i];
    }
    return vec4<f32>(c, 1.0);
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_tonemap(in: VOut) -> @location(0) vec4<f32> {
    var c = textureSampleLevel(src, samp, in.uv, 0.0).rgb * pp.params.x;
    c += textureSampleLevel(bloom, samp, in.uv, 0.0).rgb * pp.params.y;
    var m = aces(c);
    let v = in.uv - 0.5;
    m *= 1.0 - pp.params.w * dot(v, v) * 1.2;
    if (pp.params.z < 0.5) {
        m = pow(m, vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(m, 1.0);
}
