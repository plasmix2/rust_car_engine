struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,       // xyz, time
    sun_dir: vec4<f32>,   // direction towards the sun, w: menu blur 0..1
    sun_color: vec4<f32>,
    car_color: vec4<f32>,
    shadow_a: vec4<f32>,  // centre.xz, forward.xz
    shadow_b: vec4<f32>,  // car damage 0..1, angle of the worst hit, ground y, shadow strength
    shadow_c: vec4<f32>,  // body half width, half length
    screen: vec4<f32>,    // w, h, srgb_target, upscale sharpening
    amb_up: vec4<f32>,
    amb_down: vec4<f32>,
    csm0: mat4x4<f32>,
    csm1: mat4x4<f32>,
    wx: vec4<f32>,      // rain, wetness, night, lightning
    patch_c: vec4<f32>, // fine ground patch: centre xz, half size
    lamp_p: vec4<f32>,  // headlight position, brightness
    lamp_d: vec4<f32>,  // headlight direction
    mot: vec4<f32>,     // camera velocity, speed-blur amount
    qual: vec4<f32>,    // shadow texel, wide shadow filter, light shafts, speed blur
    qual2: vec4<f32>,   // plant view distance, soft shadows, render scale, bloom boost
    sea: vec4<f32>,     // sea level, 1 on a stage by the sea (-1 in the garage), half the width of the map, grid spacing
    glass: array<vec4<f32>, 6>, // each window: crack origin (body space), crack amount
    decals: array<vec4<f32>, 24>, // 8 decals: centre + width; normal + picture layer (< 0 none); right
    blast_d: vec4<f32>, // towards a nuclear fireball from the camera, w: white-out 0..1
    blast_c: vec4<f32>, // the fireball's light where we are (rgb), w: unused
    blast_o: vec4<f32>, // the fireball's centre, w: its radius
    blast_l: vec4<f32>, // the fireball's light 1 km away (rgb), w: how much of the distance haze to clear 0..1
    cine: vec4<f32>,    // cutscene: x lens fringing, y film grain, z warhead armed 0..1, w fade to black
    warp_a: vec4<f32>,  // the warp's middle on screen (uv), the black hole's radius (fraction of screen height), light bent 0..1
    warp_b: vec4<f32>,  // the warp bubble's radius on screen, how hard it bends, twist (radians), smear inwards
    tint: vec4<f32>,    // the picture tinted: colour to multiply by, how much
    warp_c: vec4<f32>,  // x: the picture drawn into the black hole 0..1, y: ambient occlusion strength (0 off), z: check engine lamp
    water: vec4<f32>,   // x: FFT water on, y: wave size (wind and rain)
    wake: array<vec4<f32>, 32>, // the car's wake: x, z, age (s), strength (0: unused)
    mirror_vp: mat4x4<f32>,     // the rear-facing mirror camera
    mirror: vec4<f32>,          // x: live mirrors on, yzw: the mirror camera's eye
    dash: vec4<f32>,            // the instrument panel: km/h, revs (0..1 of the red line), gear, 1 on the grey test plate
    style: vec4<f32>,           // x: graphics style: 0 classic, 1 realistic, 2 golden hour, 3 overcast, 4 comic, 5 synthwave
};
fn style_is(n: f32) -> bool { return abs(g.style.x - n) < 0.5; }
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var sky_tex: texture_2d<f32>;
@group(0) @binding(2) var lin_samp: sampler;
@group(0) @binding(3) var shadow_tex: texture_depth_2d_array;
@group(0) @binding(4) var shadow_samp: sampler_comparison;
@group(0) @binding(5) var ground_tex: texture_2d<f32>;
@group(0) @binding(6) var base_tex: texture_2d<f32>;    // terrain height, one texel per metre
@group(0) @binding(7) var deform_tex: texture_2d<f32>;  // tyre ruts: height, swept
@group(0) @binding(8) var decal_tex: texture_2d_array<f32>; // pictures the player stuck on the car
@group(0) @binding(9) var ocean_disp: texture_2d_array<f32>;  // FFT ocean: displacement xyz, foam; 3 cascades
@group(0) @binding(10) var ocean_deriv: texture_2d_array<f32>; // slopes xz, jacobian terms
@group(0) @binding(11) var ocean_samp: sampler;
@group(0) @binding(12) var mirror_tex: texture_2d<f32>;  // what the mirror camera saw (HDR)

