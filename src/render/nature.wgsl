// ---------------------------------------------------------------- terrain
struct TOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) nxz: vec2<f32>,
};

@vertex
fn vs_terrain(@location(0) pos: vec3<f32>, @location(1) nxz: vec2<f32>) -> TOut {
    var o: TOut;
    o.wpos = pos;
    o.nxz = nxz;
    o.clip = g.view_proj * vec4<f32>(pos, 1.0);
    return o;
}

fn base_h(p: vec2<f32>) -> f32 {
    // grid units: g.sea.z is half the width of the map, g.sea.w the grid spacing
    let q = clamp((p + g.sea.z) / g.sea.w, vec2<f32>(0.0), vec2<f32>(2.0 * g.sea.z / g.sea.w - 0.01));
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let a = mix(textureLoad(base_tex, i, 0).r, textureLoad(base_tex, i + vec2<i32>(1, 0), 0).r, f.x);
    let b = mix(textureLoad(base_tex, i + vec2<i32>(0, 1), 0).r, textureLoad(base_tex, i + vec2<i32>(1, 1), 0).r, f.x);
    return mix(a, b, f.y);
}

// the finely meshed square around the car, where ruts are real geometry
@vertex
fn vs_patch(@location(0) pos: vec3<f32>) -> TOut {
    let p = g.patch_c.xy + pos.xz;
    let e = max(abs(pos.x), abs(pos.z));
    let k = 1.0 - smoothstep(g.patch_c.z - 3.0, g.patch_c.z - 0.3, e);
    let y = base_h(p) + deform_at(p).x * k - pos.y * 0.6;
    let n = normalize(vec3<f32>(base_h(p - vec2<f32>(1.0, 0.0)) - base_h(p + vec2<f32>(1.0, 0.0)), 2.0, base_h(p - vec2<f32>(0.0, 1.0)) - base_h(p + vec2<f32>(0.0, 1.0))));
    var o: TOut;
    o.wpos = vec3<f32>(p.x, y, p.y);
    o.nxz = n.xz;
    o.clip = g.view_proj * vec4<f32>(o.wpos, 1.0);
    return o;
}

// How much open sky a point on the ground sees: in six directions, how far up the terrain rises
// a few metres and a dozen metres away. Gullies, ditches, the inside of cuttings and the foot of
// slopes go darker in the shade, which gives the land its shape where the sun does not.
fn sky_vis(p: vec2<f32>, y: f32) -> f32 {
    var occ = 0.0;
    for (var k = 0; k < 6; k++) {
        let a = f32(k) * 1.047198 + 0.39;
        let d = vec2<f32>(cos(a), sin(a));
        let t1 = (base_h(p + d * 3.5) - y) / 3.5;
        let t2 = (base_h(p + d * 12.0) - y) / 12.0;
        let t = max(max(t1, t2), 0.0);
        occ += t * inverseSqrt(1.0 + t * t);
    }
    return clamp(1.0 - occ / 6.0 * 1.6, 0.25, 1.0);
}

// nearest cell: distance, random id, and the offset from its centre (which gives a smooth stone normal)
fn voro(p: vec2<f32>) -> vec4<f32> {
    let i = floor(p);
    let f = fract(p);
    var best = vec4<f32>(9.0, 0.0, 0.0, 0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let o = vec2<f32>(f32(x), f32(y));
            let h = hash21(i + o);
            let h2 = hash21(i + o + vec2<f32>(41.3, 17.7));
            let v = f - (o + vec2<f32>(h, h2) * 0.8 + 0.1);
            let d = length(v);
            if (d < best.x) { best = vec4<f32>(d, fract(h * 7.31 + h2), v); }
        }
    }
    return best;
}

@fragment
fn fs_patch(in: TOut) -> @location(0) vec4<f32> { return shade_ground(in); }

@fragment
fn fs_terrain(in: TOut) -> @location(0) vec4<f32> {
    let c = shade_ground(in);
    let e = abs(in.wpos.xz - g.patch_c.xy);
    if (max(e.x, e.y) < g.patch_c.z - 0.15) { discard; }
    return c;
}

