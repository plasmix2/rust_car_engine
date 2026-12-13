//! The Doomsday's strike, start to finish. The truck paints the sky with a targeting laser, a rift
//! opens up there and a rocket falls out of it, burning, onto an energy core that has risen out of
//! the ground in the middle of the map. The core breaks open into a storm of plasma and lightning
//! that bends the light round it, then collapses into a black hole that pulls everything in, us
//! included. Then the world puts itself back together.
//!
//! Everything here is a pure function of time since the button was pressed, so any moment of it can
//! be drawn (or screenshotted) on its own, and every player in a room sees the same thing. It is all
//! drawn as a few thousand soft billboards (see `fs_blast` in blast.wgsl): smoke lit by the sun and
//! the glow, glows that only add light, stretched ones for beams, bolts and streaks, and one solid
//! black disc for the hole. The bending of light is done afterwards on the whole picture (post.wgsl).
use glam::{Quat, Vec3, vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// soft smoke, lit
    Smoke,
    /// light only, nothing behind it is hidden
    Glow,
    /// a hard-edged black disc (the black hole)
    Solid,
    /// a hard lumpy thing, lit (rocks, tree trunks and crowns adrift in the void)
    Rock,
}

/// One soft ball (or, stretched, a capsule) of smoke or glow.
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
    pub kind: Kind,
    /// 0 = buried in the cloud, 1 = out in the sun
    pub open: f32,
    pub seed: f32,
    /// half the extra length along its axis (zero: round)
    pub stretch: Vec3,
}

impl Puff {
    pub fn glow(pos: Vec3, size: f32, emit: Vec3, seed: f32) -> Puff {
        Puff { pos, size, alb: Vec3::ZERO, alpha: 0.0, emit, kind: Kind::Glow, open: 1.0, seed, stretch: Vec3::ZERO }
    }
    /// A glowing capsule from `a` to `b`.
    pub fn streak(a: Vec3, b: Vec3, size: f32, emit: Vec3, seed: f32) -> Puff {
        Puff { pos: (a + b) * 0.5, size, alb: Vec3::ZERO, alpha: 0.0, emit, kind: Kind::Glow, open: 1.0, seed, stretch: (b - a) * 0.5 }
    }
    pub fn smoke(pos: Vec3, size: f32, alb: Vec3, alpha: f32, emit: Vec3, open: f32, seed: f32) -> Puff {
        Puff { pos, size, alb, alpha, emit, kind: Kind::Smoke, open, seed, stretch: Vec3::ZERO }
    }
    /// A solid lump (stretched along `stretch` if that is not zero).
    pub fn rock(pos: Vec3, size: f32, alb: Vec3, stretch: Vec3, seed: f32) -> Puff {
        Puff { pos, size, alb, alpha: 1.0, emit: Vec3::ZERO, kind: Kind::Rock, open: 1.0, seed, stretch }
    }
}

// ---- the timeline, seconds since the button was pressed
/// The slow-motion arming shot; the world stands still after it.
pub const CALL: f32 = 3.0;
/// The truck's targeting laser fires into the sky.
pub const BEAM: f32 = 2.2;
/// The rift in the sky tears open.
pub const PORTAL: f32 = 5.5;
/// The rocket falls out of the rift.
pub const LAUNCH: f32 = 6.0;
/// The energy core starts to rise out of the ground.
pub const RISE: f32 = 6.5;
/// The rocket hits the core.
pub const IMPACT: f32 = 17.0;
/// The storm caves in on itself...
pub const COLLAPSE: f32 = 29.0;
/// ...and the black hole is born.
pub const HOLE: f32 = 29.8;
/// Our car starts sliding towards it.
pub const PULL: f32 = 37.0;
/// Swallowed: black.
pub const BLACK: f32 = 45.5;
/// (the old ending: past LENGTH now, the void takes over at black)
pub const RESTORE: f32 = 48.0;
/// The whole thing.
pub const LENGTH: f32 = BLACK + 1.0;

/// How high the core floats over the ground once risen, full size.
const CORE_H: f32 = 140.0;
/// How far up the rift is.
const RIFT_DIST: f32 = 3600.0;
/// Players this far away still see (and hear) it, and get pulled in.
pub const SEEN_RADIUS: f32 = 6000.0;

const CYAN: Vec3 = vec3(0.30, 0.85, 1.0);
const VIOLET: Vec3 = vec3(0.55, 0.25, 1.0);
const MAGENTA: Vec3 = vec3(1.0, 0.25, 0.75);
const LASER: Vec3 = vec3(1.0, 0.08, 0.05);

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

/// How big it is all drawn on a map `half` metres across (each way): full size on the open world,
/// smaller on a stage, so the camera can stand back far enough to take it all in.
pub fn scale_for(half: f32) -> f32 {
    (half / 1000.0).clamp(0.65, 1.0)
}

/// Where it all happens: the core's spot on the ground, the way the truck was heading, and the size.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub o: Vec3,
    pub fwd: Vec3,
    pub s: f32,
}

