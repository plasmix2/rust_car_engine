//! Water demo: a stand-alone look at the new water before it goes into the game.
//!
//! A coastal valley where a mountain lake spills into a river that runs down over rapids and a
//! shallow ford and widens into the sea, with a rally car (the game's own car and driving physics)
//! to splash through it all.
//!
//!   cargo run --release --example water_demo
//!   cargo run --release --example water_demo -- --shot out.png --spot ford --view front --t 6
//!
//! It also builds for the browser (WebGPU, e.g. Safari on an iPhone): see `web/README.md`.
//!
//! Keys: WASD / arrows drive, Space handbrake, P autopilot on/off, C camera, 1-4 time of day,
//! Q quality, R back to the road, mouse drag (right button or left) to look round, F12 screenshot.
#![allow(dead_code)]
#[path = "../../src/car_def.rs"]
mod car_def;
#[path = "../../src/common.rs"]
mod common;
#[path = "../../src/sim/mod.rs"]
mod sim;
#[path = "../../src/render/geom.rs"]
mod geom;
#[path = "../../src/render/car.rs"]
mod car;
#[path = "../../src/render/truck.rs"]
mod truck;
#[path = "../../src/render/supercar.rs"]
mod supercar;
#[path = "../../src/render/boat.rs"]
mod boat;
#[path = "../../src/render/van.rs"]
mod van;
#[path = "../../src/render/van_shape.rs"]
mod van_shape;
#[path = "../../src/render/door.rs"]
mod door;
mod gfx;
#[path = "../../src/render/ocean.rs"]
mod ocean;
mod float;
mod terrain;
#[cfg(target_arch = "wasm32")]
mod web;

/// What the sim needs from the game's world module.
mod world {
    pub const SURF_GRAVEL: u8 = 0;
    pub const SURF_ROAD_EDGE: u8 = 1;
    pub const SURF_GRASS: u8 = 2;
    pub const SURF_ASPHALT: u8 = 3;
    pub const SURF_MUD: u8 = 4;
}

use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use glam::{Mat4, Quat, Vec2, Vec3};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use common::{Ground, Input, VehicleState};
use gfx::{Emitter, Frame, Gfx, Quality, Stamp};
use terrain::{DRY, Terrain};

struct DemoGround<'a>(&'a Terrain);

impl Ground for DemoGround<'_> {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.0.height(x, z)
    }
    fn normal(&self, x: f32, z: f32) -> Vec3 {
        self.0.normal(x, z)
    }
    fn surface(&self, x: f32, z: f32) -> u8 {
        let m = self.0.mat_at(x, z);
        if m[0] > 128 {
            if m[1] > 128 { world::SURF_ASPHALT } else { world::SURF_GRAVEL }
        } else if m[2] > 128 {
            world::SURF_ROAD_EDGE
        } else {
            world::SURF_GRASS
        }
    }
    fn grip(&self, x: f32, z: f32) -> f32 {
        let g = [0.72, 0.62, 0.52, 0.97][self.surface(x, z) as usize];
        // a film of water takes some grip away; deep water a lot
        let d = self.0.water_depth(x, z);
        g * (1.0 - 0.25 * (d / 0.3).min(1.0))
    }
    fn drag(&self, x: f32, z: f32) -> f32 {
        let s = self.surface(x, z);
        let base = [0.012, 0.030, 0.042, 0.010][s as usize];
        // wading: the water holds the car back harder the deeper it gets
        let d = self.0.water_depth(x, z);
        base + 0.16 * smoothstep(0.03, 0.9, d)
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone)]
struct Args {
    shot: Option<String>,
    t: f32,
    spot: String,
    view: String,
    tod: usize,
    size: (u32, u32),
    quality: Quality,
    car: String,
    eye: Option<[f32; 6]>,
    still: bool,
    speed: f32,
}