// the test map: matt neutral grey, with faint 4 m lines so speed and distance can be read
fn shade_plate(in: TOut, V: vec3<f32>, dist: f32) -> vec4<f32> {
    let p = in.wpos.xz;
    let N = vec3<f32>(0.0, 1.0, 0.0);
    let w = max(fwidth(p), vec2<f32>(1e-4));
    let q = abs(fract(p / 4.0 + 0.5) - 0.5) * 4.0;
    let l = max(1.0 - smoothstep(0.02, 0.02 + w.x, q.x), 1.0 - smoothstep(0.02, 0.02 + w.y, q.y));
    let alb = vec3<f32>(0.18) * (1.0 - 0.3 * l * (1.0 - smoothstep(60.0, 220.0, dist)));
    let L = g.sun_dir.xyz;
    let sh = sun_shadow(in.wpos, N) * cloud_shadow(p);
    // the soft darkening under the car
    let rel = p - g.shadow_a.xy;
    let f = g.shadow_a.zw;
    let c = abs(vec2<f32>(dot(rel, vec2<f32>(-f.y, f.x)), dot(rel, f))) - (g.shadow_c.xy - vec2<f32>(0.5));
    let bd = length(max(c, vec2<f32>(0.0))) + min(max(c.x, c.y), 0.0) - 0.5;
    let under = 1.0 - g.shadow_b.w * (1.0 - smoothstep(-0.55, 0.45, bd)) * step(abs(in.wpos.y - g.shadow_b.z), 2.0);
    var albedo = alb;
    var rough = 0.7;
    var glow = vec3<f32>(0.0);
    let fade = 1.0 - smoothstep(60.0, 220.0, dist);
    if (style_is(1.0) || style_is(2.0) || style_is(3.0)) {
        // poured concrete: blotches, grit and 4 m expansion joints
        let grit = mix(0.5, vnoise(p * 23.0), 1.0 - smoothstep(8.0, 30.0, dist));
        albedo = vec3<f32>(0.20, 0.195, 0.185) * (0.82 + 0.36 * fbm(p * 0.21)) * (0.88 + 0.24 * grit) * (1.0 - 0.45 * l * fade);
        if (style_is(3.0)) {
            // just after rain: dark, with standing water
            let puddle = smoothstep(0.56, 0.66, fbm(p * 0.11 + 4.0));
            albedo *= mix(0.62, 0.35, puddle);
            rough = mix(0.34, 0.04, puddle);
        }
    } else if (style_is(4.0)) {
        let check = abs(floor(p.x / 4.0) + floor(p.y / 4.0)) % 2.0;
        albedo = mix(vec3<f32>(0.30, 0.30, 0.34), vec3<f32>(0.25, 0.25, 0.30), check * fade) * (1.0 - 0.8 * l * (1.0 - smoothstep(20.0, 60.0, dist)));
    } else if (style_is(5.0)) {
        albedo = vec3<f32>(0.012, 0.008, 0.025);
        rough = 0.12;
        // the neon grid, with its own soft halo, holding its brightness far out
        let line = max(1.0 - smoothstep(0.03, 0.03 + w.x, q.x), 1.0 - smoothstep(0.03, 0.03 + w.y, q.y));
        let halo = max(exp(-q.x * 6.0), exp(-q.y * 6.0));
        glow = vec3<f32>(0.10, 0.75, 1.6) * (line * 1.6 + halo * 0.22) * exp(-dist / 260.0);
    }
    var col = albedo * (g.sun_color.rgb * max(dot(N, L), 0.0) * sh + ambient(N) * under + headlight(in.wpos, N));
    col += g.sun_color.rgb * ggx(N, V, L, rough, 0.03) * 0.3 * sh;
    if (rough < 0.4) {
        let fr = 0.02 + 0.98 * pow(1.0 - max(dot(N, V), 0.0), 5.0);
        col += sky_full(reflect(-V, N)) * fr * (1.0 - rough * 2.0) * under;
    }
    col += glow * under;
    return vec4<f32>(apply_fog(col, in.wpos), 1.0);
}

