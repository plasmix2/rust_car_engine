// Water demo: one shader module for the sky, the land, the car, the water surface and the spray.
// World space: Y up, metres. Reverse-Z depth (near = 1, far = 0).

struct G {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    shadow0: mat4x4<f32>,
    shadow1: mat4x4<f32>,
    eye: vec4<f32>,       // xyz, time (s)
    sun_dir: vec4<f32>,   // towards the sun, w: exposure
    sun_col: vec4<f32>,   // w: wind strength 0..1
    sky_zen: vec4<f32>,   // w: night 0..1
    sky_hor: vec4<f32>,   // w: fog density
    amb: vec4<f32>,       // ground bounce colour, w: cloud cover
    screen: vec4<f32>,    // w, h, 1/w, 1/h
    paint: vec4<f32>,     // car paint rgb, w: waterline on the car (body space y)
    wet: vec4<f32>,       // x: spray on the car 0..1, y: seconds since the car left the water, z: submerged 0..1, w: drips
    ripple: vec4<f32>,    // ripple window: world x, z of texel (0,0) of the window, metres per texel, texels across
    ripple_o: vec4<f32>,  // the window's origin in whole texels (x, z), unused
    wind: vec4<f32>,      // wind direction xz, wave scale, unused
    qual: vec4<f32>,      // SSR steps, shadow texel, caustics on, detail normals on
    eye_water: vec4<f32>, // water level where the camera is (DRY if none), flow xz there, openness
};

@group(0) @binding(0) var<uniform> g: G;
@group(0) @binding(1) var height_tex: texture_2d<f32>;   // ground height, 1 m per texel, R32F
@group(0) @binding(2) var water_tex: texture_2d<f32>;    // level, flow x, flow z, openness
@group(0) @binding(3) var mat_tex: texture_2d<f32>;      // road, tarmac, sand
@group(0) @binding(4) var lin_samp: sampler;
@group(0) @binding(5) var shadow_tex: texture_depth_2d_array;
@group(0) @binding(6) var shadow_samp: sampler_comparison;
@group(0) @binding(7) var ripple_tex: texture_2d<f32>;   // height, previous height, foam
@group(0) @binding(8) var detail_tex: texture_2d<f32>;   // tiling wave detail: slope x, slope z, height, foam lace
@group(0) @binding(9) var ocean_disp: texture_2d_array<f32>;   // per FFT cascade: dx, height, dz, foam
@group(0) @binding(10) var ocean_deriv: texture_2d_array<f32>; // per FFT cascade: dh/dx, dh/dz, dDx/dx, dDz/dz
@group(0) @binding(11) var sky_pano: texture_2d<f32>;          // the atmosphere, equirectangular
@group(0) @binding(12) var aniso_samp: sampler;                 // repeat, trilinear, anisotropic

const PI: f32 = 3.14159265;
const HALF: f32 = 512.0;
const NTEX: i32 = 1025;
const DRY: f32 = -1000.0;
const NEAR: f32 = 0.1;

// ------------------------------------------------------------------ noise
fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}
fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
fn fbm(p: vec2<f32>) -> f32 {
    var s = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 5; i++) {
        s += a * vnoise(q);
        q = mat2x2<f32>(1.6, 1.2, -1.2, 1.6) * q;
        a *= 0.5;
    }
    return s;
}

