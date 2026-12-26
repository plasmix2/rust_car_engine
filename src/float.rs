//! The car in deep water: it floats, takes on water and slowly sinks.
//!
//! The body is split into a grid of small boxes. Each pushes up with the weight of the water it
//! displaces (Archimedes) and is held back by the water it moves through, at its own place on the
//! car, so the car pitches and rolls by itself. Water leaks in through the doors and floor while the
//! body is under, filling the cabin: the air that kept it up is lost, the heavy engine end goes down
//! first, and in about a minute it is on the bottom.
use glam::Vec3;

use crate::common::Input;
use crate::sim::Vehicle;

const RHO: f32 = 1000.0;
const G: f32 = 9.81;
const NX: usize = 3;
const NY: usize = 3;
const NZ: usize = 5;

/// Where the water's surface is at (x, z) and how deep it is there, waves included. None on dry land.
pub type Surface<'a> = &'a dyn Fn(f32, f32) -> Option<(f32, f32)>;

#[derive(Default)]
pub struct Float {
    /// 0 = cabin dry, 1 = full of water
    pub flood: f32,
    /// how much of the body is under the water, 0..1
    pub submerged: f32,
}

impl Float {
    pub fn reset(&mut self) {
        *self = Float::default();
    }

    /// Push the car for one physics step. `size` is the body (width, height, length), `low` how far
    /// the floor pan sits below the centre of mass.
    pub fn step(&mut self, veh: &mut Vehicle, surf: Surface, dt: f32, size: [f32; 3], low: f32, boat: bool) {
        let s = veh.state();
        // only where the water is deeper than a wading depth: shallows are the tyres' business
        if surf(s.pos.x, s.pos.z).map_or(true, |(_, d)| d < if boat { 0.3 } else { 0.5 }) {
            self.submerged = 0.0;
            self.flood = (self.flood - dt * 0.03).max(0.0);
            return;
        }
        let [bw, bh, bl] = size;
        let cell = Vec3::new(bw / NX as f32, bh / NY as f32, bl / NZ as f32);
        let vol = cell.x * cell.y * cell.z;
        let (mut wet, mut total) = (0.0, 0.0f32);
        for iz in 0..NZ {
            let zf = (iz as f32 + 0.5) / NZ as f32;
            let engine = iz == 0;
            for iy in 0..NY {
                let cabin = iy < NY - 1;
                let air = if boat { 0.30 } else if engine { 0.18 } else if cabin { 0.62 } else { 0.30 };
                let left = if boat { air } else if engine { air * 0.7 } else { air * (1.0 - self.flood) };
                let solid = if boat { 0.02 } else if engine { 0.12 } else { 0.03 };
                for ix in 0..NX {
                    let local = Vec3::new(-bw * 0.5 + (ix as f32 + 0.5) * cell.x, -low + (iy as f32 + 0.5) * cell.y, -bl * 0.5 + zf * bl);
                    let p = s.pos + s.rot * local;
                    total += 1.0;
                    let Some((level, _)) = surf(p.x, p.z) else { continue };
                    let frac = ((level - (p.y - cell.y * 0.5)) / cell.y).clamp(0.0, 1.0);
                    if frac <= 0.0 {
                        continue;
                    }
                    wet += frac;
                    let up = RHO * G * vol * (left + solid) * frac;
                    let v = veh.point_vel(p);
                    let along = s.rot * Vec3::Z;
                    let va = along * v.dot(along);
                    let vc = v - va;
                    let area = cell.x * cell.y;
                    let (along_k, lin) = if boat { (0.01, 30.0) } else { (0.25, 450.0) };
                    let drag = -((vc * vc.length() + va * va.length() * along_k) * 0.5 * RHO + v * lin) * area * frac / NZ as f32;
                    veh.push_at((Vec3::Y * up + drag) * dt, p);
                    if cabin && !engine && !boat {
                        let leak = if iy == 0 { 1.0 } else { 0.6 };
                        self.flood += dt * frac * leak / (30.0 * (NX * (NZ - 1) * (NY - 1)) as f32);
                    }
                }
            }
        }
        self.flood = self.flood.min(1.0);
        self.submerged = wet / total.max(1.0);
        // water holds a hull steady: it resists pitching, rolling and spinning
        let hold = self.submerged.min(0.6) / 0.6;
        let k = if boat { Vec3::new(2.2, 0.5, 4.0) } else { Vec3::new(0.8, 0.3, 1.2) };
        veh.damp_ang(k * hold, dt);
        if boat {
            // a deep-V hull trims itself level and rights itself: spring the pitch and roll back
            let (fwd, right) = (s.rot * -Vec3::Z, s.rot * Vec3::X);
            let speed = s.vel.dot(fwd).max(0.0);
            let want = 0.03 + (speed * 0.004).min(0.07);
            let pitch = fwd.y.clamp(-1.0, 1.0).asin();
            let roll = right.y.clamp(-1.0, 1.0).asin();
            veh.add_ang(Vec3::new((want - pitch) * 14.0, 0.0, -roll * 18.0) * hold * dt);
        }
    }
}
