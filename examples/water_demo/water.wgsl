// ------------------------------------------------------------------ water surface + spray
// Appended to scene.wgsl. Group 1 holds what this pass reads from the finished opaque scene.
@group(1) @binding(1) var scene_tex: texture_2d<f32>;
@group(1) @binding(2) var scene_depth: texture_depth_2d;
@group(1) @binding(3) var<storage, read> parts: array<Particle>;

struct Particle {
    pos: vec3<f32>,
    age: f32,
    vel: vec3<f32>,
    life: f32,
    size: f32,
    kind: f32,
    seed: f32,
    grow: f32,
};

// The FFT ocean (ocean.wgsl): three cascades of these patch sizes (m), each tiling on its own.
const OCEAN_L = array<f32, 3>(233.0, 37.3, 6.93);

// How much of each cascade this water gets. The open sea has all of it; lakes and rivers only
// the short wind chop. Long waves feel the bed first: they bunch up and steepen a little over the
// shallows, then die on the beach.
fn ocean_amp(open: f32, depth: f32) -> vec3<f32> {
    var a = mix(vec3<f32>(0.0, 0.07, 0.42), vec3<f32>(1.0), open);
    let sh0 = smoothstep(0.0, 3.5, depth) * (1.0 + 0.4 * (1.0 - smoothstep(2.0, 10.0, depth)));
    let sh1 = smoothstep(0.0, 1.2, depth);
    let sh2 = smoothstep(0.0, 0.2, depth);
    return a * vec3<f32>(sh0, sh1, sh2) * g.wind.z;
}

// displacement (x, height, z) and foam, filtered for a vertex `spacing` metres from its neighbours
fn ocean_disp_at(p: vec2<f32>, amp: vec3<f32>, spacing: f32) -> vec4<f32> {
    var d = vec4<f32>(0.0);
    for (var c = 0; c < 3; c++) {
        if (amp[c] < 1e-4) { continue; }
        let L = OCEAN_L[c];
        let lod = max(log2(spacing * 256.0 / L), 0.0);
        let s = textureSampleLevel(ocean_disp, aniso_samp, p / L, c, lod);
        d += vec4<f32>(s.xyz * amp[c], s.w * min(amp[c], 1.0));
    }
    return d;
}

struct Sea {
    slope: vec2<f32>,
    // height above the mean level, and how much of it is the long swell
    h: f32,
    foam: f32,
    // below 1 where the surface is squeezed (crests); the folds break
    jac: f32,
};

// The surface's slopes, height and foam at a point, filtered by the hardware for the pixel's
// footprint. Must be called in uniform control flow (it uses implicit derivatives).
fn ocean_fs(p: vec2<f32>, amp: vec3<f32>) -> Sea {
    var o: Sea;
    var sx = 0.0;
    var sz = 0.0;
    var jxx = 1.0;
    var jzz = 1.0;
    var h = 0.0;
    var foam = 0.0;
    let fw = array<f32, 3>(1.0, 0.75, 0.25);
    for (var c = 0; c < 3; c++) {
        let L = OCEAN_L[c];
        let d = textureSample(ocean_deriv, aniso_samp, p / L, c);
        let s = textureSample(ocean_disp, aniso_samp, p / L, c);
        let a = amp[c];
        sx += d.x * a;
        sz += d.y * a;
        jxx += d.z * a;
        jzz += d.w * a;
        h += s.y * a;
        foam += s.w * min(a, 1.0) * min(a, 1.0) * fw[c];
    }
    o.slope = vec2<f32>(sx / max(jxx, 0.2), sz / max(jzz, 0.2));
    o.h = h;
    o.foam = clamp(foam, 0.0, 1.0);
    o.jac = jxx * jzz;
    return o;
}