// ------------------------------------------------------------------ maps
fn coast_z(x: f32) -> f32 {
    return 140.0 + 40.0 * sin(x * 0.007 + 1.0) + 15.0 * sin(x * 0.021);
}
fn texel(p: vec2<f32>) -> vec2<i32> {
    return clamp(vec2<i32>(floor(p + HALF)), vec2<i32>(0), vec2<i32>(NTEX - 1));
}
fn in_map(p: vec2<f32>) -> bool {
    return abs(p.x) < HALF - 1.0 && abs(p.y) < HALF - 1.0;
}
fn ground_h(p: vec2<f32>) -> f32 {
    if (!in_map(p)) { return -30.0; }
    let q = p + HALF;
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let a = mix(textureLoad(height_tex, i, 0).r, textureLoad(height_tex, i + vec2<i32>(1, 0), 0).r, f.x);
    let b = mix(textureLoad(height_tex, i + vec2<i32>(0, 1), 0).r, textureLoad(height_tex, i + vec2<i32>(1, 1), 0).r, f.x);
    return mix(a, b, f.y);
}
// Water here: level (DRY if none), flow xz, openness to the ocean swell. Blends the four texels
// around the point, ignoring dry ones, so the surface carries on smoothly under the banks.
fn water_at(p: vec2<f32>) -> vec4<f32> {
    if (!in_map(p)) {
        if (p.y > coast_z(p.x) - 45.0) { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
        return vec4<f32>(DRY, 0.0, 0.0, 0.0);
    }
    let q = p + HALF - 0.5;
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    var s = vec4<f32>(0.0);
    var w = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2<i32>(k & 1, k >> 1u);
        let t = textureLoad(water_tex, clamp(i + o, vec2<i32>(0), vec2<i32>(NTEX - 1)), 0);
        let wk = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1);
        if (t.x > DRY + 1.0) {
            s += t * wk;
            w += wk;
        }
    }
    if (w < 1e-4) { return vec4<f32>(DRY, 0.0, 0.0, 0.0); }
    return s / w;
}

// ------------------------------------------------------------------ sky
// the clear sky from the scattering panorama
fn sky_base(d: vec3<f32>) -> vec3<f32> {
    let el = asin(clamp(d.y, -1.0, 1.0));
    let az = atan2(d.z, d.x);
    let uv = vec2<f32>(fract(az / (2.0 * PI)), 0.5 - el / PI);
    return textureSampleLevel(sky_pano, lin_samp, uv, 0.0).rgb;
}

fn fbm6(p: vec2<f32>) -> f32 {
    var s = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 6; i++) {
        s += a * vnoise(q);
        q = mat2x2<f32>(1.6, 1.2, -1.2, 1.6) * q + vec2<f32>(3.1, 1.7);
        a *= 0.5;
    }
    return s;
}

// A cloud deck about 1.5 km up: domain-warped noise for the shapes, density sampled again a step
// towards the sun for self-shadowing, and forward scattering for the bright rims. rgb, cover.
fn clouds(d: vec3<f32>) -> vec4<f32> {
    if (d.y < 0.012) { return vec4<f32>(0.0); }
    let L = g.sun_dir.xyz;
    let t = g.eye.w;
    let uv = d.xz / (d.y + 0.045) * 0.55 + vec2<f32>(t * 0.0035, t * 0.0012);
    let warp = vec2<f32>(fbm(uv * 0.7 + vec2<f32>(1.3, 7.1)), fbm(uv * 0.7 + vec2<f32>(5.2, 1.9))) - 0.5;
    let q = uv * 1.3 + warp * 1.6;
    let th = 0.60 - g.amb.w * 0.28;
    let n = fbm6(q);
    let dens = smoothstep(th, th + 0.28, n);
    if (dens <= 0.0) { return vec4<f32>(0.0); }
    let toward = normalize(L.xz + vec2<f32>(1e-4)) * 0.18;
    let ns = fbm6(q + toward);
    let shade = exp(-max(ns - th, 0.0) * 9.0);
    let mu = dot(d, L);
    let hg = (1.0 - 0.49) / pow(1.0 + 0.49 - 1.4 * mu, 1.5) * 0.25;
    let sun = g.sun_col.rgb * max(L.y + 0.05, 0.0) / (max(L.y, 0.0) + 0.05);
    let sky_amb = sky_base(vec3<f32>(0.0, 1.0, 0.0)) * 1.1 + sky_base(normalize(vec3<f32>(d.x, 0.05, d.z))) * 0.4;
    // thin edges let the sun through (silver lining), thick cores go grey underneath
    let edge = 1.0 - smoothstep(0.0, 0.55, dens);
    let lit = sun * (0.11 * shade + hg * (0.08 + 0.5 * edge) * shade) + sky_amb * mix(0.55, 0.85, shade);
    // far clouds melt into the haze on the horizon
    let fade = smoothstep(0.012, 0.16, d.y);
    return vec4<f32>(lit, dens * fade * 0.96);
}