fn parse_args() -> Args {
    let mut a = Args { shot: None, t: 0.6, spot: "start".into(), view: "chase".into(), tod: 1, size: (1600, 900), quality: Quality::High, car: "assets/cars/silencina.toml".into(), eye: None, still: false, speed: 60.0 };
    let v: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < v.len() {
        let next = v.get(i + 1).cloned().unwrap_or_default();
        match v[i].as_str() {
            "--shot" => a.shot = Some(next),
            "--t" => a.t = next.parse().unwrap_or(0.6),
            "--spot" => a.spot = next,
            "--view" => a.view = next,
            "--tod" => a.tod = next.parse().unwrap_or(1).min(3),
            "--speed" => a.speed = next.parse().unwrap_or(60.0),
            "--car" => a.car = next,
            "--size" => {
                let p: Vec<u32> = next.split('x').filter_map(|s| s.parse().ok()).collect();
                if p.len() == 2 {
                    a.size = (p[0], p[1]);
                }
            }
            "--quality" => {
                a.quality = match next.to_lowercase().as_str() {
                    "low" => Quality::Low,
                    "ultra" => Quality::Ultra,
                    _ => Quality::High,
                }
            }
            "--eye" => {
                let p: Vec<f32> = next.split(',').filter_map(|s| s.parse().ok()).collect();
                if p.len() == 6 {
                    a.eye = Some([p[0], p[1], p[2], p[3], p[4], p[5]]);
                }
            }
            "--still" => {
                a.still = true;
                i += 1;
                continue;
            }
            _ => {
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    a
}

fn load_car(path: &str) -> car_def::CarDef {
    // next to the exe, or in the repo
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let mut tries = vec![std::path::PathBuf::from(path)];
    if let Some(d) = &exe_dir {
        tries.push(d.join(path));
        tries.push(d.join("rally.toml"));
    }
    for p in tries {
        if let Ok(c) = car_def::CarDef::load(p.to_str().unwrap_or_default()) {
            return c;
        }
    }
    toml::from_str(include_str!("../../assets/cars/silencina.toml")).expect("built-in car")
}

/// where K and J (and --spot sea / deep) drop the car into deep water
const SEA_DROP: Vec2 = Vec2::new(20.0, 285.0);
const LAKE_DROP: Vec2 = Vec2::new(-160.0, -330.0);

const VIEWS: [&str; 7] = ["chase", "front", "side", "wheel", "low", "aerial", "under"];

/// The car, its driver, and what the water has done to it.
struct Drive {
    veh: sim::Vehicle,
    def: car_def::CarDef,
    input: Input,
    keys: [bool; 6],
    auto: bool,
    road_i: usize,
    speed_kmh: f32,
    // wetness
    waterline: f32,
    since_water: f32,
    spray_wet: f32,
    was_body_in: bool,
    prev_level_gap: f32,
    /// buoyancy: floating, flooding, sinking
    float: float::Float,
}

impl Drive {
    fn place_at(&mut self, terr: &Terrain, i: usize) {
        let n = terr.road.len();
        let (p, d) = terr.road[i % n];
        let pos = Vec3::new(p.x, terr.height(p.x, p.z) + self.def.body.cg_height + 0.35, p.z);
        let yaw = (-d.x).atan2(-d.y);
        self.veh.reset(pos);
        self.veh.place(pos, Quat::from_rotation_y(yaw));
        self.road_i = i % n;
        self.float.reset();
    }

    /// Follow the road: look a little ahead, steer for it, hold a speed that suits the bends.
    /// Drop the car into deep water at `at` (x, z), rolling forward off a ramp that is not there.
    fn plunge(&mut self, terr: &Terrain, at: Vec2, yaw: f32) {
        let w = terr.water_at(at.x, at.y)[0];
        let pos = Vec3::new(at.x, w.max(terr.height(at.x, at.y)) + 1.6, at.y);
        eprintln!("[water_demo] into the water at {at}: {:.1} m deep", w - terr.height(at.x, at.y));
        let rot = Quat::from_rotation_y(yaw);
        self.veh.place(pos, rot);
        self.veh.launch(rot * Vec3::new(0.0, -1.0, -7.0));
        self.float.reset();
        self.auto = false;
        self.input = Input::default();
    }

    fn autopilot(&mut self, terr: &Terrain, s: &VehicleState) {
        let n = terr.road.len();
        // nearest road sample, searched near the last one
        let mut best = (f32::MAX, self.road_i);
        for k in 0..120 {
            let i = (self.road_i + n - 20 + k) % n;
            let d = Vec2::new(terr.road[i].0.x - s.pos.x, terr.road[i].0.z - s.pos.z).length_squared();
            if d < best.0 {
                best = (d, i);
            }
        }
        self.road_i = best.1;
        let v = s.vel.length();
        let look = (7.0 + v * 0.75) as usize;
        let target = terr.road[(self.road_i + look) % n].0;
        let inv = s.rot.inverse();
        let local = inv * (target - s.pos);
        // body -Z is forward, +X right
        let ang = local.x.atan2(-local.z);
        let steer = (ang * 2.2).clamp(-1.0, 1.0);
        // slow for the bends ahead
        let mut bend = 0.0f32;
        for k in [15usize, 30, 45, 60] {
            let a = terr.road[(self.road_i + k) % n].1;
            let b = terr.road[(self.road_i + k + 15) % n].1;
            bend = bend.max(a.angle_to(b).abs());
        }
        let want = (self.speed_kmh / 3.6) * (1.0 - (bend * 1.6).min(0.6));
        let err = want - v;
        self.input.steer = steer;
        self.input.throttle = (err * 0.35).clamp(0.0, 1.0);
        self.input.brake = (-err * 0.25).clamp(0.0, 1.0);
        self.input.handbrake = 0.0;
    }

    fn keys_to_input(&mut self) {
        let [up, down, left, right, hand, _] = self.keys;
        self.input.throttle = if up { 1.0 } else { 0.0 };
        self.input.brake = if down { 1.0 } else { 0.0 };
        self.input.steer = if left { -1.0 } else if right { 1.0 } else { 0.0 };
        self.input.handbrake = if hand { 1.0 } else { 0.0 };
    }
}

/// The water's reaction to the car this frame: ripple stamps and particle emitters.
struct Fx {
    stamps: Vec<Stamp>,
    emit: Vec<Emitter>,
    acc: [f32; 16],
    rng: u32,
}

impl Fx {
    fn rnd(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng & 0xffffff) as f32 / 16_777_216.0
    }

    /// Accumulate fractional spawn counts so low rates still emit now and then.
    fn count(&mut self, slot: usize, rate: f32) -> f32 {
        self.acc[slot] += rate;
        let c = self.acc[slot].floor();
        self.acc[slot] -= c;
        c
    }

    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, slot: usize, rate: f32, pos: Vec3, vel: Vec3, spread: f32, kind: f32, size: f32, life: f32, grow: f32, jitter: f32, kick: f32) {
        let c = self.count(slot, rate);
        if c >= 1.0 {
            self.emit.push(Emitter { a: [pos.x, pos.y, pos.z, 0.0], b: [vel.x, vel.y, vel.z, spread], c: [kind, size, life, grow], d: [c, 0.5, jitter, kick] });
        }
    }

    /// Read the car's speed, its wheels' depth in the water and how it hit it, and turn that
    /// into spray, mist, foam, bubbles and ripples.
    fn from_car(&mut self, s: &VehicleState, d: &mut Drive, terr: &Terrain, dt: f32, q: Quality) {
        self.stamps.clear();
        self.emit.clear();
        let k = match q {
            Quality::Low => 0.35,
            Quality::High => 1.0,
            Quality::Ultra => 1.8,
        };
        let v = s.vel.length();
        let fwd = s.rot * -Vec3::Z;
        let right = s.rot * Vec3::X;
        let r = d.def.tires.radius;
        let mut any_wet = false;
        let mut spray_hit = 0.0f32;
        for (i, w) in s.wheels.iter().enumerate() {
            let cp = w.pos - Vec3::Y * r;
            let wt = terr.water_at(cp.x, cp.z);
            if wt[0] <= DRY + 1.0 {
                continue;
            }
            let depth = wt[0] - cp.y;
            if depth < 0.015 {
                continue;
            }
            any_wet = true;
            let side = if i % 2 == 0 { -right } else { right };
            let dep = (depth / 0.3).min(1.6);
            let churn = v + w.slip_speed * 1.5;
            let surf = Vec3::new(cp.x, wt[0] + 0.02, cp.z);
            // ripples: the tyre shoves the water aside, but only while it breaks the surface; a
            // wheel deep under stirs nothing up top
            let top_under = wt[0] - (w.pos.y + r);
            let near = 1.0 - smoothstep(0.0, 0.45, top_under);
            if near > 0.0 {
                self.stamps.push(Stamp { a: [cp.x, cp.z, 0.55 + 0.15 * dep, (0.5 + v * 0.22) * dep.min(1.0) * near], b: [(0.4 + v * 0.06) * near, 0.0, 0.0, 0.0] });
            }
            if depth > r * 1.6 {
                continue; // the wheel is right under: no spray off it
            }
            let up = Vec3::Y;
            // rooster tail: a jet of drops thrown up and back off the tread
            let tail_v = s.vel * 0.3 - fwd * (0.22 * v + 0.7 * w.slip_speed) + up * (1.2 + 0.11 * churn) + side * (0.5 + 0.04 * v);
            self.push(i, churn * dep * 30.0 * k * dt, surf - fwd * r * 0.6, tail_v, 0.6 + 0.04 * churn, 0.0, 0.02, 1.4, 0.4, 0.12, 1.0 + 0.05 * churn);
            // the bow sheet: water pushed out sideways ahead of the tyre, in torn sheets and clumps
            let sheet_v = s.vel * 0.55 + side * (0.8 + 0.22 * v) + up * (0.6 + 0.10 * v);
            self.push(4 + i, v * dep * 2.5 * k * dt, surf + fwd * r * 0.3 + side * 0.15, sheet_v, 0.5 + 0.03 * v, 1.0, 0.06, 1.0, 0.8, 0.1, 0.6);
            // fine mist off the spray, which hangs in the air behind the car
            self.push(8 + i, churn * dep * 1.6 * k * dt, surf - fwd * 0.4 + up * 0.3, s.vel * 0.25 + up * 0.6 - fwd * 0.6, 0.6, 2.0, 0.45, 2.6, 3.5, 0.3, 0.4);
            // foam left on the water
            self.push(12 + i % 4, (0.8 + v * 0.35) * dep * 0.6 * k * dt, surf, s.vel * 0.12 + side * 0.4, 0.3, 4.0, 0.3, 7.0, 2.0, 0.25, 0.0);
            spray_hit += churn * dep;
        }
        // the body in the water: a hull pushing a bow wave, bubbles from under it
        let body_low = s.pos + s.rot * Vec3::new(0.0, -d.def.body.cg_height + 0.25, 0.0);
        let wt = terr.water_at(body_low.x, body_low.z);
        let mut body_in = false;
        if wt[0] > DRY + 1.0 {
            let gap = wt[0] - body_low.y;
            if gap > 0.0 {
                body_in = true;
                let l = d.def.body.size[2] * 0.5;
                // the hull pushes a bow wave only while it is at the surface: the roof well under
                // and the water above lies still
                let roof = s.pos + s.rot * Vec3::new(0.0, d.def.body.size[1] - d.def.body.cg_height, 0.0);
                let near = 1.0 - smoothstep(0.0, 0.6, wt[0] - roof.y);
                // speed through the water, not along the ground (a floating car bobbing makes rings)
                let heave = s.vel.y.abs();
                for z in [-0.8f32, 0.0, 0.8] {
                    let p = s.pos + fwd * (z * l);
                    if near > 0.0 {
                        self.stamps.push(Stamp { a: [p.x, p.z, 1.1, ((0.4 + v * 0.35) * gap.min(0.6) + heave * 0.25) * near], b: [(0.3 + v * 0.05) * near, 0.0, 0.0, 0.0] });
                    }
                }
                // air escaping from the exhaust and wheel wells
                let tail = s.pos + s.rot * Vec3::new(0.35, -d.def.body.cg_height + 0.2, d.def.body.size[2] * 0.45);
                if tail.y < wt[0] - 0.05 {
                    self.push(12, 30.0 * k * dt, tail, Vec3::new(0.0, 0.3, 0.0) - fwd * 0.5, 0.25, 3.0, 0.03, 4.0, 0.6, 0.1, 0.3);
                }
                for wi in 0..4 {
                    let wp = s.wheels[wi].pos;
                    if wp.y < wt[0] - 0.1 {
                        self.push(13 + (wi % 3), 10.0 * gap.min(1.0) * k * dt, wp, Vec3::Y * 0.2, 0.3, 3.0, 0.025, 4.0, 0.5, 0.3, 0.2);
                    }
                }
            }
            // a big splash when the body comes down on the water or drives in hard
            let entering = gap > 0.0 && (!d.was_body_in || gap - d.prev_level_gap > 0.25 * dt * 60.0);
            let hit_speed = (-s.vel.y).max(0.0) * 1.5 + v * 0.45;
            if entering && hit_speed > 3.0 {
                let n = (hit_speed * 40.0 * k).min(1500.0);
                let at = Vec3::new(s.pos.x, wt[0] + 0.05, s.pos.z) + fwd * 1.2;
                let base = s.vel * 0.4;
                for sgn in [-1.0f32, 1.0] {
                    self.emit.push(Emitter { a: [at.x, at.y, at.z, 0.0], b: [base.x + right.x * sgn * hit_speed * 0.5, hit_speed * 0.45 + 1.0, base.z + right.z * sgn * hit_speed * 0.5, hit_speed * 0.25], c: [1.0, 0.11, 1.4, 1.0], d: [n * 0.3, 0.6, 0.6, 2.0] });
                    self.emit.push(Emitter { a: [at.x, at.y, at.z, 0.0], b: [base.x + right.x * sgn * hit_speed * 0.4, hit_speed * 0.55, base.z + right.z * sgn * hit_speed * 0.4, hit_speed * 0.35], c: [0.0, 0.03, 1.6, 0.3], d: [n * 0.6, 0.5, 0.9, 2.5] });
                }
                self.emit.push(Emitter { a: [at.x, at.y + 0.4, at.z, 0.0], b: [base.x, 1.2, base.z, 1.5], c: [2.0, 0.8, 3.5, 3.0], d: [n * 0.05, 0.4, 1.2, 0.5] });
                self.emit.push(Emitter { a: [at.x, at.y, at.z, 0.0], b: [base.x * 0.3, 0.0, base.z * 0.3, 1.8], c: [4.0, 0.5, 10.0, 2.5], d: [n * 0.08, 0.5, 1.5, 0.0] });
                self.stamps.push(Stamp { a: [at.x, at.z, 2.2, hit_speed * 3.0], b: [3.0, 0.0, 0.0, 0.0] });
                spray_hit += hit_speed * 6.0;
            }
            d.prev_level_gap = gap;
        }
        d.was_body_in = body_in;

        // ---- the car gets wet: up to the line the water reached, and wherever spray lands
        let line_now = if wt[0] > DRY + 1.0 { (s.rot.inverse() * (Vec3::new(s.pos.x, wt[0], s.pos.z) - s.pos)).y } else { -9.0 };
        if any_wet || body_in {
            d.since_water = 0.0;
            // a wave over a wheel wets the sill even when the body is clear
            let line = line_now.max(-d.def.body.cg_height + 0.15);
            d.waterline = d.waterline.max(line);
        } else {
            d.since_water += dt;
            // water runs off: the soaked line sinks slowly
            d.waterline -= dt * 0.012;
        }
        if d.since_water > 60.0 {
            d.waterline = -9.0;
        }
        d.spray_wet = (d.spray_wet + spray_hit * dt * 0.012).min(1.0);
        d.spray_wet -= dt * (0.004 + 0.0015 * v.min(40.0)) * if any_wet { 0.2 } else { 1.0 };
        d.spray_wet = d.spray_wet.max(0.0);
    }
}

struct App {
    args: Args,
    terr: Arc<Terrain>,
    gfx: Option<Gfx>,
    drive: Drive,
    fx: Fx,
    view: usize,
    orbit: Vec2,
    dragging: bool,
    last_mouse: Option<Vec2>,
    cam_pos: Vec3,
    cam_look: Vec3,
    time: f32,
    last: Instant,
    fps: f32,
    title_t: f32,
    shots: u32,
    /// screenshots: the road index to drive to before the clock starts
    spot: Option<usize>,
}

impl App {
    fn spot_index(terr: &Terrain, spot: &str) -> usize {
        let n = terr.road.len();
        let kind = |i: usize| -> u8 {
            let p = terr.road[i].0;
            let w = terr.water_at(p.x, p.z);
            if w[0] <= DRY + 1.0 || w[0] - terr.height(p.x, p.z) < 0.05 {
                0
            } else if w[0] > 30.0 {
                3
            } else if w[0] > 1.0 {
                2
            } else {
                1
            }
        };
        let want = match spot {
            "beach" => 1,
            "ford" => 2,
            "lake" => 3,
            _ => return spot.parse::<usize>().unwrap_or(0) % n,
        };
        // the middle of the first stretch of that kind of water
        let mut start = None;
        for i in 0..n {
            let k = kind(i);
            if k == want && start.is_none() {
                start = Some(i);
            }
            if k != want {
                if let Some(s) = start {
                    if i - s > 3 {
                        return (s + i) / 2;
                    }
                    start = None;
                }
            }
        }
        0
    }

    fn camera(&mut self, s: &VehicleState, dt: f32) -> (Vec3, Vec3, f32) {
        if let Some(e) = self.args.eye {
            return (Vec3::new(e[0], e[1], e[2]), Vec3::new(e[3], e[4], e[5]), 55.0);
        }
        let fwd = (s.rot * -Vec3::Z).with_y(0.0).normalize_or(Vec3::X);
        let right = Vec3::new(-fwd.z, 0.0, fwd.x);
        let p = s.pos;
        let terr = &self.terr;
        let water = terr.water_at(p.x, p.z)[0];
        let ground = terr.height(p.x, p.z).max(if water > DRY + 1.0 { water } else { -1e3 });
        let rot = |v: Vec3, a: f32| Quat::from_rotation_y(a) * v;
        let o = self.orbit;
        let (eye, target, fov) = match VIEWS[self.view] {
            "front" => (p + rot(fwd * 9.0 + right * 2.5, o.x) + Vec3::Y * (1.4 + o.y), p + Vec3::Y * 0.3, 52.0),
            "side" => (p + rot(right * 8.0 - fwd * 1.5, o.x) + Vec3::Y * (1.1 + o.y), p + Vec3::Y * 0.2, 50.0),
            "wheel" => (p + rot(right * 3.4 + fwd * 2.6, o.x) + Vec3::Y * (-0.15 + o.y), p + fwd * 0.6 - Vec3::Y * 0.2, 62.0),
            "low" => {
                let e = p + rot(-fwd * 7.0 + right * 3.5, o.x);
                (Vec3::new(e.x, ground.max(terr.height(e.x, e.z)) + 0.35 + o.y, e.z), p + Vec3::Y * 0.4, 55.0)
            }
            "aerial" => (p + rot(-fwd * 26.0 + right * 14.0, o.x) + Vec3::Y * (24.0 + o.y * 4.0), p, 50.0),
            "under" => {
                let e = p + rot(right * 4.5 - fwd * 3.0, o.x);
                (Vec3::new(e.x, (water - 0.6).max(terr.height(e.x, e.z) + 0.25), e.z), p - Vec3::Y * 0.2, 65.0)
            }
            _ => {
                // chase: behind and above, lagging the car a little
                let want = p + rot(-fwd * 6.8, o.x) + Vec3::Y * (2.4 + o.y);
                let k = 1.0 - (-dt * 6.0).exp();
                self.cam_pos = if self.cam_pos.distance(want) > 30.0 { want } else { self.cam_pos.lerp(want, k) };
                let look = p + Vec3::Y * 0.9 + fwd * 2.0;
                self.cam_look = if self.cam_look.distance(look) > 30.0 { look } else { self.cam_look.lerp(look, (k * 1.5).min(1.0)) };
                let mut e = self.cam_pos;
                e.y = e.y.max(terr.height(e.x, e.z) + 0.6);
                return (e, self.cam_look, 60.0);
            }
        };
        (eye, target, fov)
    }

    /// Advance everything by dt: the car, its effects on the water, the water's own simulation.
    fn step(&mut self, dt: f32) -> VehicleState {
        let terr = self.terr.clone();
        let mut s = self.drive.veh.state();
        if !self.args.still {
            if self.drive.auto {
                self.drive.autopilot(&terr, &s);
            } else {
                self.drive.keys_to_input();
            }
            let ground = DemoGround(&terr);
            // slow frames (phones) run the car in steps of at most 1/60 s so it stays stable
            let n = (dt * 60.0).ceil().max(1.0);
            let size = self.drive.def.body.size;
            let low = self.drive.def.body.cg_height - 0.2;
            for i in 0..n as u32 {
                let h = dt / n;
                self.drive.float.step(&mut self.drive.veh, &terr, self.time + h * i as f32, h, size, low);
                self.drive.veh.step(h, &self.drive.input, &ground);
            }
            s = self.drive.veh.state();
            if std::env::var("FLOAT_DEBUG").is_ok() && (self.time + dt).floor() > self.time.floor() {
                let f = &self.drive.float;
                let surf = f.surface(&terr, Vec2::new(s.pos.x, s.pos.z), self.time);
                eprintln!("t {:5.1}  car y {:6.2}  surface {:6.2}  speed {:4.1}  under {:3.0}%  flooded {:3.0}%  afloat {}", self.time, s.pos.y, surf, s.vel.length(), f.submerged * 100.0, f.flood * 100.0, f.afloat);
            }
        }
        self.time += dt;
        let q = self.gfx.as_ref().map(|g| g.quality).unwrap_or(Quality::High);
        self.fx.from_car(&s, &mut self.drive, &terr, dt, q);
        if let Some(g) = self.gfx.as_mut() {
            g.simulate(dt, self.time, s.pos, &self.fx.stamps, &self.fx.emit, Vec3::new(1.6, 0.0, 1.1));
        }
        s
    }

    fn frame(&mut self, s: &VehicleState, dt: f32) -> Frame {
        let (eye, target, fov) = self.camera(s, dt);
        let (body, wheels) = gfx::car_matrices(s);
        let d = &self.drive;
        let paint = Vec3::from_array(d.def.body.color);
        let sub = {
            let w = self.terr.water_at(s.pos.x, s.pos.z)[0];
            if w > DRY + 1.0 { ((w - (s.pos.y - d.def.body.cg_height)) / 1.2).clamp(0.0, 1.0) } else { 0.0 }
        };
        let drips = smoothstep(30.0, 2.0, d.since_water) * (d.waterline > -2.0) as u8 as f32;
        Frame { cam_eye: eye, cam_target: target, fov, time: self.time, body, wheels, paint, wet: [d.spray_wet, d.since_water, sub, drips], waterline: d.waterline }
    }

    fn screenshot(&mut self, path: &str, s: &VehicleState) {
        let f = self.frame(s, 1.0 / 60.0);
        let g = self.gfx.as_mut().unwrap();
        let (w, h, px) = g.capture(&f, &self.terr);
        save_png(path, w, h, &px);
        eprintln!("saved {path}");
    }
}

fn save_png(path: &str, w: u32, h: u32, rgba: &[u8]) {
    let file = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Apex Rally - water demo").with_inner_size(winit::dpi::PhysicalSize::new(self.args.size.0, self.args.size.1));
        #[cfg(target_arch = "wasm32")]
        {
            // the browser: a full-page canvas, and the GPU set up asynchronously
            use winit::platform::web::WindowAttributesExtWebSys;
            let window = Arc::new(el.create_window(attrs.with_append(true)).unwrap());
            web::start_gfx(window, self.terr.clone(), self.drive.def.clone(), self.args.quality, self.args.tod);
            self.last = Instant::now();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.open_native(el, attrs);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(sz) => {
                if let Some(g) = self.gfx.as_mut() {
                    #[cfg(target_arch = "wasm32")]
                    let sz = web::backbuffer(&g.window, sz);
                    g.resize(sz.width, sz.height);
                }
            }
            WindowEvent::Touch(t) => {
                // one finger dragged on the picture looks round, like the mouse
                use winit::event::TouchPhase;
                match t.phase {
                    TouchPhase::Started => {
                        self.dragging = true;
                        self.last_mouse = None;
                    }
                    TouchPhase::Moved => self.look(Vec2::new(t.location.x as f32, t.location.y as f32) * 0.5),
                    TouchPhase::Ended | TouchPhase::Cancelled => self.dragging = false,
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left || button == MouseButton::Right {
                    self.dragging = state == ElementState::Pressed;
                    self.last_mouse = None;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.look(Vec2::new(position.x as f32, position.y as f32));
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state == ElementState::Pressed;
                let PhysicalKey::Code(code) = event.physical_key else { return };
                match code {
                    KeyCode::KeyW | KeyCode::ArrowUp => self.drive.keys[0] = down,
                    KeyCode::KeyS | KeyCode::ArrowDown => self.drive.keys[1] = down,
                    KeyCode::KeyA | KeyCode::ArrowLeft => self.drive.keys[2] = down,
                    KeyCode::KeyD | KeyCode::ArrowRight => self.drive.keys[3] = down,
                    KeyCode::Space => self.drive.keys[4] = down,
                    _ => {}
                }
                if matches!(code, KeyCode::KeyW | KeyCode::KeyS | KeyCode::KeyA | KeyCode::KeyD | KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::ArrowLeft | KeyCode::ArrowRight) && down {
                    self.drive.auto = false;
                }
                if !down || event.repeat {
                    return;
                }
                if code == KeyCode::Escape {
                    el.exit();
                }
                self.press(code);
            }
            WindowEvent::RedrawRequested => {
                #[cfg(target_arch = "wasm32")]
                {
                    if self.gfx.is_none() {
                        self.gfx = web::take_gfx();
                        self.last = Instant::now();
                        if let Some(g) = self.gfx.as_mut() {
                            let sz = web::backbuffer(&g.window, g.window.inner_size());
                            g.resize(sz.width, sz.height);
                        }
                    }
                    let (keys, presses) = web::take_input();
                    if let Some(keys) = keys {
                        self.drive.keys[..5].copy_from_slice(&keys);
                        if keys[..4].iter().any(|k| *k) {
                            self.drive.auto = false;
                        }
                    }
                    for p in presses {
                        if let Some(code) = web::key_code(&p) {
                            self.press(code);
                        }
                    }
                    if self.gfx.is_none() {
                        return;
                    }
                }
                self.redraw();
            }
            _ => {}
        }
    }
}

impl App {
    #[cfg(not(target_arch = "wasm32"))]
    fn open_native(&mut self, el: &ActiveEventLoop, attrs: winit::window::WindowAttributes) {
        let window = Arc::new(el.create_window(attrs).unwrap());
        let mut g = Gfx::new(window.clone(), &self.terr, &self.drive.def, self.args.quality);
        g.tod = self.args.tod;
        self.gfx = Some(g);
        if let Some(path) = self.args.shot.clone() {
            // run the drive up to the moment, then take the picture
            let mut s = self.drive.veh.state();
            // drive up to the spot first, then on for --t seconds
            if let Some(spot) = self.spot {
                let n = self.terr.road.len();
                for k in 0..60 * 60 {
                    s = self.step(1.0 / 60.0);
                    if k % 30 == 0 {
                        self.gfx.as_ref().unwrap().wait();
                    }
                    let ahead = (spot + n - self.drive.road_i) % n;
                    if ahead < 6 || ahead > n - 6 {
                        break;
                    }
                }
            }
            let frames = (self.args.t * 60.0) as u32;
            for k in 0..frames {
                s = self.step(1.0 / 60.0);
                if k % 30 == 0 {
                    self.gfx.as_ref().unwrap().wait();
                }
            }
            self.cam_pos = Vec3::ZERO;
            let _ = self.camera(&s, 1.0);
            self.screenshot(&path, &s);
            el.exit();
            return;
        }
        self.last = Instant::now();
        window.request_redraw();
    }

    fn look(&mut self, p: Vec2) {
        if self.dragging {
            if let Some(l) = self.last_mouse {
                let d = p - l;
                self.orbit.x -= d.x * 0.006;
                self.orbit.y = (self.orbit.y - d.y * 0.01).clamp(-1.5, 12.0);
            }
            self.last_mouse = Some(p);
        }
    }

    /// A one-shot key (or the matching button on the phone).
    fn press(&mut self, code: KeyCode) {
        {
            {
                match code {
                    KeyCode::KeyP => self.drive.auto = !self.drive.auto,
                    KeyCode::KeyC => {
                        self.view = (self.view + 1) % VIEWS.len();
                        self.orbit = Vec2::ZERO;
                    }
                    KeyCode::KeyR => {
                        let s = self.drive.veh.state();
                        let terr = self.terr.clone();
                        let mut best = (f32::MAX, 0);
                        for (i, (p, _)) in terr.road.iter().enumerate() {
                            let d = p.distance_squared(s.pos);
                            if d < best.0 {
                                best = (d, i);
                            }
                        }
                        self.drive.place_at(&terr, best.1);
                    }
                    KeyCode::KeyB => {
                        let i = Self::spot_index(&self.terr, "beach");
                        let terr = self.terr.clone();
                        self.drive.place_at(&terr, i + terr.road.len() - 150);
                    }
                    KeyCode::KeyF => {
                        let i = Self::spot_index(&self.terr, "ford");
                        let terr = self.terr.clone();
                        self.drive.place_at(&terr, i + terr.road.len() - 150);
                    }
                    KeyCode::KeyK => {
                        let terr = self.terr.clone();
                        self.drive.plunge(&terr, SEA_DROP, 0.4);
                    }
                    KeyCode::KeyJ => {
                        let terr = self.terr.clone();
                        self.drive.plunge(&terr, LAKE_DROP, 2.2);
                    }
                    KeyCode::KeyL => {
                        let i = Self::spot_index(&self.terr, "lake");
                        let terr = self.terr.clone();
                        self.drive.place_at(&terr, i + terr.road.len() - 150);
                    }
                    KeyCode::Digit1 | KeyCode::Digit2 | KeyCode::Digit3 | KeyCode::Digit4 => {
                        let i = match code {
                            KeyCode::Digit1 => 0,
                            KeyCode::Digit2 => 1,
                            KeyCode::Digit3 => 2,
                            _ => 3,
                        };
                        if let Some(g) = self.gfx.as_mut() {
                            g.tod = i;
                        }
                    }
                    KeyCode::KeyQ => {
                        if let Some(g) = self.gfx.as_mut() {
                            let q = match g.quality {
                                Quality::Low => Quality::High,
                                Quality::High => Quality::Ultra,
                                Quality::Ultra => Quality::Low,
                            };
                            g.set_quality(q);
                        }
                    }
                    KeyCode::F12 => {
                        self.shots += 1;
                        let s = self.drive.veh.state();
                        self.screenshot(&format!("water_demo_{:03}.png", self.shots), &s);
                    }
                    _ => {}
                }
            }
        }
    }

    fn redraw(&mut self) {
        {
            {
                let now = Instant::now();
                let dt = (now - self.last).as_secs_f32().clamp(1e-4, 0.05);
                self.last = now;
                self.fps += (1.0 / dt - self.fps) * 0.05;
                let s = self.step(dt);
                let f = self.frame(&s, dt);
                let terr = self.terr.clone();
                if let Some(g) = self.gfx.as_mut() {
                    g.render(&f, &terr);
                    self.title_t += dt;
                    if self.title_t > 0.4 {
                        self.title_t = 0.0;
                        #[cfg(not(target_arch = "wasm32"))]
                        let title = format!(
                            "Apex Rally water demo  |  {:.0} fps  |  {} km/h  |  {}  |  {}  |  camera: {}  |  autopilot {}  |  WASD drive, P autopilot, C camera, 1-4 time, Q quality, B/F/L beach/ford/lake, R reset, F12 shot",
                            self.fps,
                            s.speed_kmh.round(),
                            g.quality.name(),
                            g.tod_name(),
                            VIEWS[self.view],
                            if self.drive.auto { "ON" } else { "OFF" }
                        );
                            #[cfg(not(target_arch = "wasm32"))]
                        g.window.set_title(&title);
                        #[cfg(target_arch = "wasm32")]
                        web::hud(&format!("{:.0} fps · {} km/h · {} · {} · {} · autopilot {}", self.fps, s.speed_kmh.round(), g.quality.name(), g.tod_name(), VIEWS[self.view], if self.drive.auto { "on" } else { "off" }));
                    }
                    g.window.request_redraw();
                }
            }
        }
    }
}

fn main() {
    #[allow(unused_mut)]
    let mut args = parse_args();
    #[cfg(target_arch = "wasm32")]
    {
        // phones: start on LOW (the Q button still switches)
        args.quality = Quality::Low;
        args.size = (1280, 720);
        args.spot = "beach".into();
    }
    let terr = Arc::new(Terrain::generate());
    let def = load_car(&args.car);
    let veh = sim::Vehicle::new(&def, Vec3::new(0.0, 50.0, 0.0));
    let mut drive = Drive { veh, def, input: Input::default(), keys: [false; 6], auto: true, road_i: 0, speed_kmh: args.speed, waterline: -9.0, since_water: 99.0, spray_wet: 0.0, was_body_in: false, prev_level_gap: 0.0, float: float::Float::new() };
    let spot = App::spot_index(&terr, &args.spot);
    let n = terr.road.len();
    // start far enough back that the car reaches the spot after --t seconds at speed
    let deep = matches!(args.spot.as_str(), "sea" | "deep");
    let lead = if args.spot == "start" || args.still || deep { 0 } else { 160 };
    let drive_to = (lead > 0 && args.shot.is_some()).then_some(spot);
    drive.place_at(&terr, (spot + n - lead.min(n - 1)) % n);
    if args.still {
        drive.place_at(&terr, spot);
    }
    match args.spot.as_str() {
        "sea" => drive.plunge(&terr, SEA_DROP, 0.4),
        "deep" => drive.plunge(&terr, LAKE_DROP, 2.2),
        _ => {}
    }
    let mut app = App { args, terr, gfx: None, drive, fx: Fx { stamps: Vec::new(), emit: Vec::new(), acc: [0.0; 16], rng: 0x9e37_79b9 }, view: 0, orbit: Vec2::ZERO, dragging: false, last_mouse: None, cam_pos: Vec3::ZERO, cam_look: Vec3::ZERO, time: 0.0, last: Instant::now(), fps: 60.0, title_t: 0.0, shots: 0, spot: drive_to };
    app.view = VIEWS.iter().position(|v| *v == app.args.view).unwrap_or(0);
    let el = EventLoop::new().unwrap();
    el.set_control_flow(ControlFlow::Poll);
    #[cfg(not(target_arch = "wasm32"))]
    el.run_app(&mut app).unwrap();
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        el.spawn_app(app);
    }
}

#[allow(dead_code)]
fn unused(_: Mat4) {}

/// A line for the log: stderr, or the browser's console.
pub fn elog(msg: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("{msg}");
    #[cfg(target_arch = "wasm32")]
    web_sys::console::warn_1(&msg.into());
}