// the car's ripples: height, slope x, slope z, foam (zero outside the window around the car)
fn ripple_texel(i: vec2<i32>) -> vec4<f32> {
    let n = i32(g.ripple.w);
    let w = ((i % n) + n) % n;
    return textureLoad(ripple_tex, w, 0);
}
fn ripple_bilin(q: vec2<f32>) -> vec4<f32> {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let a = mix(ripple_texel(i), ripple_texel(i + vec2<i32>(1, 0)), f.x);
    let b = mix(ripple_texel(i + vec2<i32>(0, 1)), ripple_texel(i + vec2<i32>(1, 1)), f.x);
    return mix(a, b, f.y);
}
fn ripple_at(p: vec2<f32>) -> vec4<f32> {
    let cs = g.ripple.z;
    let n = g.ripple.w;
    let q = p / cs - 0.5;
    let rel = q - g.ripple_o.xy;
    let edge = min(min(rel.x, rel.y), min(n - 2.0 - rel.x, n - 2.0 - rel.y));
    if (edge < 1.0) { return vec4<f32>(0.0); }
    let fade = smoothstep(1.0, 24.0, edge);
    let c = ripple_bilin(q);
    let hx = ripple_bilin(q + vec2<f32>(1.0, 0.0)).x - ripple_bilin(q - vec2<f32>(1.0, 0.0)).x;
    let hz = ripple_bilin(q + vec2<f32>(0.0, 1.0)).x - ripple_bilin(q - vec2<f32>(0.0, 1.0)).x;
    return vec4<f32>(c.x, hx / (2.0 * cs), hz / (2.0 * cs), c.z) * fade;
}

struct WOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) base: vec2<f32>,
    @location(2) vz: f32,
    @location(3) water: vec4<f32>,
    @location(4) depth: f32,
};

@vertex
fn vs_water(@location(0) off: vec2<f32>) -> WOut {
    let snap = floor(g.eye.xz);
    let p = snap + off;
    var w = water_at(p);
    var o: WOut;
    let far = length(off);
    if (w.x <= DRY + 1.0) {
        // no water here: tuck the vertex far under the land
        o.wpos = vec3<f32>(p.x, -200.0, p.y);
        o.base = p;
        o.water = w;
        o.depth = 0.0;
    } else {
        let depth = w.x - ground_h(p);
        let spacing = 0.35 + 0.052 * far;
        let wv = ocean_disp_at(p, ocean_amp(w.w, depth), spacing);
        let fade = 1.0 - smoothstep(600.0, 3000.0, far);
        var y = w.x + wv.y * fade;
        var xz = p + wv.xz * fade;
        if (far < g.ripple.w * g.ripple.z) {
            y += ripple_at(p).x;
        }
        o.wpos = vec3<f32>(xz.x, y, xz.y);
        o.base = p;
        o.water = w;
        o.depth = depth;
    }
    o.clip = g.view_proj * vec4<f32>(o.wpos, 1.0);
    o.vz = o.clip.w;
    return o;
}

fn view_z(d: f32) -> f32 {
    return NEAR / max(d, 1e-7);
}

fn detail(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(detail_tex, lin_samp, uv, 0.0) * 2.0 - 1.0;
}

// Reflections traced over the depth buffer; .w = how far to trust them (0: use the sky)
fn ssr(P: vec3<f32>, R: vec3<f32>, vz0: f32) -> vec4<f32> {
    let steps = i32(g.qual.x);
    if (steps <= 0 || R.y < 0.0) { return vec4<f32>(0.0); }
    var t = 0.6 + vz0 * 0.01;
    var prev_t = 0.0;
    for (var i = 0; i < steps; i++) {
        let q = P + R * t;
        let c = g.view_proj * vec4<f32>(q, 1.0);
        if (c.w <= NEAR) { break; }
        let uv = vec2<f32>(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5);
        if (uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0) { break; }
        let px = vec2<i32>(uv * g.screen.xy);
        let sz = view_z(textureLoad(scene_depth, px, 0));
        let diff = c.w - sz;
        if (diff > 0.0 && diff < max(t * 0.25, 1.5)) {
            // close in on the crossing
            var lo = prev_t;
            var hi = t;
            var uvh = uv;
            for (var k = 0; k < 5; k++) {
                let m = 0.5 * (lo + hi);
                let qm = P + R * m;
                let cm = g.view_proj * vec4<f32>(qm, 1.0);
                let um = vec2<f32>(cm.x / cm.w * 0.5 + 0.5, 0.5 - cm.y / cm.w * 0.5);
                let szm = view_z(textureLoad(scene_depth, vec2<i32>(clamp(um, vec2<f32>(0.0), vec2<f32>(0.999)) * g.screen.xy), 0));
                if (cm.w > szm) { hi = m; uvh = um; } else { lo = m; }
            }
            let col = textureSampleLevel(scene_tex, lin_samp, uvh, 0.0).rgb;
            let edge = min(min(uvh.x, 1.0 - uvh.x), min(uvh.y, 1.0 - uvh.y));
            let conf = smoothstep(0.0, 0.08, edge) * (1.0 - f32(i) / f32(steps));
            return vec4<f32>(col, conf);
        }
        prev_t = t;
        t = t * 1.28 + 0.3;
    }
    return vec4<f32>(0.0);
}

