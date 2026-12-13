//! The void: where the black hole spits you out. A glowing road winding through space, far above
//! the map, with trees and rocks torn off the land drifting across it, and the energy core burning
//! at the far end. Drive into the core and you fall out of the sky, back onto the map.
//!
//! The road is the only ground here: drive off its edge and you fall, and are put back on it.
use std::collections::HashMap;

use glam::{Quat, Vec3, vec3};

use crate::common::Ground;

/// How high the road runs: far above anything on any map (the garage is at 600 m).
pub const Y0: f32 = 5000.0;
/// Half the road's width.
pub const HALF_W: f32 = 9.0;
/// Spacing of the road's centreline points.
const STEP: f32 = 2.0;
/// The road's length.
pub const LENGTH: f32 = 2200.0;
/// Fallen this far below the road: put back on it.
pub const FALL: f32 = 70.0;
/// The core at the end: its radius, and how close counts as driving into it.
pub const CORE_R: f32 = 11.0;
pub const CORE_REACH: f32 = 13.0;
/// The grid the road's points are filed in, for finding the nearest quickly.
const CELL: f32 = 24.0;

fn hash(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B).rotate_left(13);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebrisKind {
    Rock,
    Tree,
}

/// Something torn off the land, drifting across the road (or past it).
#[derive(Clone, Copy, Debug)]
pub struct Debris {
    pub kind: DebrisKind,
    /// where along the road (index of its point)
    pub at: usize,
    /// how far it swings from side to side across the road, and how fast
    pub swing: f32,
    pub rate: f32,
    pub phase: f32,
    /// how high above the road it floats (0: on it, in the way)
    pub lift: f32,
    /// rock radius, or tree height
    pub size: f32,
    pub seed: f32,
}

/// One piece of debris now: where, which way it is turned, and its size.
#[derive(Clone, Copy, Debug)]
pub struct DebrisNow {
    pub kind: DebrisKind,
    pub pos: Vec3,
    pub rot: Quat,
    pub size: f32,
    pub seed: f32,
    /// low enough to hit
    pub solid: bool,
}

pub struct Course {
    /// centreline, every STEP metres
    pub pts: Vec<Vec3>,
    /// the way along the road at each point (flat)
    pub dirs: Vec<Vec3>,
    grid: HashMap<(i32, i32), Vec<u32>>,
    pub debris: Vec<Debris>,
}

