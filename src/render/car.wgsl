// ---------------------------------------------------------------- meshes: car, wheels, props
// Material id in col.w: 0 livery paint (col.rgb = reference position), 1 glass, 2 headlamp, 3 tail lamp,
// 4 tyre, 5 bare metal, 6 black trim, 7 props, 8 plain paint, 9 cabin, 10 caliper, 11 lettering,
// 20 dashboard screen, 21 leather.
// Body instance tint: rgb = paint colour, w = lamps: brake(0..15) + 16 * reverse + 32 * night(0..15).
struct MIn {
    @location(0) pos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) col: vec4<f32>,
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
    @location(7) tint: vec4<f32>,
};
struct MOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) col: vec4<f32>,
    @location(3) @interpolate(flat) tint: vec4<f32>,
    @location(4) onrm: vec3<f32>,
    @location(5) opos: vec3<f32>,
};

@vertex
fn vs_mesh(i: MIn) -> MOut {
    var m = mat4x4<f32>(i.m0, i.m1, i.m2, i.m3);
    if (i.col.w > 9.5 && i.col.w < 10.5) {
        // calipers ride on the wheel matrix but must not spin
        let bz = normalize(cross(i.m0.xyz, vec3<f32>(0.0, 1.0, 0.0)));
        m = mat4x4<f32>(i.m0, vec4<f32>(cross(bz, i.m0.xyz), 0.0), vec4<f32>(bz, 0.0), i.m3);
    }
    var wp = m * vec4<f32>(i.pos, 1.0);
    // crash damage: the shell is pushed in, most around the worst hit (not on other cars: tint.w < 0)
    let mid = i32(i.col.w + 0.5);
    let dmg = g.shadow_b.x;
    if (dmg > 0.0 && i.tint.w > -0.5 && (mid == 0 || mid == 1 || mid == 2 || mid == 3 || mid == 6)) {
        let hit = vec2<f32>(sin(g.shadow_b.y), -cos(g.shadow_b.y));
        let dir = normalize(i.pos.xz + vec2<f32>(1e-4, 0.0));
        let near = smoothstep(0.05, 0.85, dot(dir, hit));
        let crumple = vnoise(i.pos.xz * 3.3 + i.pos.y * 2.1) * 0.65 + vnoise(i.pos.xz * 9.0 - i.pos.y * 4.0) * 0.35;
        let dent = dmg * (0.2 + 0.8 * near) * crumple * 0.05;
        // pushed in towards the middle of the car: one smooth direction, so thin parts bend, not tear
        let inward = -vec3<f32>(dir.x, 0.0, dir.y);
        wp = m * vec4<f32>(i.pos + inward * dent, 1.0);
    }
    // a loaded tyre flattens against the ground and its sidewall bulges out (tint.w = squash in metres)
    if (i.col.w > 3.5 && i.col.w < 4.5 && i.tint.w > 0.0) {
        let low = m[3].y - g.shadow_c.z + i.tint.w;
        if (wp.y < low) { wp.y = low; }
        let near = smoothstep(0.10, 0.0, wp.y - low);
        wp += vec4<f32>(i.m0.xyz * sign(i.pos.x) * near * i.tint.w * 0.55, 0.0);
    }
    // the sea, lakes and rivers heave with the FFT ocean
    if (g.water.x > 0.5 && (mid == 15 || mid == 11)) {
        let open = select(0.0, 1.0 - i.col.g, mid == 15);
        let amp = ocean_amp(open, max(i.col.r, 0.0));
        let dist = length(g.eye.xyz - wp.xyz);
        let sp = mix(4.0, 16.0, smoothstep(300.0, 700.0, dist));
        let fade = 1.0 - smoothstep(900.0, 4000.0, dist);
        var dd = vec3<f32>(0.0);
        for (var c = 0; c < 3; c++) {
            let a = amp[c];
            if (a < 1e-4) { continue; }
            let Lc = OCEAN_L[c];
            let lod = max(log2(sp * 256.0 / Lc), 0.0);
            dd += textureSampleLevel(ocean_disp, ocean_samp, wp.xz / Lc, c, lod).xyz * a;
        }
        wp += vec4<f32>(dd * fade, 0.0);
    }
    let s2 = vec3<f32>(dot(m[0].xyz, m[0].xyz), dot(m[1].xyz, m[1].xyz), dot(m[2].xyz, m[2].xyz));
    let m3 = mat3x3<f32>(m[0].xyz, m[1].xyz, m[2].xyz);
    var o: MOut;
    o.wpos = wp.xyz;
    o.nrm = normalize(m3 * (i.nrm / s2));
    o.col = i.col;
    o.tint = i.tint;
    o.onrm = i.nrm;
    o.opos = i.pos;
    o.clip = g.view_proj * wp;
    return o;
}

// ---- little distance-field font: strokes in a 1 x 1 box per glyph
fn seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let d = b - a;
    return length(p - a - d * clamp(dot(p - a, d) / dot(d, d), 0.0, 1.0));
}
fn poly6(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, d: vec2<f32>) -> f32 {
    return min(seg(p, a, b), min(seg(p, b, c), seg(p, c, d)));
}
// 0 A, 1 P, 2 E, 3 X, 4 '0', 5 '7'
fn glyph(id: i32, p: vec2<f32>) -> f32 {
    let v = vec2<f32>(p.x, p.y);
    switch id {
        case 0: { return min(poly6(v, vec2<f32>(0.0, 0.0), vec2<f32>(0.5, 1.0), vec2<f32>(0.5, 1.0), vec2<f32>(1.0, 0.0)), seg(v, vec2<f32>(0.2, 0.32), vec2<f32>(0.8, 0.32))); }
        case 1: { return min(poly6(v, vec2<f32>(0.1, 0.0), vec2<f32>(0.1, 1.0), vec2<f32>(0.75, 1.0), vec2<f32>(0.95, 0.85)), poly6(v, vec2<f32>(0.95, 0.85), vec2<f32>(0.95, 0.58), vec2<f32>(0.75, 0.43), vec2<f32>(0.1, 0.43))); }
        case 2: { return min(poly6(v, vec2<f32>(0.9, 0.0), vec2<f32>(0.1, 0.0), vec2<f32>(0.1, 1.0), vec2<f32>(0.9, 1.0)), seg(v, vec2<f32>(0.1, 0.5), vec2<f32>(0.75, 0.5))); }
        case 3: { return min(seg(v, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0)), seg(v, vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0))); }
        case 4: { return min(min(poly6(v, vec2<f32>(0.2, 0.0), vec2<f32>(0.8, 0.0), vec2<f32>(1.0, 0.15), vec2<f32>(1.0, 0.85)), poly6(v, vec2<f32>(1.0, 0.85), vec2<f32>(0.8, 1.0), vec2<f32>(0.2, 1.0), vec2<f32>(0.0, 0.85))), poly6(v, vec2<f32>(0.0, 0.85), vec2<f32>(0.0, 0.15), vec2<f32>(0.0, 0.15), vec2<f32>(0.2, 0.0))); }
        default: { return poly6(v, vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.95, 0.85), vec2<f32>(0.35, 0.0)); }
    }
}
/// Signed distance to "APEX"; p spans 0..1 x 0..1 over the word, in glyph heights.
fn word_apex(p: vec2<f32>) -> f32 {
    let x = p.x * 4.0;
    let i = clamp(i32(floor(x)), 0, 3);
    let q = vec2<f32>((x - f32(i) - 0.16) / 0.68, (p.y - 0.12) / 0.76);
    return glyph(i, vec2<f32>(q.x - (q.y - 0.5) * 0.12, q.y));
}
/// Distance to a big slanted "07", p in metres from its centre, h = height in metres.
fn num07(p: vec2<f32>, h: f32) -> f32 {
    let q = vec2<f32>(p.x - p.y * 0.16, p.y) / h + vec2<f32>(0.0, 0.5);
    let w = 0.54;
    let a = (q - vec2<f32>(-0.66, 0.0)) / vec2<f32>(w, 1.0);
    let b = (q - vec2<f32>(0.12, 0.0)) / vec2<f32>(w, 1.0);
    // glyph strokes are measured in a box w wide, so undo the squash for even strokes
    return min(glyph_w(4, a, w), glyph_w(5, b, w)) * h;
}
fn glyph_w(id: i32, p: vec2<f32>, w: f32) -> f32 {
    let s = vec2<f32>(w, 1.0);
    let v = p * s;
    if (id == 4) {
        let d = abs(v - vec2<f32>(w * 0.5, 0.5)) - vec2<f32>(w * 0.5, 0.5);
        // chamfered box outline
        let c = (d.x + d.y + 0.16) * 0.7071;
        return abs(max(max(d.x, d.y), c));
    }
    return min(seg(v, vec2<f32>(0.0, 1.0), vec2<f32>(w, 1.0)), seg(v, vec2<f32>(w, 1.0), vec2<f32>(w * 0.38, 0.0)));
}

/// 1 inside (d < 0), 0 outside, antialiased over pixel size px.
fn cov(d: f32, px: f32) -> f32 { return clamp(0.5 - d / max(px, 1e-5), 0.0, 1.0); }

/// Deepen a paint colour so it survives a sun of 5 and the tone curve without going pastel.
fn rich(c: vec3<f32>) -> vec3<f32> {
    let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    return max(mix(vec3<f32>(l), c, 1.18), vec3<f32>(0.0)) * 0.45;
}

