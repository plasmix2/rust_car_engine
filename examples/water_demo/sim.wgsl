// Compute passes: the ripple field around the car, and the spray particles.

// ------------------------------------------------------------------ ripples
// A wave-equation height field on a square window of texels that follows the car. Texels are
// addressed by world position modulo the window size, so moving the window costs nothing: texels
// that wrap round to new ground start flat.
struct Stamp {
    a: vec4<f32>, // world x, z, radius, push (m/s of surface pushed down; < 0 lifts)
    b: vec4<f32>, // foam per second, unused...
};
struct RU {
    origin: vec2<i32>,
    prev: vec2<i32>,
    n: i32,
    nstamps: i32,
    c2: f32,
    damp: f32,
    dt: f32,
    cell: f32,
    foam_keep: f32,
    pad: f32,
    stamps: array<Stamp, 32>,
};
@group(0) @binding(0) var<uniform> ru: RU;
@group(0) @binding(1) var rsrc: texture_2d<f32>;
@group(0) @binding(2) var rdst: texture_storage_2d<rgba16float, write>;

fn inside(w: vec2<i32>, o: vec2<i32>) -> bool {
    let r = w - o;
    return r.x >= 0 && r.y >= 0 && r.x < ru.n && r.y < ru.n;
}
fn rval(w: vec2<i32>) -> vec4<f32> {
    if (!inside(w, ru.prev) || !inside(w, ru.origin)) { return vec4<f32>(0.0); }
    let s = ((w % ru.n) + ru.n) % ru.n;
    return textureLoad(rsrc, s, 0);
}

@compute @workgroup_size(8, 8)
fn cs_ripple(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = ru.n;
    let s = vec2<i32>(id.xy);
    if (s.x >= n || s.y >= n) { return; }
    // which world texel this storage texel holds now
    let w = ru.origin + (((s - ru.origin) % n) + n) % n;
    let c = rval(w);
    let lap = rval(w + vec2<i32>(1, 0)).x + rval(w - vec2<i32>(1, 0)).x + rval(w + vec2<i32>(0, 1)).x + rval(w - vec2<i32>(0, 1)).x - 4.0 * c.x;
    var h = c.x + (c.x - c.y) * ru.damp + ru.c2 * lap;
    // a little smoothing kills the checkerboard the scheme leaves behind fast sources
    h = mix(h, c.x + lap * 0.25, 0.02);
    var foam = c.z * ru.foam_keep;
    let p = (vec2<f32>(w) + 0.5) * ru.cell;
    for (var i = 0; i < ru.nstamps; i++) {
        let st = ru.stamps[i];
        let d = distance(p, st.a.xy);
        if (d < st.a.z) {
            let k = 1.0 - (d / st.a.z) * (d / st.a.z);
            h -= st.a.w * k * k * ru.dt;
            foam += st.b.x * k * ru.dt;
        }
    }
    // water churned hard (moving up or down fast) turns white and stays so for a while; gentle
    // rings spreading out do not
    let vy = abs(h - c.x) / ru.dt;
    foam += clamp((vy - 0.9) * 0.6, 0.0, 0.5) * ru.dt * 4.0;
    h = clamp(h, -0.5, 0.5);
    textureStore(rdst, s, vec4<f32>(h, c.x, clamp(foam, 0.0, 1.5), 0.0));
}

// ------------------------------------------------------------------ particles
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
struct Emitter {
    a: vec4<f32>, // position, first spawn index of this emitter
    b: vec4<f32>, // velocity, random spread (m/s)
    c: vec4<f32>, // kind, size, life, growth over life
    d: vec4<f32>, // count, size jitter 0..1, position jitter (m), extra upward kick (m/s)
};
struct PU {
    dt: f32,
    time: f32,
    head: u32,
    nspawn: u32,
    wind: vec4<f32>,
    nemit: u32,
    maxp: u32,
    pad0: u32,
    pad1: u32,
    emit: array<Emitter, 48>,
};
@group(0) @binding(0) var<uniform> pu: PU;
@group(0) @binding(1) var<storage, read_write> ps: array<Particle>;
@group(0) @binding(2) var p_height: texture_2d<f32>;
@group(0) @binding(3) var p_water: texture_2d<f32>;

