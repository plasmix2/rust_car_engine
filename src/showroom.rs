//! The car on show in the garage: its own copy of the physics standing on the garage floor (so a
//! new setup really settles it lower or higher, and a softer spring really bobs), and the camera
//! that walks round it.
use glam::{Quat, Vec3};

use crate::car_def::CarDef;
use crate::common::{Ground, Input, VehicleState};
use crate::render::{garage, Camera};
use crate::sim;

const DT: f32 = 0.001;

/// The garage floor: flat, and grippy like tarmac.
pub struct Floor;
impl Ground for Floor {
    fn height(&self, _: f32, _: f32) -> f32 {
        garage::ORIGIN.y + 0.012
    }
    fn normal(&self, _: f32, _: f32) -> Vec3 {
        Vec3::Y
    }
    fn surface(&self, _: f32, _: f32) -> u8 {
        3
    }
}

/// Where the camera looks from: angle round the car (0 = behind it, + towards its right),
/// height angle, distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
}

/// A view that shows off what each setup knob (see `tuning::KNOBS`) changes. Most look at the
/// car's left side, where the leader line points.
pub fn knob_view(knob: usize) -> View {
    let (yaw, pitch, dist) = match knob {
        0 => (-2.35, 0.10, 4.8), // front springs: front three-quarter
        1 => (-0.80, 0.10, 4.8), // rear springs: rear three-quarter
        2 => (-2.05, 0.08, 4.6), // dampers
        3 => (-2.75, 0.06, 5.0), // anti-roll bars: low at the front
        4 => (-1.5708, 0.02, 6.6), // ride height: square on, wheel height, so the gaps show
        5 => (-2.20, 0.10, 4.6), // brake bias
        6 => (-0.35, 0.06, 5.2), // differential: from behind
        7 => (-1.90, 0.12, 6.0), // gearing
        8 => (-2.70, 0.80, 5.2), // steering lock: from above the bonnet, wheels at full lock
        _ => (-0.55, 0.36, 5.6), // downforce: the wing from behind and above
    };
    View { yaw, pitch, dist }
}

const FREE: View = View { yaw: -2.2, pitch: 0.17, dist: 7.6 };

pub struct Showroom {
    pub car: sim::Vehicle,
    steer: f32,
    view: View,
    goal: View,
    /// seconds since the player last turned the view; the camera drifts round on its own after a while
    idle: f32,
}