impl Course {
    pub fn new() -> Course {
        let n = (LENGTH / STEP) as usize + 1;
        let mut pts = Vec::with_capacity(n);
        let mut dirs = Vec::with_capacity(n);
        let mut p = vec3(0.0, Y0, 0.0);
        for i in 0..n {
            let s = i as f32 * STEP;
            // never turned more than ~75 degrees off straight on: the road never crosses itself
            let head = 0.85 * (s / 230.0).sin() + 0.4 * (s / 97.0 + 1.0).sin() * (s / 400.0).min(1.0);
            let d = vec3(head.sin(), 0.0, -head.cos());
            p.y = Y0 + 14.0 * (s / 160.0).sin() * (s / 300.0).min(1.0) + 6.0 * (s / 63.0 + 2.0).sin() * (s / 500.0).min(1.0);
            pts.push(p);
            dirs.push(d);
            p += d * STEP;
        }
        let mut grid: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, q) in pts.iter().enumerate() {
            grid.entry(((q.x / CELL).floor() as i32, (q.z / CELL).floor() as i32)).or_default().push(i as u32);
        }
        // the debris: rocks and trees, thicker the further in, none on the first stretch
        let mut debris = Vec::new();
        let mut i = 0u32;
        let mut s = 160.0;
        while s < LENGTH - 90.0 {
            let k = s / LENGTH;
            let kind = if hash(i, 1) < 0.55 { DebrisKind::Rock } else { DebrisKind::Tree };
            let lift = if hash(i, 2) < 0.7 { 0.0 } else { 8.0 + 30.0 * hash(i, 3) };
            debris.push(Debris {
                kind,
                at: (s / STEP) as usize,
                swing: 4.0 + 13.0 * hash(i, 4),
                rate: 0.25 + 0.5 * hash(i, 5) + 0.3 * k,
                phase: hash(i, 6) * std::f32::consts::TAU,
                lift,
                size: if kind == DebrisKind::Rock { 1.4 + 2.2 * hash(i, 7) } else { 7.0 + 5.0 * hash(i, 7) },
                seed: hash(i, 8),
            });
            s += 34.0 - 16.0 * k + 14.0 * hash(i, 9);
            i += 1;
        }
        Course { pts, dirs, grid, debris }
    }

    /// The nearest point of the road: its index, and how far off the centreline across it.
    pub fn nearest(&self, x: f32, z: f32) -> Option<(usize, f32)> {
        let (cx, cz) = ((x / CELL).floor() as i32, (z / CELL).floor() as i32);
        let mut best: Option<(usize, f32)> = None;
        for j in -1..=1 {
            for i in -1..=1 {
                for &k in self.grid.get(&(cx + i, cz + j)).into_iter().flatten() {
                    let q = self.pts[k as usize];
                    let d = (q.x - x).powi(2) + (q.z - z).powi(2);
                    if best.is_none_or(|b| d < b.1) {
                        best = Some((k as usize, d));
                    }
                }
            }
        }
        best.map(|(k, _)| {
            let q = self.pts[k];
            let side = self.dirs[k].cross(Vec3::Y);
            (k, (vec3(x, q.y, z) - q).dot(side))
        })
    }

    /// The road's surface height near (x, z), if (x, z) is on the road.
    pub fn road_height(&self, x: f32, z: f32) -> Option<f32> {
        let (k, side) = self.nearest(x, z)?;
        if side.abs() > HALF_W {
            return None;
        }
        // between this point and the next, along the road
        let q = self.pts[k];
        let along = (vec3(x, q.y, z) - q).dot(self.dirs[k]) / STEP;
        let other = if along >= 0.0 { (k + 1).min(self.pts.len() - 1) } else { k.saturating_sub(1) };
        let y = q.y + (self.pts[other].y - q.y) * along.abs().min(1.0);
        // past the very ends there is nothing
        if (k == 0 && along < -0.5) || (k == self.pts.len() - 1 && along > 0.5) {
            return None;
        }
        Some(y)
    }

    /// Where the car stands at road point `i`, and which way it faces.
    pub fn pose_at(&self, i: usize) -> (Vec3, Quat) {
        let i = i.min(self.pts.len() - 2);
        let d = self.dirs[i];
        let rot = Quat::from_rotation_arc(Vec3::NEG_Z, d);
        (self.pts[i] + Vec3::Y * 0.9, rot)
    }

    /// The core, burning on the road's far end.
    pub fn core(&self) -> Vec3 {
        let n = self.pts.len();
        self.pts[n - 1] - self.dirs[n - 1] * 6.0 + Vec3::Y * (CORE_R + 1.5)
    }

    /// Where the white hole opens, just behind the road's start, and the way out of it.
    pub fn mouth(&self) -> (Vec3, Vec3) {
        (self.pts[0] - self.dirs[0] * 30.0 + Vec3::Y * 9.0, self.dirs[0])
    }

    /// Every piece of debris at time `t` (seconds since we came through).
    pub fn debris_at(&self, t: f32, out: &mut Vec<DebrisNow>) {
        out.clear();
        for d in &self.debris {
            let q = self.pts[d.at.min(self.pts.len() - 1)];
            let side = self.dirs[d.at.min(self.dirs.len() - 1)].cross(Vec3::Y);
            let off = d.swing * (t * d.rate + d.phase).sin();
            let bob = 0.6 * (t * 0.7 + d.seed * 9.0).sin();
            let base = match d.kind {
                DebrisKind::Rock => d.size * 0.85,
                DebrisKind::Tree => 0.4,
            };
            let pos = q + side * off + Vec3::Y * (base + d.lift + bob + if d.lift > 0.0 { 0.0 } else { 0.0 });
            let spin = t * (0.2 + 0.5 * d.seed) + d.seed * 20.0;
            let rot = match d.kind {
                DebrisKind::Rock => Quat::from_euler(glam::EulerRot::YXZ, spin, spin * 0.7, 0.3),
                // trees drift upright-ish, slowly keeling over
                DebrisKind::Tree => Quat::from_rotation_y(spin * 0.3) * Quat::from_rotation_z(0.25 * (t * 0.3 + d.seed * 5.0).sin()),
            };
            out.push(DebrisNow { kind: d.kind, pos, rot, size: d.size, seed: d.seed, solid: d.lift == 0.0 });
        }
    }

    /// The posts the car can hit near `p`: (x, z, radius, top), for the sim's `collide`.
    pub fn solids_near(&self, now: &[DebrisNow], p: Vec3) -> Vec<(f32, f32, f32, f32)> {
        now.iter()
            .filter(|d| d.solid && d.pos.distance(p) < 40.0)
            .map(|d| match d.kind {
                DebrisKind::Rock => (d.pos.x, d.pos.z, d.size * 0.9, d.pos.y + d.size),
                DebrisKind::Tree => (d.pos.x, d.pos.z, 0.6, d.pos.y + d.size),
            })
            .collect()
    }

    /// How far along the road `p` is, 0..1.
    pub fn progress(&self, p: Vec3) -> f32 {
        self.nearest(p.x, p.z).map_or(0.0, |(k, _)| k as f32 / (self.pts.len() - 1) as f32)
    }
}