fn sky(d: vec3<f32>) -> vec3<f32> {
    var c = sky_base(d);
    if (d.y < 0.0) {
        // below the horizon: the haze over the far sea and land
        c = mix(c * 0.9, c * 0.45 + g.amb.rgb * 0.2, smoothstep(0.0, -0.3, d.y));
    }
    let cl = clouds(d);
    c = mix(c, cl.rgb, cl.a);
    // stars at night
    if (g.sky_zen.w > 0.5 && d.y > 0.0) {
        let s = hash21(floor(d.xz / (d.y + 0.3) * 260.0));
        c += vec3<f32>(smoothstep(0.996, 1.0, s)) * 0.8 * g.sky_zen.w * (1.0 - cl.a);
    }
    return c;
}

fn sun_disk(d: vec3<f32>) -> vec3<f32> {
    let mu = dot(d, g.sun_dir.xyz);
    return g.sun_col.rgb * smoothstep(0.99955, 0.9998, mu) * 60.0;
}

// what a mirror-like surface sees in direction r
fn env(r: vec3<f32>) -> vec3<f32> {
    var d = r;
    if (d.y < 0.0) {
        // the far land and sea below the horizon: dim, hazy
        let hz = sky_base(normalize(vec3<f32>(d.x, 0.0, d.z) + vec3<f32>(0.0, 0.01, 0.0)));
        return mix(hz * 0.6, g.amb.rgb * 0.5, smoothstep(0.0, -0.4, d.y));
    }
    return sky(d);
}

// distance haze (Rayleigh-ish, thicker low down)
fn fog(c: vec3<f32>, wp: vec3<f32>) -> vec3<f32> {
    let v = wp - g.eye.xyz;
    let dist = length(v);
    let dens = g.sky_hor.w;
    let hf = exp(-max(min(wp.y, g.eye.y), 0.0) * 0.004);
    let f = 1.0 - exp(-dist * dens * hf);
    let d = v / max(dist, 1e-3);
    let haze = sky_base(normalize(vec3<f32>(d.x, max(d.y, 0.015), d.z)));
    return mix(c, haze, clamp(f, 0.0, 1.0));
}

// The water's real surface (mean level + waves + the car's ripples) at a point, DRY if none.
fn surface_y(p: vec2<f32>) -> f32 {
    let w = water_at(p);
    if (w.x <= DRY + 1.0) { return DRY; }
    let depth = max(w.x - ground_h(p), 0.0);
    return w.x + ocean_disp_at(p, ocean_amp(max(w.w, 0.0), depth), 0.3).y + ripple_at(p).x;
}

// Is the camera's lens under water for a pixel looking towards `wp`? Decided per pixel at the
// near plane, so a camera half in the water shows a clean waterline across the picture.
fn lens_under(wp: vec3<f32>) -> bool {
    let lv = g.eye_water.x;
    if (lv <= DRY + 1.0 || g.eye.y > lv + 3.0) { return false; }
    let d = normalize(wp - g.eye.xyz);
    let q = g.eye.xyz + d * 0.12;
    return q.y < surface_y(q.xz);
}