struct Skin { base: vec3<f32>, dirt: f32, seam: f32 };

/// Gravel dust and caked mud on the hatch's shell (reference position).
fn grime(rp: vec3<f32>) -> f32 {
    // gravel dust: low down, behind each wheel, all over the tail
    let q = vec2<f32>(rp.z * 1.0 + rp.x * 0.83, rp.y + rp.x * 0.21);
    let grain = vnoise(q * vec2<f32>(6.0, 9.0)) * 0.35 + vnoise(q * 24.0) * 0.35 + vnoise(q * 75.0) * 0.30;
    let plume = max(exp(-pow((rp.z - 0.62) * 2.2, 2.0)), exp(-pow((rp.z - 3.15) * 2.0, 2.0)));
    let amount = smoothstep(0.78, 0.18, rp.y) * (0.55 + 0.40 * plume);
    var dirt = smoothstep(0.50, 0.80, amount + (grain - 0.5) * 0.9) * 0.96 + smoothstep(0.70, 0.05, rp.y) * 0.12;
    // caked mud: climbs up from the sills and out of the wheel arches as more builds up, in splats
    let mud = g.car_color.w;
    if (mud > 0.001) {
        let splat = vnoise(q * vec2<f32>(3.1, 4.3) + 7.0) * 0.55 + vnoise(q * 11.0 + 3.0) * 0.30 + vnoise(q * 37.0) * 0.15;
        let reach = mix(0.15, 1.15, mud) + 0.35 * plume * mud;
        let m = smoothstep(reach, reach - 0.45, rp.y + (splat - 0.5) * 0.7);
        dirt = max(dirt, m * min(mud * 3.0, 1.0));
    }
    return clamp(dirt, 0.0, 0.96);
}

/// The truck's paint: two-tone with a dark lower body, a side stripe, bonnet stripes, door numbers.
fn livery_truck(rp: vec3<f32>, n: vec3<f32>, px: f32, paint: vec3<f32>) -> Skin {
    let white = vec3<f32>(0.60, 0.60, 0.58);
    let hot = vec3<f32>(0.80, 0.16, 0.012);
    let deep = paint * 0.22;
    let ax = abs(rp.x);
    var c = paint;
    // dark lower body, a white stripe with a hot pin line along the waist
    c = mix(c, deep, cov(rp.y - 1.075, px));
    let s = rp.y - 1.17 + 0.012 * rp.z;
    c = mix(c, white, cov(abs(s) - 0.032, px) * step(0.5, abs(n.x)));
    c = mix(c, hot, cov(abs(s + 0.05) - 0.009, px) * step(0.5, abs(n.x)));
    // twin stripes over bonnet and roof
    if (n.y > 0.6) {
        c = mix(c, white, cov(abs(ax - 0.17) - 0.07, px));
        c = mix(c, hot, cov(abs(ax - 0.17) - 0.014, px));
    }
    // numbers on the rear doors
    if (abs(n.x) > 0.5 && rp.y > 1.0 && rp.y < 1.32) {
        let u = (rp.z - 2.05) * -sign(rp.x);
        let d = num07(vec2<f32>(u, rp.y - 1.16), 0.20);
        c = mix(c, deep, cov(d - 0.04, px));
        c = mix(c, white, cov(d - 0.026, px));
    }
    // panel gaps: door shuts, bonnet edges
    var gap = 10.0;
    if (abs(n.x) > 0.35 && rp.y > 0.98 && rp.y < 1.37) {
        gap = min(abs(rp.z - 1.0), min(abs(rp.z - 1.80), abs(rp.z - 2.55)));
    }
    if (n.y > 0.6 && rp.z < 0.95) { gap = abs(ax - 0.80); }
    let seam = cov(gap - 0.0045, px) * clamp(0.02 / px, 0.0, 1.0);
    var o: Skin;
    o.base = c;
    // the hatch's dirt map, squeezed to the truck's taller body and longer wheelbase
    o.dirt = grime(vec3<f32>(rp.x * 0.9, (rp.y - 0.45) * 0.95, rp.z * 0.79));
    o.seam = seam;
    return o;
}

/// Distance to a radiation trefoil of radius `r` centred on the origin (negative inside the ink):
/// a dot in the middle and three blades 60 degrees wide.
fn trefoil(p: vec2<f32>, r: f32) -> f32 {
    let d = length(p);
    let dot_ = d - 0.18 * r;
    let a = atan2(p.y, p.x) + 1.5707963;
    let sector = abs(fract(a / 2.0943951 + 0.5) - 0.5) * 2.0943951; // 0 at a blade's middle
    let blade = max(max(0.30 * r - d, d - r), (sector - 0.5235988) * d);
    return min(dot_, blade);
}

/// The Doomsday: matt army drab, a black-and-yellow hazard band along the waist, radiation
/// roundels on the doors and the bonnet, stencilled stripes.
fn livery_nuke(rp: vec3<f32>, n: vec3<f32>, px: f32, paint: vec3<f32>) -> Skin {
    let yellow = vec3<f32>(0.62, 0.42, 0.006);
    let ink = vec3<f32>(0.010, 0.010, 0.010);
    let deep = paint * 0.45;
    let ax = abs(rp.x);
    var c = paint;
    c = mix(c, deep, cov(rp.y - 1.075, px));
    // hazard band: diagonal black and yellow stripes along the sides
    if (abs(n.x) > 0.5) {
        let s = rp.y - 1.17;
        let inband = cov(abs(s) - 0.045, px) * step(rp.z, 2.62);
        let stripe = step(0.5, fract((rp.z * sign(rp.x) + rp.y) * 3.2));
        c = mix(c, mix(yellow, ink, stripe), inband);
        // roundels on the sides of the bed, beside the payload
        let q = vec2<f32>((rp.z - 3.55) * -sign(rp.x), rp.y - 1.14);
        c = mix(c, ink, cov(length(q) - 0.152, px));
        c = mix(c, yellow, cov(length(q) - 0.14, px));
        c = mix(c, ink, cov(trefoil(q, 0.118), px));
    }
    // the bonnet: a big roundel, and stencil stripes either side
    if (n.y > 0.6 && rp.z < 0.95) {
        let q = vec2<f32>(rp.x, -(rp.z + 0.12));
        c = mix(c, yellow, cov(length(q) - 0.30, px));
        c = mix(c, ink, cov(trefoil(q, 0.26), px));
        c = mix(c, vec3<f32>(0.45, 0.45, 0.40), cov(abs(ax - 0.58) - 0.03, px) * step(-0.95, -rp.z) * step(0.0, rp.z + 1.0));
    }
    var gap = 10.0;
    if (abs(n.x) > 0.35 && rp.y > 0.98 && rp.y < 1.37) {
        gap = min(abs(rp.z - 1.0), min(abs(rp.z - 1.80), abs(rp.z - 2.55)));
    }
    if (n.y > 0.6 && rp.z < 0.95) { gap = min(gap, abs(ax - 0.80)); }
    var o: Skin;
    o.base = c;
    o.dirt = grime(vec3<f32>(rp.x * 0.9, (rp.y - 0.45) * 0.95, rp.z * 0.79)) * 1.2;
    o.seam = cov(gap - 0.0045, px) * clamp(0.02 / px, 0.0, 1.0);
    return o;
}

/// The supercar's paint: twin pin stripes nose to tail over the top, dark sills, door shuts.
fn livery_super(rp: vec3<f32>, n: vec3<f32>, px: f32, paint: vec3<f32>) -> Skin {
    let deep = paint * 0.18;
    let ax = abs(rp.x);
    var c = paint;
    if (n.y > 0.45) {
        c = mix(c, deep, cov(abs(ax - 0.13) - 0.035, px));
        c = mix(c, vec3<f32>(0.60, 0.60, 0.58), cov(abs(ax - 0.13) - 0.008, px));
    }
    // dark sill line along the bottom of the doors
    c = mix(c, deep, cov(rp.y - 0.26, px) * step(0.5, abs(n.x)));
    // panel gaps: door shuts and the front bonnet edge
    var gap = 10.0;
    if (abs(n.x) > 0.35 && rp.y > 0.2 && rp.y < 0.80) {
        gap = min(abs(rp.z - 0.66 - 0.25 * (rp.y - 0.2)), abs(rp.z - 1.62));
        let plaque_p = vec2<f32>((rp.z - 1.10) / 0.42 + 0.5, (rp.y - 0.49) / 0.20 + 0.5);
        let plaque_edge = max(abs(plaque_p.x - 0.5) - 0.49, abs(plaque_p.y - 0.5) - 0.43);
        let plaque = cov(plaque_edge, px);
        c = mix(c, vec3<f32>(0.012, 0.018, 0.024), plaque);
        let lettering = cov(word_apex(plaque_p), px * 0.8) * plaque;
        c = mix(c, vec3<f32>(0.36, 0.84, 0.98), lettering);
        let pin = cov(abs(plaque_p.y - 0.08) - 0.014, px) * plaque;
        c = mix(c, vec3<f32>(0.10, 0.53, 0.78), pin);
    }
    if (n.y > 0.6 && rp.z < 0.55) { gap = abs(ax - 0.70); }
    let seam = cov(gap - 0.0045, px) * clamp(0.02 / px, 0.0, 1.0);
    var o: Skin;
    o.base = c;
    // the hatch's dirt map, stretched to the longer, lower body
    o.dirt = grime(vec3<f32>(rp.x * 0.93, rp.y * 1.2, rp.z * 0.9));
    o.seam = seam;
    return o;
}