impl Site {
    pub fn new(o: Vec3, fwd: Vec3, half: f32) -> Site {
        let f = vec3(fwd.x, 0.0, fwd.z).try_normalize().unwrap_or(Vec3::NEG_Z);
        Site { o, fwd: f, s: scale_for(half) }
    }
    fn side(&self) -> Vec3 {
        self.fwd.cross(Vec3::Y)
    }
    /// The core's centre: in the ground, rising, then hanging there bobbing.
    pub fn core(&self, t: f32) -> Vec3 {
        let up = smooth(RISE, RISE + 4.5, t);
        self.o + Vec3::Y * (CORE_H * up + 4.0 * (t * 0.9).sin() * up - 30.0 * (1.0 - up)) * self.s
    }
    /// From the core up towards the rift.
    pub fn inbound(&self) -> Vec3 {
        (self.side() * 0.42 - self.fwd * 0.30 + Vec3::Y).normalize()
    }
    pub fn rift(&self) -> Vec3 {
        self.core(IMPACT) + self.inbound() * RIFT_DIST
    }
    /// How far the rocket still has to fall, metres.
    fn rocket_left(&self, t: f32) -> f32 {
        let u = ((t - LAUNCH) / (IMPACT - LAUNCH)).clamp(0.0, 1.0);
        RIFT_DIST * (1.0 - u).powf(1.5)
    }
    /// The rocket, while it is falling.
    pub fn rocket(&self, t: f32) -> Option<Vec3> {
        (LAUNCH..IMPACT).contains(&t).then(|| self.core(IMPACT) + self.inbound() * self.rocket_left(t))
    }
    /// Radius of the plasma storm (zero before the impact and after the collapse).
    pub fn storm(&self, t: f32) -> f32 {
        if t < IMPACT {
            return 0.0;
        }
        let tau = t - IMPACT;
        let grow = 45.0 + 125.0 * (1.0 - (-tau / 2.2).exp()) + 8.0 * (t * 3.1).sin() * smooth(0.0, 2.0, tau);
        let cave = 1.0 - smooth(COLLAPSE - 0.3, COLLAPSE + 0.55, t);
        grow * cave * cave * self.s
    }
    /// Radius of the black hole's horizon (zero before it is born).
    pub fn horizon(&self, t: f32) -> f32 {
        if t < HOLE || t >= BLACK {
            return 0.0;
        }
        (16.0 + 44.0 * smooth(HOLE, HOLE + 1.2, t) + 22.0 * smooth(HOLE + 1.2, BLACK, t)) * self.s
    }
    /// The disc's tilt: its axis, and two directions in its plane.
    pub fn disc_axes(&self) -> (Vec3, Vec3, Vec3) {
        let n = (Vec3::Y + self.fwd * 0.30 + self.side() * 0.12).normalize();
        let a = n.cross(self.fwd).normalize();
        let b = n.cross(a);
        (n, a, b)
    }
    /// How far the warp bubble from the impact has run.
    pub fn bubble(&self, t: f32) -> f32 {
        if t < IMPACT {
            return 0.0;
        }
        1100.0 * (1.0 - (-(t - IMPACT) / 1.1).exp()) * self.s
    }
    /// The main light: where it is and what it gives 1 km off (HDR).
    pub fn light(&self, t: f32) -> (Vec3, f32, Vec3) {
        let c = self.core(t);
        if t < IMPACT {
            let wake = smooth(RISE - 0.5, RISE + 2.0, t);
            return (c, 20.0 * self.s, CYAN * 1.6 * wake * (0.85 + 0.15 * (t * 7.0).sin()));
        }
        if t < HOLE {
            let tau = t - IMPACT;
            let flash = vec3(0.8, 0.9, 1.0) * 25.0 * (-tau * 7.0).exp();
            let storm = VIOLET.lerp(CYAN, 0.35 + 0.25 * (t * 5.0).sin()) * 2.5 * smooth(0.0, 0.5, tau);
            let implode = vec3(1.0, 0.9, 1.0) * 12.0 * smooth(COLLAPSE - 0.2, COLLAPSE + 0.5, t);
            return (c, self.storm(t).max(10.0), flash + storm * (self.storm(t) > 1.0) as u8 as f32 + implode);
        }
        if t < BLACK {
            let born = (-(t - HOLE) * 3.0).exp();
            return (c, self.horizon(t) * 3.0, vec3(1.0, 0.55, 0.25) * (1.2 + 4.0 * born));
        }
        (c, 1.0, Vec3::ZERO)
    }
    /// How the world is tinted: rgb to multiply by and how much (the sky darkens round the storm).
    pub fn tint(&self, t: f32) -> (Vec3, f32) {
        if t >= BLACK {
            return (Vec3::ONE, 0.0);
        }
        if t < HOLE {
            return (vec3(0.55, 0.45, 0.85), 0.25 * smooth(RISE, IMPACT, t) + 0.35 * smooth(IMPACT + 1.0, COLLAPSE, t));
        }
        (vec3(0.40, 0.30, 0.62), 0.75 + 0.1 * smooth(HOLE, BLACK, t))
    }
}

/// Where a car `p0` (turned `r0`) sits as the hole drags it in, and whether it is gone.
pub fn pull(t: f32, site: &Site, p0: Vec3, r0: Quat) -> (Vec3, Quat, bool) {
    if t < PULL {
        return (p0, r0, false);
    }
    let u = ((t - PULL) / (BLACK - 0.3 - PULL)).clamp(0.0, 1.0);
    let c = site.core(t);
    let g = u.powf(2.6);
    let lift = 18.0 * site.s * smooth(0.08, 0.45, u) * (1.0 - g);
    let mut p = p0.lerp(c, g) + Vec3::Y * lift;
    // a shudder before it lets go of the ground
    p += vec3((t * 31.0).sin(), (t * 43.0).sin().abs(), (t * 37.0).cos()) * 0.12 * smooth(0.0, 0.1, u) * (1.0 - smooth(0.1, 0.3, u));
    let to = (c - p0).normalize_or(Vec3::NEG_Z);
    let axis = to.cross(Vec3::Y).normalize_or(Vec3::X);
    let spin = Quat::from_axis_angle(axis, -9.0 * u.powi(3)) * Quat::from_axis_angle(to, 4.0 * u * u);
    let gone = p.distance(c) < site.horizon(t).max(1.0) * 1.05 || t >= BLACK;
    (p, spin * r0, gone)
}