fn spawn(def: &CarDef, lift: f32) -> sim::Vehicle {
    let p = garage::ORIGIN + Vec3::Y * (0.012 + def.body.cg_height + def.suspension.travel * 0.2 + lift);
    let mut v = sim::Vehicle::new(def, p);
    v.place(p, Quat::IDENTITY);
    v
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

impl Showroom {
    pub fn new(def: &CarDef) -> Self {
        let mut s: Showroom = Showroom { car: spawn(def, 0.0), steer: 0.0, view: FREE, goal: FREE, idle: 99.0 };
        s.settle(1.5);
        s
    }

    fn settle(&mut self, secs: f32) {
        for _ in 0..(secs / DT) as i32 {
            self.step_sim(0.0);
        }
    }

    fn step_sim(&mut self, steer: f32) {
        // handbrake only: brake held at a standstill selects reverse (and then drives backwards)
        let input = Input { handbrake: 1.0, steer, ..Default::default() };
        self.car.step(DT, &input, &Floor);
    }

    /// A different car rolls in, already settled on its springs.
    pub fn set_car(&mut self, def: &CarDef) {
        self.car = spawn(def, 0.0);
        self.settle(1.5);
    }

    /// The same car with a new setup: lifted a touch and dropped, so it settles at its new ride
    /// height and the springs and dampers show how they take it.
    pub fn retune(&mut self, def: &CarDef) {
        self.car = spawn(def, 0.04);
    }

    pub fn state(&self) -> VehicleState {
        self.car.state()
    }

    /// The player dragged the view by (dx, dy) pixels.
    pub fn turn(&mut self, dx: f32, dy: f32) {
        self.view.yaw = wrap(self.view.yaw - dx * 0.006);
        self.view.pitch = (self.view.pitch + dy * 0.004).clamp(-0.05, 1.2);
        self.goal.yaw = self.view.yaw;
        self.goal.pitch = self.view.pitch;
        self.idle = 0.0;
    }

    /// Mouse wheel over the car: closer or further out.
    pub fn zoom(&mut self, notches: f32) {
        self.goal.dist = (self.goal.dist * 0.9f32.powf(notches)).clamp(3.2, 7.5);
        self.idle = 0.0;
    }

    /// Run the car's physics and the camera. `knob`: the setup knob picked on the tuning page.
    pub fn update(&mut self, dt: f32, knob: Option<usize>, changed_knob: bool) -> (VehicleState, Camera) {
        // the steering lock knob shows the front wheels turned all the way
        let target = if knob == Some(8) { 1.0 } else { 0.0 };
        let n = (dt / DT).round().clamp(0.0, 100.0) as i32;
        for _ in 0..n {
            self.steer += (target - self.steer).clamp(-DT * 1.5, DT * 1.5);
            self.step_sim(self.steer);
        }
        self.idle += dt;
        match knob {
            Some(k) if changed_knob || self.idle > 2.5 => self.goal = knob_view(k),
            None if changed_knob => self.goal = View { yaw: self.view.yaw, ..FREE },
            None if self.idle > 4.0 => self.goal.yaw = wrap(self.goal.yaw + dt * 0.18),
            _ => {}
        }
        let k = 1.0 - (-dt * 3.0).exp();
        self.view.yaw = wrap(self.view.yaw + wrap(self.goal.yaw - self.view.yaw) * k);
        self.view.pitch += (self.goal.pitch - self.view.pitch) * k;
        self.view.dist += (self.goal.dist - self.view.dist) * k;
        let s = self.car.state();
        (s, self.camera(&s))
    }

    fn camera(&self, s: &VehicleState) -> Camera {
        let v = self.view;
        let focus = s.pos + Vec3::Y * 0.1;
        let dir = Vec3::new(v.yaw.sin() * v.pitch.cos(), v.pitch.sin(), v.yaw.cos() * v.pitch.cos());
        let mut eye = focus + dir * v.dist;
        let o = garage::ORIGIN;
        eye.x = eye.x.clamp(o.x - garage::HALF_X + 0.6, o.x + garage::HALF_X - 0.6);
        eye.z = eye.z.clamp(o.z - garage::HALF_Z + 0.6, o.z + garage::HALF_Z - 0.6);
        eye.y = eye.y.clamp(o.y + 0.35, o.y + garage::HEIGHT - 0.5);
        // the menu covers the left of the screen: aim to the left of the car so it sits on the right
        let fwd = (focus - eye).normalize_or_zero();
        let right = fwd.cross(Vec3::Y).normalize_or_zero();
        let shift = v.dist * 0.24;
        Camera { eye, target: focus - right * shift, fov_y_deg: 46.0 }
    }
}

/// The camera for a car's menu picture: a front three-quarter view that fits the whole car.
pub fn thumb_camera(def: &CarDef, s: &VehicleState) -> Camera {
    let (yaw, pitch) = (-2.3f32, 0.2f32);
    let len = def.body.size[2].max(def.body.size[0] * 2.0);
    let dist = len * 0.95 + 0.7;
    let centre = s.pos + s.rot * Vec3::new(0.0, 0.0, -def.body.cg_to_front_axle + def.body.wheelbase * 0.5) + Vec3::Y * 0.05;
    let dir = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    Camera { eye: centre + dir * dist, target: centre, fov_y_deg: 40.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ride_height_shows_on_the_show_car() {
        let base: CarDef = toml::from_str(include_str!("../assets/cars/silencina.toml")).unwrap();
        let mut steps = [0i8; 10];
        let low = Showroom::new(&crate::tuning::apply(&base, &{ steps[4] = -5; steps })).state().pos.y;
        let high = Showroom::new(&crate::tuning::apply(&base, &{ steps[4] = 5; steps })).state().pos.y;
        // a body visibly higher off the floor: several centimetres, not a millimetre or two
        assert!(high - low > 0.07, "low {low} high {high}");
        // it stays on the turntable, however long it stands there, steering lock and all
        for def in [base.clone(), crate::tuning::apply(&base, &[3, -2, 4, 0, -5, 0, 0, 0, 5, 0])] {
            let mut sr = Showroom::new(&def);
            let start = sr.state().pos;
            for i in 0..60 * 30 {
                sr.update(1.0 / 60.0, if i > 600 { Some(8) } else { None }, i == 601);
            }
            let moved = (sr.state().pos - start).length();
            assert!(moved < 0.05, "rolled {moved} m");
        }
        // and it stands on its wheels on the floor
        let s = Showroom::new(&base).state();
        assert!(s.wheels.iter().all(|w| w.on_ground));
    }
}
