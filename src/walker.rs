//! The player on foot: walking, running, jumping, and stepping in and out of the car.
//! Pure movement rules; the game feeds in the world and the parked car.
use crate::world::World;
use glam::{Quat, Vec2, Vec3};

pub const WALK: f32 = 2.2;
pub const RUN: f32 = 5.6;
const RADIUS: f32 = 0.32;
const JUMP: f32 = 4.4;
const GRAVITY: f32 = 11.0;
/// steepest climb on foot: rise over run
const MAX_SLOPE: f32 = 1.1;
/// deeper than this and the ground is too wet to wade
const WADE: f32 = 0.9;
/// the car may only be left when it is slower than this (m/s)
pub const EXIT_SPEED: f32 = 3.0;
/// how close to the car you must be to get back in (m from its hull)
pub const ENTER_REACH: f32 = 2.2;

/// What the player is asking for this frame.
#[derive(Clone, Copy, Default)]
pub struct Move {
    /// +1 forward, -1 back
    pub fwd: f32,
    /// +1 right, -1 left
    pub side: f32,
    pub run: bool,
    pub jump: bool,
}

/// The parked car as an obstacle: a box on the ground plane.
#[derive(Clone, Copy)]
pub struct Hull {
    pub pos: Vec3,
    pub rot: Quat,
    /// half width, half length (m)
    pub half: Vec2,
}

impl Hull {
    /// Distance from a point on the ground to the box edge (negative inside).
    pub fn gap(&self, p: Vec3) -> f32 {
        let l = self.rot.inverse() * (p - self.pos);
        let q = Vec2::new(l.x.abs() - self.half.x, l.z.abs() - self.half.y);
        q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0)
    }
}

pub struct Walker {
    pub pos: Vec3,
    pub vy: f32,
    /// facing, same convention as the car heading: 0 faces -z
    pub yaw: f32,
    /// camera orbit: yaw (0 looks along -z) and pitch (up positive)
    pub cam_yaw: f32,
    pub cam_pitch: f32,
    pub stride: f32,
    pub speed: f32,
    pub grounded: bool,
    /// seconds spent standing still
    pub idle: f32,
    /// camera distance behind the shoulder (m)
    pub cam_dist: f32,
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

impl Walker {
    pub fn new(pos: Vec3, yaw: f32) -> Self {
        Walker { pos, vy: 0.0, yaw, cam_yaw: yaw, cam_pitch: 0.22, stride: 0.0, speed: 0.0, grounded: true, idle: 0.0, cam_dist: 3.4 }
    }

    /// Can a person stand at `p`, having come from `from`?
    fn open(&self, p: Vec3, from: Vec3, w: &World, hull: Option<&Hull>) -> bool {
        if let Some(h) = hull {
            // a roof is not a floor: the car is simply in the way
            if h.gap(p) < RADIUS && h.gap(p) < h.gap(from) {
                return false;
            }
        }
        for &(x, z, r, top) in w.solids_near(p.x, p.z) {
            if top > p.y + 0.5 && Vec2::new(p.x - x, p.z - z).length() < r + RADIUS {
                return false;
            }
        }
        // deep water
        if self.grounded && w.deck_height(p.x, p.z).is_none() && w.still_water(p.x, p.z).is_some_and(|(_, d)| d > WADE) {
            return false;
        }
        // too steep to climb
        let run = Vec2::new(p.x - from.x, p.z - from.z).length().max(1e-4);
        let rise = w.ground_y(p.x, p.z) - w.ground_y(from.x, from.z);
        !(self.grounded && rise / run > MAX_SLOPE && rise > 0.05)
    }