// What the water between the camera and a point does to it, when the camera is under water:
// absorption (red goes within metres), scattering towards a murky blue-green, and shafts of
// sunlight that the waves focus into the water and that sway with them.
fn underwater_view(c: vec3<f32>, wp: vec3<f32>) -> vec3<f32> {
    if (!lens_under(wp)) { return c; }
    let lv = g.eye_water.x;
    let v = wp - g.eye.xyz;
    let dist = length(v);
    let d = v / max(dist, 1e-4);
    var len = dist;
    // only the part of the path under the surface (things above it are seen through it)
    if (wp.y > lv && d.y > 0.0) { len = min(len, (lv - g.eye.y) / d.y); }
    len = max(len, 0.0);
    let open = g.eye_water.w;
    let sigma = mix(vec3<f32>(0.42, 0.12, 0.10), vec3<f32>(0.36, 0.075, 0.055), open);
    let tr = exp(-sigma * len);
    // the water's own glow: brighter looking up towards the light, dark looking down
    let up = d.y * 0.5 + 0.5;
    let deep = water_inscatter(open, g.eye.y - lv) * mix(0.35, 1.6, up * up);
    var col = c * tr + deep * (1.0 - tr);
    // light shafts: march a few steps, and at each one ask how much of the focused light from
    // the surface passes through it
    let L = g.sun_dir.xyz;
    if (L.y > 0.05 && g.qual.z > 0.5) {
        let steps = 8;
        let reach = min(len, 18.0);
        var shaft = 0.0;
        for (var i = 0; i < steps; i++) {
            let s = (f32(i) + 0.5) / f32(steps) * reach;
            let q = g.eye.xyz + d * s;
            let below = max(lv - q.y, 0.0);
            // back along the sunlight to the surface, where the waves focus it
            let at = q.xz + L.xz / L.y * below;
            let k = caustics(at * 0.35, g.eye.w * 0.9);
            shaft += k * exp(-below * 0.12 - s * 0.09);
        }
        let mu = dot(d, L);
        let phase = 0.4 + 1.2 * pow(max(mu, 0.0), 3.0);
        col += vec3<f32>(0.25, 0.75, 0.70) * g.sun_col.rgb * L.y * shaft / f32(steps) * reach * 0.045 * phase;
    }
    return col;
}

// the colour light picks up from the water itself (scattering), lit from above
fn water_inscatter(open: f32, below: f32) -> vec3<f32> {
    let night = g.sky_zen.w;
    let light = g.sun_col.rgb * max(g.sun_dir.y, 0.0) * 0.6 + g.sky_zen.rgb * 0.8 + vec3<f32>(0.002);
    let sea = vec3<f32>(0.004, 0.035, 0.060);
    let fresh = vec3<f32>(0.010, 0.040, 0.035);
    return mix(fresh, sea, open) * light * exp(min(below, 0.0) * 0.06) * (1.0 - 0.7 * night);
}

// ------------------------------------------------------------------ lighting
fn shadow_at(wp: vec3<f32>, n: vec3<f32>) -> f32 {
    let p = wp + n * 0.06;
    var c = g.shadow0 * vec4<f32>(p, 1.0);
    var layer = 0;
    if (max(abs(c.x), abs(c.y)) > 0.97) {
        c = g.shadow1 * vec4<f32>(p + n * 0.8, 1.0);
        layer = 1;
        if (max(abs(c.x), abs(c.y)) > 0.99) { return 1.0; }
    }
    let uv = vec2<f32>(c.x, -c.y) * 0.5 + 0.5;
    let t = g.qual.y;
    var s = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            s += textureSampleCompareLevel(shadow_tex, shadow_samp, uv + vec2<f32>(f32(x), f32(y)) * t * 1.2, layer, c.z - 0.0015 * f32(layer + 1));
        }
    }
    return s / 9.0;
}