/// What a mirror at `wp` shows along the reflected ray `r`: the live view behind the car where
/// the ray falls inside the mirror camera's picture, else the sky/environment `fallback`.
fn mirror_view(wp: vec3<f32>, r: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    if (g.mirror.x < 0.5) { return fallback; }
    // the mirror and the camera sit a metre apart at most: aim far down the ray so the parallax
    // between them stays small
    let c = g.mirror_vp * vec4<f32>(wp + r * 60.0, 1.0);
    if (c.w <= 0.0) { return fallback; }
    let ndc = c.xy / c.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let edge = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    if (edge <= 0.0) { return fallback; }
    let live = textureSampleLevel(mirror_tex, lin_samp, uv, 0.0).rgb;
    return mix(fallback, live, smoothstep(0.0, 0.04, edge));
}

const PI: f32 = 3.14159265;
const FOG_DENSITY: f32 = 0.0009;
const EXPOSURE: f32 = 0.74;

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51; let b = 0.03; let c = 2.43; let d = 0.59; let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Scene shaders now write linear HDR; tone mapping happens once, in the post pass.
fn finish(c: vec3<f32>, frag: vec2<f32>) -> vec3<f32> { return c; }

// AgX (Troy Sobotka's curve, Benjamin Wrensch's fit): unlike the ACES fit it keeps hues where they
// are as they get bright, so sunlit grass stays green instead of sliding to yellow, and bright
// colours roll off to white gently instead of clipping into flat patches.
fn agx_curve(x: vec3<f32>) -> vec3<f32> {
    let x2 = x * x;
    let x4 = x2 * x2;
    return 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
}

fn agx(c: vec3<f32>) -> vec3<f32> {
    let m = mat3x3<f32>(
        vec3<f32>(0.842479062253094, 0.0423282422610123, 0.0423756549057051),
        vec3<f32>(0.0784335999999992, 0.878468636469772, 0.0784336),
        vec3<f32>(0.0792237451477643, 0.0791661274605434, 0.879142973793104));
    let lo = -12.47393;
    let hi = 4.026069;
    var x = m * max(c, vec3<f32>(1e-10));
    x = clamp(log2(x), vec3<f32>(lo), vec3<f32>(hi));
    x = (x - lo) / (hi - lo);
    return agx_curve(x);
}