impl Ground for Course {
    fn height(&self, x: f32, z: f32) -> f32 {
        // off the road there is nothing for a long way down
        self.road_height(x, z).unwrap_or(Y0 - 4000.0)
    }
    fn normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.5;
        let h = |x: f32, z: f32| self.road_height(x, z);
        match (h(x + e, z), h(x - e, z), h(x, z + e), h(x, z - e)) {
            (Some(a), Some(b), Some(c), Some(d)) => vec3(b - a, 2.0 * e, d - c).normalize(),
            _ => Vec3::Y,
        }
    }
    fn grip(&self, _: f32, _: f32) -> f32 {
        1.05
    }
    fn surface(&self, _: f32, _: f32) -> u8 {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_road_holds_together() {
        let c = Course::new();
        // every point is on the road, right down the middle, and the road never crosses itself
        for (i, p) in c.pts.iter().enumerate().step_by(7) {
            let (k, side) = c.nearest(p.x, p.z).unwrap();
            assert!(k.abs_diff(i) <= 1 && side.abs() < 0.5, "{i}: {k} {side}");
            assert!((c.road_height(p.x, p.z).unwrap() - p.y).abs() < 0.2);
        }
        // off the edge there is nothing
        let (p, d) = (c.pts[300], c.dirs[300]);
        let off = p + d.cross(Vec3::Y) * (HALF_W + 2.0);
        assert!(c.road_height(off.x, off.z).is_none() && c.height(off.x, off.z) < Y0 - 1000.0);
        // gentle enough to drive
        for w in c.pts.windows(2) {
            assert!(((w[1].y - w[0].y) / STEP).abs() < 0.3);
        }
        assert!(c.debris.len() > 50);
        let (end, start) = (c.core(), c.pts[0]);
        assert!(end.distance(start) > 1200.0);
    }

    #[test]
    fn debris_crosses_the_road() {
        let c = Course::new();
        let mut now = Vec::new();
        let mut crossed = 0;
        for t in [0.0, 1.5, 3.0, 4.5] {
            c.debris_at(t, &mut now);
            crossed += now.iter().filter(|d| d.solid && c.road_height(d.pos.x, d.pos.z).is_some()).count();
        }
        assert!(crossed > 40, "{crossed}");
    }
}

// ------------------------------------------------------------------ what it looks like, and the shots
use crate::render::blast::Puff;

/// The cutscene of coming through: the white hole tears open, the land's rubble pours out, then us.
pub const ARRIVE: f32 = 6.5;
/// When our car is thrown out of the white hole.
pub const SPAT: f32 = 3.4;
/// Leaving, seconds since we reached the core: sucked in until SUCK (then the world comes back),
/// the sky tears open at TEAR, we drop out of it at DROP, land at LAND, and it is over at LEAVE.
pub const SUCK: f32 = 1.9;
pub const TEAR: f32 = SUCK + 0.7;
pub const DROP: f32 = SUCK + 3.0;
pub const LAND: f32 = DROP + 3.4;
pub const LEAVE: f32 = LAND + 1.8;

const CYAN: Vec3 = vec3(0.30, 0.85, 1.0);
const VIOLET: Vec3 = vec3(0.55, 0.25, 1.0);

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn bark(seed: f32) -> Vec3 {
    vec3(0.20, 0.13, 0.08) * (0.8 + 0.4 * seed)
}
fn leaves(seed: f32) -> Vec3 {
    vec3(0.10, 0.22, 0.06).lerp(vec3(0.30, 0.28, 0.07), (seed * 7.0).fract() * 0.6)
}
fn stone(seed: f32) -> Vec3 {
    vec3(0.30, 0.28, 0.26) * (0.75 + 0.5 * seed)
}

/// A tree: a trunk and a few lumps of leaves, `h` tall, standing up `rot`'s Y from `base`.
fn tree(base: Vec3, rot: Quat, h: f32, seed: f32, out: &mut Vec<Puff>) {
    let up = rot * Vec3::Y;
    out.push(Puff::rock(base + up * h * 0.35, 0.32 + 0.03 * h, bark(seed), up * h * 0.33, seed));
    for k in 0..3 {
        let kf = k as f32;
        let off = rot * vec3((seed * 13.0 + kf * 2.1).sin(), 0.0, (seed * 7.0 + kf * 2.1).cos()) * h * 0.12;
        out.push(Puff::rock(base + up * h * (0.62 + 0.14 * kf) + off, h * (0.26 - 0.05 * kf), leaves(seed + kf * 0.1), Vec3::ZERO, (seed + kf * 0.37).fract()));
    }
}

impl Course {
    /// The land's leftovers hanging in the distance: big slabs of rock, some still with trees.
    fn islands(&self, t: f32, out: &mut Vec<Puff>) {
        let n = self.pts.len();
        for i in 0..46u32 {
            let k = ((hash(i, 1) * n as f32) as usize).min(n - 1);
            let side = self.dirs[k].cross(Vec3::Y);
            let off = (if hash(i, 2) < 0.5 { -1.0 } else { 1.0 }) * (140.0 + 520.0 * hash(i, 3));
            let size = 18.0 + 50.0 * hash(i, 4);
            let p = self.pts[k] + side * off + Vec3::Y * ((hash(i, 5) - 0.45) * 260.0) + Vec3::Y * (t * 0.3 + i as f32).sin() * 3.0;
            let s = hash(i, 6);
            out.push(Puff::rock(p, size, stone(s), Vec3::ZERO, s));
            if hash(i, 7) < 0.6 {
                // a crust of grass and a few trees on top
                out.push(Puff::rock(p + Vec3::Y * size * 0.55, size * 0.7, vec3(0.12, 0.20, 0.07), Vec3::ZERO, (s + 0.3).fract()));
                for j in 0..3 {
                    let a = hash(i, 10 + j) * std::f32::consts::TAU;
                    let base = p + vec3(a.cos(), 0.0, a.sin()) * size * 0.35 + Vec3::Y * size * 0.8;
                    tree(base, Quat::IDENTITY, size * 0.45, hash(i, 20 + j), out);
                }
            }
        }
    }

