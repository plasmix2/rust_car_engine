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
/// Falling back out of the sky onto the map, start to finish.
pub const LEAVE: f32 = 8.0;
/// Seconds into the fall that the world comes back (the first part is the flash of going through).
const LEAVE_FLASH: f32 = 0.6;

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

/// Falling back onto the map at `home` (a pose on the road), `t` seconds into the fall: where the
/// car is and how it is turned.
pub fn descent_pose(home: (Vec3, Quat), t: f32) -> (Vec3, Quat) {
    let u = ((t - LEAVE_FLASH) / (LEAVE - LEAVE_FLASH)).clamp(0.0, 1.0);
    let (p, r) = home;
    let fwd = r * Vec3::NEG_Z;
    let side = fwd.cross(Vec3::Y);
    let left = (1.0 - u).powf(1.7);
    let a = u * 7.0;
    let pos = p + Vec3::Y * 650.0 * left + (side * a.cos() + fwd * a.sin()) * 35.0 * left * left - fwd * 60.0 * left;
    let tumble = Quat::from_euler(glam::EulerRot::XYZ, 5.0 * left, 2.0 * left, 3.0 * left);
    (pos, (r * tumble).slerp(r, smooth(0.35, 0.85, u)))
}

/// The light that guides us down: a pillar over `home` and rings to fall through.
pub fn descent_puffs(home: Vec3, t: f32, out: &mut Vec<Puff>) {
    out.clear();
    let on = smooth(LEAVE_FLASH, LEAVE_FLASH + 0.8, t) * (1.0 - smooth(LEAVE - 0.6, LEAVE + 0.4, t));
    if on <= 0.0 {
        return;
    }
    let pulse = 0.85 + 0.15 * (t * 5.0).sin();
    out.push(Puff::streak(home, home + Vec3::Y * 900.0, 1.6, CYAN * 10.0 * on * pulse, 0.1));
    out.push(Puff::streak(home, home + Vec3::Y * 900.0, 7.0, CYAN * 0.8 * on, 0.2));
    out.push(Puff::glow(home + Vec3::Y * 0.5, 9.0, CYAN * 4.0 * on, 0.3));
    for k in 0..7 {
        let h = 40.0 + k as f32 * 90.0;
        let r = 12.0 + k as f32 * 2.0;
        let segs = 36;
        for i in 0..segs {
            let a0 = i as f32 / segs as f32 * std::f32::consts::TAU + t * 0.8 * if k % 2 == 0 { 1.0 } else { -1.0 };
            let a1 = a0 + std::f32::consts::TAU / segs as f32 * 0.8;
            let p0 = home + vec3(a0.cos() * r, h, a0.sin() * r);
            let p1 = home + vec3(a1.cos() * r, h, a1.sin() * r);
            out.push(Puff::streak(p0, p1, 0.45, CYAN.lerp(VIOLET, k as f32 / 7.0) * 14.0 * on, hash(i as u32, 50 + k)));
        }
    }
}

/// The camera falling with us: above and behind, looking down past the car at the road.
pub fn descent_camera(home: (Vec3, Quat), t: f32, car: Vec3) -> (Vec3, Vec3, f32) {
    let u = ((t - LEAVE_FLASH) / (LEAVE - LEAVE_FLASH)).clamp(0.0, 1.0);
    let fwd = home.1 * Vec3::NEG_Z;
    let eye = car + Vec3::Y * (18.0 - 12.0 * u) - fwd * (6.0 + 8.0 * u);
    let target = car.lerp(home.0, 0.35 * (1.0 - u)) + fwd * 4.0 * u;
    (eye, target, 62.0 - 6.0 * u)
}