fn ggx(N: vec3<f32>, V: vec3<f32>, L: vec3<f32>, rough: f32, f0: f32) -> f32 {
    let H = normalize(V + L);
    let nh = max(dot(N, H), 0.0);
    let nv = max(dot(N, V), 1e-3);
    let nl = max(dot(N, L), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let D = a2 / (PI * d * d);
    let k = a * 0.5;
    let vis = 1.0 / ((nv * (1.0 - k) + k) * (nl * (1.0 - k) + k));
    let F = f0 + (1.0 - f0) * pow(1.0 - max(dot(H, V), 0.0), 5.0);
    return D * vis * F * nl * 0.25;
}

fn ambient(n: vec3<f32>) -> vec3<f32> {
    return mix(g.amb.rgb, g.sky_zen.rgb * 1.3 + g.sky_hor.rgb * 0.3, n.y * 0.5 + 0.5);
}

// Light focused by the waves onto whatever lies under them: bright interlaced lines that crawl
// across the bed. Built from a few layers of a warped interference pattern.
fn caustics(p: vec2<f32>, t: f32) -> f32 {
    var uv = p * 0.55;
    var c = 0.0;
    for (var k = 0; k < 3; k++) {
        let fk = f32(k);
        let q = uv * (1.0 + fk * 0.37) + vec2<f32>(t * (0.21 + fk * 0.05), -t * (0.17 - fk * 0.04));
        let w = q + vec2<f32>(sin(q.y * 1.7 + t * 0.9), cos(q.x * 1.5 - t * 0.8)) * 0.55;
        let a = abs(sin(w.x * 2.1) + sin(w.y * 2.3) + sin((w.x + w.y) * 1.3));
        c += pow(max(1.0 - a * 0.6, 0.0), 6.0);
    }
    return c / 3.0;
}

// sunlight reaching a point under water: dimmed with depth, with the caustic pattern on it
fn underwater_light(wp: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    let w = water_at(wp.xz);
    if (w.x <= DRY + 1.0 || wp.y > w.x) { return vec2<f32>(1.0, 0.0); }
    let depth = w.x - wp.y;
    let dim = exp(-depth * 0.16);
    var c = 0.0;
    if (g.qual.z > 0.5) {
        // the pattern is sharpest a metre or two down and blurs out deeper; it rides the flow
        let flow = w.yz * g.eye.w * 0.6;
        let p = wp.xz - g.sun_dir.xz / max(g.sun_dir.y, 0.2) * depth - flow;
        c = caustics(p, g.eye.w * 1.3) * smoothstep(0.03, 0.5, depth) * exp(-depth * 0.22) * max(n.y, 0.0) * 2.6;
    }
    return vec2<f32>(dim, c);
}

// ------------------------------------------------------------------ fullscreen sky
struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vi: u32) -> SkyOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var o: SkyOut;
    o.ndc = uv * 2.0 - 1.0;
    o.clip = vec4<f32>(o.ndc, 0.0, 1.0);
    return o;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let p = g.inv_view_proj * vec4<f32>(in.ndc, 0.5, 1.0);
    let d = normalize(p.xyz / p.w - g.eye.xyz);
    var c = sky(d) + sun_disk(d) * (1.0 - clouds(d).a);
    c = underwater_view(c, g.eye.xyz + d * 400.0);
    return vec4<f32>(c, 1.0);
}

// ------------------------------------------------------------------ land
struct TOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
};

@vertex
fn vs_terrain(@location(0) pos: vec3<f32>, @location(1) nrm: vec3<f32>) -> TOut {
    var o: TOut;
    o.wpos = pos;
    o.nrm = nrm;
    o.clip = g.view_proj * vec4<f32>(pos, 1.0);
    return o;
}

