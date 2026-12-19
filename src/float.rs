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
    pub fn step(&mut self, veh: &mut Vehicle, w: &World, dt: f32, size: [f32; 3], low: f32, boat: bool) {
        let s = veh.state();
        // only where the water is deeper than a wading depth: shallows are the tyres' business
        if w.still_water(s.pos.x, s.pos.z).map_or(true, |(_, d)| d < if boat { 0.3 } else { 0.5 }) {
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
                let left = if engine && !boat { air * 0.7 } else if boat { air } else { air * (1.0 - self.flood) };
                let solid = if boat { 0.02 } else if engine { 0.12 } else { 0.03 };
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
    }
}

/// Outboard thrust and rudder, for a boat afloat. Returns how hard the propeller is biting (0..1).
pub fn drive_boat(veh: &mut Vehicle, w: &World, input: &Input, dt: f32, size: [f32; 3]) -> f32 {
    let s = veh.state();
    let [_, _, bl] = size;
    // the propeller is at the stern, 0.6 m under the surface line of the hull
    let stern = s.pos + s.rot * Vec3::new(0.0, -0.62, bl * 0.5);
    let Some((level, _)) = w.still_water(stern.x, stern.z) else { return 0.0 };
    let bite = ((level - stern.y + 0.1) / 0.25).clamp(0.0, 1.0);
    if bite <= 0.0 {
        return 0.0;
    }
    let fwd = s.rot * -Vec3::Z;
    let right = s.rot * Vec3::X;
    let mass = veh.mass();
    let speed = veh.point_vel(stern).dot(fwd);
    // thrust fades towards its top speed; reverse is weaker
    let t = input.throttle * (1.0 - (speed / 34.0).clamp(0.0, 1.0)) - input.brake * 0.45 * (1.0 + (speed / 20.0).clamp(0.0, 1.0)).min(1.0);
    let flat = Vec3::new(fwd.x, fwd.y * 0.3, fwd.z).normalize_or_zero();
    veh.push_at(flat * t * mass * 9.0 * bite * dt, stern);
    // the rudder is the thrust (or the flow) swung sideways at the stern; it needs water moving past
    let steer_force = -right * input.steer * mass * (2.2 + 0.22 * speed.abs().min(24.0)) * bite;
    veh.push_at(steer_force * dt, stern);
    // the keel and skeg stop it sliding sideways
    let at = s.pos + s.rot * Vec3::new(0.0, -0.4, 0.0);
    let side = veh.point_vel(at).dot(right);
    if w.still_water(at.x, at.z).is_some_and(|(l, _)| l > at.y) {
        veh.push_at(-right * side * mass * 3.5 * dt, at);
    }
    bite
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_def::CarDef;

    fn lake_world() -> (World, Vec3, glam::Quat) {
        let st = crate::stages::STAGES.iter().find(|s| s.id == "bay").unwrap();
        let w = World::generate_with(st.seed, st.layout());
        let (p, r) = w.pose_at(0);
        let (p, r) = w.boat_pose(p, r).expect("water to launch into");
        (w, p, r)
    }

    fn run(secs: f32, throttle: f32, steer: f32) -> (Vehicle, f32, World) {
        let def = CarDef::load("assets/cars/boat.toml").unwrap();
        let (w, p, r) = lake_world();
        let mut veh = Vehicle::new(&def, p);
        veh.place(p, r);
        let mut f = Float::default();
        let input = Input { throttle, steer, ..Default::default() };
        let mut top = 0.0f32;
        for _ in 0..(secs * 1000.0) as usize {
            veh.step(0.001, &input, &w);
            f.step(&mut veh, &w, 0.001, def.body.size, 0.55, true);
            drive_boat(&mut veh, &w, &input, 0.001, def.body.size);
            top = top.max(veh.state().vel.length());
        }
        (veh, top, w)
    }

    /// A boat dropped on the water floats at its waterline, does not flood, and drives and turns.
    #[test]
    fn boat_floats_drives_and_turns() {
        let (veh, _, w) = run(4.0, 0.0, 0.0);
        let s = veh.state();
        let (level, _) = w.still_water(s.pos.x, s.pos.z).expect("still over water");
        assert!((s.pos.y - level).abs() < 0.9, "floating at {:.2} m vs the surface at {level:.2}", s.pos.y);
        assert!((s.rot * Vec3::Y).y > 0.9, "upright");
        let (veh, top, _) = run(6.0, 1.0, 0.0);
        assert!(top > 8.0, "full throttle reaches {top:.1} m/s");
        assert!((veh.state().rot * Vec3::Y).y > 0.7, "still upright at speed");
        let (a, _, _) = run(1.0, 1.0, 0.0);
        let (b, _, _) = run(5.0, 1.0, 1.0);
        let yaw = |s: &crate::common::VehicleState| (s.rot * -Vec3::Z).x.atan2((s.rot * -Vec3::Z).z);
        assert!((yaw(&b.state()) - yaw(&a.state())).abs() > 0.5, "the rudder turns the boat");
    }
}