fn phash(n: u32) -> f32 {
    var x = n;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return f32(x & 0xffffffu) / 16777216.0;
}

const PHALF: f32 = 512.0;
const PN: i32 = 1025;
fn p_texel(p: vec2<f32>) -> vec2<i32> {
    return clamp(vec2<i32>(floor(p + PHALF)), vec2<i32>(0), vec2<i32>(PN - 1));
}

@compute @workgroup_size(64)
fn cs_spawn(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= pu.nspawn) { return; }
    var e = pu.emit[0];
    for (var k = 0u; k < pu.nemit; k++) {
        let ek = pu.emit[k];
        if (f32(i) >= ek.a.w && f32(i) < ek.a.w + ek.d.x) { e = ek; break; }
    }
    let seed = i * 9781u + u32(pu.time * 1000.0) * 6271u;
    let r = vec3<f32>(phash(seed), phash(seed + 1u), phash(seed + 2u)) * 2.0 - 1.0;
    let r2 = vec3<f32>(phash(seed + 3u), phash(seed + 4u), phash(seed + 5u)) * 2.0 - 1.0;
    var p: Particle;
    p.pos = e.a.xyz + r * e.d.z;
    p.vel = e.b.xyz + r2 * e.b.w + vec3<f32>(0.0, phash(seed + 6u) * e.d.w, 0.0);
    p.age = 0.0;
    p.life = e.c.z * (0.6 + 0.8 * phash(seed + 7u));
    p.size = e.c.y * (1.0 + (phash(seed + 8u) * 2.0 - 1.0) * e.d.y);
    p.kind = e.c.x;
    p.seed = phash(seed + 9u);
    p.grow = e.c.w;
    ps[(pu.head + i) % pu.maxp] = p;
}

@compute @workgroup_size(64)
fn cs_update(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= pu.maxp) { return; }
    var p = ps[i];
    if (p.age >= p.life) { return; }
    let dt = pu.dt;
    let kind = i32(p.kind + 0.5);
    let t = p_texel(p.pos.xz);
    let wtex = textureLoad(p_water, t, 0);
    let ground = textureLoad(p_height, t, 0).r;
    let has_water = wtex.x > -999.0;
    let level = select(-1000.0, wtex.x, has_water);
    switch kind {
        case 0, 1: {
            let drag = select(0.35, 1.1, kind == 1);
            p.vel.y -= 9.81 * dt;
            p.vel += (pu.wind.xyz - p.vel) * (1.0 - exp(-drag * dt));
            p.pos += p.vel * dt;
            if ((p.pos.y < level && p.vel.y < 0.0) || p.pos.y < ground) { p.age = p.life; }
        }
        case 2: {
            p.vel += (pu.wind.xyz + vec3<f32>(0.0, 0.25, 0.0) - p.vel) * (1.0 - exp(-1.6 * dt));
            p.pos += p.vel * dt;
            p.pos.y = max(p.pos.y, max(level, ground) + 0.2);
        }
        case 3: {
            // bubbles rise and wobble, and are gone at the surface
            p.vel.y += (1.1 + p.seed * 0.6 - p.vel.y) * min(dt * 3.0, 1.0);
            p.vel.x = sin(p.age * 9.0 + p.seed * 40.0) * 0.25;
            p.vel.z = cos(p.age * 7.0 + p.seed * 25.0) * 0.25;
            p.pos += p.vel * dt;
            if (p.pos.y > level - 0.04 || !has_water) { p.age = p.life; }
        }
        default: {
            // foam rides the surface, drifts with the current and spreads
            p.vel *= exp(-0.9 * dt);
            p.pos += (p.vel + vec3<f32>(wtex.y, 0.0, wtex.z) * 0.8) * dt;
            if (has_water) { p.pos.y = level + 0.035; } else { p.age = p.life; }
        }
    }
    p.age += dt;
    ps[i] = p;
}