@fragment
fn fs_terrain(in: TOut) -> @location(0) vec4<f32> {
    let p = in.wpos.xz;
    let dist = distance(in.wpos, g.eye.xyz);
    var N = normalize(in.nrm);
    if (in_map(p)) {
        let e = 1.0;
        N = normalize(vec3<f32>(ground_h(p - vec2<f32>(e, 0.0)) - ground_h(p + vec2<f32>(e, 0.0)), 2.0 * e, ground_h(p - vec2<f32>(0.0, e)) - ground_h(p + vec2<f32>(0.0, e))));
    }
    let m = select(vec4<f32>(0.0), textureSampleLevel(mat_tex, lin_samp, (p + HALF + 0.5) / f32(NTEX), 0.0), in_map(p));
    let road = m.r;
    let tarmac = m.g;
    let sand = m.b;
    let slope = 1.0 - N.y;
    let n1 = fbm(p * 0.08);
    let n2 = vnoise(p * 0.9);
    let n3 = vnoise(p * 7.0);
    // grass, darker and lusher in hollows; rock on the steep parts; snow up high
    var alb = mix(vec3<f32>(0.075, 0.12, 0.035), vec3<f32>(0.14, 0.15, 0.06), n1);
    alb *= 0.8 + 0.4 * n2;
    let rock = smoothstep(0.30, 0.50, slope + (n1 - 0.5) * 0.25);
    let rock_c = mix(vec3<f32>(0.13, 0.125, 0.115), vec3<f32>(0.22, 0.21, 0.19), vnoise(p * 0.3 + vec2<f32>(in.wpos.y * 0.4, 0.0))) * (0.8 + 0.3 * n3);
    alb = mix(alb, rock_c, rock);
    let snow = smoothstep(190.0, 215.0, in.wpos.y + n1 * 30.0) * smoothstep(0.55, 0.3, slope);
    alb = mix(alb, vec3<f32>(0.85, 0.87, 0.9), snow);
    // sand and shingle
    let sand_c = mix(vec3<f32>(0.37, 0.33, 0.25), vec3<f32>(0.30, 0.27, 0.21), n2) * (0.9 + 0.2 * n3);
    alb = mix(alb, sand_c, sand * (1.0 - rock * 0.7));
    // the road: gravel or tarmac with worn edges
    let grav = mix(vec3<f32>(0.34, 0.30, 0.25), vec3<f32>(0.42, 0.37, 0.30), n3) * (0.85 + 0.3 * n2);
    let tar = vec3<f32>(0.055, 0.055, 0.058) * (0.85 + 0.3 * n3);
    alb = mix(alb, mix(grav, tar, tarmac), road);

    // wet near the water: sand darkens and shines; the bed under the water is wet stones and silt
    let w = water_at(p);
    var wet = 0.0;
    var gloss = 0.0;
    if (w.x > DRY + 1.0) {
        let above = in.wpos.y - w.x;
        wet = 1.0 - smoothstep(0.0, 0.7 + 0.4 * n2, above);
        if (above < 0.0) {
            // the bed: pebbles in rivers and lakes, rippled sand in the sea
            let peb = mix(vec3<f32>(0.20, 0.18, 0.14), vec3<f32>(0.36, 0.33, 0.27), vnoise(p * 3.0)) * (0.7 + 0.5 * n3);
            let rip = 0.85 + 0.15 * sin(dot(p, vec2<f32>(0.6, 1.9)) + n1 * 6.0);
            alb = mix(peb, sand_c * rip, smoothstep(0.3, 0.8, w.w + sand * 0.5));
            alb = mix(alb, alb * vec3<f32>(0.75, 0.95, 0.7), smoothstep(0.5, 3.0, -above) * (1.0 - w.w)); // weed
        }
    }
    alb *= 1.0 - 0.45 * wet;
    gloss = wet * (1.0 - road * tarmac * 0.3);

    let L = g.sun_dir.xyz;
    let V = normalize(g.eye.xyz - in.wpos);
    let sh = shadow_at(in.wpos, N);
    let uw = underwater_light(in.wpos, N);
    let sun = g.sun_col.rgb * sh * uw.x;
    let nl = max(dot(N, L), 0.0);
    var c = alb * (sun * nl + ambient(N) * mix(1.0, uw.x, 0.6)) + alb * sun * uw.y * 0.9;
    // under water there is no air-to-ground sheen (the water's own surface does the reflecting)
    let in_air = select(0.0, 1.0, uw.x > 0.9999);
    c += sun * ggx(N, V, L, mix(0.6, 0.12, gloss), 0.02 + 0.03 * gloss) * (0.3 + gloss) * in_air;
    c = fog(c, in.wpos);
    c = underwater_view(c, in.wpos);
    return vec4<f32>(c, 1.0);
}

// ------------------------------------------------------------------ car
struct CIn {
    @location(0) pos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) col: vec4<f32>,
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
    @location(7) tint: vec4<f32>,
};
struct COut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) col: vec4<f32>,
    @location(3) opos: vec3<f32>,
    @location(4) @interpolate(flat) tint: vec4<f32>,
};