/// The minivan's paint: one plain coat. Its panel gaps are real geometry in the model, so no painted
/// shut lines. rp = (x, height, metres behind the nose).
fn livery_van(rp: vec3<f32>, n: vec3<f32>, px: f32, paint: vec3<f32>) -> Skin {
    var o: Skin;
    o.base = paint;
    o.dirt = grime(vec3<f32>(rp.x * 0.9, rp.y * 2.0 - 0.42, rp.z * 0.72)) * 0.5;
    o.seam = 0.0;
    return o;
}

/// Colour of the painted shell. rp0: reference position (+100 z: street car, +200 z: truck),
/// n: body-space normal, px: metres per pixel.
fn livery(rp0: vec3<f32>, n: vec3<f32>, px: f32, paint: vec3<f32>) -> Skin {
    let kind = floor((rp0.z + 50.0) / 100.0);
    let rp = rp0 - vec3<f32>(0.0, 0.0, kind * 100.0);
    if (kind > 4.5) {
        return livery_van(rp, n, px, paint);
    }
    if (kind > 3.5) {
        return livery_nuke(rp, n, px, paint);
    }
    if (kind > 2.5) {
        return livery_super(rp, n, px, paint);
    }
    if (kind > 1.5) {
        return livery_truck(rp, n, px, paint);
    }
    let street = kind > 0.5;
    let white = vec3<f32>(0.60, 0.60, 0.58);
    let hot = vec3<f32>(0.80, 0.16, 0.012);
    let deep = paint * 0.25;
    let ax = abs(rp.x);
    let top = n.y > 0.55 && rp.y > 0.70;
    var c = paint;

    // bands that lean back through the whole body, so they meet across every edge
    let s = rp.z + 0.85 * (rp.y - 0.2);
    let ahead = rp.z < 2.9 && !street;
    if (ahead) {
        c = mix(c, deep, cov(max(s - 2.30, 1.78 - s), px));
        c = mix(c, white, cov(max(s - 2.66, 2.24 - s), px));
        c = mix(c, hot, cov(max(s - 2.80, 2.69 - s), px));
    }
    if (rp.z > 2.7 && rp.y > 1.2 && ax > 0.70 && !street) {
        // wing end plates
        c = mix(c, white, cov(max(s - 4.12, 3.96 - s), px));
        c = mix(c, hot, cov(max(s - 4.24, 4.14 - s), px));
    }
    // lower edge: dark sill sweep rising to the front wheel
    let sweep = rp.y - (0.30 + 0.05 * rp.z);
    if (!top && !street) { c = mix(c, deep, cov(max(sweep, rp.y - 0.46), px) * step(-0.3, rp.z) * step(rp.z, 2.2)); }

    // bonnet and nose: a white blade that narrows towards the screen
    if (rp.z < 0.55 && rp.y < 1.02 && !street) {
        let half = 0.06 + 0.20 * clamp((0.40 - rp.z) / 1.15, 0.0, 1.0);
        let e = ax - half;
        c = mix(c, white, cov(e, px));
        c = mix(c, hot, cov(abs(e - 0.045) - 0.022, px));
    }
    // tailgate chevron
    if (n.z > 0.4 && rp.z > 2.95 && rp.y > 0.632 && rp.y < 0.86 && !street) {
        let t = rp.y + 0.50 * ax;
        c = mix(c, white, cov(max(t - 1.035, 0.965 - t), px));
        c = mix(c, hot, cov(max(t - 0.950, 0.915 - t), px));
    }
    // numbers: doors, roof
    if (abs(n.x) > 0.5 && rp.y < 0.98 && !street) {
        let u = (rp.z - 1.06) * -sign(rp.x);
        let d = num07(vec2<f32>(u, rp.y - 0.655), 0.30);
        c = mix(c, deep, cov(d - 0.052, px));
        c = mix(c, white, cov(d - 0.034, px));
    }
    if (top && rp.y > 1.3 && rp.z > 1.85 && !street) {
        let d = num07(vec2<f32>(rp.x, 2.31 - rp.z), 0.44);
        c = mix(c, white, cov(d - 0.046, px));
    }

    // panel gaps
    var gap = 10.0;
    if (abs(n.x) > 0.35 && rp.y < 1.0 && rp.y > 0.2) {
        let q = vec2<f32>(rp.z, rp.y);
        gap = poly6(q, vec2<f32>(0.62, 1.0), vec2<f32>(0.57, 0.50), vec2<f32>(0.66, 0.26), vec2<f32>(1.62, 0.26));
        gap = min(gap, poly6(q, vec2<f32>(1.64, 1.0), vec2<f32>(1.62, 0.26), vec2<f32>(1.96, 0.26), vec2<f32>(2.06, 0.46)));
        gap = min(gap, poly6(q, vec2<f32>(2.18, 0.72), vec2<f32>(2.36, 0.90), vec2<f32>(2.42, 1.02), vec2<f32>(2.42, 1.02)));
        // fuel flap
        gap = min(gap, abs(max(abs(q.x - 2.62), abs(q.y - 0.935)) - 0.045) + select(0.0, 1.0, rp.x < 0.0));
    }
    if (top && rp.y < 1.0 && rp.z < 0.6) { gap = abs(ax - (0.60 + 0.055 * rp.z)); }
    if (n.z > 0.4 && rp.z > 2.95 && rp.y > 0.3) {
        gap = min(abs(ax - 0.655 + (rp.y - 0.64) * 0.12) + select(0.0, 1.0, rp.y < 0.63), abs(rp.y - 0.625));
    }
    let seam = cov(gap - 0.0045, px) * clamp(0.02 / px, 0.0, 1.0);

    var o: Skin;
    o.base = c;
    o.dirt = grime(rp);
    o.seam = seam;
    return o;
}

fn lamps(w: f32) -> vec3<f32> {
    let k = u32(w + 0.5);
    return vec3<f32>(f32(k & 15u) / 15.0, f32((k >> 4u) & 1u), f32(k >> 5u) / 15.0);
}

/// Lacquer over colour: saturated diffuse, sharp sky reflection, tight sun glint.
fn clearcoat(base: vec3<f32>, dirt: f32, N: vec3<f32>, V: vec3<f32>, sun: vec3<f32>, amb: vec3<f32>, ao: f32) -> vec3<f32> {
    let L = g.sun_dir.xyz;
    let nl = max(dot(N, L), 0.0);
    let nv = max(dot(N, V), 0.0);
    // fresh mud is darker than dust and still has a damp sheen; water darkens the dirt and glazes
    // everything over
    let mud = clamp(g.car_color.w * 1.5, 0.0, 1.0);
    let wet = g.lamp_d.w;
    let gloss = mix(1.0 - dirt * (1.0 - 0.35 * mud), 1.0 - 0.25 * dirt, wet);
    let fres = (0.035 + 0.03 * wet + 0.80 * pow(1.0 - nv, 5.0)) * gloss * gloss;
    let grit = mix(vec3<f32>(0.112, 0.087, 0.044), vec3<f32>(0.062, 0.043, 0.024), mud) * (1.0 - 0.45 * wet);
    let albedo = mix(base * (1.0 - 0.10 * wet), grit, dirt);
    let spec = ggx(N, V, L, 0.10, 0.04) * 0.55 * gloss + ggx(N, V, L, 0.38, 0.04) * 0.20 * gloss * gloss;
    return albedo * (sun * nl + amb) * (1.0 - fres) + env(reflect(-V, N)) * fres * mix(0.4, 1.0, ao) + min(sun * spec, vec3<f32>(9.0));
}