    /// The core at the end of the road, burning, with a pillar of light so it shows a long way off.
    fn core_puffs(&self, t: f32, out: &mut Vec<Puff>) {
        let c = self.core();
        let pulse = 0.85 + 0.15 * (t * 6.0).sin();
        out.push(Puff::glow(c, CORE_R, vec3(0.8, 0.97, 1.0) * 45.0 * pulse, 0.1));
        out.push(Puff::glow(c, CORE_R * 5.0, CYAN * 3.0, 0.2));
        out.push(Puff::glow(c, CORE_R * 22.0, VIOLET * 0.5, 0.3));
        out.push(Puff::streak(c - Vec3::Y * 900.0, c + Vec3::Y * 2500.0, 3.0, CYAN * 8.0 * pulse, 0.4));
        out.push(Puff::streak(c - Vec3::Y * 900.0, c + Vec3::Y * 2500.0, 14.0, CYAN * 0.7, 0.5));
        for (k, r) in [1.6f32, 2.1, 2.7].into_iter().enumerate() {
            let q = Quat::from_rotation_y(t * (0.6 + 0.3 * k as f32)) * Quat::from_rotation_x(0.5 + k as f32 * 0.8 + 0.2 * (t * 0.4).sin());
            let segs = 32;
            for i in 0..segs {
                let a0 = i as f32 / segs as f32 * std::f32::consts::TAU + t * (1.0 - 0.6 * k as f32);
                let a1 = a0 + std::f32::consts::TAU / segs as f32 * 0.8;
                let p0 = c + q * vec3(a0.cos(), 0.0, a0.sin()) * CORE_R * r;
                let p1 = c + q * vec3(a1.cos(), 0.0, a1.sin()) * CORE_R * r;
                out.push(Puff::streak(p0, p1, 0.5, CYAN.lerp(Vec3::ONE, 0.3) * 12.0, hash(i as u32, 30 + k as u32)));
            }
        }
    }

    /// Everything out here at `t`: the debris (already worked out in `now`), the islands, the core,
    /// and specks of dust streaming past `eye` so speed shows against the black.
    pub fn puffs(&self, t: f32, now: &[DebrisNow], eye: Vec3, out: &mut Vec<Puff>) {
        out.clear();
        for d in now {
            match d.kind {
                DebrisKind::Rock => out.push(Puff::rock(d.pos, d.size, stone(d.seed), Vec3::ZERO, d.seed)),
                DebrisKind::Tree => tree(d.pos, d.rot, d.size, d.seed, out),
            }
        }
        self.islands(t, out);
        self.core_puffs(t, out);
        // close to the core, light pours into it from all round
        let near = smooth(700.0, 150.0, eye.distance(self.core()));
        if near > 0.0 {
            let c = self.core();
            for i in 0..160u32 {
                let d = vec3(hash(i, 1) - 0.5, hash(i, 2) - 0.5, hash(i, 3) - 0.5).normalize_or_zero();
                let ph = (hash(i, 5) + t * (0.3 + 0.4 * hash(i, 4))).fract();
                let r = 260.0 * (1.0 - ph) + CORE_R;
                let col = CYAN.lerp(VIOLET, hash(i, 6)) * (2.0 + 8.0 * ph) * near;
                out.push(Puff::streak(c + d * r, c + d * (r * 0.7).max(CORE_R), 0.3 + 0.4 * hash(i, 7), col, hash(i, 8)));
            }
        }
        // dust: a box of specks round the camera, each wrapping round as we pass it
        let cell = 90.0;
        for i in 0..260u32 {
            let base = vec3(hash(i, 1), hash(i, 2), hash(i, 3)) * cell;
            let rel = (base - eye).rem_euclid(Vec3::splat(cell)) - Vec3::splat(cell * 0.5);
            let p = eye + rel;
            let far = rel.length() / (cell * 0.5);
            // faded out close up too, so none blooms into a ball in front of the lens
            let near = smooth(4.0, 14.0, rel.length());
            out.push(Puff::glow(p, 0.12 + 0.1 * hash(i, 4), vec3(0.7, 0.8, 1.0) * 6.0 * (1.0 - far).max(0.0) * near, hash(i, 5)));
        }
    }