@fragment
fn fs_water(in: WOut) -> @location(0) vec4<f32> {
    let w = in.water;
    let p = in.base;
    let open = max(w.w, 0.0);
    let depth_bed = w.x - ground_h(p);
    let amp = ocean_amp(open, max(depth_bed, 0.0));
    // filtered samples first (they need every pixel of the quad)
    let sea = ocean_fs(p, amp);
    let lace_a = textureSample(detail_tex, aniso_samp, p / 5.3 + sea.slope * 0.35).w;
    let lace_b = textureSample(detail_tex, aniso_samp, p / 1.9 - sea.slope * 0.2 + vec2<f32>(0.31, 0.77)).w;
    let front = g.eye.y > in.wpos.y - 0.02;
    if (w.x <= DRY + 1.0) { discard; }
    let t = g.eye.w;
    let toeye = g.eye.xyz - in.wpos;
    let dist = length(toeye);
    let V = toeye / dist;
    let L = g.sun_dir.xyz;

    // ---- the surface's slope: the FFT sea, the river's own flowing detail, and the car's ripples
    var slope = sea.slope;
    let flow = w.yz;
    let speed = length(flow);
    let running = smoothstep(0.15, 0.8, speed);
    var flace = 0.5;
    if (g.qual.w > 0.5 && running > 0.0) {
        // running water: the detail is carried along by the flow (two phases, faded in turn)
        let ph0 = fract(t * 0.35);
        let ph1 = fract(t * 0.35 + 0.5);
        let fa = detail(p / 4.0 - flow * ph0 * 1.4);
        let fb = detail(p / 4.0 - flow * ph1 * 1.4 + vec2<f32>(0.37, 0.71));
        let fl = mix(fa, fb, abs(ph0 * 2.0 - 1.0));
        let fade = 1.0 - smoothstep(30.0, 300.0, dist);
        slope += fl.xy * (0.22 + 0.1 * min(speed, 2.0)) * running * fade;
        flace = fl.w * 0.5 + 0.5;
    }
    let rip = ripple_at(p);
    slope += rip.yz;
    var n = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    if (!front) { n = -n; }

    // ---- what is under the surface, from the finished opaque scene
    let px = vec2<i32>(in.clip.xy);
    let uv = in.clip.xy * g.screen.zw;
    let sz = view_z(textureLoad(scene_depth, px, 0));
    let thick = max(sz - in.vz, 0.0) * dist / max(in.vz, 1e-3);
    // refraction: nudge the lookup along the slope, more through deeper water; never pick up
    // something in front of the water
    var ruv = uv + n.xz * 0.05 * clamp(thick * 0.4, 0.0, 1.0) / (1.0 + in.vz * 0.03);
    ruv = clamp(ruv, vec2<f32>(0.001), vec2<f32>(0.999));
    var rz = view_z(textureLoad(scene_depth, vec2<i32>(ruv * g.screen.xy), 0));
    if (rz < in.vz) { ruv = uv; rz = sz; }
    let rthick = max(rz - in.vz, 0.0) * dist / max(in.vz, 1e-3);
    let below = textureSampleLevel(scene_tex, lin_samp, ruv, 0.0).rgb;
    // Beer-Lambert: red goes first, then green; the sea is clear and blue-green, the lake and
    // river greener and a little silty
    let sigma = mix(vec3<f32>(0.34, 0.085, 0.085), vec3<f32>(0.45, 0.065, 0.042), open) * mix(1.0, 1.6, smoothstep(0.6, 2.0, speed));
    let path = min(rthick, 400.0);
    let tr = exp(-sigma * path);
    let inscatter = water_inscatter(open, 0.0);
    var col = below * tr + inscatter * (1.0 - tr);

    // ---- reflection: traced over the scene where it can, the sky where not; and the sun
    let nv = max(dot(n, V), 0.0);
    let F = 0.02 + 0.98 * pow(1.0 - nv, 5.0);
    var R = reflect(-V, n);
    R.y = abs(R.y);
    let sh = shadow_at(in.wpos, vec3<f32>(0.0, 1.0, 0.0));
    var refl = env(R);
    if (front) {
        let s = ssr(in.wpos, R, in.vz);
        refl = mix(refl, s.rgb, s.w);
    }
    // far off, the filtered slopes are smoother than the real sea: widen the highlight to match
    let rough = 0.035 + clamp(dist * 0.00022, 0.0, 0.16);
    let spec = g.sun_col.rgb * sh * ggx(n, V, L, rough, 0.02) * 2.2;

    // ---- light scattered inside the water (the Atlas model): the backs of waves glow
    // blue-green where the sun shines through them, more so on the crests
    let scat_col = mix(vec3<f32>(0.04, 0.16, 0.12), vec3<f32>(0.03, 0.20, 0.22), open);
    let crest = max(sea.h, 0.0);
    let k1 = 2.2 * crest * pow(max(dot(L, -V), 0.0), 4.0) * pow(0.5 - 0.5 * dot(L, n), 3.0);
    let k2 = 0.35 * pow(nv, 2.0);
    let sun_l = g.sun_col.rgb * sh;
    let sss = scat_col * (k1 + k2) * sun_l * (0.2 + 0.8 * open);

    col = mix(col, refl, F) + spec + sss * (1.0 - F);

    // ---- foam
    let vdepth = rthick * max(-(-V).y, 0.05);
    // the lace: bubbles and webs, at two sizes, a little stretched by the waves
    let lace = lace_a * 0.6 + lace_b * 0.4;
    // whitecaps from the simulation: dense where a crest just broke, thinning to lace after
    let sim = sea.foam * open;
    let caps = clamp((sim * 1.25 - (1.0 - lace)) * 2.2, 0.0, 1.0) * smoothstep(0.02, 0.12, sim);
    // waves too tall for the depth break and spill white over the shallows
    let br = sea.h / max(depth_bed, 0.15);
    let surf = smoothstep(0.22, 0.42, br) * smoothstep(0.08, 0.3, depth_bed) * open * smoothstep(0.25, 0.6, lace + 0.2);
    // where the water meets the land, a stone, or the car: a thin wet edge and lapping froth
    let lap = 0.5 + 0.5 * sin(t * 1.3 + depth_bed * 4.0 + lace_a * 3.0);
    let shore = (1.0 - smoothstep(0.0, 0.05 + 0.14 * lap * (0.4 + open), vdepth)) * smoothstep(0.3, 0.65, lace);
    let rapids = smoothstep(1.7, 3.2, speed) * smoothstep(0.3, 0.7, flace + lace_b * 0.4 - 0.1);
    let wake = clamp(rip.w, 0.0, 1.0) * smoothstep(0.2, 0.6, lace + 0.15);
    let foam = clamp(max(max(shore, surf), max(max(caps, rapids), wake)), 0.0, 1.0) * select(0.4, 1.0, front);
    // foam is lit like a rough white surface, with a little light coming through it
    let foam_c = vec3<f32>(0.92, 0.95, 0.96) * (sun_l * (max(dot(n, L), 0.0) * 0.85 + 0.12) + ambient(vec3<f32>(0.0, 1.0, 0.0)) * 1.25);
    col = mix(col, foam_c, foam * 0.94);

    // seen from below: Snell's window, the sky squeezed into a bright circle straight up; outside
    // it the surface is a mirror (total internal reflection) of the dim water underneath
    if (!front) {
        let rt = refract(-V, n, 1.33);
        let mirror = water_inscatter(open, -3.0) * 0.9;
        if (dot(rt, rt) < 1e-4) {
            col = mirror;
        } else {
            let ft = 1.0 - (0.02 + 0.98 * pow(1.0 - abs(dot(rt, -n)), 5.0));
            let sky_t = env(rt) * ft + g.sun_col.rgb * sh * pow(max(dot(rt, L), 0.0), 600.0) * 30.0;
            // the window's rim fades into the mirror
            let rim = smoothstep(0.0, 0.25, -dot(rt, n));
            col = mix(mirror, sky_t, rim) + foam_c * foam * 0.25;
        }
    }
    col = fog(col, in.wpos);
    col = underwater_view(col, in.wpos);
    // the sun's mirror image can exceed what a half-float holds: keep it finite
    return vec4<f32>(min(col, vec3<f32>(200.0)), 1.0);
}

