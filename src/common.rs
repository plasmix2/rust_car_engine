//! Shared types: the contract between sim, audio, render and main.
//! World space: right-handed, Y up. Car body space: +X right, +Y up, -Z forward.
use glam::{Quat, Vec3};

/// Player/AI control input, already smoothed by the caller. All ranges are normalized.
#[derive(Default, Clone, Copy, Debug)]
pub struct Input {
    pub throttle: f32,   // 0..1
    pub brake: f32,      // 0..1
    pub steer: f32,      // -1 (left) .. 1 (right)
    pub handbrake: f32,  // 0..1
    pub shift_up: bool,   // edge-triggered (true for one frame)
    pub shift_down: bool, // edge-triggered
}

/// Terrain interface. Flat today; later a heightmap / map-editor mesh implements this.
pub trait Ground {
    fn height(&self, x: f32, z: f32) -> f32;
    fn normal(&self, x: f32, z: f32) -> Vec3;
    /// Surface grip multiplier (1.0 = dry asphalt).
    fn grip(&self, _x: f32, _z: f32) -> f32 { 1.0 }
    /// Extra rolling-resistance coefficient of a soft surface (0 = hard road).
    fn drag(&self, _x: f32, _z: f32) -> f32 { 0.0 }
    /// Surface id, see `WheelState::surface`.
    fn surface(&self, _x: f32, _z: f32) -> u8 { 0 }
    /// Height of the ground as the body shell meets it, if that differs from what the tyres feel
    /// (loose stones get knocked aside by the body).
    fn body_height(&self, x: f32, z: f32) -> f32 { self.height(x, z) }
}

pub struct FlatGround;
impl Ground for FlatGround {
    fn height(&self, _: f32, _: f32) -> f32 { 0.0 }
    fn normal(&self, _: f32, _: f32) -> Vec3 { Vec3::Y }
}

/// Wheel order everywhere: 0 = front-left, 1 = front-right, 2 = rear-left, 3 = rear-right.
#[derive(Default, Clone, Copy, Debug)]
pub struct WheelState {
    pub pos: Vec3,          // world position of wheel centre (hub)
    pub steer_angle: f32,   // radians, positive = turned right
    pub spin_angle: f32,    // accumulated rotation about axle (radians), for drawing
    pub compression: f32,   // metres of suspension compression
    pub load: f32,          // vertical load, Newtons
    pub slip_ratio: f32,    // longitudinal slip, ~ -1..1
    pub slip_angle: f32,    // radians
    pub on_ground: bool,
    pub surface: u8,        // 0 = gravel road, 1 = loose road edge / dirt, 2 = grass
    pub slip_speed: f32,    // m/s the tyre is sliding over the ground (0 = pure rolling)
    pub susp_vel: f32,      // suspension compression speed, m/s (+ = compressing); spikes on bumps and landings
}

/// Everything the renderer and audio need, produced by the sim each frame.
#[derive(Default, Clone, Copy, Debug)]
pub struct VehicleState {
    pub pos: Vec3,   // world position of body origin (centre of body box / CG reference)
    pub rot: Quat,   // body -> world
    pub vel: Vec3,   // world linear velocity, m/s
    pub speed_kmh: f32,
    pub rpm: f32,
    pub gear: i32,   // -1 reverse, 0 neutral, 1.. forward
    pub throttle: f32,
    pub engine_load: f32, // 0..1, how hard the engine is working (for audio)
    pub on_limiter: bool,
    pub brake: f32,        // 0..1
    pub handbrake: f32,    // 0..1
    pub boost: f32,        // turbo pressure 0..1 (always 0 on cars without a turbo)
    pub shift_count: u32,  // goes up by one on every gear change
    pub impact: f32,       // m/s of speed lost in body collisions since the previous frame (0 = none)
    pub impact_at: Vec3,   // where on the car the hardest of those hits landed (body space)
    pub impact_with: u8,   // what that hit was against: one of `hit::*`
    pub abs: f32,          // 0..1 how hard ABS is working (releasing the brakes)
    pub scrape: f32,       // body shell dragging on the ground: normal force (N) x sliding speed (m/s)
    pub wheels: [WheelState; 4],
}

/// Surroundings, for audio (and anything else that cares).
#[derive(Default, Clone, Copy, Debug)]
pub struct Env {
    pub rain: f32,    // 0..1 rainfall right now
    pub wet: f32,     // 0..1 how wet the ground is
    pub night: f32,   // 0 = day, 1 = night
    pub inside: f32,  // 1 = in-car camera (muffled, cabin sounds), 0 = outside
    pub forest: f32,  // 0..1 how dense the trees are around the car
    pub tunnel: f32,  // 1 = in a tunnel (echo, no rain)
    pub bridge: f32,  // 1 = on a bridge deck (plank rumble)
    pub water: f32,   // 0..1 how many wheels are in water
    pub shore: f32,   // 0..1 how close the open sea is (surf)
}

/// What the car struck, for `VehicleState::impact_with` (picks the crash sound).
pub mod hit {
    /// the ground, rolling over
    pub const GROUND: u8 = 0;
    /// a tree, post or wall
    pub const POST: u8 = 1;
    /// a boulder
    pub const ROCK: u8 = 2;
    /// another car
    pub const CAR: u8 = 3;
    /// a steel guardrail or bridge railing
    pub const RAIL: u8 = 4;
}

/// One-shot sounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sfx {
    CountBeep,  // 3, 2, 1
    CountGo,
    Checkpoint,
    Finish,
    NewRecord,
    Thunder,
    /// thunder far off, with no flash to speak of
    ThunderFar,
    UiTick,
    Reset,
}