@vertex
fn vs_car(i: CIn) -> COut {
    let m = mat4x4<f32>(i.m0, i.m1, i.m2, i.m3);
    var o: COut;
    let wp = m * vec4<f32>(i.pos, 1.0);
    o.wpos = wp.xyz;
    o.nrm = normalize((m * vec4<f32>(i.nrm, 0.0)).xyz);
    o.col = i.col;
    o.opos = i.pos;
    o.tint = i.tint;
    o.clip = g.view_proj * wp;
    return o;
}

// drops on a panel: a cell pattern that slides slowly downwards; xy = slope of the drop, z = on a drop
fn drops(uv: vec2<f32>, t: f32, amount: f32) -> vec3<f32> {
    let cell = floor(uv);
    let f = fract(uv);
    let h = hash21(cell);
    let slide = fract(t * (0.05 + 0.25 * h * h) + h);
    let c = vec2<f32>(0.2 + 0.6 * fract(h * 13.7), 1.0 - slide);
    let r = (0.08 + 0.2 * fract(h * 7.3)) * step(1.0 - amount, fract(h * 3.1));
    let d = (f - c) / max(r, 1e-3);
    let l = dot(d, d);
    let on = step(l, 1.0);
    // a thin wet trail above each sliding drop
    let trail = step(abs(f.x - c.x), r * 0.25) * step(c.y, f.y) * step(f.y, c.y + 0.6 * slide) * 0.4;
    return vec3<f32>(d * on * 0.8, max(on, trail));
}