/// All the puffs at `t` seconds since the button. `bomb` is the truck (the laser comes from it),
/// `eye` the camera (the disc glows brighter on the side coming towards it).
pub fn puffs(site: &Site, t: f32, bomb: Vec3, eye: Vec3, ground: &dyn Fn(f32, f32) -> f32, out: &mut Vec<Puff>) {
    out.clear();
    if !(BEAM - 0.1..BLACK).contains(&t) {
        return;
    }
    let tau = std::f32::consts::TAU;
    let golden = 2.399_963_2;
    let s = site.s;
    let o = site.o;
    let c = site.core(t);
    let ti = t - IMPACT;

    // ---- the targeting laser and the rift in the sky
    let rift = site.rift();
    let beam = smooth(BEAM, BEAM + 0.12, t) * (1.0 - smooth(9.0, 10.0, t));
    if beam > 0.0 {
        let from = bomb + Vec3::Y * 1.6;
        let flick = 0.75 + 0.25 * (t * 37.0).sin();
        // in pieces that thicken with distance, so it reads as a thin line close up and far off
        let len = from.distance(rift);
        let dir = (rift - from) / len;
        let mut a = 0.0;
        for k in 0..14 {
            let b = len * (2.0f32).powf(k as f32 - 13.0);
            let r = 0.12 + 0.0022 * a;
            out.push(Puff::streak(from + dir * a, from + dir * b, r, LASER * 45.0 * beam * flick, 0.11));
            out.push(Puff::streak(from + dir * a, from + dir * b, r * 4.0, LASER * 2.0 * beam, 0.12));
            a = b;
        }
        out.push(Puff::glow(from, 1.5 + 2.0 * (-(t - BEAM) * 3.0).exp(), vec3(1.0, 0.3, 0.2) * 20.0 * beam, 0.13));
    }
    let open = smooth(PORTAL, PORTAL + 1.3, t) * (1.0 - smooth(8.8, 10.2, t));
    if open > 0.0 {
        let n = site.inbound();
        let a = n.cross(Vec3::Y).normalize();
        let b = n.cross(a);
        let rp = 300.0 * open;
        let segs = 60;
        for i in 0..segs {
            let ui = 100 + i as u32;
            let th0 = i as f32 / segs as f32 * tau + t * 0.6;
            let th1 = th0 + tau / segs as f32 * 1.1;
            let wob = |th: f32| rp * (1.0 + 0.06 * (th * 5.0 + t * 3.0).sin());
            let p0 = rift + (a * th0.cos() + b * th0.sin()) * wob(th0);
            let p1 = rift + (a * th1.cos() + b * th1.sin()) * wob(th1);
            out.push(Puff::streak(p0, p1, 9.0, VIOLET.lerp(vec3(1.0, 0.8, 1.0), hash(ui, 1) * 0.5) * 16.0 * open, hash(ui, 2)));
        }
        // the dark of the other side, and storm clouds boiling round its lip
        out.push(Puff::glow(rift, rp * 1.4, VIOLET * 2.2 * open, 0.2));
        for i in 0..48 {
            let ui = 200 + i as u32;
            let th = i as f32 * golden + t * 0.25;
            let r = rp * (1.05 + 0.5 * hash(ui, 1));
            let p = rift + (a * th.cos() + b * th.sin()) * r + n * (hash(ui, 2) - 0.5) * 80.0;
            out.push(Puff::smoke(p, 70.0 + 60.0 * hash(ui, 3), vec3(0.12, 0.08, 0.16), 0.75 * open, VIOLET * 1.5 * hash(ui, 4), 0.6, hash(ui, 5)));
        }
    }

    // ---- the rocket falling out of it, wrapped in burning air, and the trail it leaves
    let dn = -site.inbound();
    let core_at_hit = site.core(IMPACT);
    if let Some(p) = site.rocket(t) {
        let left = site.rocket_left(t);
        let hot = 0.35 + 0.65 * smooth(RIFT_DIST, 600.0, left);
        let body = 9.0;
        out.push(Puff { stretch: dn * body, ..Puff::smoke(p, 1.5, vec3(0.16, 0.16, 0.17), 1.0, Vec3::ZERO, 1.0, 0.3) });
        // a sheath of plasma round the nose, streaming back along the body
        let nose = p + dn * body;
        out.push(Puff::streak(nose + dn * 1.5, p - dn * 6.0, 2.2, vec3(1.0, 0.62, 0.3) * 16.0 * hot, 0.31));
        out.push(Puff::glow(nose, 4.0, vec3(1.0, 0.85, 0.6) * 12.0 * hot, 0.32));
        // the motor
        out.push(Puff::streak(p - dn * body, p - dn * (body + 30.0), 2.0, vec3(1.0, 0.5, 0.2) * 30.0, 0.33));
        out.push(Puff::glow(p - dn * (body + 6.0), 9.0, vec3(1.0, 0.45, 0.15) * 3.0, 0.34));
    }
    if t > LAUNCH {
        let now = site.rocket_left(t.min(IMPACT));
        let fade = 1.0 - smooth(IMPACT + 3.0, IMPACT + 9.0, t);
        let n = 110;
        for k in 1..=n {
            let ui = 300 + k as u32;
            let l = now + k as f32 * 30.0 + 12.0;
            if l > RIFT_DIST {
                break;
            }
            // when the rocket went by here
            let at = LAUNCH + (IMPACT - LAUNCH) * (1.0 - (l / RIFT_DIST).powf(1.0 / 1.5));
            let age = (t - at).max(0.0);
            let curl = site.side() * (k as f32 * 0.23 + hash(ui, 1)).sin() * age * 2.5 + Vec3::Y * age * 0.8;
            let p = core_at_hit + site.inbound() * l + curl;
            let fire = (-age * 3.5).exp();
            out.push(Puff::smoke(p, 3.5 + 4.0 * age, vec3(0.80, 0.80, 0.84), 0.55 * (-age / 7.0).exp() * fade, heat_color(0.5 + 0.4 * fire) * 12.0 * fire, 0.9, hash(ui, 2)));
        }
    }

    // ---- the core: rising out of cracks in the ground, ringed and humming, with a pillar of light
    let wake = smooth(RISE - 0.7, RISE + 1.0, t);
    let whole = 1.0 - smooth(IMPACT, IMPACT + 0.05, t);
    let cracks = wake * (1.0 - smooth(COLLAPSE, HOLE + 2.0, t));
    if cracks > 0.0 {
        for i in 0..30 {
            let ui = 400 + i as u32;
            let th = i as f32 / 30.0 * tau + hash(ui, 1) * 0.2;
            let reach = (40.0 + 70.0 * hash(ui, 2)) * s * smooth(RISE - 0.7 + 0.6 * hash(ui, 3), RISE + 1.5, t);
            let mut prev = o;
            for k in 1..=4 {
                let d = reach * k as f32 / 4.0;
                let a = th + (hash(ui, 10 + k) - 0.5) * 0.35;
                let (x, z) = (o.x + a.cos() * d, o.z + a.sin() * d);
                let p = vec3(x, ground(x, z) + 0.4, z);
                let flick = 0.7 + 0.3 * (t * 9.0 + i as f32).sin();
                out.push(Puff::streak(prev, p, 1.6 * s, CYAN * 9.0 * cracks * flick, hash(ui, 20 + k)));
                prev = p;
            }
        }
        out.push(Puff::glow(o + Vec3::Y * 4.0 * s, 70.0 * s, CYAN * 2.0 * cracks, 0.41));
    }
    if whole > 0.0 && wake > 0.0 {
        let pulse = 0.8 + 0.2 * (t * 6.0).sin();
        out.push(Puff::glow(c, 22.0 * s, vec3(0.75, 0.97, 1.0) * 45.0 * wake * pulse, 0.42));
        out.push(Puff::glow(c, 110.0 * s, CYAN * 2.2 * wake, 0.43));
        // the pillar, up into the sky and down into the ground
        out.push(Puff::streak(o, c + Vec3::Y * 2600.0, 4.0 * s, CYAN * 7.0 * wake * pulse, 0.44));
        out.push(Puff::streak(o, c + Vec3::Y * 2600.0, 16.0 * s, CYAN * 0.5 * wake, 0.45));
        // three rings turning on their own axes
        for (k, (r, tilt, speed)) in [(52.0, 0.35, 0.9), (72.0, -0.6, -0.6), (94.0, 1.2, 0.4)].into_iter().enumerate() {
            let q = Quat::from_rotation_y(t * speed * 0.7 + k as f32) * Quat::from_rotation_x(tilt + 0.25 * (t * 0.5 + k as f32).sin());
            let spin = t * speed;
            let segs = 40;
            for i in 0..segs {
                let ui = 500 + (k * 100 + i) as u32;
                let a0 = i as f32 / segs as f32 * tau + spin;
                let a1 = a0 + tau / segs as f32 * 0.8;
                let p0 = c + q * vec3(a0.cos(), 0.0, a0.sin()) * r * s;
                let p1 = c + q * vec3(a1.cos(), 0.0, a1.sin()) * r * s;
                let gap = if (i + k * 7) % 9 == 0 { 0.15 } else { 1.0 };
                out.push(Puff::streak(p0, p1, 2.0 * s, CYAN.lerp(Vec3::ONE, 0.3) * 10.0 * wake * gap, hash(ui, 1)));
            }
        }
    }
    // after the hit the rings fly apart
    if (0.0..2.5).contains(&ti) {
        let k = 1.0 - ti / 2.5;
        for i in 0..90 {
            let ui = 700 + i as u32;
            let d = vec3(hash(ui, 1) - 0.5, hash(ui, 2) - 0.5, hash(ui, 3) - 0.5).normalize_or(Vec3::X);
            let p = c + d * (50.0 + 260.0 * ti) * s;
            out.push(Puff::streak(p, p + d * 22.0 * s, 1.6 * s, CYAN * 14.0 * k, hash(ui, 4)));
        }
    }

    // ---- rocks torn up round the core, floating
    if wake > 0.0 {
        for i in 0..40 {
            let ui = 800 + i as u32;
            let th = hash(ui, 1) * tau + t * (0.08 + 0.08 * hash(ui, 2));
            let r0 = (70.0 + 110.0 * hash(ui, 3)) * s;
            let up = smooth(RISE + 0.5 * hash(ui, 4), RISE + 4.0 + hash(ui, 5), t);
            // drawn in once the storm is going
            let inw = smooth(IMPACT + 2.0 + 6.0 * hash(ui, 6), COLLAPSE + 2.0 * hash(ui, 7), t);
            let r = r0 * (1.0 - 0.9 * inw);
            let (x, z) = (o.x + th.cos() * r, o.z + th.sin() * r);
            let gy = ground(x, z);
            let y = gy + (c.y - gy) * up * (0.35 + 0.9 * hash(ui, 8)) + (t * 0.7 + i as f32).sin() * 3.0 * s;
            let size = (2.5 + 6.0 * hash(ui, 9)) * s;
            if inw < 0.98 {
                out.push(Puff::smoke(vec3(x, y, z), size, vec3(0.20, 0.18, 0.17), 1.0, CYAN * 0.25 * wake, 0.8, hash(ui, 10)));
            }
        }
    }

    // ---- the impact: a blinding flash, and a bubble of bent light racing out over the land
    if ti >= 0.0 && t < HOLE {
        let flash = (-ti * 7.0).exp();
        if flash > 0.01 {
            out.push(Puff::glow(c, (150.0 + 600.0 * flash) * s, vec3(0.75, 0.9, 1.0) * 10.0 * flash, 0.5));
        }
        let rb = site.bubble(t);
        let shell = (-ti / 1.6).exp();
        if shell > 0.02 && rb > 1.0 {
            for i in 0..200 {
                let ui = 900 + i as u32;
                let v = (i as f32 + 0.5) / 200.0;
                let el = (1.0 - v).asin().max(-0.1);
                let th = i as f32 * golden;
                let p = c + vec3(th.cos() * el.cos(), el.sin() * 0.8, th.sin() * el.cos()) * rb;
                out.push(Puff::glow(p, rb * 0.05, CYAN.lerp(VIOLET, hash(ui, 1)) * 0.3 * shell, hash(ui, 2)));
            }
        }
        // the dust thrown up where it passes over the ground
        let dust = smooth(0.05, 0.3, ti) * (-ti / 4.0).exp();
        if dust > 0.01 {
            for i in 0..200 {
                let ui = 1100 + i as u32;
                let th = (i as f32 + hash(ui, 1)) / 200.0 * tau;
                let d = rb * 0.92 - 18.0 * hash(ui, 2) * s;
                let (x, z) = (o.x + th.cos() * d, o.z + th.sin() * d);
                let size = (14.0 + 16.0 * hash(ui, 3)) * s + 0.015 * d;
                out.push(Puff::smoke(vec3(x, ground(x, z) + size * 0.5, z), size, vec3(0.58, 0.55, 0.52), 0.5 * dust, Vec3::ZERO, 0.8, hash(ui, 4)));
            }
        }
    }

    // ---- the storm: a ball of plasma boiling, lightning lashing out of it
    let e = site.storm(t);
    if e > 0.5 {
        let rage = smooth(0.0, 1.5, ti);
        for i in 0..260 {
            let ui = 1400 + i as u32;
            let v = (i as f32 + 0.5) / 260.0;
            let el = (1.0 - 2.0 * v).asin();
            let th = i as f32 * golden;
            let d0 = vec3(th.cos() * el.cos(), el.sin(), th.sin() * el.cos());
            let axis = vec3(hash(ui, 1) - 0.5, 1.0, hash(ui, 2) - 0.5).normalize();
            let d = Quat::from_axis_angle(axis, t * (0.6 + 1.4 * hash(ui, 3))) * d0;
            let r = e * (0.7 + 0.35 * hash(ui, 4));
            let mix = 0.5 + 0.5 * (t * (2.0 + 3.0 * hash(ui, 5)) + i as f32).sin();
            let col = VIOLET.lerp(CYAN, mix).lerp(MAGENTA, (hash(ui, 6) - 0.7).max(0.0) * 2.0);
            out.push(Puff::smoke(c + d * r, e * (0.30 + 0.12 * hash(ui, 7)), vec3(0.10, 0.05, 0.16), 0.75, col * (1.5 + 7.0 * mix * mix) * rage, 0.7, hash(ui, 8)));
        }
        out.push(Puff::glow(c, e * 1.15, VIOLET.lerp(Vec3::ONE, 0.3) * 10.0, 0.6));
        out.push(Puff::glow(c, e * 0.45, vec3(0.9, 0.95, 1.0) * 35.0, 0.61));
        out.push(Puff::glow(c, e * 3.2, VIOLET * 1.1, 0.62));
        // lightning: new bolts every ninth of a second
        let epoch = (ti * 9.0).floor() as u32;
        for b in 0..14u32 {
            let ub = epoch * 31 + b * 7 + 2000;
            if hash(ub, 1) < 0.4 || ti < 0.15 {
                continue;
            }
            let th = hash(ub, 2) * tau;
            let from = c + vec3(th.cos(), hash(ub, 3) - 0.6, th.sin()).normalize() * e * 0.9;
            let to = if hash(ub, 4) < 0.55 {
                // to the ground
                let d = (160.0 + 360.0 * hash(ub, 5)) * s;
                let a = th + (hash(ub, 6) - 0.5) * 0.8;
                let (x, z) = (o.x + a.cos() * d, o.z + a.sin() * d);
                vec3(x, ground(x, z), z)
            } else {
                // arcing through the air
                c + vec3((th + 1.3).cos(), hash(ub, 7) * 1.2 - 0.2, (th + 1.3).sin()) * e * (2.0 + 1.5 * hash(ub, 8))
            };
            let len = from.distance(to);
            let dir = (to - from) / len.max(1e-3);
            let a = dir.cross(Vec3::Y).normalize_or(Vec3::X);
            let bb = dir.cross(a);
            let mut prev = from;
            let segs = 10;
            for k in 1..=segs {
                let f = k as f32 / segs as f32;
                let jit = if k == segs { 0.0 } else { len * 0.07 };
                let p = from.lerp(to, f) + (a * (hash(ub, 10 + k) - 0.5) + bb * (hash(ub, 30 + k) - 0.5)) * jit * 2.0;
                out.push(Puff::streak(prev, p, 1.8 * s, vec3(0.85, 0.88, 1.0) * 70.0, hash(ub, 50 + k)));
                out.push(Puff::streak(prev, p, 9.0 * s, VIOLET.lerp(CYAN, 0.5) * 2.0, hash(ub, 70 + k)));
                prev = p;
            }
            out.push(Puff::glow(to, 25.0 * s, vec3(0.8, 0.85, 1.0) * 8.0, hash(ub, 9)));
        }
        // dust dragged round under it
        for i in 0..110 {
            let ui = 2600 + i as u32;
            let th = hash(ui, 1) * tau + t * (0.35 + 0.2 * hash(ui, 2));
            let d = (90.0 + 260.0 * hash(ui, 3)) * s;
            let (x, z) = (o.x + th.cos() * d, o.z + th.sin() * d);
            let size = (22.0 + 14.0 * hash(ui, 4)) * s;
            out.push(Puff::smoke(vec3(x, ground(x, z) + size * 0.4, z), size, vec3(0.48, 0.44, 0.44), 0.45 * rage, VIOLET * 0.2, 0.7, hash(ui, 5)));
        }
    }

    // ---- everything falling in: sparks and rubble spiralling into the middle
    if ti > 0.4 {
        let in_k = smooth(0.4, 2.5, ti);
        let hole_r = site.horizon(t);
        let inner = (e.max(hole_r * 1.6)).max(8.0 * s);
        let reach = 650.0 * s;
        let flat = if t >= COLLAPSE { 0.12 } else { 0.4 };
        let (n, a, b) = if t >= COLLAPSE { site.disc_axes() } else { (Vec3::Y, Vec3::X, Vec3::Z) };
        for i in 0..800 {
            let ui = 3000 + i as u32;
            let q = (hash(ui, 1) + ti * (0.10 + 0.12 * hash(ui, 2))).fract();
            let r = inner + (reach - inner) * (1.0 - q).powf(1.4);
            let th = hash(ui, 3) * tau + 2.2 * (reach / r).ln() + 0.25 * ti;
            let h = (hash(ui, 4) - 0.5) * r * flat;
            let p = c + (a * th.cos() + b * th.sin()) * r + n * h;
            let tan = (-a * th.sin() + b * th.cos()) * (0.35 + 0.4 * q) - (a * th.cos() + b * th.sin()) * 0.25;
            let near = 1.0 - (r - inner) / (reach - inner);
            let col = VIOLET.lerp(CYAN, smooth(0.3, 0.7, near)).lerp(vec3(1.0, 0.9, 0.8), smooth(0.75, 1.0, near));
            let fade = smooth(0.0, 0.08, q) * smooth(1.0, 0.95, q) * in_k;
            let len = (3.0 + 26.0 * near) * s;
            out.push(Puff::streak(p - tan * len, p + tan * len, (0.8 + 0.8 * hash(ui, 5)) * s, col * (1.5 + 10.0 * near * near) * fade, hash(ui, 6)));
        }
        // rubble torn off the ground: rising, then whipped round and in
        for i in 0..320 {
            let ui = 4000 + i as u32;
            let t0 = IMPACT + 1.0 + (BLACK - IMPACT - 6.0) * hash(ui, 1);
            let life = (t - t0) / (5.0 + 5.0 * hash(ui, 2));
            if !(0.0..1.0).contains(&life) {
                continue;
            }
            let th0 = hash(ui, 3) * tau;
            let r0 = (180.0 + 600.0 * hash(ui, 4)) * s;
            let r = inner + (r0 - inner) * (1.0 - life).powf(1.2);
            let th = th0 + 2.0 * (r0 / r).ln();
            let (x, z) = (c.x + th.cos() * r, c.z + th.sin() * r);
            let gy = ground(x, z);
            let y = gy + (c.y - gy) * smooth(0.0, 0.7, life) + 10.0 * s * smooth(0.0, 0.2, life);
            let size = (2.0 + 5.0 * hash(ui, 5)) * s;
            out.push(Puff::smoke(vec3(x, y, z), size, vec3(0.24, 0.21, 0.19) * (0.8 + 0.4 * hash(ui, 6)), smooth(0.0, 0.05, life) * smooth(1.0, 0.85, life), VIOLET * 0.4 * life, 0.8, hash(ui, 7)));
        }
    }

    // ---- the collapse: the storm drops into a point, and the hole is born in a ring of light
    if (COLLAPSE - 0.4..HOLE + 0.2).contains(&t) {
        let k = smooth(COLLAPSE - 0.4, COLLAPSE + 0.6, t);
        out.push(Puff::glow(c, (8.0 + 30.0 * (1.0 - k)) * s, vec3(1.0, 0.95, 1.0) * (15.0 + 30.0 * k), 0.7));
    }
    let born = t - HOLE;
    if (0.0..3.0).contains(&born) {
        let (_, a, b) = site.disc_axes();
        let r = (60.0 + 1400.0 * (1.0 - (-born * 1.5).exp())) * s;
        let k = (-born * 1.6).exp();
        for i in 0..90 {
            let a0 = i as f32 / 90.0 * tau;
            let a1 = a0 + tau / 90.0;
            out.push(Puff::streak(c + (a * a0.cos() + b * a0.sin()) * r, c + (a * a1.cos() + b * a1.sin()) * r, 6.0 * s, vec3(1.0, 0.85, 0.7) * 25.0 * k, hash(i as u32, 77)));
        }
        out.push(Puff::glow(c, (200.0 + 600.0 * k) * s, vec3(1.0, 0.85, 0.7) * 2.5 * k, 0.71));
    }

    // ---- the black hole: the horizon, the disc of fire wheeling round it, jets out of its poles
    let rh = site.horizon(t);
    if rh > 0.0 {
        let grow = smooth(HOLE, HOLE + 2.5, t);
        out.push(Puff { kind: Kind::Solid, ..Puff::smoke(c, rh, Vec3::ZERO, 1.0, vec3(1.0, 0.6, 0.3) * 3.0, 1.0, 0.8) });
        let (n, a, b) = site.disc_axes();
        let r_in = rh * 1.8;
        let view = (eye - c).normalize_or(Vec3::Y);
        for i in 0..1100 {
            let ui = 5000 + i as u32;
            let x = hash(ui, 1);
            let r = r_in * (1.0 + 4.2 * x.powf(1.6) * grow);
            let w = 1.7 * (r_in / r).powf(1.5);
            let th = hash(ui, 2) * tau + w * (t - HOLE);
            let radial = a * th.cos() + b * th.sin();
            let tan = -a * th.sin() + b * th.cos();
            let p = c + radial * r + n * (hash(ui, 3) - 0.5) * r * 0.035;
            let hot = r_in / r;
            let col = vec3(0.55, 0.18, 0.75).lerp(vec3(1.0, 0.42, 0.12), smooth(0.2, 0.55, hot)).lerp(vec3(1.0, 0.92, 0.75), smooth(0.65, 1.0, hot));
            // the side coming at us burns brighter
            let doppler = 1.0 + 0.7 * tan.dot(view);
            let len = r * 0.16;
            out.push(Puff::streak(p - tan * len, p + tan * len, (1.6 + 2.6 * hash(ui, 4)) * s, col * (1.5 + 22.0 * hot.powi(3)) * doppler * grow, hash(ui, 5)));
        }
        // the dust in the disc, glowing from inside
        for i in 0..220 {
            let ui = 6500 + i as u32;
            let x = hash(ui, 1);
            let r = r_in * (1.1 + 3.8 * x * grow);
            let th = hash(ui, 2) * tau + 1.7 * (r_in / r).powf(1.5) * (t - HOLE);
            let p = c + (a * th.cos() + b * th.sin()) * r + n * (hash(ui, 3) - 0.5) * r * 0.06;
            let hot = r_in / r;
            out.push(Puff::smoke(p, r * 0.13, vec3(0.08, 0.05, 0.06), 0.55 * grow, vec3(1.0, 0.4, 0.12) * (0.6 + 4.0 * hot * hot), 0.5, hash(ui, 4)));
        }
        out.push(Puff::glow(c, rh * 7.0, vec3(0.6, 0.3, 0.2) * 0.9 * grow, 0.81));
        // the jets
        let jet = smooth(HOLE + 0.8, HOLE + 2.5, t);
        if jet > 0.0 {
            for sgn in [1.0f32, -1.0] {
                let tip = c + n * sgn * 1100.0 * s;
                let fl = 0.8 + 0.2 * (t * 23.0 + sgn).sin();
                out.push(Puff::streak(c + n * sgn * rh, tip, 6.0 * s, vec3(0.55, 0.7, 1.0) * 14.0 * jet * fl, 0.82));
                out.push(Puff::streak(c + n * sgn * rh, tip, 28.0 * s, vec3(0.4, 0.45, 1.0) * 0.9 * jet, 0.83));
                for k in 0..14 {
                    let uk = 7000 + k as u32 + if sgn > 0.0 { 0 } else { 50 };
                    let f = (hash(uk, 1) + (t - HOLE) * 0.5).fract();
                    out.push(Puff::glow(c + n * sgn * (rh + 1000.0 * s * f), (14.0 + 20.0 * f) * s, vec3(0.6, 0.7, 1.0) * 5.0 * jet * (1.0 - f), hash(uk, 2)));
                }
            }
        }
    }
}