fn shade_ground(in: TOut) -> vec4<f32> {
    let p = in.wpos.xz;
    let toeye = g.eye.xyz - in.wpos;
    let dist = length(toeye);
    let V = toeye / dist;
    let gt4 = textureSample(ground_tex, lin_samp, (p + g.sea.z + 0.5 * g.sea.w) / (2.0 * g.sea.z + g.sea.w));
    let gt = gt4.rgb;
    let snow = g.shadow_c.w;
    let d = gt.r * 12.75;
    let Nb = normalize(vec3<f32>(in.nxz.x, sqrt(max(1.0 - dot(in.nxz, in.nxz), 0.01)), in.nxz.y));
    if (g.dash.w > 0.5) { return shade_plate(in, V, dist); }

    // ---- tyre ruts
    let df = deform_at(p);
    let e1 = 0.07;
    var ruts = vec2<f32>(0.0);
    if (length(p - g.patch_c.xy) < 60.0) { ruts = vec2<f32>(deform_at(p + vec2<f32>(e1, 0.0)).x - deform_at(p - vec2<f32>(e1, 0.0)).x, deform_at(p + vec2<f32>(0.0, e1)).x - deform_at(p - vec2<f32>(0.0, e1)).x) / (2.0 * e1); }
    let N0 = normalize(Nb + vec3<f32>(-ruts.x, 0.0, -ruts.y) * 1.6);
    let rutd = smoothstep(0.004, 0.034, -df.x);
    let pile = smoothstep(0.003, 0.022, df.x);

    let nb = fbm(p * 0.03);
    let nm = fbm(p * 0.45);
    let ns = vnoise(p * 3.3);
    let nf = vnoise(p * 13.0);

    // ---- where the road is
    let packed_road_data = gt.b > 0.45 && d < 4.5;
    let packed_green = gt.g * 255.0;
    let canopy = select(gt.g, floor(packed_green / 16.0) / 15.0, packed_road_data);
    let de = d + (nm - 0.47) * 1.7;
    let road = 1.0 - smoothstep(3.5, 4.3, de);
    let verge = 1.0 - smoothstep(4.2, 6.2, de);
    let rw = (nm - 0.47) * 0.35;
    let rut = exp(-pow((d - 1.0 + rw) / 0.42, 2.0)) + 0.55 * exp(-pow((d - 2.15 + rw) / 0.38, 2.0));
    let loose = clamp(1.0 - rut, 0.0, 1.0);
    // tarmac: breaks up into patches where it fades into gravel, and has a ragged edge
    let asp = smoothstep(0.30, 0.62, gt.b + (nm - 0.47) * 0.55 + (ns - 0.5) * 0.18) * (1.0 - smoothstep(3.25, 3.85, d + (nm - 0.47) * 0.6 + (nf - 0.5) * 0.15));

    // ---- loose stones (three sizes) shape both colour and surface relief
    let near = clamp(1.0 - dist / 45.0, 0.0, 1.0);
    // (27 cell lookups each: only worth it where the stones can be seen)
    var v1 = vec4<f32>(9.0, 0.0, 0.0, 0.0);
    var v2 = v1;
    var v3 = v1;
    if (near > 0.0) {
        v1 = voro(p * 7.0);
        v2 = voro(p * 19.0);
        v3 = voro(p * 47.0);
    }
    let s1 = (1.0 - smoothstep(0.16, 0.36, v1.x)) * step(0.80, v1.y) * loose;
    let s2 = (1.0 - smoothstep(0.22, 0.46, v2.x)) * step(0.50, v2.y) * mix(0.35, 1.0, loose);
    let s3 = 1.0 - smoothstep(0.2, 0.6, v3.x);
    // mud holes: ragged-edged patches of dark, wet earth
    let mudk = smoothstep(0.22, 0.60, gt4.a + (nm - 0.47) * 0.7 + (ns - 0.5) * 0.25) * (1.0 - asp);
    let stony = max(road * (1.0 - asp), verge * 0.6) * near * (1.0 - mudk) * (1.0 - snow);

    // ---- materials
    var gravel = mix(vec3<f32>(0.235, 0.190, 0.140), vec3<f32>(0.315, 0.262, 0.200), ns) * (0.78 + 0.45 * nb);
    gravel = mix(gravel, gravel * vec3<f32>(0.72, 0.70, 0.68), clamp(rut, 0.0, 1.0) * 0.8);
    gravel *= 0.90 + 0.20 * nf;
    gravel *= mix(1.0, 0.72 + 0.50 * s3, near);
    gravel = mix(gravel, vec3<f32>(0.33, 0.31, 0.285) * (0.55 + 0.8 * fract(v2.y * 5.7)), s2 * stony * 0.8);
    gravel = mix(gravel, vec3<f32>(0.38, 0.36, 0.33) * (0.55 + 0.8 * fract(v1.y * 9.1)), s1 * stony);
    let dirt = vec3<f32>(0.155, 0.112, 0.074) * (0.7 + 0.6 * nm) * (0.85 + 0.3 * nf);
    var grass = mix(vec3<f32>(0.050, 0.080, 0.022), vec3<f32>(0.128, 0.142, 0.046), smoothstep(0.3, 0.65, nb + (nm - 0.47) * 0.5));
    grass *= (0.70 + 0.35 * ns + 0.30 * nf * clamp(1.0 - dist / 120.0, 0.0, 1.0));
    let litter = vec3<f32>(0.070, 0.048, 0.027) * (0.6 + 0.9 * ns);
    grass = mix(grass, litter, clamp(canopy * 1.1 + (nm - 0.6), 0.0, 0.85));
    var rockc = vec3<f32>(0.19, 0.18, 0.165) * (0.6 + 0.8 * fbm(vec2<f32>(p.x + p.y, in.wpos.y * 2.0) * 0.8));
    // sea cliffs: layered rock in bands, stained darker towards the waterline
    if (g.sea.y > 0.5) {
        let hy = in.wpos.y - g.sea.x;
        rockc *= (0.72 + 0.42 * vnoise(vec2<f32>(hy * 1.1 + nm * 2.0, (p.x - p.y) * 0.03))) * mix(0.55, 1.0, smoothstep(0.0, 6.0, hy));
    }
    grass = mix(grass, rockc, smoothstep(0.80, 0.68, N0.y + (nm - 0.47) * 0.15));
    var alb = mix(grass, dirt, verge);
    alb = mix(alb, gravel, road);
    // ---- tarmac: fine aggregate, darker repair patches, painted lines that wear away
    var tar = vec3<f32>(0.075, 0.074, 0.072) * (0.80 + 0.35 * nf + 0.18 * ns) * (0.85 + 0.3 * nb);
    tar = mix(tar, tar * 0.62, smoothstep(0.60, 0.66, fbm(p * 0.11 + vec2<f32>(13.0, 7.0))));
    tar = mix(tar, tar * 0.82, clamp(rut, 0.0, 1.0) * 0.6); // polished wheel tracks
    let wear = smoothstep(0.30, 0.55, nm + (nf - 0.5) * 0.3);
    let green_code = packed_green - floor(packed_green / 16.0) * 16.0;
    let dash_on = smoothstep(3.0, 12.0, green_code);
    let edge_line = 1.0 - smoothstep(0.055, 0.105, abs(d - 3.02));
    let centre_line = (1.0 - smoothstep(0.045, 0.085, d)) * dash_on;
    // Reflective edge lines stay continuous; the centre stripe follows the road's curve in dashes.
    let lines = clamp(edge_line + centre_line, 0.0, 1.0);
    tar = mix(tar, vec3<f32>(0.86, 0.84, 0.77), lines * (0.72 + 0.28 * wear) * smoothstep(0.78, 0.95, gt.b));
    alb = mix(alb, tar, asp);
    // sparse growth down the middle of the track
    let mid_g = (1.0 - smoothstep(0.05, 0.42, d)) * smoothstep(0.50, 0.66, nm + (nf - 0.5) * 0.2) * road * (1.0 - asp);
    alb = mix(alb, grass * 0.9, mid_g * 0.7);

    // mud: dark brown, glistening, with standing water in the hollows
    let mudc = vec3<f32>(0.120, 0.074, 0.038) * (0.72 + 0.55 * nm) * (0.88 + 0.24 * nf);
    alb = mix(alb, mudc, mudk);
    let mud_pool = mudk * smoothstep(0.52, 0.60, nb * 0.5 + nm * 0.5 + (nf - 0.5) * 0.04);

    // beaches: pale sand above the tide line, darker where the waves wash over it; cliffs stay rock
    var sand_wet = 0.0;
    if (g.sea.y > 0.5) {
        let hy = in.wpos.y - g.sea.x + (nm - 0.47) * 0.9 + (ns - 0.5) * 0.3;
        let sandk = (1.0 - smoothstep(2.0, 3.3, hy)) * (1.0 - road * 0.85) * (1.0 - asp) * smoothstep(0.66, 0.80, N0.y);
        var sandc = mix(vec3<f32>(0.40, 0.35, 0.25), vec3<f32>(0.47, 0.42, 0.31), ns) * (0.88 + 0.18 * nf) * (0.92 + 0.16 * nb);
        // ripples left by the tide, and shells and weed along the high-water line
        sandc *= 0.94 + 0.08 * sin(dot(p, vec2<f32>(0.9, 1.7)) + nm * 6.0);
        sand_wet = 1.0 - smoothstep(0.3, 0.9, hy);
        sandc = mix(sandc, sandc * vec3<f32>(0.55, 0.53, 0.50), sand_wet);
        sandc = mix(sandc, vec3<f32>(0.12, 0.11, 0.07), smoothstep(0.86, 0.95, vnoise(p * 0.8)) * (1.0 - smoothstep(0.08, 0.3, abs(hy - 1.1))));
        alb = mix(alb, sandc, sandk);
        sand_wet *= sandk;
    }

    // grass that has been driven over: the blades lie down and catch the light, so the track
    // shows as a paler, yellower sheen like a mown stripe rather than a dug rut
    let lawn = (1.0 - verge) * (1.0 - mudk) * (1.0 - snow) * (1.0 - smoothstep(0.80, 0.68, N0.y + (nm - 0.47) * 0.15));
    let pressed = smoothstep(0.02, 0.20, df.y) * lawn;
    alb = mix(alb, alb * vec3<f32>(1.30, 1.22, 0.85) + vec3<f32>(0.010, 0.008, 0.0), pressed * 0.6);
    // freshly turned earth: dark and damp in the rut, pale loose stuff thrown up beside it
    alb = mix(alb, alb * vec3<f32>(0.46, 0.41, 0.36), rutd * 0.95 * (1.0 - 0.5 * mudk) * (1.0 - 0.6 * lawn));
    alb = mix(alb, mix(mix(vec3<f32>(0.21, 0.155, 0.105), vec3<f32>(0.34, 0.28, 0.21), road), mudc * 1.25, mudk) * (0.7 + 0.6 * nf), pile * 0.75);

    // snow: deep and soft off the road, packed and greyer where cars have run, blue in the shadows of
    // ruts and bright where it has been thrown up; the road's stones peek through the wheel tracks
    if (snow > 0.0) {
        let fresh = vec3<f32>(0.50, 0.54, 0.60) * (0.92 + 0.10 * ns + 0.04 * nf);
        let packed = vec3<f32>(0.33, 0.33, 0.35) * (0.88 + 0.18 * ns);
        var sn = mix(fresh, packed, road * (0.70 + 0.30 * clamp(rut, 0.0, 1.0)));
        // a soft bank of ploughed snow along the shoulder
        sn = mix(sn, fresh * 1.06, (verge - road) * 0.6);
        // gravel shows through where the tracks are worn
        sn = mix(sn, gravel * 1.1, road * clamp(rut, 0.0, 1.0) * smoothstep(0.40, 0.70, ns + nf * 0.3) * 0.75);
        // rocks on steep ground stay bare
        let bare = smoothstep(0.74, 0.62, N0.y + (nm - 0.47) * 0.2) * (1.0 - road);
        sn = mix(sn, rockc, bare);
        sn = mix(sn, sn * vec3<f32>(0.62, 0.70, 0.86), rutd * 0.85);
        sn = mix(sn, fresh * 1.08, pile * 0.8);
        alb = mix(alb, sn, snow * (1.0 - asp * 0.85));
    }
    // rain darkens everything and collects in ruts and dips
    let wet = g.wx.y;
    let puddle = max(max(mud_pool, mudk * smoothstep(0.02, 0.05, -df.x)) * 0.85, wet * max(smoothstep(0.012, 0.030, -df.x), road * smoothstep(mix(0.56, 0.62, asp), mix(0.63, 0.66, asp), nb * 0.6 + nm * 0.4 + rut * 0.06)) * smoothstep(0.93, 0.985, Nb.y));
    alb *= 1.0 - wet * 0.42 * (1.0 - 0.6 * snow) - puddle * 0.25;
    // how damp the surface looks: rain, or mud that never dries
    let damp = max(max(wet, mudk * 0.75), sand_wet * 0.8);

    // ---- relief: stones tilt the normal away from their centres, dirt gets soft bumps
    var tilt = (v1.zw * s1 * 2.6 + v2.zw * s2 * 1.5 + v3.zw * s3 * 0.5) * stony;
    let bump = clamp(1.0 - dist / 50.0, 0.0, 1.0) * (1.0 - road * 0.6);
    tilt -= (vec2<f32>(vnoise((p + vec2<f32>(0.04, 0.0)) * 5.0), vnoise((p + vec2<f32>(0.0, 0.04)) * 5.0)) - vnoise(p * 5.0)) * bump * 1.6;
    var ripple = vec2<f32>(0.0);
    if (puddle > 0.0) { ripple = (vec2<f32>(vnoise(p * 9.0 + g.eye.w * 3.0), vnoise(p * 9.0 - g.eye.w * 3.0 + 40.0)) - 0.5) * 0.05 * g.wx.x; }
    let N = normalize(mix(N0 + vec3<f32>(tilt.x, 0.0, tilt.y), Nb + vec3<f32>(ripple.x, 0.0, ripple.y), puddle * 0.95));

    // ---- light
    let L = g.sun_dir.xyz;
    let baked = 1.0 - canopy * 0.75 * smoothstep(95.0, 135.0, dist);
    let sh = sun_shadow(in.wpos, N0) * baked * cloud_shadow(p);
    let nl = max(dot(N, L), 0.0) * smoothstep(-0.05, 0.1, dot(N0, L));
    // soft darkening underneath the car
    let rel = p - g.shadow_a.xy;
    let f = g.shadow_a.zw;
    let q = abs(vec2<f32>(dot(rel, vec2<f32>(-f.y, f.x)), dot(rel, f))) - (g.shadow_c.xy - vec2<f32>(0.5));
    let bd = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - 0.5;
    let under = 1.0 - g.shadow_b.w * (1.0 - smoothstep(-0.55, 0.45, bd)) * step(abs(in.wpos.y - g.shadow_b.z), 2.0);
    var skyv = 1.0;
    if (dist < 450.0) { skyv = mix(sky_vis(p, base_h(p)), 1.0, smoothstep(250.0, 450.0, dist)); }
    let ao = (1.0 - canopy * 0.45) * under * (1.0 - rutd * 0.35) * skyv;
    var col = alb * (g.sun_color.rgb * nl * sh + ambient(N) * ao + headlight(in.wpos, N));
    // dry ground has a faint sheen at grazing angles towards the sun
    col += g.sun_color.rgb * ggx(N, V, L, mix(mix(mix(0.78, 0.55, asp), 0.30, damp), 0.10, puddle), 0.03 + 0.02 * asp) * mix(0.25 + 0.25 * asp, 0.9, damp) * sh * max(0.35 + 0.65 * road, mudk);
    // snow sparkles a little at grazing angles
    col += g.sun_color.rgb * ggx(N, V, L, 0.35, 0.02) * 0.25 * snow * sh * step(0.985, vnoise(p * 60.0));
    let fres = 0.03 + 0.97 * pow(1.0 - max(dot(N, V), 0.0), 5.0);
    col += env(reflect(-V, N)) * fres * (damp * (0.22 + 0.25 * asp) * max(0.4 + 0.6 * road, mudk) + puddle * 0.85) * under;
    col = apply_fog(col, in.wpos);
    return vec4<f32>(col, 1.0);
}