// ------------------------------------------------------------------ spray, mist, bubbles, foam
struct POut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) kind: i32,
    @location(2) fade: f32,
    @location(3) wpos: vec3<f32>,
    @location(4) vz: f32,
    @location(5) seed: f32,
};

@vertex
fn vs_part(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> POut {
    let pt = parts[ii];
    var o: POut;
    let corners = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let cxy = corners[vi];
    o.uv = cxy;
    o.kind = i32(pt.kind + 0.5);
    o.seed = pt.seed;
    if (pt.age >= pt.life || pt.life <= 0.0) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    let a = pt.age / pt.life;
    let size = pt.size * (1.0 + pt.grow * a);
    let toeye = normalize(g.eye.xyz - pt.pos);
    var right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), toeye) + vec3<f32>(1e-5, 0.0, 0.0));
    var up = cross(toeye, right);
    var half = vec2<f32>(size, size);
    if (o.kind <= 1) {
        // drops and sheets stretch along their path (motion blur)
        let v = pt.vel - toeye * dot(pt.vel, toeye);
        let sp = length(v);
        if (sp > 0.2) {
            up = v / sp;
            right = normalize(cross(up, toeye));
            half.y = size + sp * 0.012;
        }
    }
    var wp: vec3<f32>;
    if (o.kind == 4) {
        // foam lies flat on the water
        let r = pt.seed * 6.283;
        let ax = vec3<f32>(cos(r), 0.0, sin(r));
        let az = vec3<f32>(-sin(r), 0.0, cos(r));
        wp = pt.pos + ax * cxy.x * size + az * cxy.y * size;
    } else {
        wp = pt.pos + right * cxy.x * half.x + up * cxy.y * half.y;
    }
    // in, then out
    let fin = smoothstep(0.0, 0.08, a);
    let fout = 1.0 - smoothstep(select(0.55, 0.3, o.kind == 2), 1.0, a);
    o.fade = fin * fout;
    o.wpos = wp;
    o.clip = g.view_proj * vec4<f32>(wp, 1.0);
    o.vz = o.clip.w;
    return o;
}

