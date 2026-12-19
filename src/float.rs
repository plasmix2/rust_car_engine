//! The car in deep water: it floats, takes on water and slowly sinks.
//!
//! The body is split into a grid of small boxes. Each pushes up with the weight of the water it
//! displaces (Archimedes) and is held back by the water it moves through, at its own place on the
//! car, so the car pitches and rolls by itself. Water leaks in through the doors and floor while the
//! body is under, filling the cabin: the air that kept it up is lost, the heavy engine end goes down
//! first, and in about a minute it is on the bottom.
use glam::Vec3;

use crate::sim::Vehicle;
use crate::world::World;

const RHO: f32 = 1000.0;
const G: f32 = 9.81;
const NX: usize = 3;
const NY: usize = 3;
const NZ: usize = 5;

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
    pub fn step(&mut self, veh: &mut Vehicle, w: &World, dt: f32, size: [f32; 3], low: f32) {
        let s = veh.state();
        // only where the water is deeper than a wading depth: shallows are the tyres' business
        if w.still_water(s.pos.x, s.pos.z).map_or(true, |(_, d)| d < 0.5) {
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
                let air = if engine { 0.18 } else if cabin { 0.62 } else { 0.30 };
                let left = if engine { air * 0.7 } else { air * (1.0 - self.flood) };
                let solid = if engine { 0.12 } else { 0.03 };
                for ix in 0..NX {
                    let local = Vec3::new(-bw * 0.5 + (ix as f32 + 0.5) * cell.x, -low + (iy as f32 + 0.5) * cell.y, -bl * 0.5 + zf * bl);
                    let p = s.pos + s.rot * local;
                    total += 1.0;
                    let Some((surf, _)) = w.still_water(p.x, p.z) else { continue };
                    let frac = ((surf - (p.y - cell.y * 0.5)) / cell.y).clamp(0.0, 1.0);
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
                    let drag = -((vc * vc.length() + va * va.length() * 0.25) * 0.5 * RHO + v * 450.0) * area * frac / NZ as f32;
                    veh.push_at((Vec3::Y * up + drag) * dt, p);
                    if cabin && !engine {
                        let leak = if iy == 0 { 1.0 } else { 0.6 };
                        self.flood += dt * frac * leak / (30.0 * (NX * (NZ - 1) * (NY - 1)) as f32);
                    }
                }
            }
        }
        self.flood = self.flood.min(1.0);
        self.submerged = wet / total.max(1.0);
    }
}
