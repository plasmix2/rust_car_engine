//! The car in deep water: it floats, rides the swell, takes on water and slowly sinks.
//!
//! The body is split into a grid of small boxes. Each box pushes up with the weight of the water
//! it displaces (Archimedes) and is held back by the water it moves through, at its own place on
//! the car, so the car pitches and rolls on the waves by itself. Water leaks in through the doors
//! and floor while the body is under, filling the cabin: the air that kept it up is lost, the heavy
//! engine end goes down first, and in about a minute it is on the bottom.
use glam::{Vec2, Vec3};

use crate::ocean::{ocean_amp, SeaCpu};
use crate::terrain::Terrain;

const RHO: f32 = 1000.0;
const G: f32 = 9.81;
const NX: usize = 3;
const NY: usize = 3;
const NZ: usize = 5;
const DRY: f32 = -1000.0;

pub struct Float {
    sea: SeaCpu,
    /// 0 = cabin dry, 1 = full of water
    pub flood: f32,
    /// how much of the body is under the water, 0..1 (for sounds, effects, the HUD)
    pub submerged: f32,
    /// whether the water is holding the car up (wheels off the bed)
    pub afloat: bool,
}

impl Float {
    pub fn new() -> Float {
        Float { sea: SeaCpu::new(), flood: 0.0, submerged: 0.0, afloat: false }
    }

    /// The water's surface at a point, waves included; DRY where there is none.
    pub fn surface(&self, terr: &Terrain, p: Vec2, t: f32) -> f32 {
        let w = terr.water_at(p.x, p.y);
        if w[0] <= DRY + 1.0 {
            return DRY;
        }
        let depth = (w[0] - terr.height(p.x, p.y)).max(0.0);
        w[0] + self.sea.height(p, t, ocean_amp(w[3].max(0.0), depth))
    }

    pub fn reset(&mut self) {
        self.flood = 0.0;
        self.submerged = 0.0;
        self.afloat = false;
    }

    /// Push the car for one physics step of `dt`. `size` is the body (width, height, length),
    /// `low` how far the floor pan sits below the centre of mass.
    pub fn step(&mut self, veh: &mut crate::sim::Vehicle, terr: &Terrain, t: f32, dt: f32, size: [f32; 3], low: f32) {
        let s = veh.state();
        let [w, h, l] = size;
        // the shell sits from the floor pan up to the roof; the lower 70% is the sealed tub (doors,
        // floor), above it the glasshouse, which lets water in freely
        let cell = Vec3::new(w / NX as f32, h / NY as f32, l / NZ as f32);
        let vol = cell.x * cell.y * cell.z;
        let mut wet = 0.0;
        let mut total = 0.0f32;
        let mut lift = 0.0;
        for iz in 0..NZ {
            // front (−z) to back: the engine bay at the front holds little air
            let zf = (iz as f32 + 0.5) / NZ as f32;
            let engine = iz == 0;
            for iy in 0..NY {
                let cabin = iy < NY - 1;
                // how much of this box is air that keeps the car up, before and once flooded
                let air = if engine { 0.18 } else if cabin { 0.62 } else { 0.30 };
                let left = if engine { air * 0.7 } else { air * (1.0 - self.flood) };
                // steel, glass, seats and engine still displace water once flooded
                let solid = if engine { 0.12 } else { 0.03 };
                for ix in 0..NX {
                    let local = Vec3::new(-w * 0.5 + (ix as f32 + 0.5) * cell.x, -low + (iy as f32 + 0.5) * cell.y, -l * 0.5 + zf * l);
                    let p = s.pos + s.rot * local;
                    let surf = self.surface(terr, Vec2::new(p.x, p.z), t);
                    total += 1.0;
                    if surf <= DRY + 1.0 {
                        continue;
                    }
                    // how much of the box is under: its height spread along the vertical
                    let frac = ((surf - (p.y - cell.y * 0.5)) / cell.y).clamp(0.0, 1.0);
                    if frac <= 0.0 {
                        continue;
                    }
                    wet += frac;
                    let up = RHO * G * vol * (left + solid) * frac;
                    lift += up;
                    // water drag: quadratic, stronger across the car than along it
                    let v = veh.point_vel(p);
                    let along = s.rot * Vec3::Z;
                    let va = along * v.dot(along);
                    let vc = v - va;
                    let area = cell.x * cell.y;
                    // (a quadratic part, and a linear part that stands in for the waves the car makes, which is
                    // what really damps its bobbing)
                    let drag = -((vc * vc.length() + va * va.length() * 0.25) * 0.5 * RHO + v * 450.0) * area * frac / NZ as f32;
                    veh.push_at((Vec3::Y * up + drag) * dt, p);
                    // water finds its way in through the door seals and the floor
                    if cabin && !engine {
                        let leak = if iy == 0 { 1.0 } else { 0.6 };
                        self.flood += dt * frac * leak / (30.0 * (NX * (NZ - 1) * (NY - 1)) as f32);
                    }
                }
            }
        }
        self.flood = self.flood.min(1.0);
        self.submerged = wet / total.max(1.0);
        self.afloat = lift > veh.mass() * G * 0.8;
        // out of the water for good: the cabin drains through the door seals
        if self.submerged <= 0.0 {
            self.flood = (self.flood - dt * 0.03).max(0.0);
        }
    }
}