    /// The white hole we come out of: tearing open, pouring out rubble, then us.
    pub fn arrive_puffs(&self, t: f32, out: &mut Vec<Puff>) {
        let (m, dir) = self.mouth();
        let a = dir.cross(Vec3::Y).normalize();
        let b = Vec3::Y;
        let open = smooth(0.7, 1.6, t) * (1.0 - smooth(ARRIVE - 1.2, ARRIVE + 0.5, t));
        if open <= 0.0 {
            return;
        }
        let r = 16.0 * open;
        let segs = 48;
        for i in 0..segs {
            let a0 = i as f32 / segs as f32 * std::f32::consts::TAU - t * 1.2;
            let a1 = a0 + std::f32::consts::TAU / segs as f32 * 1.1;
            let w = |x: f32| r * (1.0 + 0.07 * (x * 6.0 + t * 4.0).sin());
            out.push(Puff::streak(m + (a * a0.cos() + b * a0.sin()) * w(a0), m + (a * a1.cos() + b * a1.sin()) * w(a1), 0.7, vec3(0.9, 0.95, 1.0) * 22.0 * open, hash(i as u32, 40)));
        }
        out.push(Puff::glow(m, r * 1.1, vec3(0.9, 0.95, 1.0) * 6.0 * open, 0.6));
        out.push(Puff::glow(m, r * 4.0, VIOLET * 0.8 * open, 0.7));
        // rubble thrown out of it, flying at us and on past
        for i in 0..70u32 {
            let t0 = 1.3 + 2.4 * hash(i, 1);
            let age = t - t0;
            if !(0.0..4.0).contains(&age) {
                continue;
            }
            let spread = vec3((hash(i, 2) - 0.5) * 0.9, (hash(i, 3) - 0.35) * 0.5, 0.0);
            let v = (dir + a * spread.x + Vec3::Y * spread.y).normalize() * (40.0 + 40.0 * hash(i, 4));
            let p = m + v * age - Vec3::Y * 1.5 * age * age;
            let s = hash(i, 5);
            let rot = Quat::from_euler(glam::EulerRot::XYZ, age * (2.0 + 3.0 * s), age * 1.3, s * 6.0);
            if hash(i, 6) < 0.6 {
                out.push(Puff::rock(p, 0.8 + 2.2 * s, stone(s), Vec3::ZERO, s));
            } else {
                tree(p, rot, 5.0 + 5.0 * s, s, out);
            }
        }
    }

    /// The camera while we come through: off to the side, watching the white hole, then us.
    pub fn arrive_camera(&self, t: f32, car: Vec3) -> (Vec3, Vec3, f32) {
        let (m, dir) = self.mouth();
        let side = dir.cross(Vec3::Y).normalize();
        let eye = self.pts[32] + side * 14.0 + Vec3::Y * 4.0;
        let look = if t < SPAT { m } else { m.lerp(car, smooth(SPAT, SPAT + 0.6, t)) };
        (eye + Vec3::Y * 1.5 * smooth(SPAT, ARRIVE, t), look, 50.0 - 8.0 * smooth(0.5, SPAT, t))
    }
}

/// The post effects while we leave: the warp's centre and how hard it bends, the fades, the shake.
#[derive(Default, Clone, Copy)]
pub struct LeaveFx {
    pub at: Vec3,
    pub swirl: f32,
    pub pull_blur: f32,
    pub consume: f32,
    pub bubble_r: f32,
    pub ripple: f32,
    pub whiteout: f32,
    pub fade: f32,
    pub fringe: f32,
    pub shake: f32,
}

/// Where the sky tears open, over `home` and out ahead of it.
pub fn tear_at(home: (Vec3, Quat)) -> Vec3 {
    home.0 + Vec3::Y * 330.0 + home.1 * Vec3::NEG_Z * 170.0
}

/// Where the car is while we leave: dragged into the core and spun (`from` is where we were when
/// it caught us), then thrown out of the tear and guided down onto `home`.
pub fn leave_pose(home: (Vec3, Quat), from: (Vec3, Quat), core: Vec3, t: f32) -> (Vec3, Quat) {
    if t < SUCK {
        let u = (t / SUCK).clamp(0.0, 1.0);
        let p = from.0.lerp(core, u * u * 0.9);
        return (p, from.1 * Quat::from_rotation_z(u * u * 5.0) * Quat::from_rotation_x(u * u * u * 1.5));
    }
    let (h, r) = home;
    let fwd = r * Vec3::NEG_Z;
    let u = ((t - DROP) / (LAND - DROP)).clamp(0.0, 1.0);
    // fast out of the tear, eased down by the rings, a soft touch at the end
    let s = 1.0 - (1.0 - u).powi(2);
    let top = tear_at(home);
    let arc = fwd.cross(Vec3::Y) * (u * 9.0).sin() * 18.0 * (1.0 - u);
    let pos = top.lerp(h + Vec3::Y * 0.4, s) + arc;
    let left = 1.0 - smooth(0.0, 0.8, u);
    let tumble = Quat::from_euler(glam::EulerRot::XYZ, 7.0 * left, 3.0 * left, 4.0 * left);
    (pos, (r * tumble).slerp(r, smooth(0.45, 0.9, u)))
}

/// The camera while we leave: riding behind the car into the core, then down on the road looking
/// up as the sky tears, following us down, and settling in behind the car.
pub fn leave_camera(home: (Vec3, Quat), from: (Vec3, Quat), core: Vec3, t: f32, car: Vec3) -> (Vec3, Vec3, f32) {
    if t < SUCK {
        let to = (core - from.0).normalize_or_zero();
        let u = t / SUCK;
        let eye = from.0.lerp(core, u * u * 0.8) - to * (9.0 - 5.0 * u) + Vec3::Y * 3.0;
        return (eye, core, 62.0 + 30.0 * u * u);
    }
    let (h, r) = home;
    let fwd = r * Vec3::NEG_Z;
    let side = fwd.cross(Vec3::Y);
    let tear = tear_at(home);
    let ground = h - fwd * 34.0 + side * 3.0 + Vec3::Y * 2.0;
    let chase = h - fwd * 8.0 + Vec3::Y * 2.8;
    let k = smooth(LAND + 0.2, LEAVE - 0.1, t);
    let eye = ground.lerp(chase, k);
    let look = if t < DROP { tear } else { tear.lerp(car, smooth(DROP, DROP + 0.5, t)) };
    let target = look.lerp(h + fwd * 6.0, k);
    // wide on the sky, closing in on the car as it falls
    let fov = 74.0 - 44.0 * smooth(DROP + 0.3, DROP + 1.5, t) + 34.0 * k;
    (eye, target, fov)
}

