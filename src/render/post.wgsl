@group(1) @binding(0) var hdr: texture_2d<f32>;
@group(1) @binding(1) var bloom: texture_2d<f32>;
@group(1) @binding(2) var post_s: sampler;
@group(1) @binding(3) var ao_t: texture_2d<f32>;
struct PV { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_post(@builtin(vertex_index) i: u32) -> PV {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: PV;
    o.uv = uv;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}

// The strike bending the picture round its middle (g.warp_a.xy): the storm twists it, the bubble's
// edge ripples it, and the black hole bends light right round itself, so a ring of what is behind
// it shows round its edge (an Einstein ring) and the land behind looks wrapped round it.
fn warp_uv(uv: vec2<f32>) -> vec2<f32> {
    let wa = g.warp_a;
    let wb = g.warp_b;
    let k = g.warp_c.x;
    if (wa.w <= 0.0 && wb.y <= 0.0 && wb.z == 0.0 && k <= 0.0) { return uv; }
    let asp = g.screen.x / g.screen.y;
    var p = (uv - wa.xy) * vec2<f32>(asp, 1.0);
    let r = length(p);
    // the twist, strongest in the middle
    if (wb.z != 0.0) {
        let k = max(wa.z * 5.0, 0.12);
        let a = wb.z * k * k / (r * r + k * k);
        let cs = cos(a);
        let sn = sin(a);
        p = vec2<f32>(p.x * cs - p.y * sn, p.x * sn + p.y * cs);
    }
    // the bubble's edge, a lens rolling outwards
    if (wb.y > 0.0 && wb.x > 0.0) {
        let d = (r - wb.x) / max(0.025 + wb.x * 0.06, 0.01);
        p *= 1.0 - wb.y * 0.06 * d * exp(-d * d);
    }
    // the hole: inside its edge the picture is left alone (the black disc and the disc in front of it
    // are already drawn there); outside it what lies further out is drawn in and wrapped round the
    // edge, so the land and sky look pulled towards it and squeezed into a ring of light
    let rs = wa.z;
    if (wa.w > 0.0 && rs > 0.0 && r > rs) {
        let e = smoothstep(rs, rs * 1.03, r);
        p *= 1.0 + 1.6 * wa.w * e * rs * rs / (r * r);
    }
    // swallowed: everything on screen pours into the middle, turning as it goes, until nothing is left
    if (k > 0.0) {
        let rr = length(p);
        let a = 2.5 * k * k / (rr * 4.0 + 0.3);
        let cs = cos(a);
        let sn = sin(a);
        p = vec2<f32>(p.x * cs - p.y * sn, p.x * sn + p.y * cs) * (1.0 + 8.0 * pow(k, 2.5) * smoothstep(0.0, 0.25, rr + 0.05));
    }
    return wa.xy + p / vec2<f32>(asp, 1.0);
}

@fragment
fn fs_post(in: PV) -> @location(0) vec4<f32> {
    let uv = warp_uv(in.uv);
    var c = textureSampleLevel(hdr, post_s, uv, 0.0).rgb;
    // past the edge of the picture there is nothing left: black
    let off = max(max(-uv.x, uv.x - 1.0), max(-uv.y, uv.y - 1.0));
    let from_hole = length((uv - g.warp_a.xy) * vec2<f32>(g.screen.x / g.screen.y, 1.0));
    let gone = max(smoothstep(-0.1, 0.06, off), smoothstep(0.8, 1.35, from_hole) * smoothstep(0.0, 0.3, g.warp_c.x)) * step(0.001, g.warp_c.x);
    // cutscene lens: red and blue pulled apart towards the edges after the flash and the shockwave
    let fringe = g.cine.x;
    if (fringe > 0.002) {
        let d = (in.uv - 0.5) * fringe * 0.018;
        c = vec3<f32>(textureSampleLevel(hdr, post_s, uv + d, 0.0).r, c.g, textureSampleLevel(hdr, post_s, uv - d, 0.0).b);
    }
    // supersampled (Ultra): four bilinear taps spread over the output pixel make a tent filter
    // across the extra source pixels, so nothing is skipped and edges come out smooth
    if (g.qual2.z > 1.01) {
        let o = 0.375 / g.screen.xy;
        c = (textureSampleLevel(hdr, post_s, uv + vec2<f32>(-o.x, -o.y), 0.0).rgb + textureSampleLevel(hdr, post_s, uv + vec2<f32>(o.x, -o.y), 0.0).rgb
           + textureSampleLevel(hdr, post_s, uv + vec2<f32>(-o.x, o.y), 0.0).rgb + textureSampleLevel(hdr, post_s, uv + vec2<f32>(o.x, o.y), 0.0).rgb) * 0.25;
    }
    // rendering below window resolution: a little sharpening wins back crispness
    if (g.screen.w > 0.01) {
        let t = 1.0 / vec2<f32>(textureDimensions(hdr));
        let bl = (textureSampleLevel(hdr, post_s, uv + vec2<f32>(t.x, 0.0), 0.0).rgb + textureSampleLevel(hdr, post_s, uv - vec2<f32>(t.x, 0.0), 0.0).rgb
                + textureSampleLevel(hdr, post_s, uv + vec2<f32>(0.0, t.y), 0.0).rgb + textureSampleLevel(hdr, post_s, uv - vec2<f32>(0.0, t.y), 0.0).rgb) * 0.25;
        c = max(c + clamp(c - bl, vec3<f32>(-0.4), vec3<f32>(0.4)) * g.screen.w, vec3<f32>(0.0));
    }
    // comic: ink lines where the brightness or colour jumps
    var ink = 0.0;
    if (style_is(4.0)) {
        let t = max(1.0, g.screen.y / 800.0) / g.screen.xy;
        let e = vec3<f32>(0.04);
        let a1 = log(textureSampleLevel(hdr, post_s, uv + vec2<f32>(t.x, t.y), 0.0).rgb + e);
        let a2 = log(textureSampleLevel(hdr, post_s, uv - vec2<f32>(t.x, t.y), 0.0).rgb + e);
        let b1 = log(textureSampleLevel(hdr, post_s, uv + vec2<f32>(t.x, -t.y), 0.0).rgb + e);
        let b2 = log(textureSampleLevel(hdr, post_s, uv - vec2<f32>(t.x, -t.y), 0.0).rgb + e);
        ink = smoothstep(0.45, 0.95, length(a1 - a2) + length(b1 - b2));
    }
    // ambient occlusion: the nooks and the places where things meet get less of the sky's light
    if (g.warp_c.y > 0.0) {
        let a = textureSampleLevel(ao_t, post_s, uv, 0.0).r;
        c *= mix(1.0, a * a, g.warp_c.y);
    }
    // frosted glass behind the menus: a wide disc blur, each pixel's taps turned by its own
    // random angle so 40 taps read as a smooth blur instead of 40 ghost copies
    let mb = g.sun_dir.w;
    if (mb > 0.002) {
        let rad = vec2<f32>(g.screen.y / g.screen.x, 1.0) * 0.022 * mb;
        let rot = hash21(in.pos.xy) * 6.2831853;
        var acc = c;
        for (var i = 1; i < 40; i++) {
            let fi = f32(i);
            let a = fi * 2.39996323 + rot;
            let r = sqrt(fi / 40.0);
            acc += textureSampleLevel(hdr, post_s, uv + vec2<f32>(cos(a), sin(a)) * r * rad, 0.0).rgb;
        }
        c = mix(c, acc / 40.0, smoothstep(0.0, 0.35, mb));
    }
    // speed blur: streaks outwards at the edges of the view, the car itself stays sharp
    if (g.mot.w > 0.001 && g.qual.w > 0.5) {
        let v = in.uv - vec2<f32>(0.5, 0.48);
        let k = g.mot.w * smoothstep(0.18, 0.75, length(v * vec2<f32>(1.0, 0.8)));
        let j = hash21(in.pos.xy + 7.0);
        for (var i = 1; i <= 6; i++) {
            c += textureSampleLevel(hdr, post_s, uv - v * k * 0.07 * (f32(i) - j) / 6.0, 0.0).rgb;
        }
        c /= 7.0;
    }
    // dragged into the hole: everything smears in towards it
    if (g.warp_b.w > 0.001) {
        let v = uv - g.warp_a.xy;
        let j = hash21(in.pos.xy + 3.0);
        var acc = c;
        for (var i = 1; i <= 8; i++) {
            acc += textureSampleLevel(hdr, post_s, uv - v * g.warp_b.w * 0.16 * (f32(i) - j) / 8.0, 0.0).rgb;
        }
        c = acc / 9.0;
    }
    c += textureSampleLevel(bloom, post_s, uv, 0.0).rgb * select(0.045, 0.055, g.qual2.w > 0.5);
    // the sky going dark and strange round the strike
    c *= mix(vec3<f32>(1.0), g.tint.rgb, g.tint.w);

    // light shafts: march towards the sun through the bright-pass image
    let sc = g.view_proj * vec4<f32>(g.sun_dir.xyz, 0.0);
    if (sc.w > 0.05 && g.qual.z > 0.5) {
        let sun_uv = vec2<f32>(sc.x, -sc.y) / sc.w * 0.5 + 0.5;
        let off = length((sun_uv - 0.5) * 1.1);
        let vis = 1.0 - smoothstep(0.55, 1.1, off);
        if (vis > 0.0) {
            // Ultra marches twice as many, shorter steps: smoother shafts with no stepping
            let steps = select(26, 52, g.qual2.w > 0.5);
            let dv = (sun_uv - in.uv) / (f32(steps) + 2.0);
            var su = uv + dv * hash21(in.pos.xy);
            var acc = vec3<f32>(0.0);
            var w = 1.0;
            let decay = select(0.95, 0.975, g.qual2.w > 0.5);
            // only open sky casts rays. Sunlit leaves, gravel and paint are bright enough to pass a
            // brightness test too, and they used to throw rays out through the forest; with the
            // ambient occlusion's distance (60 km = sky) the test is exact, without it a much
            // higher threshold keeps all but the brightest sky out
            let use_depth = g.warp_c.y > 0.0;
            for (var k = 0; k < steps; k++) {
                let h = textureSampleLevel(hdr, post_s, su, 0.0).rgb;
                var open_sky = smoothstep(4.0, 8.0, h.r);
                if (use_depth) { open_sky = smoothstep(30000.0, 55000.0, textureSampleLevel(ao_t, post_s, su, 0.0).g) * smoothstep(1.6, 4.0, h.r); }
                acc += min(h, vec3<f32>(6.0)) * open_sky * w;
                w *= decay;
                su += dv;
            }
            c += acc / f32(steps) * 0.10 * vis * vec3<f32>(1.0, 0.9, 0.75);
        }
    }
    let q = in.uv - 0.5;
    c *= 1.0 - dot(q, q) * (0.45 + 1.2 * g.cine.y);
    // the flash: everything burns out to white, the middle first
    let wo = g.blast_d.w;
    if (wo > 0.0) {
        c = c * (1.0 + 6.0 * wo) + vec3<f32>(1.0, 0.97, 0.92) * 40.0 * wo * wo * (1.0 - 0.5 * length(q));
    }
    c *= 1.0 - gone;
    c *= 1.0 - 0.93 * ink;
    var o = tonemap(c, in.pos.xy);
    if (style_is(2.0)) {
        // film: grain, and cinema bars (2.39 : 1)
        o += (hash21(in.pos.xy * 0.61 + vec2<f32>(g.eye.w * 53.0, g.eye.w * 29.0)) - 0.5) * 0.018;
        let half = 0.5 * min(g.screen.x / g.screen.y / 2.39, 1.0);
        o *= step(abs(in.uv.y - 0.5), half);
    } else if (style_is(5.0)) {
        // the lines of an old screen
        let pitch = max(3.0, floor(g.screen.y / 270.0));
        o *= 0.86 + 0.14 * step(1.0, in.pos.y % pitch);
    }
    // film grain and the fade to black at the end of the cutscene
    if (g.cine.y > 0.0) {
        o += (hash21(in.pos.xy * 0.73 + vec2<f32>(g.eye.w * 91.0, g.eye.w * 37.0)) - 0.5) * g.cine.y;
    }
    o *= 1.0 - g.cine.w;
    return vec4<f32>(o, 1.0);
}
