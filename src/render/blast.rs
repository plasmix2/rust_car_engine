//! The Doomsday's warhead going off: the fireball, the shockwave running out over the ground, the
//! condensation dome, the dust skirt and the mushroom cloud that climbs out of it all, plus the
//! cutscene that films it.
//!
//! Everything here is a pure function of time since the detonation, so any moment of the blast can
//! be drawn (or screenshotted) on its own, and every player in a room sees the same cloud. The cloud
//! is a few thousand big soft puffs (see `fs_blast` in blast.wgsl): smoke ones lit by the sun and the
//! fireball, glowing ones that only add light.
use glam::{Quat, Vec3, vec3};

/// One soft sphere of smoke or glow.
#[derive(Clone, Copy, Debug)]
pub struct Puff {
    pub pos: Vec3,
    /// radius, metres
    pub size: f32,
    /// smoke colour, before lighting
    pub alb: Vec3,
    /// 0 = only light, 1 = opaque smoke
    pub alpha: f32,
    /// light it gives off (HDR)
    pub emit: Vec3,
    /// 0 smoke, 1 glow (no smoke, a soft additive blob)
    pub glow: bool,
    /// 0 = buried in the cloud, 1 = out in the sun
    pub open: f32,
    pub seed: f32,
}

/// Seconds from pressing the button to the flash: the slow-motion arming shot.
pub const ARM: f32 = 2.6;
/// The whole cutscene, arming included.
pub const LENGTH: f32 = 24.5;
/// How fast the shockwave runs out over the ground, m/s.
pub const SHOCK_SPEED: f32 = 330.0;
/// Within this distance of the blast a car is wrecked and thrown.
pub const KILL_RADIUS: f32 = 450.0;
/// Players this far away still see (and hear) it.
pub const SEEN_RADIUS: f32 = 6000.0;

fn hash(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B).rotate_left(13);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Black-body-ish colour for heat 0..1: dull red, orange, yellow, white.
pub fn heat_color(h: f32) -> Vec3 {
    let h = h.clamp(0.0, 1.0);
    let stops = [(0.0, vec3(0.35, 0.03, 0.0)), (0.3, vec3(1.0, 0.22, 0.02)), (0.6, vec3(1.0, 0.55, 0.12)), (0.85, vec3(1.0, 0.86, 0.55)), (1.0, vec3(1.0, 0.97, 0.92))];
    for w in stops.windows(2) {
        if h <= w[1].0 {
            return w[0].1.lerp(w[1].1, (h - w[0].0) / (w[1].0 - w[0].0));
        }
    }
    stops[4].1
}

/// How big the blast is drawn on a map `half` metres across (each way): full size on the open
/// world, smaller on a stage, so the camera can stand back far enough to take it all in.
pub fn scale_for(half: f32) -> f32 {
    (half / 1000.0).clamp(0.65, 1.0)
}

/// Radius of the fireball, metres.
pub fn fireball_radius(t: f32) -> f32 {
    15.0 + 165.0 * (1.0 - (-2.0 * t.max(0.0)).exp())
}
/// Height of the fireball (later the cap of the mushroom) above the ground zero.
pub fn cap_height(t: f32) -> f32 {
    let t = t.max(0.0);
    fireball_radius(t) * 0.85 + 820.0 * (1.0 - (-t / 7.5).exp())
}
/// The ring of the mushroom's cap: (distance of the tube from the stem, tube radius) and how far the
/// fireball has turned into a ring (0..1).
pub fn cap_ring(t: f32) -> (f32, f32, f32) {
    let rf = fireball_radius(t);
    let m = smooth(1.0, 5.0, t);
    let a = m * (0.75 * rf + 13.0 * t + 50.0);
    let b = rf * (1.0 - 0.45 * m) + 3.0 * t * m;
    (a, b, m)
}
/// How hot the fireball still is, 0..1.
pub fn heat(t: f32) -> f32 {
    (-t.max(0.0) / 2.4).exp()
}
/// How far the shockwave has run.
pub fn shock_radius(t: f32) -> f32 {
    SHOCK_SPEED * t.max(0.0)
}