pub fn leave_fx(home: (Vec3, Quat), core: Vec3, t: f32) -> LeaveFx {
    let mut f = LeaveFx::default();
    if t < SUCK {
        f.at = core;
        f.swirl = 2.2 * smooth(0.0, SUCK, t);
        f.pull_blur = smooth(0.2, SUCK, t);
        f.consume = smooth(0.5, SUCK - 0.05, t).powf(1.3);
        f.fringe = 1.4 * smooth(0.0, SUCK, t);
        f.shake = 0.4 + 0.8 * smooth(0.0, SUCK, t);
        return f;
    }
    let tear = tear_at(home);
    f.at = tear;
    // light comes back in a flash
    f.fade = 1.0 - smooth(SUCK, SUCK + 0.35, t);
    f.whiteout = 0.5 * smooth(SUCK, SUCK + 0.1, t) * (1.0 - smooth(SUCK + 0.1, SUCK + 0.9, t));
    // the sky tearing: a bubble rolls out of it and the sky twists round it
    let ti = t - TEAR;
    if ti > 0.0 {
        f.bubble_r = 60.0 + 900.0 * smooth(0.0, 2.2, ti);
        f.ripple = 1.6 * (-ti * 1.1).exp();
        f.swirl = 0.5 * smooth(0.0, 1.0, ti) * (1.0 - smooth(LAND - 0.5, LAND + 0.5, t));
        f.shake = 0.5 * (-ti * 1.5).exp();
        f.fringe = 0.9 * (-ti * 1.2).exp();
    }
    // out we come: a flash at the tear
    let td = t - DROP;
    if td > -0.1 {
        f.whiteout = f.whiteout.max(0.2 * (-(td.max(0.0)) * 4.0).exp() * smooth(-0.1, 0.0, td));
        f.fringe = f.fringe.max(0.7 * (-(td.max(0.0)) * 2.0).exp());
        f.shake = f.shake.max(0.25 * smooth(DROP, LAND, t));
    }
    // and down: the ground shakes and the light rings out from where we land
    let tl = t - LAND;
    if tl > 0.0 {
        f.at = home.0;
        f.bubble_r = 8.0 + 140.0 * smooth(0.0, 1.2, tl);
        f.ripple = 1.4 * (-tl * 2.0).exp();
        f.swirl = 0.0;
        f.whiteout = 0.15 * (-tl * 5.0).exp();
        f.shake = 1.4 * (-tl * 3.0).exp();
        f.fringe = 0.3 * (-tl * 2.0).exp();
    }
    f
}

/// Light lines raking in towards the core as it pulls us in, and its glow swelling to fill the view.
pub fn suck_puffs(core: Vec3, eye: Vec3, t: f32, out: &mut Vec<Puff>) {
    let u = smooth(0.0, SUCK, t);
    out.push(Puff::glow(core, CORE_R * (1.5 + 2.0 * u), vec3(0.8, 0.95, 1.0) * (5.0 + 8.0 * u), 0.2));
    out.push(Puff::glow(core, CORE_R * (8.0 + 10.0 * u), VIOLET * (0.8 + 1.2 * u), 0.4));
    for i in 0..220u32 {
        let d = vec3(hash(i, 1) - 0.5, hash(i, 2) - 0.5, hash(i, 3) - 0.5).normalize_or_zero();
        let speed = 0.6 + 0.8 * hash(i, 4);
        let ph = (hash(i, 5) + t * speed * (1.0 + 2.0 * u)).fract();
        let r = 220.0 * (1.0 - ph) + CORE_R;
        let a = core + d * r;
        let b = core + d * (r * (0.55 + 0.25 * ph)).max(CORE_R * 0.5);
        let c = CYAN.lerp(VIOLET, hash(i, 6)).lerp(Vec3::ONE, 0.3) * (3.0 + 10.0 * ph) * (0.3 + u);
        out.push(Puff::streak(a, b, 0.35 + 0.5 * hash(i, 7), c, hash(i, 8)));
    }
    // sparks whipping past the lens
    for i in 0..60u32 {
        let d = vec3(hash(i, 11) - 0.5, hash(i, 12) - 0.5, hash(i, 13) - 0.5).normalize_or_zero();
        let ph = (hash(i, 14) + t * 2.5).fract();
        let p = eye.lerp(core, ph * 0.5) + d * 12.0 * (1.0 - ph);
        let to = (core - p).normalize_or_zero();
        out.push(Puff::streak(p, p + to * (4.0 + 10.0 * u), 0.08, vec3(0.9, 0.95, 1.0) * 14.0 * u, hash(i, 15)));
    }
}