// ---------------------------------------------------------------- trees, grass, rocks
struct PIn {
    @location(0) pos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) col: vec4<f32>,
    @location(3) ip: vec4<f32>,
    @location(4) yt: vec4<f32>,
};
struct POut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) col: vec3<f32>,
    @location(3) @interpolate(flat) kind: f32,
    @location(4) up: f32,
    @location(5) @interpolate(flat) base: vec3<f32>,
};

@vertex
fn vs_plant(i: PIn) -> POut {
    let c = cos(i.yt.x);
    let s = sin(i.yt.x);
    var sc = i.ip.w;
    let kind = i.col.w;
    if (kind > 1.5 && kind < 2.5) {
        let far = max(g.qual2.x, 1.0);
        sc *= 1.0 - smoothstep(55.0 * far, 85.0 * far, length(i.ip.xyz - g.eye.xyz));
        // mostly buried under snow
        sc *= 1.0 - 0.85 * g.shadow_c.w;
    }
    var lp = vec3<f32>(i.pos.x * c + i.pos.z * s, i.pos.y, -i.pos.x * s + i.pos.z * c) * sc;
    if (kind > 1.5 && kind < 2.5) {
        // squashed where a wheel has run over it: the blades are bent over and pressed flat along
        // the ground (splayed out from the tuft, with a lean of their own), not cut short
        let df = deform_at(i.ip.xz);
        let squash = max(smoothstep(0.02, 0.16, df.y), smoothstep(0.004, 0.02, -df.x));
        if (squash > 0.0) {
            let lean = vec2<f32>(cos(i.yt.x * 3.7), sin(i.yt.x * 3.7));
            let out = normalize(lp.xz + lean * 0.06 + vec2<f32>(1e-4, 0.0));
            let h = max(lp.y, 0.0);
            lp = vec3<f32>(lp.x + out.x * h * 0.9 * squash, mix(lp.y, 0.012 + h * 0.08, squash), lp.z + out.y * h * 0.9 * squash);
        }
    }
    lp += sway(i.ip.xyz, lp, kind, g.eye.w);
    var o: POut;
    o.wpos = i.ip.xyz + lp;
    o.nrm = vec3<f32>(i.nrm.x * c + i.nrm.z * s, i.nrm.y, -i.nrm.x * s + i.nrm.z * c);
    var t = i.yt.yzw;
    if (kind < 0.5) { t = vec3<f32>(1.0); }
    o.col = i.col.rgb * t;
    o.kind = kind;
    o.up = lp.y;
    o.base = i.ip.xyz;
    o.clip = g.view_proj * vec4<f32>(o.wpos, 1.0);
    return o;
}