/// Light the fireball throws at a point `d` metres away (HDR colour), for the ambient glare.
pub fn light_at(t: f32, d: f32) -> Vec3 {
    if t < 0.0 {
        return Vec3::ZERO;
    }
    let h = heat(t);
    let k = (1000.0 / d.max(300.0)).powi(2);
    let flash = 60.0 * (-t * 5.0).exp();
    heat_color(h) * (flash + 2.5 * h * h + 0.3 * h) * k.min(3.0)
}

/// All the puffs at `t` seconds after the detonation at `o` (on the ground), drawn at `scale`
/// (see `scale_for`). `ground` gives the height of the land, so the dust hugs it.
pub fn puffs(o: Vec3, t: f32, scale: f32, ground: &dyn Fn(f32, f32) -> f32, out: &mut Vec<Puff>) {
    out.clear();
    if t < 0.0 {
        return;
    }
    // worked out at full size round `o`, then shrunk onto the land
    let s = scale.max(0.05);
    let ground_n = |x: f32, z: f32| o.y + (ground(o.x + (x - o.x) * s, o.z + (z - o.z) * s) - o.y) / s;
    full_size(o, t, &ground_n, out);
    if s != 1.0 {
        for p in out.iter_mut() {
            p.pos = o + (p.pos - o) * s;
            p.size *= s;
        }
    }
}