@fragment
fn fs_car(in: COut) -> @location(0) vec4<f32> {
    let mid = i32(in.col.w + 0.5);
    var N = normalize(in.nrm);
    let V = normalize(g.eye.xyz - in.wpos);
    let L = g.sun_dir.xyz;
    let wheel = in.tint.w > 0.5;
    let t = g.eye.w;

    // ---- how wet this bit of the car is: below the line the water reached it is soaked; above
    // that only spray. After the car leaves the water, streaks run down from that line and dry.
    let since = g.wet.y;
    var soaked = 0.0;
    var streak = 0.0;
    if (wheel) {
        soaked = max(g.wet.z, smoothstep(30.0, 0.0, since) * step(0.0, g.paint.w + 0.3));
    } else {
        let line = g.paint.w;
        soaked = smoothstep(line + 0.04, line - 0.04, in.opos.y) * smoothstep(40.0, 4.0, since);
        // drips: thin runs from the water line down the panels, crawling down while they last
        let along = in.opos.x * 0.7 + in.opos.z * 1.3;
        let col = floor(along * 18.0);
        let h = hash21(vec2<f32>(col, 7.0));
        let run = fract(-in.opos.y * 0.8 + t * (0.2 + 0.3 * h) + h);
        let thin = 1.0 - smoothstep(0.0, 0.35, abs(fract(along * 18.0) - 0.5) * 2.0 - 0.2 * h);
        let below = smoothstep(line + 0.25, line - 0.05, in.opos.y);
        streak = thin * smoothstep(0.55, 0.95, run) * step(0.55, h) * below * g.wet.w;
    }
    let spray = g.wet.x * smoothstep(-0.35, 0.6, -in.opos.y + 0.2);
    let wet = clamp(max(max(soaked, spray * 0.8), streak), 0.0, 1.0);

    // drops beading on the paint and glass
    if ((mid == 0 || mid == 8 || mid == 1) && !wheel && (g.wet.x > 0.02 || g.wet.w > 0.02)) {
        let uv = vec2<f32>(in.opos.x * 9.0 + in.opos.z * 2.0, in.opos.y * 9.0 + in.opos.z * 6.0);
        let dr = drops(uv * select(1.0, 1.6, mid == 1), t, clamp(max(g.wet.x, g.wet.w * 0.6), 0.0, 1.0) * 0.8);
        let T = normalize(cross(N, vec3<f32>(0.0, 1.0, 0.0)) + vec3<f32>(1e-4, 0.0, 0.0));
        let B = cross(T, N);
        N = normalize(N + (T * dr.x + B * dr.y) * dr.z * 0.6);
    }
    if (streak > 0.1) {
        N = normalize(N + vec3<f32>(0.0, 0.0, 0.0));
    }

    let sh = shadow_at(in.wpos, N);
    let uw = underwater_light(in.wpos, N);
    let sun = g.sun_col.rgb * sh * uw.x;
    let nl = max(dot(N, L), 0.0);
    let nv = max(dot(N, V), 1e-3);
    let R = reflect(-V, N);
    let amb = ambient(N) * mix(1.0, uw.x, 0.6);
    var c = vec3<f32>(0.0);
    switch mid {
        case 0, 8: {
            var base = select(in.col.rgb, g.paint.rgb, mid == 0);
            // a stripe and a darker sill: a bit of livery on the plain paint
            if (mid == 0) {
                base = mix(base, vec3<f32>(0.85, 0.85, 0.82), step(abs(in.opos.x - 0.18), 0.09) * step(0.0, in.opos.y) * 0.9);
            }
            base *= 1.0 - 0.35 * wet;
            let rough = mix(0.32, 0.06, wet);
            let fres = 0.04 + 0.96 * pow(1.0 - nv, 5.0);
            c = base * (sun * nl + amb) + env(R) * fres * mix(0.55, 1.0, wet) + sun * ggx(N, V, L, rough, 0.05) * (1.0 + wet);
            c += sun * ggx(N, V, L, 0.05, 0.04) * 0.6; // clear coat
        }
        case 1: {
            let fres = 0.05 + 0.95 * pow(1.0 - nv, 5.0);
            c = vec3<f32>(0.012, 0.014, 0.016) * (amb + sun * nl) + env(R) * mix(0.25, 1.0, fres) + sun * ggx(N, V, L, 0.04, 0.05) * 1.5;
        }
        case 2: {
            c = in.col.rgb * 0.6 * (amb + sun * nl) + env(R) * 0.3 + vec3<f32>(2.0, 1.9, 1.6) * g.sky_zen.w * 4.0;
        }
        case 3: {
            c = vec3<f32>(0.35, 0.02, 0.01) * (amb + sun * nl) + env(R) * 0.15 + vec3<f32>(3.0, 0.1, 0.05) * g.sky_zen.w;
        }
        case 4: {
            let base = vec3<f32>(0.035, 0.034, 0.033) * (1.0 - 0.3 * wet);
            c = base * (sun * nl + amb) + sun * ggx(N, V, L, mix(0.7, 0.2, wet), 0.04) * (0.3 + wet);
        }
        case 5, 10: {
            c = in.col.rgb * (sun * nl * 0.4 + amb * 0.5) + env(R) * in.col.rgb * 0.5 + sun * ggx(N, V, L, 0.25, 0.7) * 0.6;
        }
        default: {
            let base = in.col.rgb * (1.0 - 0.3 * wet);
            c = base * (sun * nl + amb) + sun * ggx(N, V, L, mix(0.5, 0.15, wet), 0.04) * (0.3 + wet);
        }
    }
    c += in.col.rgb * sun * uw.y * 0.5 * select(1.0, 0.0, mid == 1);
    c = fog(c, in.wpos);
    c = underwater_view(c, in.wpos);
    return vec4<f32>(c, 1.0);
}

// ------------------------------------------------------------------ shadow map
struct ShIn {
    @location(0) pos: vec3<f32>,
};
@group(1) @binding(0) var<uniform> light_vp: mat4x4<f32>;

@vertex
fn vs_shadow_terrain(@location(0) pos: vec3<f32>, @location(1) nrm: vec3<f32>) -> @builtin(position) vec4<f32> {
    return light_vp * vec4<f32>(pos, 1.0);
}

@vertex
fn vs_shadow_car(i: CIn) -> @builtin(position) vec4<f32> {
    let m = mat4x4<f32>(i.m0, i.m1, i.m2, i.m3);
    return light_vp * (m * vec4<f32>(i.pos, 1.0));
}