@fragment
fn fs_plant(in: POut) -> @location(0) vec4<f32> {
    let N = normalize(in.nrm);
    let V = normalize(g.eye.xyz - in.wpos);
    let L = g.sun_dir.xyz;
    let sh = sun_shadow(in.wpos, N) * cloud_shadow(in.wpos.xz);
    let ndl = dot(N, L);
    var direct = max(ndl, 0.0);
    var ao = 1.0;
    var glow = vec3<f32>(0.0);
    let back = pow(max(dot(V, -L), 0.0), 3.0);
    var alb = in.col;
    if (in.kind > 0.5 && in.kind < 1.5) {
        // break up the flat facets: clusters of lighter and darker needles / leaves
        let q = in.wpos * vec3<f32>(2.3, 3.1, 2.3);
        alb *= 0.80 + 0.32 * vnoise(q.xz + q.y) + 0.14 * vnoise(q.zx * 3.1 - q.y * 2.0);
        // a crown is lit as one soft, rounded mass rather than as its flat facets: bend each
        // facet's normal towards "out from the trunk", and let the faces that look back in
        // towards the trunk sit in the crown's own shade
        let rel = in.wpos - in.base;
        let out_dir = normalize(vec3<f32>(rel.x, 0.0, rel.z) + vec3<f32>(1e-4, 0.0, 0.0));
        let Ns = normalize(N * 0.55 + normalize(out_dir + vec3<f32>(0.0, 0.55, 0.0)) * 0.45);
        let sl = dot(Ns, L);
        direct = max((sl + 0.3) / 1.3, 0.0);
        let inward = smoothstep(-0.6, 0.4, dot(N, out_dir) + N.y * 0.6);
        let reach = smoothstep(0.3, 2.2, length(rel.xz));
        ao = (0.45 + 0.55 * smoothstep(0.0, 6.0, in.up)) * mix(0.62, 1.0, inward) * mix(0.8, 1.0, reach);
        // sun shining through the leaves: strongest at the thin outer edge of the crown
        glow = in.col * vec3<f32>(1.25, 1.35, 0.45) * (max(-sl, 0.0) * 0.30 + back * (0.45 + 0.35 * reach));
        // a soft waxy sheen on the sunny side
        glow += vec3<f32>(0.6, 0.65, 0.5) * ggx(Ns, V, L, 0.55, 0.04) * 0.08 * max(sl, 0.0);
    } else if (in.kind > 1.5 && in.kind < 2.5) {
        direct = 0.55 + 0.3 * max(L.y, 0.0);
        ao = 0.35 + 0.65 * smoothstep(0.0, 0.35, in.up);
        // tips a touch fresher and paler than the bases, varying tuft to tuft
        alb *= mix(vec3<f32>(1.0), vec3<f32>(0.92, 1.08, 0.9), smoothstep(0.1, 0.4, in.up) * vnoise(in.base.xz * 0.35));
        glow = in.col * vec3<f32>(1.4, 1.25, 0.5) * back * 0.55;
    }
    if (in.kind < 0.5) {
        // bark: fine vertical grain
        alb *= 0.82 + 0.3 * vnoise(vec2<f32>(atan2(in.nrm.z, in.nrm.x) * 6.0, in.wpos.y * 9.0));
    }
    // snow settles on everything that faces up
    if (g.shadow_c.w > 0.0) {
        let lie = select(0.85, 0.65, in.kind > 0.5 && in.kind < 1.5);
        let cover = g.shadow_c.w * smoothstep(0.10, 0.65, N.y + (vnoise(in.wpos.xz * 1.7 + in.wpos.y) - 0.5) * 0.5) * lie;
        alb = mix(alb, vec3<f32>(0.50, 0.54, 0.60), cover);
    }
    var col = alb * (g.sun_color.rgb * direct * sh + ambient(N) * ao + headlight(in.wpos, N) * 0.8) + glow * g.sun_color.rgb * sh * (1.0 - 0.6 * g.shadow_c.w);
    col = apply_fog(col, in.wpos);
    return vec4<f32>(col, 1.0);
}