fn full_size(o: Vec3, t: f32, ground: &dyn Fn(f32, f32) -> f32, out: &mut Vec<Puff>) {
    let tau = std::f32::consts::TAU;
    let golden = 2.399_963_2;
    let h = heat(t);
    let rf = fireball_radius(t);
    let hc = cap_height(t);
    let (ra, rb, m) = cap_ring(t);
    let centre = o + Vec3::Y * hc;
    let fade_in = smooth(0.0, 0.08, t);
    // smoke darkens with soot early and pales to grey-tan as it cools and rises
    let soot = vec3(0.075, 0.062, 0.055).lerp(vec3(0.40, 0.35, 0.31), smooth(2.0, 10.0, t));

    // ---- the fireball, rolling over into the mushroom's cap
    let n_cap = 460;
    let roll = 0.30 * m;
    for i in 0..n_cap {
        let ui = i as u32;
        let th = i as f32 * golden + hash(ui, 1) * 0.3;
        let v = (i as f32 + 0.5) / n_cap as f32;
        // poloidal angle round the tube: spread evenly, then rolling up the outside and in over the top
        let mut ph = (1.0 - 2.0 * v).acos() * if hash(ui, 2) < 0.5 { 1.0 } else { -1.0 } + std::f32::consts::FRAC_PI_2;
        ph += roll * t * (0.8 + 0.4 * hash(ui, 3));
        let q = 0.45 + 0.55 * hash(ui, 4).sqrt();
        let (sp, cp) = ph.sin_cos();
        let flat = 1.0 - 0.38 * m;
        let rr = ra + q * rb * cp;
        let pos = centre + vec3(th.cos() * rr, q * rb * sp * flat, th.sin() * rr);
        // inside and underneath keep their heat longest: the glowing heart under the cap
        let inner = 1.0 - q;
        let under = (-sp).max(0.0) * m;
        let hi = (-t / (1.4 + 4.0 * inner + 2.6 * under)).exp();
        let glow_k = smooth(0.04, 0.35, hi);
        let emit = heat_color(hi) * (1.5 + 80.0 * hi.powi(3)) * glow_k;
        let top = (sp * 0.5 + 0.5) * (0.6 + 0.4 * q);
        out.push(Puff {
            pos,
            size: rb * (0.42 + 0.22 * hash(ui, 5)) * (0.85 + 0.3 * q) + 6.0,
            alb: soot * (0.85 + 0.3 * hash(ui, 6)),
            alpha: (0.62 + 0.25 * hash(ui, 7)) * fade_in,
            emit,
            glow: false,
            open: top,
            seed: hash(ui, 8),
        });
    }
    // the crown: once the cap has rolled into a ring, its middle stays piled up with smoke
    if m > 0.05 {
        for i in 0..90 {
            let ui = 7000 + i as u32;
            let th = i as f32 * golden;
            let d = ra * hash(ui, 1).sqrt();
            let pos = centre + vec3(th.cos() * d, rb * (0.15 + 0.45 * hash(ui, 2)) * (1.0 - 0.38 * m), th.sin() * d);
            let hi = (-t / 1.6).exp();
            out.push(Puff {
                pos,
                size: rb * (0.55 + 0.2 * hash(ui, 3)),
                alb: soot * (0.9 + 0.25 * hash(ui, 4)),
                alpha: 0.7 * m,
                emit: heat_color(hi) * (1.0 + 30.0 * hi.powi(3)) * smooth(0.04, 0.3, hi),
                glow: false,
                open: 0.85,
                seed: hash(ui, 5),
            });
        }
    }
    // the heart of the fireball shines through it all
    out.push(Puff { pos: centre, size: rf * 1.25, alb: Vec3::ZERO, alpha: 0.0, emit: heat_color(h) * (40.0 * h * h * h + 2.0 * h), glow: true, open: 1.0, seed: 0.5 });

    // ---- the flash: a huge bloom of white light that fades in a second
    let flash = (-t * 4.0).exp();
    if flash > 0.01 {
        out.push(Puff { pos: o + Vec3::Y * rf * 0.6, size: 300.0 + 2600.0 * flash, alb: Vec3::ZERO, alpha: 0.0, emit: vec3(1.0, 0.95, 0.85) * 18.0 * flash, glow: true, open: 1.0, seed: 0.1 });
    }

    // ---- the stem, drawn up out of the dust into the cap
    let stem_a = smooth(0.8, 3.0, t);
    if stem_a > 0.0 {
        let top = (hc - rb * 0.55).max(1.0);
        let n = 170;
        for i in 0..n {
            let ui = 1000 + i as u32;
            let s = (hash(ui, 1) + t * 0.07).fract();
            let y = s * top;
            let base_r = 26.0 + 5.0 * t;
            let r = base_r * (1.0 + 2.4 * (1.0 - s).powi(6) + 1.2 * s.powi(4) * m);
            let th = hash(ui, 2) * tau + t * 0.15;
            let off = r * hash(ui, 3).sqrt() * 0.8;
            let pos = o + vec3(th.cos() * off, y, th.sin() * off);
            let end = smooth(0.0, 0.07, s) * smooth(1.0, 0.85, s);
            let hot = heat(t * 1.3) * (1.0 - s).powi(2);
            out.push(Puff {
                pos,
                size: r * (0.75 + 0.35 * hash(ui, 4)),
                alb: vec3(0.30, 0.24, 0.19) * (0.9 + 0.25 * hash(ui, 5)),
                alpha: 0.62 * stem_a * end,
                emit: heat_color(hot) * 6.0 * hot,
                glow: false,
                open: 0.35 + 0.4 * s,
                seed: hash(ui, 6),
            });
        }
    }

    // ---- the dust skirt boiling out round ground zero
    let skirt_a = smooth(0.3, 1.6, t);
    if skirt_a > 0.0 {
        let reach = 380.0 * (1.0 - (-t / 3.2).exp());
        for i in 0..220 {
            let ui = 3000 + i as u32;
            let th = i as f32 * golden;
            let d = reach * (0.25 + 0.75 * hash(ui, 1).sqrt());
            let (x, z) = (o.x + th.cos() * d, o.z + th.sin() * d);
            let size = 34.0 + 26.0 * hash(ui, 2) + 4.5 * t;
            let pos = vec3(x, ground(x, z) + size * (0.35 + 0.5 * hash(ui, 3)), z);
            let hot = heat(t * 1.6) * (1.0 - d / reach.max(1.0));
            out.push(Puff {
                pos,
                size,
                alb: vec3(0.46, 0.39, 0.30) * (0.85 + 0.3 * hash(ui, 4)),
                alpha: 0.7 * skirt_a,
                emit: heat_color(hot) * 5.0 * hot,
                glow: false,
                open: 0.5,
                seed: hash(ui, 5),
            });
        }
    }

    // ---- the shockwave: a wall of dust thrown up where it is passing
    let sr = shock_radius(t);
    let front_a = smooth(0.05, 0.3, t) * (-t / 4.5).exp();
    if front_a > 0.01 {
        let n = 260;
        for i in 0..n {
            let ui = 4000 + i as u32;
            let th = (i as f32 + hash(ui, 1)) / n as f32 * tau;
            let d = sr - 18.0 * hash(ui, 2);
            let (x, z) = (o.x + th.cos() * d, o.z + th.sin() * d);
            let size = 16.0 + 0.018 * sr + 14.0 * hash(ui, 3);
            let pos = vec3(x, ground(x, z) + size * 0.55, z);
            out.push(Puff { pos, size, alb: vec3(0.62, 0.56, 0.48), alpha: 0.55 * front_a, emit: Vec3::ZERO, glow: false, open: 0.8, seed: hash(ui, 4) });
        }
    }

    // ---- the condensation dome (the Wilson cloud): a flash of white mist riding the shock
    let dome = smooth(0.12, 0.45, t) * smooth(1.8, 0.9, t);
    if dome > 0.01 {
        let w = 160.0 + SHOCK_SPEED * 0.95 * t;
        for i in 0..190 {
            let ui = 5000 + i as u32;
            let th = i as f32 * golden;
            let e = (hash(ui, 1)).acos().min(1.45) * 0.95;
            let pos = o + vec3(th.cos() * e.cos() * w, e.sin() * w * 0.72 + rf * 0.2, th.sin() * e.cos() * w);
            out.push(Puff { pos, size: w * (0.16 + 0.08 * hash(ui, 2)), alb: vec3(0.86, 0.88, 0.91), alpha: 0.28 * dome * (1.0 - 0.5 * e), emit: heat_color(h) * 0.6 * h, glow: false, open: 1.0, seed: hash(ui, 3) });
        }
    }

    // ---- burning debris thrown out on long arcs
    if t < 7.0 {
        for i in 0..110 {
            let ui = 6000 + i as u32;
            let th = hash(ui, 1) * tau;
            let el = 0.25 + 1.0 * hash(ui, 2);
            let v0 = 70.0 + 120.0 * hash(ui, 3);
            let dir = vec3(th.cos() * el.cos(), el.sin(), th.sin() * el.cos());
            let k = 0.55;
            let mut p = o + dir * v0 * (1.0 - (-k * t).exp()) / k - Vec3::Y * 4.0 * t * t;
            p.y = p.y.max(ground(p.x, p.z) + 1.0);
            let life = (1.0 - t / (3.0 + 4.0 * hash(ui, 4))).max(0.0);
            if life <= 0.0 {
                continue;
            }
            out.push(Puff { pos: p, size: 3.5 + 4.0 * hash(ui, 5), alb: Vec3::ZERO, alpha: 0.0, emit: heat_color(0.25 + 0.5 * life) * 14.0 * life, glow: true, open: 1.0, seed: hash(ui, 6) });
        }
    }
    // smoke the puffs a touch into the sun where the cloud tops out
    let _ = centre;
}