/// The tear in the sky, the bolts off it, the car's burning trail and the guide rings, and the
/// landing's ring of light and dust.
pub fn descent_puffs(home: (Vec3, Quat), t: f32, out: &mut Vec<Puff>) {
    out.clear();
    if t < SUCK {
        return;
    }
    let (h, r) = home;
    let fwd = r * Vec3::NEG_Z;
    let side = fwd.cross(Vec3::Y).normalize();
    let tear = tear_at(home);
    let ti = t - TEAR;
    let open = smooth(0.0, 1.6, ti) * (1.0 - smooth(LAND + 0.4, LEAVE + 0.3, t));
    let flick = |i: u32, k: u32| hash(i + (t * 14.0) as u32 * 977, k);
    if open > 0.0 {
        // a jagged rip across the sky, facing the road below: two ragged lips of white fire, a
        // glimpse of the void between them, and violet light bleeding out
        let eye = h - fwd * 34.0 + Vec3::Y * 2.0;
        let view = (tear - eye).normalize();
        let across = (side * 0.94 + Vec3::Y * 0.34).normalize();
        let up = view.cross(across).normalize();
        let len = 210.0 * open.sqrt();
        let gap = 46.0 * open;
        let n = 40u32;
        let lip = |i: u32, sgn: f32| {
            let x = i as f32 / n as f32 * 2.0 - 1.0;
            let wide = (1.0 - x * x).max(0.0).powf(0.7);
            let j = (hash(i, 60 + (sgn > 0.0) as u32) - 0.5) * 0.5 + 0.12 * (t * 7.0 + i as f32 * 1.7).sin();
            tear + across * x * len + up * (sgn * wide + j * (0.4 + wide)) * gap
        };
        for sgn in [-1.0f32, 1.0] {
            for i in 0..n {
                let (a, b) = (lip(i, sgn), lip(i + 1, sgn));
                out.push(Puff::streak(a, b, 1.2 + 2.0 * open, vec3(0.95, 0.97, 1.0) * 24.0 * open, hash(i, 62)));
                out.push(Puff::streak(a, b, 7.0 + 12.0 * open, CYAN.lerp(VIOLET, 0.6) * 1.6 * open, hash(i, 63)));
            }
        }
        // inside: the dark of space, with stars
        for i in 1..n {
            let (a, b) = (lip(i, -1.0), lip(i, 1.0));
            let m = (a + b) * 0.5;
            let hgt = a.distance(b);
            if hgt > 4.0 {
                out.push(Puff::smoke(m, hgt * 0.42, vec3(0.03, 0.01, 0.07), 0.95, VIOLET * 0.25, 1.0, hash(i, 64)));
            }
            for k in 0..3u32 {
                let q = a.lerp(b, 0.2 + 0.6 * hash(i * 3 + k, 65)) - view * 2.0;
                out.push(Puff::glow(q, 0.5 + 0.8 * hash(i * 3 + k, 66), vec3(0.9, 0.9, 1.0) * 20.0 * open * smooth(4.0, 20.0, hgt), hash(i, 67)));
            }
        }
        // the sky round it lit violet, and embers drifting off the lips
        for i in 0..50u32 {
            let k = (hash(i, 68) * n as f32) as u32;
            let base = lip(k, if hash(i, 69) < 0.5 { -1.0 } else { 1.0 });
            let ph = (hash(i, 76) + t * 0.5).fract();
            let p = base + (up * (hash(i, 77) - 0.5) + across * (hash(i, 78) - 0.5)) * 50.0 * ph - Vec3::Y * 30.0 * ph;
            out.push(Puff::glow(p, 0.8 + 1.4 * (1.0 - ph), vec3(1.0, 0.6, 1.0) * 14.0 * (1.0 - ph) * open, hash(i, 79)));
        }
        out.push(Puff::glow(tear, len * 0.9, VIOLET * 1.4 * open, 0.1));
        out.push(Puff::glow(tear, len * 0.35, vec3(0.85, 0.9, 1.0) * 4.0 * open, 0.2));
        // lightning crawling off it
        for b in 0..5u32 {
            if flick(b, 70) > 0.45 {
                continue;
            }
            let mut p = tear + across * (flick(b, 71) - 0.5) * len * 1.6;
            for k in 0..7u32 {
                let q = p + (side * (flick(b * 9 + k, 72) - 0.5) * 2.0 + Vec3::Y * (flick(b * 9 + k, 73) - 0.7) + fwd * (flick(b * 9 + k, 74) - 0.5)) * 30.0;
                out.push(Puff::streak(p, q, 0.6, vec3(0.8, 0.85, 1.0) * 26.0 * open, hash(b, 75 + k)));
                p = q;
            }
        }
        // bits of the void falling out with us, burning as they come
        for i in 0..40u32 {
            let t0 = TEAR + 0.5 + 5.0 * hash(i, 80);
            let age = t - t0;
            if !(0.0..3.5).contains(&age) {
                continue;
            }
            let v = (side * (hash(i, 81) - 0.5) * 1.2 + fwd * (hash(i, 82) - 0.5) * 0.8 - Vec3::Y * 0.3) * (30.0 + 40.0 * hash(i, 83));
            let p = tear + across * (hash(i, 84) - 0.5) * len + v * age - Vec3::Y * 4.9 * age * age;
            let vel = v - Vec3::Y * 9.8 * age;
            let s = hash(i, 85);
            out.push(Puff::rock(p, 0.8 + 1.8 * s, vec3(0.25, 0.22, 0.3), Vec3::ZERO, s));
            out.push(Puff::streak(p, p - vel * 0.25, 0.9 + s, vec3(1.0, 0.55, 0.9) * 8.0, s));
        }
    }
    // our car's trail of light, from the tear down to us, and a burning glow round it
    if t > DROP {
        let (c, _) = leave_pose(home, home, h, t);
        let hot = 1.0 - smooth(LAND - 1.2, LAND, t);
        out.push(Puff::glow(c, 4.0, vec3(0.8, 0.95, 1.0) * 10.0 * hot, 0.3));
        out.push(Puff::glow(c, 12.0, CYAN * 3.0 * hot, 0.32));
        out.push(Puff::glow(c, 30.0, VIOLET * 1.2 * hot, 0.35));
        for i in 0..24u32 {
            let ph = (hash(i, 96) + t * 3.0).fract();
            let d = vec3(hash(i, 97) - 0.5, hash(i, 98) - 0.5, hash(i, 99) - 0.5).normalize_or_zero();
            let p = c + d * 2.5 + Vec3::Y * 26.0 * ph;
            out.push(Puff::streak(p, p + Vec3::Y * 6.0, 0.15, vec3(1.0, 0.8, 1.0) * 16.0 * (1.0 - ph) * hot, hash(i, 100)));
        }
        for k in 1..40 {
            let tk = t - k as f32 * 0.05;
            if tk < DROP {
                break;
            }
            let (a, _) = leave_pose(home, home, h, tk);
            let (b, _) = leave_pose(home, home, h, tk + 0.05);
            let fade = 1.0 - k as f32 / 40.0;
            let land = 1.0 - smooth(LAND - 0.4, LAND + 0.3, t);
            out.push(Puff::streak(a, b, 0.5 + 1.8 * fade, CYAN.lerp(VIOLET, 1.0 - fade) * 9.0 * fade * land, k as f32 * 0.1));
        }
    }
    // the guide: a pillar from the road to the tear, and rings to fall through
    let on = smooth(TEAR + 0.6, DROP, t) * (1.0 - smooth(LAND, LAND + 0.8, t));
    if on > 0.0 {
        let pulse = 0.85 + 0.15 * (t * 6.0).sin();
        out.push(Puff::streak(h, tear, 1.4, CYAN * 8.0 * on * pulse, 0.1));
        out.push(Puff::streak(h, tear, 6.0, CYAN * 0.8 * on, 0.2));
        for k in 0..6u32 {
            let u = (k as f32 + 0.5) / 6.0;
            let (c, _) = leave_pose(home, home, h, DROP + (LAND - DROP) * (1.0 - (1.0 - u).sqrt()));
            let rr = 9.0 + 6.0 * (1.0 - u);
            let spin = t * 0.9 * if k % 2 == 0 { 1.0 } else { -1.0 };
            let segs = 30;
            for i in 0..segs {
                let a0 = i as f32 / segs as f32 * std::f32::consts::TAU + spin;
                let a1 = a0 + std::f32::consts::TAU / segs as f32 * 0.75;
                let p0 = c + (side * a0.cos() + fwd * a0.sin()) * rr;
                let p1 = c + (side * a1.cos() + fwd * a1.sin()) * rr;
                out.push(Puff::streak(p0, p1, 0.4, CYAN.lerp(VIOLET, u) * 14.0 * on, hash(i as u32, 50 + k)));
            }
        }
    }
    // the landing: a ring of light racing out over the ground, and a burst of dust
    let tl = t - LAND;
    if tl > 0.0 {
        let k = (-tl * 1.6).exp();
        // sparks thrown up and out
        for i in 0..60u32 {
            let a = hash(i, 101) * std::f32::consts::TAU;
            let v = vec3(a.cos(), 0.0, a.sin()) * (6.0 + 14.0 * hash(i, 102)) + Vec3::Y * (6.0 + 12.0 * hash(i, 103));
            let age = tl * (0.7 + 0.6 * hash(i, 104));
            let p = h + v * age - Vec3::Y * 4.9 * age * age;
            let vel = v - Vec3::Y * 9.8 * age;
            if p.y > h.y - 0.5 && age < 2.0 {
                out.push(Puff::streak(p, p - vel * 0.06, 0.06, vec3(0.8, 0.95, 1.0) * 30.0 * (1.0 - age * 0.5), hash(i, 105)));
            }
        }
        out.push(Puff::glow(h + Vec3::Y, 10.0 * k + 3.0, CYAN * 2.0 * k, 0.5));
        for i in 0..36u32 {
            let a = hash(i, 91) * std::f32::consts::TAU;
            let d = vec3(a.cos(), 0.0, a.sin());
            let dist = (3.0 + 22.0 * hash(i, 92)) * (1.0 - (-tl * 2.0).exp());
            let p = h + d * dist + Vec3::Y * (1.0 + 2.5 * hash(i, 93) * tl.min(1.5));
            let size = 2.5 + 3.5 * hash(i, 94) + tl * 2.0;
            out.push(Puff::smoke(p, size, vec3(0.55, 0.5, 0.45), 0.3 * k, CYAN * 0.15 * k, 1.0, hash(i, 95)));
        }
    }
}