// back from AgX's encoding to linear display light
fn agx_out(x: vec3<f32>) -> vec3<f32> {
    let m = mat3x3<f32>(
        vec3<f32>(1.19687900512017, -0.0528968517574562, -0.0529716355144438),
        vec3<f32>(-0.0980208811401368, 1.15190312990417, -0.0980434501171241),
        vec3<f32>(-0.0990297440797205, -0.0989611768448433, 1.15107367264116));
    return pow(max(m * x, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// The grade: a little more contrast and colour than the neutral curve, cool shadows and warm
// highlights, the way an outdoor photo is usually finished. Works on AgX's log-like encoding.
fn grade(x: vec3<f32>) -> vec3<f32> {
    let lw = vec3<f32>(0.2126, 0.7152, 0.0722);
    // slope / power: a gentle S on top of AgX's base contrast
    var o = pow(max(x, vec3<f32>(0.0)), vec3<f32>(GRADE_POWER));
    let l = dot(o, lw);
    // vibrance: lift the saturation of dull colours more than the already strong ones
    let sat = max(o.r, max(o.g, o.b)) - min(o.r, min(o.g, o.b));
    o = l + (o - l) * (GRADE_SAT + 0.25 * (1.0 - smoothstep(0.0, 0.35, sat)));
    // split toning
    let hl = smoothstep(0.35, 0.95, l);
    // with the sun low the highlights go properly golden, as a low sun really looks
    let low_sun = (1.0 - smoothstep(0.08, 0.45, g.sun_dir.y)) * (1.0 - g.wx.z);
    o *= mix(vec3<f32>(0.975, 0.995, 1.035), mix(vec3<f32>(1.045, 1.0, 0.94), vec3<f32>(1.10, 1.0, 0.80), low_sun), hl);
    return max(o, vec3<f32>(0.0));
}

const GRADE_POWER: f32 = 1.30;
const GRADE_SAT: f32 = 1.36;

// Each style's own finish, on the displayed (gamma) picture.
fn style_grade(lin: vec3<f32>) -> vec3<f32> {
    if (g.style.x < 0.5) { return lin; }
    let lw = vec3<f32>(0.2126, 0.7152, 0.0722);
    var o = pow(max(lin, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    let l = dot(o, lw);
    if (style_is(1.0)) {
        // true to life: the punch of the classic grade taken back out
        o = mix(vec3<f32>(l), o, 0.84);
        o = mix(o, vec3<f32>(0.46), 0.04);
    } else if (style_is(2.0)) {
        // film: teal shadows, amber highlights, deeper contrast
        o *= mix(vec3<f32>(0.84, 1.02, 1.12), vec3<f32>(1.10, 1.0, 0.84), smoothstep(0.12, 0.72, l));
        o = mix(o, o * o * (3.0 - 2.0 * o), 0.35);
    } else if (style_is(3.0)) {
        // nordic: muted, cool, lifted blacks
        o = mix(vec3<f32>(l), o, 0.52) * vec3<f32>(0.95, 1.0, 1.05);
        o = o * 0.93 + 0.035;
    } else if (style_is(4.0)) {
        // comic: strong flat colour in a few clear steps of light
        o = max(vec3<f32>(l) + (o - l) * 1.45, vec3<f32>(0.0));
        let steps = 5.0;
        let t = l * steps;
        let q = (floor(t) + smoothstep(0.42, 0.58, fract(t)) + 0.25) / steps;
        o *= q / max(l, 0.02);
    } else {
        // synthwave: violet shadows, saturated neon
        o = max(vec3<f32>(l) + (o - l) * 1.3, vec3<f32>(0.0));
        o += vec3<f32>(0.035, 0.0, 0.075) * (1.0 - smoothstep(0.0, 0.5, l));
    }
    return pow(clamp(o, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2));
}

fn tonemap(c: vec3<f32>, frag: vec2<f32>) -> vec3<f32> {
    var o = style_grade(agx_out(grade(agx(c * EXPOSURE))));
    // dither in display space to hide 8-bit banding on smooth gradients
    let d = (hash21(frag + vec2<f32>(g.eye.w * 37.0, 0.0)) - 0.5) * (1.5 / 255.0);
    if (g.screen.z < 0.5) {
        o = pow(o, vec3<f32>(1.0 / 2.2)) + d;
    } else {
        o = pow(max(pow(o, vec3<f32>(1.0 / 2.2)) + d, vec3<f32>(0.0)), vec3<f32>(2.2));
    }
    return o;
}

fn sky_base(d: vec3<f32>) -> vec3<f32> {
    let az = atan2(d.z, d.x) / (2.0 * PI) + 0.5;
    let v = sqrt(asin(clamp(d.y, 0.0, 1.0)) / (0.5 * PI));
    let c = textureSampleLevel(sky_tex, lin_samp, vec2<f32>(az, (v * 95.0 + 0.5) / 96.0), 0.0).rgb;
    let grey = vec3<f32>(0.80, 0.90, 1.0) * dot(c, vec3<f32>(0.3, 0.5, 0.2)) * 0.75;
    var o = mix(c, grey, g.wx.x * 0.88) + vec3<f32>(0.8, 0.9, 1.2) * g.wx.w;
    if (style_is(3.0)) {
        // one sheet of cloud from horizon to zenith
        let up = clamp(d.y, 0.0, 1.0);
        o = mix(vec3<f32>(0.66, 0.71, 0.77), vec3<f32>(0.36, 0.41, 0.50), sqrt(up)) * 1.05 + vec3<f32>(0.8, 0.9, 1.2) * g.wx.w;
    } else if (style_is(4.0)) {
        o = mix(vec3<f32>(0.66, 1.05, 1.35), vec3<f32>(0.05, 0.27, 0.95), sqrt(clamp(d.y * 1.6, 0.0, 1.0)));
    } else if (style_is(5.0)) {
        let up = clamp(d.y, 0.0, 1.0);
        o = mix(vec3<f32>(1.35, 0.20, 0.42), vec3<f32>(0.20, 0.025, 0.36), smoothstep(0.0, 0.20, up));
        o = mix(o, vec3<f32>(0.008, 0.004, 0.05), smoothstep(0.18, 0.75, up));
    }
    // a nuclear fireball lights the whole sky round it, and the haze everywhere
    if (dot(g.blast_c.rgb, vec3<f32>(1.0)) > 0.0) {
        let k = max(dot(d, g.blast_d.xyz), 0.0);
        o += g.blast_c.rgb * (0.05 + 0.25 * pow(k, 6.0) + 0.9 * pow(k, 60.0)) * (1.0 - 0.5 * smoothstep(0.0, 0.6, d.y));
    }
    return o;
}

fn horizon(d: vec3<f32>) -> vec3<f32> {
    return sky_base(normalize(vec3<f32>(d.x, 0.0, d.z) + vec3<f32>(1e-4, 0.03, 0.0)));
}

// Three ranges of mountains for the styles, each further one paler: peaks with sharp crests,
// gullies down their faces, snow on the far high ones and mist lying at their feet.
fn mountains(d: vec3<f32>, sky: vec3<f32>) -> vec3<f32> {
    if (d.y > 0.24) { return sky; }
    let dir = normalize(d.xz + vec2<f32>(1e-5, 0.0));
    let hz = horizon(d);
    var c = sky;
    let px = 0.0016;
    for (var i = 0; i < 3; i++) {
        let fi = f32(i);
        let q = dir * (2.6 + fi * 1.7) + vec2<f32>(5.0 + fi * 9.0, 2.0);
        // ridged noise: folding it gives sharp crests instead of round humps
        let ridged = 1.0 - abs(fbm(q) * 2.0 - 1.0);
        let top = (0.125 - fi * 0.040) * pow(ridged, 2.0) + 0.012 - fi * 0.002 + 0.012 * (fbm(dir * 31.0 + fi * 3.0) - 0.5);
        let inside = smoothstep(px, -px, d.y - top);
        if (inside <= 0.0) { continue; }
        let depth = clamp((top - d.y) / max(top, 0.01), 0.0, 1.0);
        let gully = fbm(vec2<f32>(atan2(d.z, d.x) * 60.0 + d.y * (140.0 + fi * 30.0), d.y * 55.0 + fi * 7.0));
        var haze = 0.80 - fi * 0.28;
        var col: vec3<f32>;
        if (style_is(4.0)) {
            col = select(vec3<f32>(0.16, 0.36, 0.62), select(vec3<f32>(0.07, 0.30, 0.18), vec3<f32>(0.12, 0.34, 0.40), i == 1), i > 0);
            col *= select(1.0, 1.35, gully > 0.55);
            haze = 0.0;
        } else if (style_is(5.0)) {
            // dark ranges edged in neon
            col = vec3<f32>(0.012, 0.004, 0.035) + vec3<f32>(1.6, 0.12, 1.1) * smoothstep(0.0035, 0.0, top - d.y) * (1.0 - fi * 0.25);
            haze = 0.30 - fi * 0.12;
        } else {
            let rock = mix(vec3<f32>(0.10, 0.11, 0.13), vec3<f32>(0.035, 0.055, 0.030), fi * 0.5);
            let side = clamp(dot(vec2<f32>(-dir.y, dir.x), normalize(g.sun_dir.xz + vec2<f32>(1e-4, 0.0))) * (gully - 0.5) * 5.0 + 0.5, 0.0, 1.0);
            col = rock * (g.sun_color.rgb * (0.12 + 0.55 * side) + g.amb_up.rgb * 0.8);
            let snowy = smoothstep(0.052, 0.075, d.y + (gully - 0.5) * 0.07) * select(0.0, 1.0, i == 0);
            col = mix(col, vec3<f32>(0.55, 0.58, 0.64) * (g.sun_color.rgb * (0.12 + 0.25 * side) + g.amb_up.rgb), snowy);
            if (style_is(3.0)) { haze = 0.86 - fi * 0.22; }
        }
        // mist at the feet
        haze = clamp(haze + (0.85 - haze) * smoothstep(0.45, 1.0, depth), 0.0, 1.0);
        c = mix(c, mix(col, hz, haze), inside);
    }
    return c;
}

// The skies that are painted, not simulated: a low grey cloud deck, a cartoon sky, a neon dusk.
fn styled_sky(d: vec3<f32>) -> vec3<f32> {
    var c = sky_base(d);
    let sd = dot(d, g.sun_dir.xyz);
    if (style_is(3.0)) {
        if (d.y > 0.01) {
            let uv = d.xz / (d.y + 0.12) * 0.7 + vec2<f32>(g.eye.w * 0.006, 1.3);
            let n = fbm(uv) + 0.45 * (fbm(uv * 3.3) - 0.47);
            c *= 1.0 + (n - 0.5) * 0.85 * smoothstep(0.01, 0.25, d.y);
        }
        // a brighter patch where the sun is behind the cloud
        c += vec3<f32>(0.20, 0.20, 0.19) * pow(max(sd, 0.0), 8.0);
    } else if (style_is(4.0)) {
        if (d.y > 0.02) {
            let uv = d.xz / (d.y + 0.16) * 1.1 + vec2<f32>(g.eye.w * 0.004, 8.0);
            let n = fbm(uv) + 0.2 * (fbm(uv * 4.0) - 0.47);
            let under = fbm(uv * 1.0 + vec2<f32>(0.0, 0.14)) + 0.2 * (fbm(uv * 4.0 + 0.56) - 0.47);
            let cloud = smoothstep(0.555, 0.565, n) * smoothstep(0.02, 0.07, d.y);
            c = mix(c, mix(vec3<f32>(0.75, 0.95, 1.35), vec3<f32>(2.6), step(0.54, under)), cloud);
        }
        c = mix(c, vec3<f32>(5.0, 3.6, 0.8), smoothstep(0.9985, 0.9988, sd));
    } else {
        // the striped sun, far bigger than life
        let r = acos(clamp(sd, -1.0, 1.0)) / 0.17;
        let h = (d.y - g.sun_dir.y) / 0.17;
        let gap = step(fract(h * 6.0), clamp(0.30 - h * 0.45, 0.0, 0.65)) * step(h, 0.45);
        let disc = smoothstep(1.0, 0.985, r) * (1.0 - gap);
        c += vec3<f32>(1.0, 0.10, 0.35) * pow(max(sd, 0.0), 24.0) * 0.45;
        c = mix(c, mix(vec3<f32>(2.6, 0.12, 0.75), vec3<f32>(3.2, 1.9, 0.25), smoothstep(-0.8, 0.9, h)), disc);
        let q = d.xz / (d.y + 0.35) * 70.0;
        let hs = hash21(floor(q));
        c += vec3<f32>(0.8, 0.75, 1.0) * step(0.982, hs) * smoothstep(0.22, 0.0, length(fract(q) - 0.5)) * smoothstep(0.22, 0.45, d.y);
    }
    return mountains(d, c);
}

fn sky_full(d: vec3<f32>) -> vec3<f32> {
    let L = g.sun_dir.xyz;
    let sd = dot(d, L);
    if (style_is(3.0) || style_is(4.0) || style_is(5.0)) { return styled_sky(d); }
    var c = sky_base(d);
    c += g.sun_color.rgb * 14.0 * smoothstep(0.99985, 0.99995, sd);
    c *= 1.0 - 0.9 * g.wx.x * smoothstep(0.99, 1.0, sd);
    if (g.wx.z > 0.0 && d.y > 0.02) {
        // stars, and a moon with a visible disc
        let q = d.xz / (d.y + 0.35) * 70.0;
        let h = hash21(floor(q));
        let r = length(fract(q) - 0.5);
        c += vec3<f32>(0.75, 0.85, 1.0) * step(0.982, h) * smoothstep(0.22, 0.0, r) * (0.10 + 0.5 * fract(h * 771.0)) * smoothstep(0.02, 0.25, d.y) * (1.0 - g.wx.x);
        c += vec3<f32>(0.9, 0.95, 1.0) * 1.5 * smoothstep(0.99972, 0.99978, sd) * (0.7 + 0.5 * vnoise(d.xz * 160.0)) * g.wx.z * (1.0 - g.wx.x);
    }
    // clouds on a flat layer, lit from the sun side
    if (d.y > 0.015) {
        let uv = d.xz / (d.y + 0.09) * 0.85 + vec2<f32>(g.eye.w * 0.004, 3.7);
        let n = fbm(uv) + 0.35 * (fbm(uv * 4.1) - 0.47);
        let n2 = fbm(uv + normalize(L.xz) * 0.16) + 0.35 * (fbm((uv + normalize(L.xz) * 0.06) * 4.1) - 0.47);
        let den = smoothstep(0.47 - 0.30 * g.wx.x, 0.70 - 0.25 * g.wx.x, n);
        let lit = clamp(0.55 + (n - n2) * 2.8, 0.0, 1.0);
        let thick = smoothstep(0.55, 0.85, n);
        let silver = pow(max(sd, 0.0), 10.0) * (1.0 - thick);
        let cc = g.amb_up.rgb * mix(1.15, 0.75, thick) + g.sun_color.rgb * (0.10 + 0.26 * lit) * mix(1.0, 0.75, thick) + g.sun_color.rgb * silver * 0.5;
        let a = den * smoothstep(0.02, 0.22, d.y) * 0.92;
        c = mix(c, cc, a);
    }
    if (g.style.x > 0.5) { return mountains(d, c); }
    // hazy ridgelines past the edge of the map
    let dir = normalize(d.xz + vec2<f32>(1e-5, 0.0));
    let hz = horizon(d);
    let r1 = 0.050 + 0.085 * fbm(dir * 3.1 + 5.0) + 0.010 * vnoise(dir * 60.0);
    let r2 = 0.018 + 0.075 * fbm(dir * 5.3 + 11.0) + 0.008 * vnoise(dir * 90.0);
    c = mix(c, mix(hz, vec3<f32>(0.10, 0.14, 0.20), 0.30), smoothstep(0.0025, -0.0025, d.y - r1));
    c = mix(c, mix(hz, vec3<f32>(0.05, 0.08, 0.07), 0.50), smoothstep(0.0025, -0.0025, d.y - r2));
    return c;
}

/// What shiny things reflect in the garage: dark walls with the orange stripe round them, a grey
/// floor, and the rows of light panels across the ceiling.
fn garage_env(r: vec3<f32>) -> vec3<f32> {
    var c = mix(vec3<f32>(0.10, 0.098, 0.094), vec3<f32>(0.11, 0.11, 0.115), smoothstep(-0.12, 0.02, r.y));
    c = mix(c, vec3<f32>(0.03, 0.03, 0.033), smoothstep(0.0, 0.12, r.y));
    c = mix(c, vec3<f32>(0.70, 0.18, 0.012), smoothstep(0.012, 0.0, abs(r.y + 0.035)));
    if (r.y > 0.08) {
        // the ceiling about 4.4 m above the car: strips every 4 m across, 6 m either way
        let p = r.xz / r.y * 4.4;
        let d = abs(fract(p.x / 4.0 + 0.5) - 0.5) * 4.0;
        let strip = (1.0 - smoothstep(0.15, 0.24, d)) * (1.0 - smoothstep(5.8, 6.3, abs(p.y)));
        c = mix(c, vec3<f32>(6.0, 5.8, 5.5), strip * smoothstep(0.08, 0.2, r.y));
    }
    return c;
}

/// Deep space round the void's road: black, thick with stars, clouds of violet and teal gas, and
/// a bright band of galaxy across it all.
fn space_sky(d: vec3<f32>) -> vec3<f32> {
    // the galaxy's band runs round a tilted great circle
    let band_n = normalize(vec3<f32>(0.35, 0.55, 0.76));
    let b = dot(d, band_n);
    let band = exp(-b * b * 14.0);
    // gas: big soft shapes on a few octaves, coloured by where they are
    let q = vec2<f32>(atan2(d.z, d.x) * 1.6, asin(clamp(d.y, -1.0, 1.0)) * 3.2);
    let n1 = fbm(q * 1.3 + vec2<f32>(3.0, 7.0));
    let n2 = fbm(q * 2.7 + vec2<f32>(11.0, 2.0));
    let gas = smoothstep(0.45, 0.85, n1) * (0.4 + 0.6 * band);
    var c = vec3<f32>(0.004, 0.004, 0.012);
    c += mix(vec3<f32>(0.30, 0.07, 0.55), vec3<f32>(0.05, 0.40, 0.55), smoothstep(0.35, 0.7, n2)) * gas * 0.55;
    c += vec3<f32>(0.55, 0.45, 0.65) * band * (0.10 + 0.25 * smoothstep(0.4, 0.8, n2));
    // dark lanes of dust through the band
    c *= 1.0 - 0.7 * band * smoothstep(0.55, 0.75, fbm(q * 4.0 + 20.0));
    // stars: three layers, a cube map of hashed cells so they do not stretch anywhere
    let a = abs(d);
    var uv: vec2<f32>;
    var face: f32;
    if (a.x > a.y && a.x > a.z) { uv = d.yz / a.x; face = sign(d.x); } else if (a.y > a.z) { uv = d.xz / a.y; face = 2.0 + sign(d.y); } else { uv = d.xy / a.z; face = 4.0 + sign(d.z); }
    for (var k = 0; k < 3; k++) {
        let sc = 90.0 * (1.0 + f32(k) * 1.9);
        let cell = floor(uv * sc);
        let h = hash21(cell + vec2<f32>(face * 131.0 + f32(k) * 17.0, f32(k) * 59.0));
        let r = length(fract(uv * sc) - 0.5 - (vec2<f32>(fract(h * 37.0), fract(h * 91.0)) - 0.5) * 0.6);
        let thresh = 0.965 - 0.02 * band - 0.01 * f32(k);
        let lit = step(thresh, h) * smoothstep(0.30, 0.0, r) * (0.5 + 3.5 * pow(fract(h * 711.0), 3.0)) / (1.0 + f32(k));
        let tint = mix(vec3<f32>(0.75, 0.85, 1.0), vec3<f32>(1.0, 0.85, 0.65), fract(h * 313.0));
        c += tint * lit;
    }
    // the star we are lit by
    let sd = dot(d, g.sun_dir.xyz);
    c += vec3<f32>(1.0, 0.97, 0.92) * (20.0 * smoothstep(0.9997, 0.9999, sd) + 0.6 * pow(max(sd, 0.0), 200.0));
    return c;
}

fn env(r: vec3<f32>) -> vec3<f32> {
    if (g.sea.y < -1.5) { return min(space_sky(r) * 0.8, vec3<f32>(1.2)); }
    if (g.sea.y < -0.5) { return garage_env(r); }
    let gcol = g.amb_down.rgb * 1.2;
    // soft treeline in reflections
    let trees = mix(vec3<f32>(0.03, 0.04, 0.02) * g.sun_color.rgb * 0.5, horizon(r), 0.25);
    var c = sky_base(r);
    c = mix(c, trees, smoothstep(0.24, 0.08, r.y));
    return mix(c, gcol, smoothstep(0.02, -0.10, r.y));
}

fn apply_fog(col: vec3<f32>, wp: vec3<f32>) -> vec3<f32> {
    if (g.sea.y < -0.5) { return col; }
    let v = wp - g.eye.xyz;
    let dist = length(v);
    let clear = 1.0 - g.blast_l.w;
    // aerial perspective: two parts. Out-scattering dims and blues what is far away (the
    // extinction is stronger for blue, so distant land goes cool and darker, not milky white);
    // in-scattering adds the sky's own light along the way. Haze also hangs thicker in the low
    // ground than over the ridges.
    let rain = g.wx.x;
    let hk = exp(-max(wp.y - g.eye.y + 30.0, 0.0) * 0.004) * 0.4 + 0.6;
    let thick = select(1.0, 2.4, style_is(3.0));
    let od = (dist * FOG_DENSITY * thick * hk * (1.0 + 2.2 * rain) + pow(dist * 0.00045, 2.0)) * clear;
    let f = 1.0 - exp(-od);
    let ext = exp(-od * vec3<f32>(0.80, 0.92, 1.12) * 0.3 * (1.0 - rain));
    let sky = horizon(v) * 0.85;
    let haze = mix(sky * vec3<f32>(0.90, 0.96, 1.06), sky, rain);
    return mix(col * ext, haze, f);
}

fn ambient(n: vec3<f32>) -> vec3<f32> {
    // plus the glare of a nuclear fireball, from where it hangs
    return mix(g.amb_down.rgb, g.amb_up.rgb, n.y * 0.5 + 0.5) + g.blast_c.rgb * (0.12 + max(dot(n, g.blast_d.xyz), 0.0));
}

fn headlight(wp: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if (g.lamp_p.w <= 0.0) { return vec3<f32>(0.0); }
    let v = wp - g.lamp_p.xyz;
    let d = length(v);
    let dir = v / max(d, 0.01);
    let c = dot(dir, g.lamp_d.xyz);
    let beam = smoothstep(0.55, 0.95, c) * 0.35 + smoothstep(0.93, 0.993, c);
    let nd = max(dot(n, -dir), 0.0) * 0.80 + 0.20;
    return vec3<f32>(1.0, 0.94, 0.82) * g.lamp_p.w * beam * nd / (1.0 + pow(d / 22.0, 2.0)) * smoothstep(0.2, 1.5, d);
}

fn deform_at(p: vec2<f32>) -> vec2<f32> {
    let m = 1.0 - smoothstep(48.0, 60.0, length(p - g.patch_c.xy));
    if (m <= 0.0) { return vec2<f32>(0.0); }
    return textureSampleLevel(deform_tex, lin_samp, (p + 700.0) / 128.0, 0.0).rg * m;
}

fn cloud_shadow(p: vec2<f32>) -> f32 {
    if (g.sea.y < -0.5) { return 1.0; }
    let n = vnoise(p * 0.006 + vec2<f32>(g.eye.w * 0.012, 0.0)) * 0.65 + vnoise(p * 0.017 + vec2<f32>(g.eye.w * 0.03, 9.0)) * 0.35;
    return 1.0 - 0.45 * smoothstep(0.52, 0.74, n);
}

fn cascade(i: i32, m: mat4x4<f32>, wp: vec3<f32>) -> vec2<f32> {
    let c = m * vec4<f32>(wp, 1.0);
    let edge = max(abs(c.x), abs(c.y));
    if (edge > 0.99) { return vec2<f32>(1.0, 0.0); }
    let uv = vec2<f32>(c.x, -c.y) * 0.5 + 0.5;
    var s = 0.0;
    let t = g.qual.x;
    if (g.qual2.y > 0.5) {
        // Ultra: 16 taps on a Poisson disc (the first four one per quadrant, at the rim), turned per
        // pixel so the banding becomes fine noise (which the supersampling then averages away); the
        // near cascade stays crisp at contact
        var pd = array<vec2<f32>, 16>(
            vec2<f32>(0.975, 0.756), vec2<f32>(-0.814, 0.914), vec2<f32>(-0.815, -0.879), vec2<f32>(0.443, -0.975),
            vec2<f32>(-0.942, -0.399), vec2<f32>(0.946, -0.769), vec2<f32>(-0.094, -0.929), vec2<f32>(0.345, 0.294),
            vec2<f32>(-0.916, 0.458), vec2<f32>(-0.383, 0.277), vec2<f32>(0.537, -0.474), vec2<f32>(-0.265, -0.419),
            vec2<f32>(0.792, 0.191), vec2<f32>(-0.242, 0.997), vec2<f32>(0.200, 0.786), vec2<f32>(0.144, -0.141));
        let a = hash21(wp.xz * 37.0 + wp.y * 11.0) * 6.2832;
        let cs = vec2<f32>(cos(a), sin(a));
        let rad = t * select(1.6, 2.4, i == 0);
        // the first four taps sit far apart around the disc: when they all agree the pixel is
        // well inside the light or the shadow, and the other twelve would only say the same
        // (most of the screen, so this saves most of the filter's cost)
        for (var k = 0; k < 4; k++) {
            let o = vec2<f32>(pd[k].x * cs.x - pd[k].y * cs.y, pd[k].x * cs.y + pd[k].y * cs.x);
            s += textureSampleCompareLevel(shadow_tex, shadow_samp, uv + o * rad, i, c.z);
        }
        if (s < 0.001 || s > 3.999) {
            return vec2<f32>(s * 0.25, 1.0 - smoothstep(0.85, 0.98, edge));
        }
        for (var k = 4; k < 16; k++) {
            let o = vec2<f32>(pd[k].x * cs.x - pd[k].y * cs.y, pd[k].x * cs.y + pd[k].y * cs.x);
            s += textureSampleCompareLevel(shadow_tex, shadow_samp, uv + o * rad, i, c.z);
        }
        return vec2<f32>(s / 16.0, 1.0 - smoothstep(0.85, 0.98, edge));
    }
    if (g.qual.y > 0.5) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                s += textureSampleCompareLevel(shadow_tex, shadow_samp, uv + vec2<f32>(f32(x), f32(y)) * t * 1.2, i, c.z);
            }
        }
        return vec2<f32>(s / 9.0, 1.0 - smoothstep(0.85, 0.98, edge));
    }
    // cheap filter: two hardware-filtered taps
    s = textureSampleCompareLevel(shadow_tex, shadow_samp, uv + vec2<f32>(-0.6, -0.3) * t, i, c.z) + textureSampleCompareLevel(shadow_tex, shadow_samp, uv + vec2<f32>(0.6, 0.3) * t, i, c.z);
    return vec2<f32>(s * 0.5, 1.0 - smoothstep(0.85, 0.98, edge));
}

fn sun_shadow(wp: vec3<f32>, n: vec3<f32>) -> f32 {
    if (g.qual.y < -0.5) { return 1.0; } // shadows off (Potato)
    let a = cascade(0, g.csm0, wp + n * 0.035);
    if (a.y >= 1.0) { return a.x; }
    let b = cascade(1, g.csm1, wp + n * 0.16);
    return mix(mix(1.0, b.x, b.y), a.x, a.y);
}

fn ggx(N: vec3<f32>, V: vec3<f32>, L: vec3<f32>, rough: f32, f0: f32) -> f32 {
    let H = normalize(V + L);
    let nl = max(dot(N, L), 0.0);
    let nv = max(dot(N, V), 1e-3);
    let nh = max(dot(N, H), 0.0);
    let vh = max(dot(V, H), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let D = a2 / (PI * d * d);
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let G = (nl / (nl * (1.0 - k) + k)) * (nv / (nv * (1.0 - k) + k));
    let F = f0 + (1.0 - f0) * pow(1.0 - vh, 5.0);
    return min(D * G * F / (4.0 * nv), 40.0);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash21(i), hash21(i + vec2<f32>(1.0, 0.0)), u.x),
               mix(hash21(i + vec2<f32>(0.0, 1.0)), hash21(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    var a = 0.5;
    var s = 0.0;
    var q = p;
    for (var i = 0; i < 4; i++) {
        s += a * vnoise(q);
        q = q * 2.03 + vec2<f32>(17.1, 9.2);
        a *= 0.5;
    }
    return s;
}
