@group(1) @binding(0) var hdr: texture_2d<f32>;
@group(1) @binding(1) var bloom: texture_2d<f32>;
@group(1) @binding(2) var post_s: sampler;
struct PV { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_post(@builtin(vertex_index) i: u32) -> PV {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: PV;
    o.uv = uv;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}

@fragment
fn fs_post(in: PV) -> @location(0) vec4<f32> {
    var c = textureSampleLevel(hdr, post_s, in.uv, 0.0).rgb;
    // cutscene lens: red and blue pulled apart towards the edges after the flash and the shockwave
    let fringe = g.cine.x;
    if (fringe > 0.002) {
        let d = (in.uv - 0.5) * fringe * 0.018;
        c = vec3<f32>(textureSampleLevel(hdr, post_s, in.uv + d, 0.0).r, c.g, textureSampleLevel(hdr, post_s, in.uv - d, 0.0).b);
    }
    // supersampled (Ultra): four bilinear taps spread over the output pixel make a tent filter
    // across the extra source pixels, so nothing is skipped and edges come out smooth
    if (g.qual2.z > 1.01) {
        let o = 0.375 / g.screen.xy;
        c = (textureSampleLevel(hdr, post_s, in.uv + vec2<f32>(-o.x, -o.y), 0.0).rgb + textureSampleLevel(hdr, post_s, in.uv + vec2<f32>(o.x, -o.y), 0.0).rgb
           + textureSampleLevel(hdr, post_s, in.uv + vec2<f32>(-o.x, o.y), 0.0).rgb + textureSampleLevel(hdr, post_s, in.uv + vec2<f32>(o.x, o.y), 0.0).rgb) * 0.25;
    }
    // rendering below window resolution: a little sharpening wins back crispness
    if (g.screen.w > 0.01) {
        let t = 1.0 / vec2<f32>(textureDimensions(hdr));
        let bl = (textureSampleLevel(hdr, post_s, in.uv + vec2<f32>(t.x, 0.0), 0.0).rgb + textureSampleLevel(hdr, post_s, in.uv - vec2<f32>(t.x, 0.0), 0.0).rgb
                + textureSampleLevel(hdr, post_s, in.uv + vec2<f32>(0.0, t.y), 0.0).rgb + textureSampleLevel(hdr, post_s, in.uv - vec2<f32>(0.0, t.y), 0.0).rgb) * 0.25;
        c = max(c + clamp(c - bl, vec3<f32>(-0.4), vec3<f32>(0.4)) * g.screen.w, vec3<f32>(0.0));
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
            acc += textureSampleLevel(hdr, post_s, in.uv + vec2<f32>(cos(a), sin(a)) * r * rad, 0.0).rgb;
        }
        c = mix(c, acc / 40.0, smoothstep(0.0, 0.35, mb));
    }
    // speed blur: streaks outwards at the edges of the view, the car itself stays sharp
    if (g.mot.w > 0.001 && g.qual.w > 0.5) {
        let v = in.uv - vec2<f32>(0.5, 0.48);
        let k = g.mot.w * smoothstep(0.18, 0.75, length(v * vec2<f32>(1.0, 0.8)));
        let j = hash21(in.pos.xy + 7.0);
        for (var i = 1; i <= 6; i++) {
            c += textureSampleLevel(hdr, post_s, in.uv - v * k * 0.07 * (f32(i) - j) / 6.0, 0.0).rgb;
        }
        c /= 7.0;
    }
    c += textureSampleLevel(bloom, post_s, in.uv, 0.0).rgb * select(0.045, 0.055, g.qual2.w > 0.5);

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
            var uv = in.uv + dv * hash21(in.pos.xy);
            var acc = vec3<f32>(0.0);
            var w = 1.0;
            let decay = select(0.95, 0.975, g.qual2.w > 0.5);
            for (var k = 0; k < steps; k++) {
                acc += min(textureSampleLevel(hdr, post_s, uv, 0.0).rgb, vec3<f32>(6.0)) * smoothstep(1.6, 4.0, textureSampleLevel(hdr, post_s, uv, 0.0).r) * w;
                w *= decay;
                uv += dv;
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
    var o = tonemap(c, in.pos.xy);
    // film grain and the fade to black at the end of the cutscene
    if (g.cine.y > 0.0) {
        o += (hash21(in.pos.xy * 0.73 + vec2<f32>(g.eye.w * 91.0, g.eye.w * 37.0)) - 0.5) * g.cine.y;
    }
    o *= 1.0 - g.cine.w;
    return vec4<f32>(o, 1.0);
}