// ---------------------------------------------------------------- dust
// A cloud is hundreds of big, overlapping, see-through quads, so every pixel of it is shaded many
// times over. All the lighting (shadow map, clouds, fog) is the same across a puff, so it is worked
// out once per corner here instead of once per pixel and layer; the pixel shader only shapes the puff.
struct DOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) col: vec3<f32>,
    @location(1) uva: vec4<f32>,
};

@vertex
fn vs_dust(@location(0) pos: vec3<f32>, @location(1) uva: vec4<f32>) -> DOut {
    var o: DOut;
    o.uva = uva;
    o.clip = g.view_proj * vec4<f32>(pos, 1.0);
    let V = normalize(g.eye.xyz - pos);
    let fwd = pow(max(dot(V, -g.sun_dir.xyz), 0.0), 4.0);
    let sh = sun_shadow(pos, vec3<f32>(0.0, 1.0, 0.0)) * cloud_shadow(pos.xz);
    let lit = g.sun_color.rgb * sh * (0.45 + 0.9 * fwd + 0.25 * uva.y) + ambient(vec3<f32>(0.0, 1.0, 0.0)) + headlight(pos, V) * 0.6;
    let spray = uva.w <= -3.0;
    let fire = uva.w < -1.5 && uva.w > -2.5;
    let tire_smoke = uva.w < 0.0 && !fire && !spray;
    let earth = mix(vec3<f32>(0.36, 0.295, 0.225), vec3<f32>(0.30, 0.28, 0.26), g.wx.y);
    let rubber_smoke = vec3<f32>(0.33, 0.34, 0.36) * (0.78 + 0.22 * g.wx.y);
    let flame = vec3<f32>(1.0, 0.16, 0.018) * (2.0 + 4.0 * (1.0 - uva.y));
    let water_white = vec3<f32>(0.92, 0.96, 1.0) * (lit * 0.8 + vec3<f32>(0.10));
    o.col = apply_fog(select(select(select(earth, rubber_smoke, tire_smoke), flame, fire) * lit, water_white, spray), pos);
    return o;
}