/// What the cutscene shows at `t` seconds after the button was pressed.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub t: f32,
    pub eye: Vec3,
    pub target: Vec3,
    pub fov: f32,
    /// how fast the world runs (slow motion while arming, stopped once the strike is called in)
    pub time_scale: f32,
    /// letterbox bars 0..1
    pub bars: f32,
    pub whiteout: f32,
    pub fade: f32,
    pub fringe: f32,
    pub grain: f32,
    /// the truck's lamp strobing
    pub armed: f32,
    /// camera shake 0..1
    pub shake: f32,
    /// title card: opacity and scale
    pub title: f32,
    pub title_scale: f32,
    /// the arming countdown's opacity
    pub countdown: f32,
    /// light bent round the hole, 0..1
    pub lens: f32,
    /// the warp bubble's ring bending the picture, 0..1
    pub ripple: f32,
    /// the picture twisted round the storm, radians at its middle
    pub swirl: f32,
    /// the picture smeared in towards the hole
    pub pull_blur: f32,
    /// back to the game's own camera (the strike is over, the world is coming back)
    pub game_cam: bool,
    /// the whole picture drawn into the hole, 0..1 (1: nothing left, black)
    pub consume: f32,
}

/// The way to look at the core from `dist` off so the camera stays on the map (half width `half`):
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

