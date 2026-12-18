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

// Layered Gerstner waves: direction xz (towards the shore, -z), wavelength (m), amplitude (m),
// steepness 0..1. Long swells first; the last ones are the wind chop that lakes get too.
const NW: i32 = 9;
const WAVES = array<vec4<f32>, 9>(
    vec4<f32>(0.12, -1.0, 62.0, 0.42),
    vec4<f32>(-0.38, -1.0, 41.0, 0.27),
    vec4<f32>(0.45, -1.0, 27.0, 0.17),
    vec4<f32>(-0.15, -1.0, 17.0, 0.10),
    vec4<f32>(0.85, -1.0, 11.0, 0.060),
    vec4<f32>(-1.0, -0.55, 7.3, 0.038),
    vec4<f32>(0.6, -0.8, 4.6, 0.024),
    vec4<f32>(-0.9, 0.3, 2.9, 0.015),
    vec4<f32>(1.0, 0.25, 1.9, 0.010),
);
const STEEP = array<f32, 9>(0.55, 0.6, 0.65, 0.7, 0.7, 0.65, 0.6, 0.55, 0.5);

struct Wave {
    disp: vec3<f32>,
    nrm: vec3<f32>,
    // 1 = flat; towards 0 and below where crests pinch and fold over (whitecaps)
    jac: f32,
    // 0..1: how near the top of the swell this point is
    crest: f32,
};

// How much of each wave this water gets: the open sea all of it, lakes and rivers only the short
// wind chop; waves die out in the shallows, and steepen and slow just before.
fn wave_amp(i: i32, open: f32, depth: f32) -> f32 {
    let lam = WAVES[i].z;
    let sheltered = select(0.0, 0.35 * smoothstep(9.0, 2.5, lam), lam < 9.0);
    let shoal = smoothstep(0.0, 2.2, depth) * (1.0 + 0.5 * (1.0 - smoothstep(1.5, 7.0, depth)));
    return mix(sheltered, 1.0, open) * shoal * g.wind.z;
}