/// What the cutscene shows at `t` seconds after the button was pressed.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov: f32,
    /// seconds since the detonation (negative while arming)
    pub blast_t: f32,
    /// how fast the world runs (slow motion while arming)
    pub time_scale: f32,
    /// letterbox bars 0..1
    pub bars: f32,
    pub whiteout: f32,
    pub fade: f32,
    pub fringe: f32,
    pub grain: f32,
    /// the warhead's lamp strobing
    pub armed: f32,
    /// camera shake 0..1
    pub shake: f32,
    /// the bomb's own car is gone in the flash
    pub vaporised: bool,
    /// title card: opacity and scale
    pub title: f32,
    pub title_scale: f32,
    /// the arming countdown caption's opacity
    pub countdown: f32,
}

/// The way to look at the blast from `dist` off so the camera stays on the map (half width `half`):
/// `want` if that fits, else the nearest bearing that does, else as far as fits along `want`.
fn bearing(o: Vec3, want: Vec3, dist: f32, half: f32) -> (Vec3, f32) {
    let edge = half - 60.0;
    let fits = |d: Vec3, r: f32| {
        let p = o - d * r;
        p.x.abs() < edge && p.z.abs() < edge
    };
    for k in 0..16 {
        let a = (k as f32 * 0.5).ceil() * 0.2 * if k % 2 == 0 { 1.0 } else { -1.0 };
        let d = Quat::from_rotation_y(a) * want;
        if fits(d, dist) {
            return (d, dist);
        }
    }
    let mut r = dist;
    while r > 120.0 && !fits(want, r) {
        r -= 20.0;
    }
    (want, r)
}