/// Where the camera stands round the core, `dist` off at `up` metres over the ground, looking along `dir`.
fn standoff(o: Vec3, dir: Vec3, dist: f32, up: f32, half: f32, ground: &dyn Fn(f32, f32) -> f32) -> Vec3 {
    let (d, r) = bearing(o, dir, dist, half);
    let p = o - d * r;
    vec3(p.x, ground(p.x, p.z).max(o.y - 200.0) + up, p.z)
}

fn above_ground(p: Vec3, clear: f32, ground: &dyn Fn(f32, f32) -> f32) -> Vec3 {
    vec3(p.x, p.y.max(ground(p.x, p.z) + clear), p.z)
}

/// The cutscene at `t` seconds since the button was pressed. `bomb`/`bomb_rot` is the truck now,
/// `me`/`me_rot` our own car where the strike froze it. `half` is half the width of the map: the
/// camera never leaves it.
#[allow(clippy::too_many_arguments)]
pub fn frame(t: f32, site: &Site, bomb: Vec3, bomb_rot: Quat, me: Vec3, me_rot: Quat, half: f32, ground: &dyn Fn(f32, f32) -> f32) -> Frame {
    let s = site.s;
    let o = site.o;
    let c = site.core(t);
    let flat = site.fwd;
    let side = site.side();
    let mut f = Frame {
        t,
        eye: Vec3::ZERO,
        target: Vec3::ZERO,
        fov: 50.0,
        time_scale: 0.0,
        bars: smooth(0.0, 0.7, t) * smooth(RESTORE + 1.5, RESTORE + 0.3, t),
        whiteout: 0.0,
        fade: smooth(BLACK - 0.5, BLACK, t) * (1.0 - smooth(RESTORE - 0.01, RESTORE, t)),
        fringe: 0.0,
        grain: 0.035,
        armed: 0.0,
        shake: 0.0,
        title: 0.0,
        title_scale: 1.0,
        countdown: 0.0,
        lens: 0.0,
        ripple: 0.0,
        swirl: 0.0,
        pull_blur: 0.0,
        game_cam: false,
        consume: 0.0,
    };
    let ti = t - IMPACT;
    if t < CALL {
        // ---- A: slow motion, a crane round the truck as its lamp goes frantic and the laser fires
        let u = smooth(0.0, CALL, t);
        let bomb_c = bomb + bomb_rot * vec3(0.0, 0.75, 1.75);
        let a = 2.5 - 1.9 * u;
        let r = 4.6 - 1.2 * u;
        let back = bomb_rot * vec3(a.sin() * r, 0.0, a.cos() * r);
        f.eye = above_ground(bomb_c + back + Vec3::Y * (1.5 - 0.5 * u), 0.6, ground);
        f.target = bomb_c + Vec3::Y * 3.0 * smooth(BEAM, CALL, t);
        f.fov = 52.0 - 10.0 * u;
        f.time_scale = 0.15;
        f.armed = 1.0;
        f.shake = 0.04 + 0.12 * u * u;
        f.countdown = smooth(0.2, 0.5, t) * (1.0 - smooth(BEAM, BEAM + 0.3, t));
        f.fringe = 0.15 * u;
        return f;
    }
    if t < 7.0 {
        // ---- B: down by the truck, looking up the laser to where the sky tears open
        let u = smooth(CALL, 7.0, t);
        f.eye = above_ground(bomb - flat * 5.0 + side * 3.5 + Vec3::Y * 0.9, 0.5, ground);
        let up = smooth(CALL + 0.2, 5.2, t);
        f.target = (bomb + Vec3::Y * 15.0).lerp(site.rift(), up * up);
        f.fov = 62.0 - 24.0 * u;
        f.armed = 1.0 - u;
        f.shake = 0.03;
        return f;
    }
    if t < 11.5 {
        // ---- C: the core rising out of the ground, the rocket a spark coming down behind it
        let u = (t - 7.0) / 4.5;
        let dir = (flat * 0.9 + side * 0.45).normalize();
        f.eye = standoff(o, dir, (420.0 - 50.0 * u) * s, 30.0 * s, half, ground);
        f.target = c + Vec3::Y * (10.0 + 140.0 * smooth(9.5, 11.5, t)) * s;
        f.fov = 60.0;
        f.shake = 0.03 + 0.05 * smooth(RISE, RISE + 1.0, t) * (1.0 - smooth(RISE + 3.0, RISE + 4.5, t));
        return f;
    }
    if t < 15.0 {
        // ---- D: from beside the core, looking up the rocket's path as it comes down at us
        let p = site.rocket(t).unwrap_or(c);
        let up = site.inbound();
        let across = up.cross(Vec3::Y).normalize();
        let u = (t - 11.5) / 3.5;
        f.eye = above_ground(c + across * (260.0 + 30.0 * u) * s - up * 60.0 * s + Vec3::Y * 10.0 * s, 25.0 * s, ground);
        f.target = p.lerp(c, 0.25 + 0.25 * u);
        f.fov = 62.0;
        f.shake = 0.06 + 0.06 * u;
        f.grain = 0.04;
        return f;
    }
    if t < IMPACT + 0.6 {
        // ---- E: on the ground under the core as the rocket comes in
        let dir = (flat * 0.6 - side * 0.8).normalize();
        f.eye = standoff(o, dir, 480.0 * s, 30.0 * s, half, ground);
        f.target = c + Vec3::Y * 90.0 * s;
        f.fov = 58.0;
        f.shake = 0.04 + if ti > 0.0 { 1.2 * (-ti * 3.0).exp() } else { 0.0 };
    } else if t < 23.5 {
        // ---- F: wide, slowly circling the storm as the bubble rolls over us
        let u = (t - IMPACT - 0.6) / (23.5 - IMPACT - 0.6);
        let ang = 0.35 + 0.3 * u;
        let dir = (flat * ang.cos() + side * ang.sin()).normalize();
        f.eye = standoff(o, dir, (900.0 + 80.0 * u) * s, (30.0 + 90.0 * u) * s, half, ground);
        f.target = c + Vec3::Y * 20.0 * s;
        f.fov = 64.0;
        f.shake = 0.05;
    } else if t < COLLAPSE {
        // ---- G: behind our own car, the storm filling the sky ahead
        let mut to = c - me;
        to.y = 0.0;
        let to = to.normalize_or(flat);
        let d = me.distance(c);
        f.eye = above_ground(me - to * 9.0 + Vec3::Y * 2.4, 1.2, ground);
        f.target = c + Vec3::Y * 10.0 * s;
        f.fov = (2.0 * (site.storm(t) * 2.6 / d.max(1.0)).atan().to_degrees()).clamp(30.0, 70.0);
        f.shake = 0.08 + 0.2 * smooth(25.0, COLLAPSE, t);
    } else if t < PULL {
        // ---- H: the black hole, wide, the camera drifting round it
        let u = (t - COLLAPSE) / (PULL - COLLAPSE);
        let ang = -0.5 + 0.35 * u;
        let dir = (flat * ang.cos() + side * ang.sin()).normalize();
        let (d, r) = bearing(o, dir, (820.0 - 80.0 * u) * s, half);
        let p = o - d * r;
        f.eye = vec3(p.x, (ground(p.x, p.z) + 20.0 * s).max(c.y + (70.0 + 30.0 * u) * s), p.z);
        f.target = c;
        f.fov = 58.0;
        f.shake = 0.03 + 0.4 * (-(t - COLLAPSE).max(0.0) * 2.0).exp() * smooth(COLLAPSE - 0.1, COLLAPSE, t);
        let tt = t - 32.3;
        f.title = smooth(0.0, 0.12, tt) * smooth(36.8, 35.8, t);
        f.title_scale = 1.0 + 0.5 * (-tt.max(0.0) * 7.0).exp();
    } else if t < BLACK {
        // ---- I: dragged in, the camera chasing our car down into the hole
        let (p, _, _) = pull(t, site, me, me_rot);
        let to = (c - p).normalize_or(flat);
        let u = smooth(PULL, BLACK, t);
        f.eye = above_ground(p - to * (11.0 - 4.0 * u) + Vec3::Y * (3.0 - 1.5 * u), 0.8, ground);
        f.target = c;
        f.fov = 58.0 + 22.0 * u * u;
        f.shake = 0.12 + 0.3 * u;
        f.pull_blur = smooth(PULL + 3.0, BLACK, t);
        f.consume = smooth(PULL + 2.5, BLACK - 0.2, t).powf(1.4);
        f.fringe = 0.6 * u;
    } else {
        // ---- black, then the world again
        f.eye = me + Vec3::Y * 5.0;
        f.target = me;
        f.game_cam = t >= RESTORE;
        f.time_scale = if t >= RESTORE { 1.0 } else { 0.0 };
        f.whiteout = if t >= RESTORE { 0.22 * (1.0 - smooth(RESTORE, RESTORE + 0.8, t)) } else { 0.0 };
        f.grain = 0.035 * (1.0 - smooth(RESTORE, LENGTH, t));
        return f;
    }
    // the impact's flash, the bubble, the storm twisting the light, the hole bending it
    if ti >= 0.0 {
        f.whiteout = if ti < 0.08 { 0.6 } else { 0.6 * (-(ti - 0.08) * 6.0).exp() };
        f.fringe += 1.2 * (-ti * 1.5).exp();
        f.grain = 0.045;
        let rb = site.bubble(t);
        let d = f.eye.distance(c);
        // the bubble reaching the lens
        let hit = (rb - d) / (60.0 * s);
        if hit > -1.0 && hit < 4.0 {
            f.shake += 0.8 * (-hit.max(0.0) * 1.2).exp() * smooth(-1.0, 0.0, hit);
            f.fringe += 0.8 * (-hit.max(0.0) * 2.0).exp() * smooth(-1.0, 0.0, hit);
        }
        f.ripple = (-ti / 2.0).exp() * (1.0 - smooth(0.0, 1.0, hit));
        f.swirl = 0.9 * smooth(0.5, 4.0, ti) * (site.storm(t) / (170.0 * s)).min(1.0);
    }
    if t >= HOLE - 0.3 {
        f.lens = smooth(HOLE - 0.3, HOLE + 0.8, t);
        f.whiteout = f.whiteout.max(0.22 * (-(t - HOLE).max(0.0) * 3.0).exp() * smooth(HOLE - 0.05, HOLE, t));
        f.swirl = 0.5 * f.lens;
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> Site {
        Site::new(Vec3::ZERO, Vec3::NEG_Z, 700.0)
    }

    #[test]
    fn every_moment_draws_something_sane() {
        let flat = |_: f32, _: f32| 0.0;
        let s = site();
        let mut out = Vec::new();
        let mut t = 0.0;
        let mut most = 0;
        while t < LENGTH {
            puffs(&s, t, vec3(300.0, 0.0, 200.0), vec3(0.0, 150.0, 800.0), &flat, &mut out);
            for p in &out {
                assert!(p.pos.is_finite() && p.size > 0.0 && p.emit.is_finite() && p.stretch.is_finite(), "{t}: {p:?}");
            }
            most = most.max(out.len());
            t += 0.25;
        }
        // the renderer draws up to MAX_BLAST of them
        assert!(most > 1000 && most < 4000, "{most}");
    }

    #[test]
    fn it_happens_in_order() {
        let s = site();
        assert!(s.rocket(LAUNCH + 0.1).unwrap().y > 3000.0);
        assert!(s.rocket(IMPACT - 0.05).unwrap().distance(s.core(IMPACT)) < 30.0);
        assert!(s.core(RISE - 0.1).y < 0.0 && s.core(IMPACT).y > 80.0);
        assert!(s.storm(IMPACT - 0.1) == 0.0 && s.storm(24.0) > 60.0 && s.storm(HOLE) < 1.0);
        assert!(s.horizon(HOLE - 0.1) == 0.0 && s.horizon(35.0) > 30.0 && s.horizon(BLACK) == 0.0);
        // a car a few hundred metres off is swallowed by the end, and not before the pull
        let me = vec3(420.0, 0.0, -150.0);
        assert!(!pull(36.0, &s, me, Quat::IDENTITY).2);
        assert!(pull(BLACK - 0.1, &s, me, Quat::IDENTITY).2);
    }

    #[test]
    fn the_cutscene_runs_its_course() {
        let flat = |_: f32, _: f32| 0.0;
        let s = site();
        let me = vec3(-250.0, 0.0, 300.0);
        let mut t = 0.0;
        while t < LENGTH {
            let f = frame(t, &s, vec3(300.0, 0.0, 200.0), Quat::IDENTITY, me, Quat::IDENTITY, 700.0, &flat);
            assert!(f.eye.is_finite() && f.target.is_finite() && (f.eye - f.target).length() > 1.0, "{t}");
            if t >= CALL && t < BLACK {
                assert!(f.eye.x.abs() < 700.0 && f.eye.z.abs() < 700.0, "camera off the map at {t}: {}", f.eye);
            }
            t += 0.05;
        }
        let at = |t: f32| frame(t, &s, vec3(300.0, 0.0, 200.0), Quat::IDENTITY, me, Quat::IDENTITY, 700.0, &flat);
        assert!(at(1.0).time_scale < 0.5 && at(10.0).time_scale == 0.0);
        assert!(at(IMPACT + 0.05).whiteout > 0.5);
        assert!(at(33.0).title > 0.9 && at(33.0).lens > 0.9);
        // it ends in the dark: the void takes it from there
        assert!(at(BLACK + 0.5).fade > 0.95 && at(LENGTH - 0.05).fade > 0.95 && at(LENGTH - 0.05).bars > 0.95);
        // by the time it goes black nothing is left on screen
        assert!(at(BLACK - 0.25).consume > 0.95 && at(PULL).consume == 0.0);
    }
}