fn gerstner(p: vec2<f32>, t: f32, open: f32, depth: f32, far: f32) -> Wave {
    var o: Wave;
    o.disp = vec3<f32>(0.0);
    var dn = vec3<f32>(0.0);
    var js = 0.0;
    var amp_sum = 0.0;
    for (var i = 0; i < NW; i++) {
        let w = WAVES[i];
        // long waves only far off, so the distant sea does not shimmer
        let keep = 1.0 - smoothstep(w.z * 6.0, w.z * 30.0, far);
        let A = w.w * wave_amp(i, open, depth) * keep;
        if (A < 1e-5) { continue; }
        let D = normalize(w.xy);
        let k = 2.0 * PI / w.z;
        // shallow-water dispersion: waves slow down where it is shallow
        let om = sqrt(9.81 * k * tanh(k * max(depth, 0.3)));
        let ph = k * dot(D, p) - om * t + f32(i) * 1.7;
        let Q = STEEP[i] / (k * w.w * f32(NW));
        let s = sin(ph);
        let c = cos(ph);
        o.disp += vec3<f32>(Q * A * D.x * c, A * s, Q * A * D.y * c);
        dn += vec3<f32>(D.x * k * A * c, Q * k * A * s, D.y * k * A * c);
        js += Q * k * A * s;
        amp_sum += A;
    }
    o.nrm = normalize(vec3<f32>(-dn.x, 1.0 - dn.y, -dn.z));
    o.jac = 1.0 - js;
    o.crest = clamp(o.disp.y / max(amp_sum * 0.8, 1e-3) * 0.5 + 0.5, 0.0, 1.0);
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
        let wv = gerstner(p, g.eye.w, w.w, depth, far);
        let fade = 1.0 - smoothstep(250.0, 1500.0, far);
        var y = w.x + wv.disp.y * fade;
        var xz = p + wv.disp.xz * fade;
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
    let front = g.eye.y > in.wpos.y - 0.02;
    if (w.x <= DRY + 1.0) { discard; }
    let p = in.base;
    let t = g.eye.w;
    let open = w.w;
    let toeye = g.eye.xyz - in.wpos;
    let dist = length(toeye);
    let V = toeye / dist;
    let L = g.sun_dir.xyz;
    let depth_bed = w.x - ground_h(p);

    // ---- the surface's slope: swell + chop, the scrolling fine detail, and the car's ripples
    let wv = gerstner(p, t, open, depth_bed, dist);
    var n = wv.nrm;
    let flow = w.yz;
    let speed = length(flow);
    let wind = g.wind.xy;
    var det = vec2<f32>(0.0);
    var lace = 0.0;
    if (g.qual.w > 0.5) {
        let aniso = 1.0 - smoothstep(30.0, 300.0, dist);
        // still water: two detail layers blown along by the wind
        let a = detail(p / 9.0 + wind * t * 0.020);
        let b = detail(p / 3.3 - vec2<f32>(wind.y, -wind.x) * t * 0.031);
        // running water: the detail carried along by the flow (two phases, faded in turn)
        let ph0 = fract(t * 0.35);
        let ph1 = fract(t * 0.35 + 0.5);
        let fa = detail(p / 4.0 - flow * ph0 * 1.4);
        let fb = detail(p / 4.0 - flow * ph1 * 1.4 + vec2<f32>(0.37, 0.71));
        let fw = abs(ph0 * 2.0 - 1.0);
        let fl = mix(fa, fb, fw);
        let running = smoothstep(0.15, 0.8, speed);
        let calm = mix(a.xy * 0.55 + b.xy * 0.35, fl.xy * (0.6 + 0.25 * min(speed, 2.0)), running);
        det = calm * aniso * mix(0.55, 1.0, g.sun_col.w);
        lace = mix(a.w * 0.6 + b.w * 0.4, fl.w, running) * 0.5 + 0.5;
    }
    let rip = ripple_at(p);
    n = normalize(vec3<f32>(n.x - det.x * 0.35 - rip.y, n.y, n.z - det.y * 0.35 - rip.z));
    if (!front) { n = -n; }

    // ---- what is under the surface, from the finished opaque scene
    let px = vec2<i32>(in.clip.xy);
    let uv = in.clip.xy * g.screen.zw;
    let sz = view_z(textureLoad(scene_depth, px, 0));
    let thick = max(sz - in.vz, 0.0) * dist / max(in.vz, 1e-3);
    // refraction: nudge the lookup along the slope, more through deeper water; never pick up
    // something in front of the water
    var ruv = uv + n.xz * 0.045 * clamp(thick * 0.4, 0.0, 1.0) / (1.0 + in.vz * 0.03);
    ruv = clamp(ruv, vec2<f32>(0.001), vec2<f32>(0.999));
    var rz = view_z(textureLoad(scene_depth, vec2<i32>(ruv * g.screen.xy), 0));
    if (rz < in.vz) { ruv = uv; rz = sz; }
    let rthick = max(rz - in.vz, 0.0) * dist / max(in.vz, 1e-3);
    let below = textureSampleLevel(scene_tex, lin_samp, ruv, 0.0).rgb;
    // Beer-Lambert: red goes first, then green; the sea is clear and blue, the lake and river
    // greener and a little silty
    let sigma = mix(vec3<f32>(0.34, 0.085, 0.085), vec3<f32>(0.40, 0.060, 0.038), open) * mix(1.0, 1.6, smoothstep(0.6, 2.0, speed));
    let path = min(rthick, 400.0);
    let tr = exp(-sigma * path);
    let inscatter = water_inscatter(open, 0.0);
    var col = below * tr + inscatter * (1.0 - tr);

    // ---- reflection: traced over the scene where it can, the sky where not; and the sun's glint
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
    let rough = 0.05 + min(dist * 0.00025, 0.12);
    let glint = g.sun_col.rgb * sh * ggx(n, V, L, rough, 0.02) * 1.6;

    // ---- light through the crests: thin water at the top of a swell glows green when the sun is behind it
    let sss_dir = pow(clamp(dot(V, -normalize(L + n * 0.55)), 0.0, 1.0), 4.0);
    let sss = vec3<f32>(0.06, 0.42, 0.34) * g.sun_col.rgb * sss_dir * wv.crest * wv.crest * (0.25 + 0.75 * open) * 0.5;

    col = mix(col, refl, F) + glint + sss * (1.0 - F);

    // ---- foam
    let vdepth = rthick * max(-(-V).y, 0.05);
    let lace2 = smoothstep(0.35, 0.75, lace + vnoise(p * 1.7 + t * 0.2) * 0.3 - 0.15);
    // where the water meets the land, a stone, or the car: a thin wet edge and lapping froth
    let lap = 0.5 + 0.5 * sin(t * 1.3 + depth_bed * 4.0 + vnoise(p * 0.3) * 6.0);
    let shore = (1.0 - smoothstep(0.0, 0.05 + 0.14 * lap * (0.4 + open), vdepth)) * (0.45 + 0.55 * lace2);
    // breakers rolling in over the shallows of the open sea
    let roll = fract(depth_bed * 0.38 - t * 0.11 + vnoise(p * 0.03) * 1.5);
    let breakers = smoothstep(0.80, 0.94, roll) * (1.0 - smoothstep(0.94, 1.0, roll)) * (1.0 - smoothstep(0.5, 3.5, depth_bed)) * smoothstep(0.15, 0.5, depth_bed) * open * (0.4 + 0.6 * lace2);
    // whitecaps where swells pinch, white water where the river runs fast
    let caps = smoothstep(0.78, 0.55, wv.jac) * lace2 * open;
    let rapids = smoothstep(1.7, 3.2, speed) * smoothstep(0.3, 0.7, lace + vnoise(p * 0.8 - flow * t * 0.5) * 0.4);
    // the car's wake
    let wake = clamp(rip.w, 0.0, 1.0) * (0.35 + 0.65 * lace2);
    let foam = clamp(max(max(shore, breakers), max(max(caps, rapids), wake)), 0.0, 1.0) * select(0.4, 1.0, front);
    let foam_c = vec3<f32>(0.9, 0.93, 0.94) * (g.sun_col.rgb * sh * (max(L.y, 0.0) * 0.8 + 0.2) + ambient(vec3<f32>(0.0, 1.0, 0.0)) * 1.2);
    col = mix(col, foam_c, foam * 0.92);

    // seen from below: the bright window of sky straight up, the mirror of the deep elsewhere
    if (!front) {
        let rt = refract(-V, n, 1.33);
        if (dot(rt, rt) < 1e-4) {
            col = water_inscatter(open, -2.0) * 1.4;
        } else {
            col = mix(env(rt) * 0.8, water_inscatter(open, -2.0), 0.3);
        }
    }
    col = fog(col, in.wpos);
    col = underwater_view(col, in.wpos);
    return vec4<f32>(col, 1.0);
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
            a = ring * 0.8 + 0.1;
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