/// How much of a cracked window's surface is crack here (0..1). p, n: point and normal (body space),
/// o: where the blow landed, amount: 0 whole .. 1 badly cracked .. 1.6 crazed all over, px: metres per pixel.
/// A star of wandering radial cracks from a crushed spot, joined by broken rings, reaching further as
/// the glass takes more; past 1 a fine web spreads over the whole pane.
fn crack_lines(p: vec3<f32>, n: vec3<f32>, o: vec3<f32>, amount: f32, px: f32) -> f32 {
    if (amount <= 0.001) { return 0.0; }
    let t = normalize(cross(n, vec3<f32>(0.0, 1.0, 0.0)) + vec3<f32>(0.0, 0.0, 1e-4));
    let b = cross(n, t);
    let q = vec2<f32>(dot(p - o, t), dot(p - o, b));
    let r = length(q);
    let ang = atan2(q.y, q.x);
    let reach = 0.10 + 0.75 * min(amount, 1.2);
    let w = max(px * 0.75, 0.0005);
    let NS = 13.0;
    let sec = floor((ang / 6.2831853 + 0.5) * NS);
    var line = 0.0;
    for (var k = -1; k <= 1; k++) {
        let si = (sec + f32(k) + NS) % NS;
        let h = hash21(vec2<f32>(si, 3.7));
        let h2 = hash21(vec2<f32>(si, 9.1));
        // the ray kinks and wanders as it runs out
        let ra = ((si + 0.15 + 0.7 * h) / NS - 0.5) * 6.2831853 + 0.035 * sin(r * 9.0 + h * 40.0) + 0.015 * sin(r * 33.0 + h2 * 13.0);
        let len = reach * (0.35 + 0.65 * h2);
        let da = ang - ra;
        let d = select(r * abs(sin(da)), r, cos(da) < 0.0);
        let fade = 1.0 - smoothstep(len * 0.7, len, r);
        line = max(line, (1.0 - smoothstep(w * 0.5, w * 1.6, d)) * fade);
        // a fork part-way along some rays
        if (h > 0.45) {
            let fa = ra + (h2 - 0.5) * 0.9;
            let r0 = len * 0.35 * (0.6 + h);
            let fq = q - vec2<f32>(cos(ra), sin(ra)) * r0;
            let fd = abs(-sin(fa) * fq.x + cos(fa) * fq.y);
            let along = dot(fq, vec2<f32>(cos(fa), sin(fa)));
            line = max(line, (1.0 - smoothstep(w * 0.4, w * 1.4, fd)) * step(0.0, along) * (1.0 - smoothstep(len * 0.25, len * 0.45, along)));
        }
    }
    // broken rings between the rays, closer together near the centre
    for (var k = 0; k < 5; k++) {
        let rr = 0.022 * pow(1.85, f32(k)) * (1.0 + 0.25 * (hash21(vec2<f32>(sec, f32(k) + 0.5)) - 0.5));
        let there = step(hash21(vec2<f32>(sec * 1.3, f32(k) * 7.0)), 0.35 + 0.4 * min(amount, 1.0));
        let wob = rr * (1.0 + 0.10 * sin(ang * 9.0 + f32(k) * 2.0));
        let d = abs(r - wob);
        line = max(line, (1.0 - smoothstep(w * 0.4, w * 1.5, d)) * there * step(rr, reach * 0.75));
    }
    // the crushed spot where it was struck
    line = max(line, (1.0 - smoothstep(0.012, 0.03 + 0.04 * min(amount, 1.0), r)) * 0.9);
    // crazed all over
    if (amount > 1.0) {
        let c = (p.xy + p.zx * 0.7) * 26.0;
        let web = min(abs(vnoise(c) - 0.5), abs(vnoise(c * 1.9 + 11.0) - 0.5));
        line = max(line, (1.0 - smoothstep(0.0, 0.03 + px * 20.0, web)) * smoothstep(1.0, 1.5, amount) * 0.8);
    }
    return clamp(line, 0.0, 1.0);
}

/// Planar mapping for water drops: the axis the panel faces most decides the plane.
fn drop_uv(p: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    let a = abs(n);
    if (a.y > a.x && a.y > a.z) { return p.xz; }
    if (a.x > a.z) { return p.zy; }
    return p.xy;
}

/// Water drops on a panel: xy = slope of the drop's surface in drop_uv space, z = 1 on a drop.
/// More drops the wetter it is; on upright panels they are stretched and some run down.
fn droplets(uv: vec2<f32>, upright: f32, wet: f32, t: f32) -> vec3<f32> {
    var o = vec3<f32>(0.0);
    for (var layer = 0; layer < 2; layer++) {
        let sc = select(17.0, 29.0, layer == 1);
        var q = uv * sc;
        q.y *= mix(1.0, 0.55, upright);
        let cell = floor(q);
        let h = hash21(cell + f32(layer) * 17.0);
        if (h > wet * 0.34) { continue; }
        let h2 = hash21(cell * 1.7 + vec2<f32>(3.1, 8.3));
        let run = upright * step(0.72, h2) * fract(t * 0.3 * (0.5 + h) + h * 7.0);
        let c = vec2<f32>(0.25 + 0.5 * h2, mix(0.25 + 0.5 * fract(h * 13.1), 0.12, run));
        let r = 0.09 + 0.10 * fract(h * 71.0);
        var d = (fract(q) - c) / r;
        d.y *= mix(1.0, 0.38, run);
        let l2 = dot(d, d);
        if (l2 < 1.0) {
            o = vec3<f32>(o.xy + d / max(sqrt(1.0 - l2), 0.2) * 0.24, 1.0);
        }
    }
    return o;
}

/// The player's decals over the paint at body-space point p (n: body-space normal). Each is
/// projected straight along its normal, fading out where the panel turns away from it.
fn apply_decals(base: vec3<f32>, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var c = base;
    for (var k = 0; k < 8; k++) {
        let a = g.decals[k * 3];
        let b = g.decals[k * 3 + 1];
        if (b.w < -0.5) { continue; }
        let t = g.decals[k * 3 + 2].xyz;
        let d = p - a.xyz;
        let face = dot(n, b.xyz);
        if (face < 0.15 || abs(dot(d, b.xyz)) > 0.3) { continue; }
        let up = cross(b.xyz, t);
        let uv = vec2<f32>(dot(d, t), -dot(d, up)) / a.w + vec2<f32>(0.5);
        if (uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0) { continue; }
        let s = textureSampleLevel(decal_tex, lin_samp, uv, i32(b.w + 0.5), 0.0);
        c = mix(c, s.rgb, s.a * smoothstep(0.15, 0.4, face));
    }
    return c;
}


// ------------------------------------------------------------------ water (FFT ocean, rivers, lakes)
// The ocean (ocean.rs): three cascades of these patch sizes (m), each tiling on its own.
const OCEAN_L = array<f32, 3>(233.0, 37.3, 6.93);

// How much of each cascade this water gets. The open sea has all of it; lakes and rivers only the
// short wind chop. Long waves feel the bed first, then die on the beach.
fn ocean_amp(open: f32, depth: f32) -> vec3<f32> {
    let a = mix(vec3<f32>(0.0, 0.07, 0.42), vec3<f32>(1.0), open);
    let sh0 = smoothstep(0.0, 3.5, depth) * (1.0 + 0.4 * (1.0 - smoothstep(2.0, 10.0, depth)));
    let sh1 = smoothstep(0.0, 1.2, depth);
    let sh2 = smoothstep(0.0, 0.2, depth);
    return a * vec3<f32>(sh0, sh1, sh2) * g.water.y;
}

struct SeaS { slope: vec2<f32>, h: f32, foam: f32 };