    pub fn step(&mut self, dt: f32, mv: Move, w: &World, hull: Option<&Hull>) {
        // wishful direction, relative to where the camera looks
        let (s, c) = self.cam_yaw.sin_cos();
        let fwd = Vec2::new(-s, -c);
        let right = Vec2::new(c, -s);
        let mut wish = fwd * mv.fwd + right * mv.side;
        let len = wish.length();
        if len > 1.0 {
            wish /= len;
        }
        let target = wish * if mv.run { RUN } else { WALK };
        // ease towards the wanted speed (less grip in the air)
        let grip = if self.grounded { 14.0 } else { 2.0 };
        let vel = Vec2::new(self.speed * -self.yaw.sin(), self.speed * -self.yaw.cos());
        let vel = vel + (target - vel) * (1.0 - (-grip * dt).exp());
        self.speed = vel.length();
        if self.speed > 0.15 && self.grounded {
            // turn to face the way we go
            let want = (-vel.x).atan2(-vel.y);
            self.yaw += wrap(want - self.yaw) * (1.0 - (-12.0 * dt).exp());
        }
        let step = vel * dt;
        // try the full move, then each axis alone so walls and the car are slid along
        let from = self.pos;
        let tries = [Vec3::new(step.x, 0.0, step.y), Vec3::new(step.x, 0.0, 0.0), Vec3::new(0.0, 0.0, step.y)];
        let mut moved = Vec3::ZERO;
        for t in tries {
            let p = from + t;
            if self.open(p, from, w, hull) {
                moved = t;
                break;
            }
        }
        self.pos += moved;
        if moved == Vec3::ZERO && step != Vec2::ZERO {
            self.speed *= 0.5;
        }
        // up and down
        let ground = w.ground_y(self.pos.x, self.pos.z);
        if self.grounded {
            if mv.jump {
                self.vy = JUMP;
                self.grounded = false;
            } else {
                // follow the ground, going down faster than gravity lets a person fall off a kerb
                let dy = ground - self.pos.y;
                if dy < -0.5 {
                    self.grounded = false;
                    self.vy = 0.0;
                } else {
                    self.pos.y += dy * (1.0 - (-25.0 * dt).exp());
                }
            }
        }
        if !self.grounded {
            self.vy -= GRAVITY * dt;
            self.pos.y += self.vy * dt;
            if self.pos.y <= ground && self.vy <= 0.0 {
                self.pos.y = ground;
                self.vy = 0.0;
                self.grounded = true;
            }
        }
        if self.speed > 0.1 && self.grounded {
            // one full cycle (two steps) is about 1.5 m walking, 2.4 m running
            let run = ((self.speed - WALK) / (RUN - WALK)).clamp(0.0, 1.0);
            self.stride += self.speed * dt * (4.2 - 1.6 * run);
        }
        self.idle = if self.speed < 0.1 && self.grounded { self.idle + dt } else { 0.0 };
    }

    /// Third-person camera behind the shoulder: (eye, target).
    pub fn camera(&self, w: &World) -> (Vec3, Vec3) {
        // look at the chest from afar, at the face from close up
        let focus = self.pos + Vec3::Y * (1.45 + 0.24 * (1.0 - (self.cam_dist - 0.8) / 2.0).clamp(0.0, 1.0));
        let back = Vec3::new(self.cam_yaw.sin() * self.cam_pitch.cos(), self.cam_pitch.sin(), self.cam_yaw.cos() * self.cam_pitch.cos());
        let mut eye = focus + back * self.cam_dist;
        // do not dip under the ground or into trunks
        for &(x, z, r, top) in w.solids_near(eye.x, eye.z) {
            if top < eye.y - 0.3 {
                continue;
            }
            let d = Vec2::new(eye.x - x, eye.z - z);
            let keep = r + 0.5;
            if d.length() < keep {
                let out = d.normalize_or_zero() * keep;
                eye.x = x + out.x;
                eye.z = z + out.y;
            }
        }
        eye.y = eye.y.max(w.height(eye.x, eye.z) + 0.5);
        (eye, focus + Vec3::Y * 0.1 * (self.cam_dist / 3.4))
    }

    /// Mouse look.
    pub fn look(&mut self, dx: f32, dy: f32) {
        self.cam_yaw = wrap(self.cam_yaw - dx);
        self.cam_pitch = (self.cam_pitch + dy).clamp(-0.35, 1.2);
    }
}

/// Where a person steps out onto: beside the driver's door, in the car's frame.
pub fn door_spot(pos: Vec3, rot: Quat, half_width: f32, seat_z: f32) -> Vec3 {
    pos + rot * Vec3::new(-(half_width + 0.75), 0.0, seat_z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hull_gap_is_signed() {
        let h = Hull { pos: Vec3::ZERO, rot: Quat::IDENTITY, half: Vec2::new(1.0, 2.5) };
        assert!(h.gap(Vec3::ZERO) < 0.0);
        assert!((h.gap(Vec3::new(2.0, 0.0, 0.0)) - 1.0).abs() < 1e-4);
        assert!((h.gap(Vec3::new(0.0, 0.0, -3.5)) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn door_is_on_the_left() {
        let p = door_spot(Vec3::ZERO, Quat::IDENTITY, 1.0, 0.4);
        assert!(p.x < -1.0 && (p.z - 0.4).abs() < 1e-5);
    }

    #[test]
    fn look_wraps_and_clamps() {
        let mut w = Walker::new(Vec3::ZERO, 0.0);
        w.look(0.0, 10.0);
        assert!(w.cam_pitch <= 1.2);
        w.look(100.0, 0.0);
        assert!(w.cam_yaw.abs() <= std::f32::consts::PI + 1e-3);
    }
}