/// Where the camera stands round the blast, `dist` off at `up` metres over the ground, looking along `dir`.
fn standoff(o: Vec3, dir: Vec3, dist: f32, up: f32, half: f32, ground: &dyn Fn(f32, f32) -> f32) -> Vec3 {
    let (d, r) = bearing(o, dir, dist, half);
    let p = o - d * r;
    vec3(p.x, ground(p.x, p.z).max(o.y - 200.0) + up, p.z)
}

/// The cutscene at `t` seconds since the button was pressed. `o` is where it goes off, `car` and
/// `rot` the bomb car now (only used while arming), `fwd` the way the car was heading when armed.
/// `half` is half the width of the map: the camera never leaves it.
pub fn frame(t: f32, o: Vec3, car: Vec3, rot: Quat, fwd: Vec3, half: f32, ground: &dyn Fn(f32, f32) -> f32) -> Frame {
    let bt = t - ARM;
    let sc = scale_for(half);
    let cap_height = |t: f32| cap_height(t) * sc;
    let flat = vec3(fwd.x, 0.0, fwd.z).try_normalize().unwrap_or(Vec3::NEG_Z);
    let side = flat.cross(Vec3::Y);
    let mut f = Frame {
        eye: Vec3::ZERO,
        target: Vec3::ZERO,
        fov: 45.0,
        blast_t: bt,
        time_scale: 1.0,
        bars: smooth(0.0, 0.7, t) * smooth(LENGTH + 0.2, LENGTH - 0.6, t),
        whiteout: 0.0,
        fade: smooth(LENGTH - 1.6, LENGTH - 0.1, t),
        fringe: 0.0,
        grain: 0.03,
        armed: 0.0,
        shake: 0.0,
        vaporised: bt >= 0.0,
        title: 0.0,
        title_scale: 1.0,
        countdown: 0.0,
    };
    if bt < 0.0 {
        // ---- shot A: slow motion, a crane round the warhead as the lamp goes frantic
        let u = smooth(0.0, ARM, t);
        let bomb = car + rot * vec3(0.0, 0.75, 1.75);
        let a = 2.5 - 1.9 * u;
        let r = 4.6 - 1.5 * u;
        let back = rot * vec3(a.sin() * r, 0.0, a.cos() * r);
        f.eye = bomb + back + Vec3::Y * (1.5 - 0.6 * u);
        f.eye.y = f.eye.y.max(ground(f.eye.x, f.eye.z) + 0.6);
        f.target = bomb;
        f.fov = 52.0 - 16.0 * u;
        f.time_scale = 0.12;
        f.armed = 1.0;
        f.shake = 0.04 + 0.1 * u * u;
        f.countdown = smooth(0.2, 0.5, t);
        f.fringe = 0.15 * u;
        return f;
    }
    // the flash: blinding white, then the world comes back
    f.whiteout = if bt < 0.12 { 1.0 } else { (-(bt - 0.12) * 4.0).exp() };
    f.fringe = 1.2 * (-bt * 1.5).exp();
    f.grain = 0.04;
    let shock_here = |eye: Vec3| (eye - o).length() / (SHOCK_SPEED * sc);
    if t < 9.45 {
        // ---- shot B: from well off, low down; the shockwave comes at the lens
        let dir = (flat * 0.8 + side * 0.6).normalize();
        let dist = (900.0 - 15.0 * bt) * sc;
        f.eye = standoff(o, dir, dist, 6.0, half, ground);
        f.target = o + Vec3::Y * (cap_height(bt) * 0.78 + 20.0);
        f.fov = 70.0 - 1.0 * bt;
        let hit = bt - shock_here(f.eye);
        f.shake = 0.06 + if hit > 0.0 { 1.4 * (-hit * 1.3).exp() } else { 0.25 * smooth(-1.2, 0.0, hit) };
        f.fringe += if hit > 0.0 { 0.9 * (-hit * 2.0).exp() } else { 0.0 };
    } else if t < 14.5 {
        // ---- shot C: down by ground zero, looking up the stem at the cap boiling overhead
        let u = (t - 9.45) / (14.5 - 9.45);
        let ang = 0.9 + 0.22 * u;
        let dir = (flat * ang.cos() + side * ang.sin()).normalize();
        f.eye = standoff(o, dir, (640.0 - 40.0 * u) * sc, 3.0 + 25.0 * u, half, ground);
        f.target = o + Vec3::Y * (cap_height(bt) * (0.80 + 0.06 * u));
        f.fov = 74.0 - 6.0 * u;
        f.shake = 0.05;
    } else {
        // ---- shot D: high and wide, slowly circling, for the title
        let u = (t - 14.5) / (LENGTH - 14.5);
        let ang = -0.4 + 0.35 * u;
        let dir = (flat * ang.cos() + side * ang.sin()).normalize();
        let (d, r) = bearing(o, dir, (1500.0 + 150.0 * u) * sc, half);
        let p = o - d * r;
        f.eye = vec3(p.x, ground(p.x, p.z).max(o.y) + (260.0 + 160.0 * u) * sc, p.z);
        f.target = o + Vec3::Y * (cap_height(bt) * 0.62);
        f.fov = 66.0;
        f.shake = 0.02;
        // the title slams in on the music's big hit
        let tt = t - 19.6;
        f.title = smooth(0.0, 0.12, tt) * smooth(LENGTH - 0.9, LENGTH - 2.2, t);
        f.title_scale = 1.0 + 0.5 * (-tt.max(0.0) * 7.0).exp();
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_rises_and_spreads() {
        let flat = |_: f32, _: f32| 0.0;
        let mut a = Vec::new();
        let mut b = Vec::new();
        puffs(Vec3::ZERO, 2.0, 1.0, &flat, &mut a);
        puffs(Vec3::ZERO, 12.0, 1.0, &flat, &mut b);
        let top = |v: &Vec<Puff>| v.iter().filter(|p| !p.glow).map(|p| p.pos.y).fold(0.0f32, f32::max);
        let wide = |v: &Vec<Puff>| v.iter().filter(|p| !p.glow && p.pos.y > 200.0).map(|p| p.pos.x.hypot(p.pos.z)).fold(0.0f32, f32::max);
        assert!(top(&b) > top(&a) + 250.0, "{} vs {}", top(&b), top(&a));
        assert!(wide(&b) > 300.0);
        assert!(a.len() > 800 && b.len() < 3000, "{} {}", a.len(), b.len());
        for p in a.iter().chain(&b) {
            assert!(p.pos.is_finite() && p.size > 0.0 && p.emit.is_finite());
        }
        // cooler as it climbs
        let glow = |v: &Vec<Puff>| v.iter().filter(|p| !p.glow).map(|p| p.emit.length()).sum::<f32>();
        assert!(glow(&b) < glow(&a) * 0.3);
    }

    #[test]
    fn the_cutscene_runs_its_course() {
        let flat = |_: f32, _: f32| 0.0;
        let mut last_t = f32::NEG_INFINITY;
        let mut t = 0.0;
        while t < LENGTH {
            let f = frame(t, Vec3::ZERO, Vec3::ZERO, Quat::IDENTITY, Vec3::NEG_Z, 700.0, &flat);
            assert!(f.eye.is_finite() && f.target.is_finite() && (f.eye - f.target).length() > 1.0, "{t}");
            assert!(f.blast_t > last_t);
            last_t = f.blast_t;
            t += 0.05;
        }
        // slow motion before the flash, blinding white just after it, black at the end
        assert!(frame(1.0, Vec3::ZERO, Vec3::ZERO, Quat::IDENTITY, Vec3::NEG_Z, 700.0, &flat).time_scale < 0.5);
        assert!(frame(ARM + 0.05, Vec3::ZERO, Vec3::ZERO, Quat::IDENTITY, Vec3::NEG_Z, 700.0, &flat).whiteout > 0.99);
        assert!(frame(LENGTH - 0.05, Vec3::ZERO, Vec3::ZERO, Quat::IDENTITY, Vec3::NEG_Z, 700.0, &flat).fade > 0.95);
        assert!(frame(20.5, Vec3::ZERO, Vec3::ZERO, Quat::IDENTITY, Vec3::NEG_Z, 700.0, &flat).title > 0.9);
    }
}