@fragment
fn fs_part(in: POut) -> @location(0) vec4<f32> {
    let r2 = dot(in.uv, in.uv);
    if (r2 > 1.0) { discard; }
    let sz = view_z(textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0));
    let soft = clamp((sz - in.vz) / select(0.15, 0.8, in.kind == 2), 0.0, 1.0);
    let V = normalize(g.eye.xyz - in.wpos);
    let L = g.sun_dir.xyz;
    let sh = shadow_at(in.wpos, vec3<f32>(0.0, 1.0, 0.0));
    let sun = g.sun_col.rgb * sh;
    // forward scattering: spray lit from behind glows (Henyey-Greenstein, g = 0.6)
    let mu = dot(-V, L);
    let hg = (1.0 - 0.36) / pow(1.0 + 0.36 - 1.2 * mu, 1.5) / (4.0 * PI);
    let amb = ambient(vec3<f32>(0.0, 1.0, 0.0));
    var c = vec3<f32>(0.0);
    var a = 0.0;
    switch in.kind {
        case 0: {
            // a drop: a bright rim and a glint, mostly see-through
            let core = 1.0 - r2;
            c = (amb * 1.0 + sun * (0.15 + hg * 1.5)) + vec3<f32>(1.0) * sun * pow(max(1.0 - r2 * 2.5, 0.0), 4.0) * 0.4;
            a = core * core * 0.3;
        }
        case 1: {
            // a sheet or clump torn off a splash: white water, thick in the middle
            let n = vnoise(in.uv * 3.0 + in.seed * 37.0);
            c = vec3<f32>(0.85, 0.9, 0.92) * (amb * 1.1 + sun * (0.35 + hg * 2.0));
            a = (1.0 - smoothstep(0.0, 1.0, r2)) * (0.7 + 0.3 * n) * 0.4;
        }
        case 2: {
            // mist: soft, lit through
            let n = vnoise(in.uv * 2.0 + in.seed * 91.0);
            c = vec3<f32>(0.92, 0.95, 0.97) * (amb * 0.9 + sun * (0.2 + hg * 5.0));
            a = exp(-r2 * 3.0) * (0.6 + 0.4 * n) * 0.07;
        }
        case 3: {
            // a bubble: a thin silver ring
            let ring = smoothstep(0.55, 0.85, r2) * (1.0 - smoothstep(0.85, 1.0, r2));
            c = (amb + sun * 0.5) * 1.4;
            a = ring * 0.45 + 0.04;
        }
        default: {
            // foam: a lacy patch on the surface
            let n = vnoise(in.uv * 3.5 + in.seed * 53.0) * 0.6 + vnoise(in.uv * 9.0 + in.seed * 17.0) * 0.4;
            c = vec3<f32>(0.9, 0.93, 0.94) * (amb * 1.2 + sun * max(L.y, 0.0) * 0.8);
            a = smoothstep(0.5, 0.75, n) * (1.0 - smoothstep(0.3, 1.0, r2)) * 0.55;
        }
    }
    a *= in.fade * soft;
    c = fog(c, in.wpos);
    c = underwater_view(c, in.wpos);
    return vec4<f32>(c * a, a);
}