@fragment
fn fs_dust(in: DOut) -> @location(0) vec4<f32> {
    let r = length(in.uva.xy);
    let q = in.uva.xy * 1.6 + vec2<f32>(min(abs(in.uva.w), 1.0) * 37.0, min(abs(in.uva.w), 1.0) * 11.0);
    let n = vnoise(q) * 0.62 + vnoise(q * 2.03 + vec2<f32>(17.1, 9.2)) * 0.38;
    var body = smoothstep(1.0, 0.15, r + (n - 0.5) * 0.85);
    if (in.uva.w <= -3.0 && in.uva.w > -5.0) { body = smoothstep(1.0, 0.55, r); }
    return vec4<f32>(in.col, clamp(body * in.uva.z * (1.0 - 0.45 * g.wx.y), 0.0, 1.0));
}

// ---------------------------------------------------------------- rain
struct ROut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) u: vec2<f32>,
};

@vertex
fn vs_rain(@builtin(vertex_index) vi: u32) -> ROut {
    let k = f32(vi / 6u);
    var c = array<vec2<f32>, 6>(vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let q = c[vi % 6u];
    let h = vec3<f32>(hash21(vec2<f32>(k, 1.7)), hash21(vec2<f32>(k, 5.3)), hash21(vec2<f32>(k, 9.1)));
    let box = 18.0;
    let fall = vec3<f32>(1.2, -9.5 - 2.0 * h.x, 0.6);
    let p = g.eye.xyz + (fract(h + fall * g.eye.w / box - g.eye.xyz / box) - 0.5) * box;
    // drops smear along their motion relative to the camera
    let rel = fall - g.mot.xyz;
    let ax = rel * 0.016;
    let V = normalize(p - g.eye.xyz);
    let side = normalize(cross(ax, V)) * 0.0045;
    var o: ROut;
    o.wpos = p + ax * q.y + side * q.x;
    o.u = q;
    o.clip = g.view_proj * vec4<f32>(o.wpos, 1.0);
    if (length(p - g.eye.xyz) < mix(0.8, 1.9, g.patch_c.w)) { o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0); }
    return o;
}

@fragment
fn fs_rain(in: ROut) -> @location(0) vec4<f32> {
    let col = horizon(in.wpos - g.eye.xyz) * 1.1 + headlight(in.wpos, normalize(g.eye.xyz - in.wpos)) * 0.8;
    return vec4<f32>(col, 0.30 * (1.0 - abs(in.u.x)) * g.wx.x);
}

// ---------------------------------------------------------------- best-lap ghost
@fragment
fn fs_ghost(in: MOut) -> @location(0) vec4<f32> {
    let N = normalize(in.nrm);
    let V = normalize(g.eye.xyz - in.wpos);
    let f = pow(1.0 - abs(dot(N, V)), 2.0);
    let near = smoothstep(4.0, 12.0, length(in.wpos - g.eye.xyz));
    return vec4<f32>(vec3<f32>(0.15, 0.75, 1.3) * (0.5 + 2.0 * f), (0.16 + 0.45 * f) * near);
}