// slopes, height and foam of the surface at p; `dx`, `dy` are the pixel's footprint (so this may be
// called from inside a branch)
fn ocean_view(p: vec2<f32>, amp: vec3<f32>, dx: vec2<f32>, dy: vec2<f32>) -> SeaS {
    var o: SeaS;
    var sx = 0.0;
    var sz = 0.0;
    var jxx = 1.0;
    var jzz = 1.0;
    var h = 0.0;
    var foam = 0.0;
    let fw = array<f32, 3>(1.0, 0.75, 0.25);
    for (var c = 0; c < 3; c++) {
        let a = amp[c];
        if (a < 1e-4) { continue; }
        let Lc = OCEAN_L[c];
        let uv = p / Lc;
        let d = textureSampleGrad(ocean_deriv, ocean_samp, uv, c, dx / Lc, dy / Lc);
        let s = textureSampleGrad(ocean_disp, ocean_samp, uv, c, dx / Lc, dy / Lc);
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
    return o;
}

// The car's wake: rings spreading out from where it went through, and foam where it churned.
// Returns (slope x, slope z, foam).
fn wake_at(p: vec2<f32>) -> vec3<f32> {
    var sl = vec2<f32>(0.0);
    var foam = 0.0;
    for (var i = 0; i < 32; i++) {
        let w = g.wake[i];
        if (w.w <= 0.0) { continue; }
        let rel = p - w.xy;
        let r = length(rel);
        let ring = 1.2 + w.z * 2.6;
        if (r > ring + 3.0 || r < 1e-3) { continue; }
        let k = 3.2;
        let width = 0.7 + w.z * 0.35;
        let u = (r - ring) / width;
        let env = exp(-u * u) * w.w * exp(-w.z * 0.45) / (1.0 + 0.25 * r);
        sl += rel / r * (-sin((r - ring) * k) * k * 0.05 * env);
        foam += w.w * exp(-w.z * 0.7) * (1.0 - smoothstep(0.6, 2.4 + w.z * 0.6, r)) * 1.2;
    }
    return vec3<f32>(sl, clamp(foam, 0.0, 1.0));
}

// Water as the FFT ocean draws it. `depth` is how deep the water is under this point, `open` how
// much it is the open sea (1) or a closed lake/river (0), `flow` the river's current (m/s direction).
fn water_surface(wpos: vec3<f32>, depth: f32, open: f32, flow: vec2<f32>, V: vec3<f32>, L: vec3<f32>, sun: vec3<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    let t = g.eye.w;
    let q = wpos.xz;
    let dist = length(g.eye.xyz - wpos);
    let speed = length(flow);
    // the current carries the chop along
    let amp = ocean_amp(open, max(depth, 0.0));
    let sea = ocean_view(q - flow * t * 1.6, amp, dx, dy);
    var slope = sea.slope;
    let wk = wake_at(q);
    slope += wk.xy;
    // fine ripples on still water, stretched downstream on a river
    let fine = vec2<f32>(vnoise(q * 3.1 + vec2<f32>(t * 0.9, t * 0.5) - flow * t * 1.2) - 0.5, vnoise(q * 2.7 + vec2<f32>(9.1 - t * 0.7, t * 0.6) - flow * t * 1.2) - 0.5);
    slope += fine * (0.05 + 0.10 * min(speed, 1.0)) * (1.0 - smoothstep(25.0, 140.0, dist));
    let Nw = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    let nv = max(dot(Nw, V), 0.0);
    let F = 0.02 + 0.98 * pow(1.0 - nv, 5.0);
    var Rr = reflect(-V, Nw);
    Rr.y = abs(Rr.y);
    let night = g.wx.z;
    // what is under the surface: the bed seen through the water (Beer-Lambert: red goes first),
    // the sea clear and blue-green, lakes greener, rivers a little silty
    let sigma = mix(vec3<f32>(0.46, 0.075, 0.050), vec3<f32>(0.30, 0.085, 0.075), open) * (1.0 + 0.8 * smoothstep(0.6, 2.0, speed));
    let path = max(depth, 0.0) / max(0.15 + 0.85 * nv, 0.15);
    let tr = exp(-sigma * min(path, 90.0));
    let sky_l = ambient(vec3<f32>(0.0, 1.0, 0.0));
    let bed = vec3<f32>(0.20, 0.18, 0.12) * (sun * max(L.y, 0.0) * 0.45 * exp(-sigma * depth * 1.3) + sky_l * 0.9);
    let scat = mix(vec3<f32>(0.020, 0.085, 0.060), vec3<f32>(0.012, 0.085, 0.115), open) * (sun * max(L.y, 0.0) * 0.4 + sky_l * 1.1);
    var col = bed * tr + scat * (1.0 - tr);
    // light shining through the backs of waves
    let crest = max(sea.h, 0.0);
    let k1 = 2.2 * crest * pow(max(dot(L, -V), 0.0), 4.0) * pow(0.5 - 0.5 * dot(L, Nw), 3.0);
    let sss = vec3<f32>(0.03, 0.17, 0.17) * (k1 + 0.30 * nv * nv) * sun * (0.25 + 0.75 * open);
    let refl = env(Rr);
    let rough = 0.04 + clamp(dist * 0.00022, 0.0, 0.16);
    let spec = min(sun * ggx(Nw, V, L, rough, 0.02) * 2.0, vec3<f32>(30.0));
    col = mix(col, refl, F) + spec + sss * (1.0 - F);
    // foam: lace, whitecaps from the simulation, waves breaking over the shallows, the lapping
    // edge where water meets land, the wake of the car
    let lace = vnoise(q * 1.7 + slope * 2.0 + vec2<f32>(t * 0.2, -t * 0.12)) * 0.55 + vnoise(q * 5.3 - slope + vec2<f32>(3.0, t * 0.3)) * 0.45;
    let caps = clamp((sea.foam * open * 1.25 - (1.0 - lace)) * 2.2, 0.0, 1.0) * smoothstep(0.02, 0.12, sea.foam * open);
    let br = sea.h / max(depth, 0.15);
    let surf = smoothstep(0.35, 0.8, br) * smoothstep(0.08, 0.3, depth) * open * smoothstep(0.4, 0.7, lace + 0.1) * 0.8;
    let lap = 0.5 + 0.5 * sin(t * 1.3 + depth * 4.0 + lace * 3.0);
    let shore = (1.0 - smoothstep(0.0, 0.10 + 0.40 * lap * (0.4 + open), depth)) * smoothstep(0.3, 0.65, lace);
    let rapids = smoothstep(1.2, 2.6, speed) * smoothstep(0.45, 0.75, lace);
    let car_foam = wk.z * smoothstep(0.2, 0.6, lace + 0.2);
    let foam = clamp(max(max(shore, surf), max(max(caps, rapids), car_foam)), 0.0, 1.0);
    let foam_c = vec3<f32>(0.90, 0.93, 0.94) * (sun * (max(dot(Nw, L), 0.0) * 0.8 + 0.12) + sky_l * 1.2);
    col = mix(col, foam_c, foam * 0.92);
    return col;
}

/// Seven-segment digit in a 1 x 1 box: distance to its strokes, w = the box's width over its height.
fn digit(n: i32, p: vec2<f32>, w: f32) -> f32 {
    var on = array<i32, 10>(0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F);
    let m = on[clamp(n, 0, 9)];
    let v = p * vec2<f32>(w, 1.0);
    var d = 9.0;
    if ((m & 1) != 0) { d = min(d, seg(v, vec2<f32>(0.0, 1.0), vec2<f32>(w, 1.0))); }
    if ((m & 2) != 0) { d = min(d, seg(v, vec2<f32>(w, 1.0), vec2<f32>(w, 0.5))); }
    if ((m & 4) != 0) { d = min(d, seg(v, vec2<f32>(w, 0.5), vec2<f32>(w, 0.0))); }
    if ((m & 8) != 0) { d = min(d, seg(v, vec2<f32>(0.0, 0.0), vec2<f32>(w, 0.0))); }
    if ((m & 16) != 0) { d = min(d, seg(v, vec2<f32>(0.0, 0.5), vec2<f32>(0.0, 0.0))); }
    if ((m & 32) != 0) { d = min(d, seg(v, vec2<f32>(0.0, 1.0), vec2<f32>(0.0, 0.5))); }
    if ((m & 64) != 0) { d = min(d, seg(v, vec2<f32>(0.0, 0.5), vec2<f32>(w, 0.5))); }
    return d;
}
/// Up to three digits centred on c, h tall.
fn number(n: i32, p: vec2<f32>, c: vec2<f32>, h: f32) -> f32 {
    let count = select(select(1, 2, n > 9), 3, n > 99);
    var d = 9.0;
    var rest = n;
    for (var i = 0; i < count; i++) {
        let x = (f32(count - 1) * 0.5 - f32(i)) * 0.78;
        d = min(d, digit(rest % 10, ((p - c) / h - vec2<f32>(x - 0.27, -0.5)) / vec2<f32>(0.54, 1.0), 0.54));
        rest = rest / 10;
    }
    return d * h;
}
/// A dial of radius r about c, lit up to `t` (0..1) with a needle there.
fn dial(p: vec2<f32>, c: vec2<f32>, r: f32, t: f32, red: f32) -> vec3<f32> {
    let q = p - c;
    let l = length(q);
    // 0 at the lower left, clockwise over 260 degrees
    let a = (atan2(q.x, q.y) + 2.27) / 4.54;
    let px = max(fwidth(p.y), 1e-4);
    let inside = f32(a > 0.0 && a < 1.0);
    let ring = cov(abs(l - r) - 0.012, px) * inside;
    let tick = cov(abs(fract(a * 8.0 + 0.5) - 0.5) / 8.0 * 4.54 * l - 0.005, px) * f32(l < r - 0.02 && l > r - 0.07) * f32(a > -0.01 && a < 1.01);
    let na = t * 4.54 - 2.27;
    let dir = vec2<f32>(sin(na), cos(na));
    let needle = cov(seg(q, dir * r * 0.62, dir * (r - 0.02)) - 0.008, px);
    let hue = select(vec3<f32>(0.10, 0.42, 0.85), vec3<f32>(0.9, 0.06, 0.03), a > red);
    var c0 = hue * ring * select(0.25, 1.0, a < t);
    c0 += vec3<f32>(0.6) * tick;
    return mix(c0, vec3<f32>(1.0, 0.22, 0.04), needle);
}
/// What the van's screens show; uv from the lower left.
fn screen(uv: vec2<f32>, cluster: bool) -> vec3<f32> {
    if (cluster) {
        let p = vec2<f32>((uv.x - 0.5) * 2.1, uv.y);
        let px = max(fwidth(p.y), 1e-4);
        let kmh = g.dash.x;
        var c = vec3<f32>(0.004, 0.006, 0.010);
        c += dial(p, vec2<f32>(-0.56, 0.50), 0.34, clamp(kmh / 240.0, 0.0, 1.0), 2.0);
        c += dial(p, vec2<f32>(0.56, 0.50), 0.34, clamp(g.dash.y * 0.85, 0.0, 1.0), 0.85);
        c += vec3<f32>(0.9) * cov(number(i32(kmh + 0.5), p, vec2<f32>(0.0, 0.60), 0.20) - 0.013, px);
        // the gear, or a bar for neutral and a red one for reverse
        let gear = i32(round(g.dash.z));
        if (gear > 0) {
            c += vec3<f32>(0.25, 0.6, 0.9) * cov(number(gear, p, vec2<f32>(0.0, 0.32), 0.11) - 0.009, px);
        } else {
            c += select(vec3<f32>(0.25, 0.6, 0.9), vec3<f32>(0.9, 0.08, 0.04), gear < 0) * cov(seg(p, vec2<f32>(-0.05, 0.32), vec2<f32>(0.05, 0.32)) - 0.009, px);
        }
        // the check engine lamp: an amber engine block between the dials
        if (g.warp_c.z > 0.0) {
            let q = p - vec2<f32>(0.0, 0.86);
            let box = abs(q - vec2<f32>(0.005, -0.01)) - vec2<f32>(0.055, 0.035);
            var d = max(box.x, box.y);
            d = min(d, seg(q, vec2<f32>(-0.030, 0.050), vec2<f32>(0.030, 0.050)) - 0.008);
            d = min(d, seg(q, vec2<f32>(0.0, 0.025), vec2<f32>(0.0, 0.050)) - 0.008);
            d = min(d, seg(q, vec2<f32>(-0.090, -0.035), vec2<f32>(-0.090, 0.020)) - 0.008);
            d = min(d, seg(q, vec2<f32>(-0.090, -0.008), vec2<f32>(-0.050, -0.008)) - 0.008);
            d = min(d, seg(q, vec2<f32>(0.085, -0.045), vec2<f32>(0.085, 0.015)) - 0.012);
            c += vec3<f32>(2.2, 0.85, 0.02) * cov(d, px) * g.warp_c.z;
        }
        return c * 0.9;
    }
    // the centre screen: a map with the van's arrow on the left, tiles on the right
    let p = vec2<f32>(uv.x * 1.75, uv.y);
    let px = max(fwidth(p.y), 1e-4);
    var c = vec3<f32>(0.012, 0.018, 0.030);
    if (p.x < 1.08) {
        c = vec3<f32>(0.030, 0.050, 0.055);
        c = mix(c, vec3<f32>(0.020, 0.075, 0.13), smoothstep(0.0, 0.01, p.y - 0.72 - 0.10 * sin(p.x * 4.0)));
        for (var i = 0; i < 4; i++) {
            let k = f32(i);
            c = mix(c, vec3<f32>(0.12, 0.14, 0.15), cov(abs(p.y - 0.12 - 0.17 * k - 0.08 * sin(p.x * (1.5 + k) + k)) - 0.007, px));
            c = mix(c, vec3<f32>(0.12, 0.14, 0.15), cov(abs(p.x - 0.14 - 0.27 * k - 0.05 * sin(p.y * 5.0 + k)) - 0.006, px) * f32(p.y < 0.68));
        }
        c = mix(c, vec3<f32>(0.10, 0.38, 0.95), cov(abs(p.x - 0.54 - 0.12 * sin((p.y - 0.42) * 5.0) * f32(p.y > 0.42)) - 0.014, px) * f32(p.y > 0.42));
        let q = p - vec2<f32>(0.54, 0.40);
        c = mix(c, vec3<f32>(0.95), cov(max(abs(q.x) * 1.8 + q.y - 0.06, -q.y - 0.035 + abs(q.x) * 0.5), px));
    } else {
        for (var i = 0; i < 3; i++) {
            let q = abs(p - vec2<f32>(1.415, 0.20 + 0.30 * f32(i))) - vec2<f32>(0.275, 0.115);
            let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - 0.02;
            var tile = vec3<f32>(0.035, 0.050, 0.075);
            let r = p - vec2<f32>(1.24, 0.20 + 0.30 * f32(i));
            tile = mix(tile, vec3<f32>(0.12, 0.40, 0.85), cov(length(r) - 0.055, px));
            tile = mix(tile, vec3<f32>(0.45), cov(min(seg(r, vec2<f32>(0.12, 0.03), vec2<f32>(0.38, 0.03)), seg(r, vec2<f32>(0.12, -0.03), vec2<f32>(0.30, -0.03))) - 0.008, px));
            c = mix(c, tile, cov(d, px));
        }
    }
    return c * 1.4;
}

@fragment
fn fs_mesh(in: MOut) -> @location(0) vec4<f32> {
    // water on our own car (not ghosts: tint.w < 0); worked out before any branching so the
    // screen-space derivatives stay valid
    let wet = select(0.0, g.lamp_d.w, in.tint.w > -0.5);
    let on = normalize(in.onrm);
    let duv = drop_uv(in.opos, on);
    let dp1 = dpdx(in.wpos);
    let dp2 = dpdy(in.wpos);
    let du1 = dpdx(duv);
    let du2 = dpdy(duv);
    let wpx = length(fwidth(in.wpos));
    // paint carries its position in col.rgb, so this is metres per pixel on the panel
    let px = max(length(fwidth(in.col.rgb)) * 0.75, 1e-4);
    let N = normalize(in.nrm);
    let V = normalize(g.eye.xyz - in.wpos);
    let L = g.sun_dir.xyz;
    let hl = headlight(in.wpos, N);
    let sun = g.sun_color.rgb * sun_shadow(in.wpos, N) * cloud_shadow(in.wpos.xz);
    let nl = max(dot(N, L), 0.0);
    let nv = max(dot(N, V), 0.0);
    let R = reflect(-V, N);
    let mid = i32(in.col.w + 0.5);
    let up = in.wpos.y - g.shadow_b.z;
    let ao = select(mix(0.35, 1.0, smoothstep(0.0, 0.6, up)), 1.0, mid == 7 || mid == 11);
    var amb = ambient(N) * ao;
    if (mid == 9 || mid == 21) {
        // inside a cabin the light has bounced about: even, and no longer sky blue or ground brown
        let even = (ambient(vec3<f32>(0.0, 1.0, 0.0)) + ambient(vec3<f32>(0.0, -1.0, 0.0))) * 0.5;
        amb = mix(vec3<f32>(dot(even, vec3<f32>(0.25, 0.6, 0.15))), amb, 0.3) * ao;
    }
    let lamp = lamps(in.tint.w);
    var col = vec3<f32>(0.0);
    var alpha = 1.0;
    // lamps on the side that took the worst hit are smashed: dark, with a crazed lens
    var smashed = 0.0;
    if ((mid == 2 || mid == 3) && in.tint.w > -0.5 && g.shadow_b.x > 0.3) {
        let hit = vec2<f32>(sin(g.shadow_b.y), -cos(g.shadow_b.y));
        let near = smoothstep(0.55, 0.9, dot(normalize(in.opos.xz + vec2<f32>(1e-4, 0.0)), hit));
        let c = (in.opos.xy + in.opos.zx) * 60.0;
        let web = 1.0 - smoothstep(0.0, 0.06, min(abs(vnoise(c) - 0.5), abs(vnoise(c * 1.7 + 5.0) - 0.5)));
        smashed = step(0.35, g.shadow_b.x * near) * (0.85 + 0.15 * web);
    }
    // drops bend the normal: a cotangent frame from the derivatives taken above
    var Nw = N;
    let wet_mat = mid == 0 || mid == 1 || mid == 8;
    if (wet > 0.02 && wet_mat) {
        let dr = droplets(duv, 1.0 - abs(on.y), wet, g.eye.w) * (1.0 - smoothstep(0.006, 0.02, wpx));
        let p2 = cross(dp2, N);
        let p1 = cross(N, dp1);
        let T = p2 * du1.x + p1 * du2.x;
        let B = p2 * du1.y + p1 * du2.y;
        let inv = inverseSqrt(max(max(dot(T, T), dot(B, B)), 1e-12));
        Nw = normalize(N + (T * dr.x + B * dr.y) * inv * 0.9);
    }
    switch mid {
        case 0: {
            let k = livery(in.col.rgb, on, px, rich(in.tint.rgb));
            var base = k.base;
            if (in.tint.w > -0.5) { base = apply_decals(base, in.opos, on); }
            col = clearcoat(base, k.dirt, Nw, V, sun, amb, ao) * (1.0 - 0.85 * k.seam);
        }
        case 1: {
            let kind = i32(in.col.r + 0.5);
            let inside = in.col.g > 0.5;
            // which window this is, and how broken (own car only: shards and ghosts carry tint.w < 0)
            var slot = 0;
            if (kind == 1) { slot = 1 + i32(in.opos.x > 0.0); }
            if (kind == 2) { slot = 3 + i32(in.opos.x > 0.0); }
            if (kind == 3) { slot = 5; }
            var pane = vec4<f32>(0.0);
            if (kind < 4 && in.tint.w > -0.5) { pane = g.glass[slot]; }
            // a toughened side or rear window that has burst is simply gone
            if (slot != 0 && pane.w >= 1.0) { discard; }
            // a flying shard is all broken edges: it catches the light like a crack does
            let crack = select(crack_lines(in.opos, on, pane.xyz, pane.w, wpx), 0.75, kind >= 9);
            let lit = vec3<f32>(0.62, 0.65, 0.68) * (sun * (0.25 + 0.5 * nl) + amb + 0.12) + min(sun * ggx(N, V, L, 0.35, 0.3) * 0.6, vec3<f32>(4.0));
            if (inside) {
                // from within: only the cracks, so the view stays clear until the screen is crazed
                let haze = 0.22 * smoothstep(1.0, 1.6, pane.w) * select(0.0, 1.0, slot == 0);
                if (crack < 0.02 && haze < 0.01) { discard; }
                alpha = max(crack * 0.85, haze);
                col = mix(vec3<f32>(0.55, 0.58, 0.6) * (amb + 0.1), lit, crack / max(alpha, 1e-3) * 0.85);
            } else {
                let nvw = max(dot(Nw, V), 0.0);
                let fr = clamp(0.05 + 0.75 * pow(1.0 - nvw, 4.0), 0.0, 1.0);
                // col.b: privacy glass (a van's rear windows), much darker to look through
                alpha = mix(0.58, 0.86, in.col.b) + (1.0 - mix(0.58, 0.86, in.col.b)) * fr;
                col = (vec3<f32>(0.006, 0.008, 0.010) * (sun * nl + amb) + env(reflect(-V, Nw)) * fr + min(sun * ggx(Nw, V, L, 0.07, 0.04), vec3<f32>(10.0))) / alpha;
                // cracks scatter light: pale, almost opaque lines that glint in the sun
                col = mix(col, lit, crack * 0.9);
                alpha = mix(alpha, 0.97, crack * 0.85);
            }
        }
        case 2: {
            let face = 0.45 + 0.55 * nv * (1.0 - smashed) + 0.3 * smashed;
            if (in.col.r > 0.5) {
                // lamp: a silvery reflector by day, a lit lens at night
                let pod = in.col.g;
                let day = env(R) * mix(0.25, 0.55, pod) + sun * ggx(N, V, L, 0.25, 0.3) * 0.5 + 0.06;
                col = day * face + vec3<f32>(17.0, 15.0, 11.5) * lamp.z * face * (1.0 - smashed);
            } else {
                col = vec3<f32>(2.5, 2.7, 3.0) * (0.75 + 1.6 * lamp.z) * face * (1.0 - 0.97 * smashed);
            }
        }
        case 3: {
            let face = (0.5 + 0.5 * nv) * (1.0 - 0.9 * smashed);
            let shine = env(R) * (0.04 + 0.5 * pow(1.0 - nv, 5.0)) + sun * ggx(N, V, L, 0.12, 0.04) * 0.4;
            if (in.col.r > 1.5) {
                col = vec3<f32>(0.10) * (sun * nl + amb) + vec3<f32>(5.0, 5.0, 4.8) * lamp.y * face;
            } else if (in.col.r > 0.5) {
                col = vec3<f32>(0.10, 0.003, 0.002) * (sun * nl + amb) + vec3<f32>(1.0, 0.030, 0.016) * (0.16 + 0.9 * lamp.z + 9.0 * lamp.x) * face;
            } else {
                col = vec3<f32>(0.07, 0.003, 0.002) * (sun * nl + amb) + vec3<f32>(1.0, 0.025, 0.012) * (0.03 + 0.35 * lamp.z + 1.4 * lamp.x) * face;
            }
            col += shine;
        }
        case 4: {
            let tw = select(0.0, g.lamp_d.w, in.tint.w > -0.5);
            col = in.col.rgb * (1.0 - 0.3 * tw) * (sun * nl + amb) + sun * ggx(N, V, L, mix(0.75, 0.32, tw), 0.04) * mix(0.25, 0.6, tw) + env(R) * tw * 0.06 * pow(1.0 - nv, 3.0);
        }
        case 5: {
            let alb = in.col.rgb;
            col = alb * (sun * nl * 0.45 + amb * 0.55 + env(R) * 0.35 * ao + min(sun * ggx(N, V, L, 0.30, 0.9) * 0.5, vec3<f32>(6.0)));
        }
        case 6: {
            let fres = 0.04 + 0.5 * pow(1.0 - nv, 5.0);
            let dust = smoothstep(0.55, 0.10, up) * 0.35;
            col = mix(in.col.rgb, vec3<f32>(0.16, 0.12, 0.08), dust) * (sun * nl + amb) + env(R) * fres * 0.6 * ao + min(sun * ggx(N, V, L, 0.45, 0.04) * 0.4, vec3<f32>(3.0));
        }
        case 23: {
            // a curl of Theo's hair: strands cut out of a ribbon, soft at the edges and the tip
            let u = in.col.r;
            let v = in.col.g;
            let tone = in.col.b;
            let x = u * 13.0 + tone * 37.0 + sin(v * 9.0 + tone * 20.0) * 0.35;
            let strand = vnoise(vec2<f32>(x, v * 1.5));
            let edge = 1.0 - pow(abs(u * 2.0 - 1.0), 2.0);
            if (strand * 0.75 + edge * 0.75 - v * v * 0.45 < 0.55) {
                discard;
            }
            let base = mix(vec3<f32>(0.0048, 0.0040, 0.0036), vec3<f32>(0.024, 0.019, 0.016), tone * 0.8) * (0.72 + 0.56 * strand) * (0.75 + 0.4 * v);
            // hair wraps light round itself and catches a soft sheen
            let wrap = clamp(dot(N, L) * 0.45 + 0.55, 0.0, 1.0);
            // a soft band of shine across the middle of each curl
            let band = exp(-pow((v - 0.42 - 0.12 * sin(tone * 31.0)) / 0.16, 2.0)) * edge * strand * strand;
            col = base * (sun * wrap + amb + hl) + (sun * wrap + amb) * vec3<f32>(0.035, 0.030, 0.027) * band + sun * ggx(N, V, L, 0.5, 0.04) * 0.12 * strand;
        }
        case 22: {
            // Theo's flannel: col.xyz is where this thread sits on the standing figure
            let q = in.col.rgb;
            let across = q.x + q.z;
            var base = vec3<f32>(0.048, 0.027, 0.022);
            for (var k = 0; k < 2; k++) {
                let f = fract(select(across, q.y, k == 1) / 0.09);
                let aa = clamp(fwidth(select(across, q.y, k == 1) / 0.09), 0.001, 0.25);
                let band = smoothstep(0.05 - aa, 0.05 + aa, f) - smoothstep(0.32 - aa, 0.32 + aa, f);
                let dark = smoothstep(0.52 - aa, 0.52 + aa, f) - smoothstep(0.74 - aa, 0.74 + aa, f);
                let line = smoothstep(0.84 - aa, 0.84 + aa, f) - smoothstep(0.88 - aa, 0.88 + aa, f);
                base = mix(base, vec3<f32>(0.165, 0.115, 0.095), band * 0.5);
                base = mix(base, vec3<f32>(0.008, 0.007, 0.008), dark * 0.65);
                base = mix(base, vec3<f32>(0.27, 0.19, 0.155), line * 0.55);
            }
            col = base * (sun * nl + amb + hl) + env(R) * pow(1.0 - nv, 5.0) * 0.04;
        }
        case 7: {
            let base = in.col.rgb * in.tint.rgb;
            let fres = 0.04 + 0.96 * pow(1.0 - nv, 5.0);
            col = base * (sun * nl + amb + hl) + sun * ggx(N, V, L, 0.6, 0.04) * 0.25 + env(R) * fres * 0.1;
        }
        case 8: {
            var base = in.col.rgb;
            if (in.tint.w > -0.5) { base = apply_decals(base, in.opos, on); }
            col = clearcoat(base, smoothstep(0.5, 0.1, up) * 0.4, Nw, V, sun, amb, ao);
        }
        case 9: { col = in.col.rgb * (sun * nl + amb * 1.1) + sun * ggx(N, V, L, 0.6, 0.04) * 0.1; }
        case 20: {
            // a glossy display: col.rg = position on it, col.b = 0 centre screen, 1 instruments
            col = screen(in.col.rg, in.col.b > 0.5) + env(R) * (0.02 + 0.4 * pow(1.0 - nv, 5.0)) + 0.004 * (sun * nl + amb);
        }
        case 21: {
            // leather: a fine pebbled grain that fades with distance, and a soft broad sheen
            let q = (in.opos.xy + in.opos.zx * vec2<f32>(1.0, 0.7)) * 900.0;
            let fade = 1.0 - smoothstep(0.0004, 0.0012, wpx);
            let grain = (vnoise(q) - 0.5) * fade;
            let Ng = normalize(N + vec3<f32>(grain, vnoise(q + 17.0) * fade - 0.5 * fade, -grain) * 0.18);
            let base = in.col.rgb * (1.0 + 0.25 * grain);
            col = base * (sun * max(dot(Ng, L), 0.0) + amb * 1.1) + sun * ggx(Ng, V, L, 0.48, 0.04) * 0.35 + amb * (0.02 + 0.15 * pow(1.0 - nv, 5.0));
        }
        case 10: {
            let heat = clamp(in.tint.b, 0.0, 1.0);
            col = clearcoat(in.col.rgb, 0.35, N, V, sun, amb * 0.6, ao) + vec3<f32>(1.0, 0.11, 0.015) * heat * heat * 0.45;
        }
        case 18: {
            let heat = clamp(in.tint.b, 0.0, 1.0);
            let steel = in.col.rgb * (sun * nl * 0.5 + amb * 0.65 + env(R) * 0.16) + min(sun * ggx(N, V, L, 0.24, 0.8) * 0.5, vec3<f32>(5.0));
            col = steel + vec3<f32>(1.0, 0.12, 0.018) * heat * heat * 4.0;
        }
        case 19: {
            // Amber side repeater, lens-lit at night and reflective in daylight.
            col = vec3<f32>(0.75, 0.20, 0.018) * (sun * nl + amb * 0.65 + 0.12) + vec3<f32>(8.0, 1.8, 0.12) * lamp.z;
        }
        case 11: {
          if (g.water.x > 0.5) {
            col = water_surface(in.wpos, in.col.r, 0.0, in.col.gb * 0.9, V, L, sun, dp1.xz, dp2.xz);
          } else {
            // river: dark water, rippling as it flows, mirroring the sky and banks
            let q = in.wpos.xz;
            let t = g.eye.w;
            let rn = vec2<f32>(vnoise(q * 0.55 + vec2<f32>(t * 0.45, t * 0.2)) - vnoise(q * 0.55 + vec2<f32>(3.1, 1.7) - vec2<f32>(t * 0.3, -t * 0.25)), vnoise(q * 1.9 + vec2<f32>(-t * 0.7, t * 0.5)) - 0.5) * (0.16 + 0.25 * g.wx.x);
            let Nw = normalize(vec3<f32>(rn.x, 1.0, rn.y));
            let fres = 0.025 + 0.975 * pow(1.0 - max(dot(Nw, V), 0.0), 5.0);
            let deep = mix(vec3<f32>(0.018, 0.036, 0.034), vec3<f32>(0.05, 0.045, 0.03), g.wx.x);
            col = deep * (sun * max(dot(Nw, L), 0.0) * 0.4 + ambient(Nw)) + env(reflect(-V, Nw)) * fres * 0.85 + min(sun * ggx(Nw, V, L, 0.07, 0.02) * 0.9, vec3<f32>(6.0));
          }
        }
        case 15: {
          if (g.water.x > 0.5) {
            // closed water (a lake) is flagged in col.g
            col = water_surface(in.wpos, in.col.r, 1.0 - in.col.g, vec2<f32>(0.0), V, L, sun, dp1.xz, dp2.xz);
          } else {
            // open sea: long swells rolling in under a fine chop, deep blue offshore and green over
            // the sand, with surf breaking along the beach; col.r = depth of the water here
            let q = in.wpos.xz;
            let t = g.eye.w;
            let depth = in.col.r;
            let calm = smoothstep(80.0, 1200.0, length(q - g.eye.xz));
            let sw = vec2<f32>(vnoise(q * 0.045 + vec2<f32>(t * 0.035, t * 0.02)) - vnoise(q * 0.045 + vec2<f32>(5.2, 1.3) - vec2<f32>(t * 0.03, -t * 0.04)), vnoise(q * 0.13 + vec2<f32>(-t * 0.09, t * 0.06)) - vnoise(q * 0.13 + vec2<f32>(2.7, 8.1) + vec2<f32>(t * 0.07, t * 0.05)));
            let ch = vec2<f32>(vnoise(q * 0.9 + vec2<f32>(t * 0.5, t * 0.3)) - 0.5, vnoise(q * 0.8 + vec2<f32>(7.0 - t * 0.4, t * 0.35)) - 0.5);
            let Nw = normalize(vec3<f32>(sw.x * 0.30 + ch.x * 0.16 * (1.0 - calm), 1.0, sw.y * 0.30 + ch.y * 0.16 * (1.0 - calm)));
            let fres = 0.02 + 0.98 * pow(1.0 - max(dot(Nw, V), 0.0), 5.0);
            let night = g.wx.z;
            let deepc = vec3<f32>(0.008, 0.060, 0.120);
            let shallow = vec3<f32>(0.040, 0.19, 0.18);
            let sandy = vec3<f32>(0.20, 0.22, 0.15);
            var body = mix(sandy, shallow, smoothstep(0.0, 1.5, depth));
            body = mix(body, deepc, smoothstep(1.0, 9.0, depth));
            body = mix(body, body * vec3<f32>(0.75, 0.8, 0.9), g.wx.x);
            col = body * (sun * max(dot(Nw, L), 0.0) * 0.55 + ambient(Nw) * 1.2) + env(reflect(-V, Nw)) * fres * 0.6 + min(sun * ggx(Nw, V, L, 0.08, 0.02) * 1.4, vec3<f32>(8.0));
            // surf: a churned band at the water's edge and lines of breakers rolling in over the shallows
            let edge = (1.0 - smoothstep(0.0, 0.7 + 0.4 * vnoise(q * 0.2 + t * 0.1), depth)) * step(-0.05, depth);
            let roll = fract(depth * 0.35 - t * 0.10 + vnoise(q * 0.035) * 1.6);
            let breakers = smoothstep(0.80, 0.93, roll) * (1.0 - smoothstep(0.93, 1.0, roll)) * (1.0 - smoothstep(0.6, 4.0, depth)) * smoothstep(0.2, 0.55, vnoise(q * 0.12 + vec2<f32>(t * 0.05, 0.0)));
            let lace = smoothstep(0.35, 0.75, vnoise(q * 1.6 + vec2<f32>(t * 0.4, -t * 0.25)) * 0.6 + vnoise(q * 4.0) * 0.4);
            let foam = clamp(edge * (0.55 + 0.45 * lace) + breakers * (0.45 + 0.55 * lace), 0.0, 1.0) * (1.0 - calm);
            let froth = vec3<f32>(0.80, 0.83, 0.84) * (sun * max(L.y, 0.0) * 0.5 + ambient(vec3<f32>(0.0, 1.0, 0.0)) * 1.4) * (1.0 - 0.6 * night);
            col = mix(col, froth, foam * 0.85);
          }
        }
        case 16: {
            // warning lamp: a slow blink, a frantic strobe once armed (cine.z), always a dim glow
            let rate = mix(2.2, 14.0, g.cine.z);
            let blink = pow(max(sin(g.eye.w * rate * 3.14159), 0.0), 6.0);
            col = in.col.rgb * (0.08 + 4.0 * blink * (1.0 + 2.0 * g.cine.z)) + env(R) * 0.05;
        }
        case 17: {
            // Convex side-mirror glass: reflect the scene's sky/garage environment, with a
            // neutral blue safety-glass tint and a tight sun highlight on the curved face.
            let rain = clamp(g.wx.x, 0.0, 1.0);
            let bead = vnoise(in.opos.xy * 180.0 + vec2<f32>(0.0, g.eye.w * 0.025)) - 0.5;
            let wet_n = normalize(N + vec3<f32>(bead * rain * 0.08, bead * rain * 0.12, 0.0));
            let wet_v = max(dot(wet_n, V), 0.0);
            let wet_r = reflect(-V, wet_n);
            let fres = 0.06 + 0.90 * pow(1.0 - wet_v, 5.0);
            let reflected = mirror_view(in.wpos, wet_r, env(wet_r));
            let glass_tint = in.col.rgb;
            let highlight = min(sun * ggx(wet_n, V, L, 0.075, 0.92) * 1.2, vec3<f32>(8.0));
            // a silvered mirror reflects almost everything, whatever the angle
            let silver = select(0.28 + 0.70 * fres, 0.9, g.mirror.x > 0.5);
            col = mix(glass_tint * (amb * 0.22 + vec3<f32>(0.025, 0.032, 0.040)), reflected * glass_tint, silver) + highlight;
        }
        case 13: {
            // garage floor and walls: soft shade under the car, and a glossy floor that mirrors
            // the lights a little
            var occ = 1.0;
            var gloss = 0.0;
            if (N.y > 0.9) {
                let rel = in.wpos.xz - g.shadow_a.xy;
                let f = g.shadow_a.zw;
                let q = abs(vec2<f32>(dot(rel, vec2<f32>(-f.y, f.x)), dot(rel, f))) - (g.shadow_c.xy - vec2<f32>(0.35));
                let bd = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - 0.35;
                occ = 1.0 - 0.8 * (1.0 - smoothstep(-0.5, 0.7, bd));
                gloss = 1.0;
            }
            let fres = 0.03 + 0.97 * pow(1.0 - nv, 5.0);
            // the road through the void: a broad dim sheen, not a sun glint that blooms into a ball
            let void_road = g.sea.y < -1.5;
            let rough = select(0.22, 0.5, void_road);
            let spec = select(0.35, 0.06, void_road);
            col = in.col.rgb * (sun * nl + amb * occ) + env(R) * fres * mix(0.15, 0.3, gloss) * occ + min(sun * ggx(N, V, L, rough, 0.04) * spec * gloss, vec3<f32>(4.0));
        }
        case 12: {
            // tunnel lamp: glows, a touch brighter at night
            col = in.col.rgb * (5.0 + 4.0 * f32(g.lamp_p.w > 0.0));
        }
        case 14: {
            // tunnel lining, in flat bands like the rest of the world; col.r = metres along,
            // col.g = height above the road, col.b = how much daylight reaches this far in
            let u = in.col.r;
            let h = in.col.g;
            var alb = vec3<f32>(0.30, 0.285, 0.26);
            alb = select(alb, vec3<f32>(0.19, 0.18, 0.165), h > 0.32 && h < 1.3);
            alb = select(alb, vec3<f32>(0.23, 0.22, 0.20), h > 3.7);
            alb = select(alb, vec3<f32>(0.36, 0.35, 0.33), h > 0.27 && h <= 0.32);
            // red and white kerb blocks, 2 m each
            alb = select(alb, select(vec3<f32>(0.80, 0.80, 0.78), vec3<f32>(0.62, 0.05, 0.03), fract(u / 4.0) < 0.5), h <= 0.27);
            // warm light pooling under each roof lamp (every 12 m)
            let lu = abs(fract((u - 5.2) / 12.0 + 0.5) - 0.5) * 12.0;
            let pool = exp(-lu * lu / 20.0) * (0.35 + 0.65 * smoothstep(0.0, 4.5, h));
            let lamp_light = vec3<f32>(1.0, 0.80, 0.52) * (0.8 * pool + 0.07);
            col = alb * ((sun * nl + amb) * in.col.b + lamp_light + hl);
        }
        default: {
            let w = 1.0 / 4.0;
            if (in.col.b > 1.5) {
                // rally plate: white card, dark figures, coloured edge
                let p = in.col.rg;
                let m = (p - 0.5) * vec2<f32>(0.40, 0.10);
                var c = vec3<f32>(0.62, 0.62, 0.60);
                c = mix(c, vec3<f32>(0.80, 0.16, 0.012), step(p.x, 0.16));
                let a = word_apex(vec2<f32>((p.x - 0.22) / 0.44, (p.y - 0.2) / 0.6));
                c = mix(c, vec3<f32>(0.012), cov(a - 0.13, 0.10));
                c = mix(c, vec3<f32>(0.012), cov(num07(m - vec2<f32>(0.135, 0.0), 0.058) - 0.0065, px * 0.25));
                col = clearcoat(c, 0.25, N, V, sun, amb, ao);
            } else {
                let d = word_apex(in.col.rg) - 0.15;
                if (d > 0.0) { discard; }
                col = clearcoat(vec3<f32>(0.60, 0.60, 0.58), 0.0, N, V, sun, amb, ao);
            }
        }
    }
    col = apply_fog(col, in.wpos);
    return vec4<f32>(finish(col, in.clip.xy), alpha);
}
