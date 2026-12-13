// ---------------------------------------------------------------- the Doomsday strike (render/blast.rs)
// Soft puffs, premultiplied alpha: smoke both hides what is behind it and glows; glow puffs only add;
// the solid one is the black hole. Stretched puffs are capsules (beams, bolts, streaks).
// Lighting is worked out per corner (a corner sits on the puff's rim, so across the quad it shades
// like a ball lit from one side); the pixel shader shapes the puff and stirs the fire.
struct BOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec4<f32>,
    @location(1) lit: vec4<f32>,
    @location(2) emit: vec3<f32>,
    @location(3) ext: f32,
};

@vertex
fn vs_blast(@location(0) pos: vec3<f32>, @location(1) ctr: vec4<f32>, @location(2) uv: vec4<f32>, @location(3) alb: vec4<f32>, @location(4) emit: vec4<f32>, @location(5) ext: vec4<f32>) -> BOut {
    var o: BOut;
    o.clip = g.view_proj * vec4<f32>(pos, 1.0);
    o.uv = uv;
    o.ext = ext.x;
    let V = normalize(g.eye.xyz - ctr.xyz);
    let N = normalize((pos - ctr.xyz) / max(ctr.w * ext.x, 0.01) * 1.0 + V * 0.45);
    let L = g.sun_dir.xyz;
    let open = emit.w;
    let wrap = max(dot(N, L) * 0.6 + 0.4, 0.0);
    // the glow's light on the smoke round it
    let tf = g.blast_o.xyz - ctr.xyz;
    let df = length(tf);
    let fk = pow(1000.0 / max(df, 250.0), 2.0) * (0.2 + 0.8 * max(dot(N, tf / max(df, 1e-3)), 0.0));
    let light = g.sun_color.rgb * wrap * (0.12 + 0.88 * open) + ambient(N) * (0.30 + 0.45 * open) + g.blast_l.rgb * min(fk, 1.5);
    var col = alb.rgb * light;
    // distant haze, kept light: it must stand out kilometres away
    let dist = length(ctr.xyz - g.eye.xyz);
    let f = (1.0 - exp(-dist * 0.00022)) * select(1.0, 0.0, uv.w > 0.5);
    col = mix(col, horizon(ctr.xyz - g.eye.xyz) * 0.85, f);
    o.lit = vec4<f32>(col, alb.a);
    o.emit = emit.rgb * (1.0 - 0.4 * f);
    return o;
}

@fragment
fn fs_blast(in: BOut) -> @location(0) vec4<f32> {
    // a capsule: past the straight part, round ends one radius long
    let along = max(abs(in.uv.y) * in.ext - (in.ext - 1.0), 0.0);
    let p = vec2<f32>(in.uv.x, along);
    let r = length(p);
    if (r > 1.0) { discard; }
    if (in.uv.w > 2.5) {
        // a rock (or a tree's trunk or crown): hard, lumpy, lit like a ball
        let q2 = vec2<f32>(in.uv.x, in.uv.y * in.ext) * 1.7 + vec2<f32>(in.uv.z * 41.0, in.uv.z * 17.0);
        let n2 = vnoise(q2) * 0.6 + vnoise(q2 * 2.6 + 3.0) * 0.4;
        let edge = r + (n2 - 0.5) * 0.35;
        if (edge > 0.97) { discard; }
        let shade = 0.45 + 0.95 * smoothstep(0.2, 0.8, n2);
        let rim = smoothstep(0.6, 0.95, edge) * 0.35;
        return vec4<f32>(in.lit.rgb * shade * (1.0 - rim) + in.emit, 1.0);
    }
    if (in.uv.w > 1.5) {
        // the black hole: dead black, a thin hot rim where light skims round it
        let rim = smoothstep(0.86, 1.0, r);
        return vec4<f32>(in.emit * rim * rim, 1.0);
    }
    if (in.uv.w > 0.5) {
        // glow: a soft blob of light, nothing to hide what is behind
        let a = exp(-r * r * 3.2) * (1.0 - smoothstep(0.8, 1.0, r));
        return vec4<f32>(in.emit * a, 0.0);
    }
    let seed = in.uv.z;
    let t = g.eye.w;
    let q = vec2<f32>(in.uv.x, in.uv.y * in.ext) * 2.2 + vec2<f32>(seed * 41.0, seed * 17.0);
    // billows: big lumps, cauliflower detail on top, a fine grain
    let n = vnoise(q + vec2<f32>(t * 0.05, -t * 0.03)) * 0.50 + vnoise(q * 2.3 + vec2<f32>(9.2, 3.1)) * 0.30 + vnoise(q * 5.9 + 5.0) * 0.20;
    // a hard thing (the rocket) keeps its outline; smoke frays
    let fray = select(0.95, 0.12, in.ext > 1.5);
    let body = smoothstep(1.0, 0.62, r + (n - 0.5) * fray);
    let a = clamp(body * in.lit.a, 0.0, 1.0);
    // fire boils in the smoke: brightest in the folds, patchy at the edges
    let fire = in.emit * (0.25 + 1.6 * smoothstep(0.40, 0.85, n)) * smoothstep(1.0, 0.4, r);
    // lumps catch the light, the creases between them stay dark
    let shade = in.lit.rgb * (0.45 + 1.1 * smoothstep(0.25, 0.8, n));
    return vec4<f32>((shade + fire) * a, a);
}
