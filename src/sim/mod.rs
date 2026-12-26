//! Vehicle simulation: the van's driving engine. Pure math, no window/GPU/audio dependencies.
//!
//! How it works
//! * One 6-DOF rigid body on four ray-cast struts (spring, bump/rebound damper, progressive bump
//!   stop, anti-roll bars). Weight transfer and body lean come out of the body's own motion.
//! * Tyres are a soft friction constraint, solved implicitly at each contact: grip builds with slip
//!   (cornering and traction stiffness from the car file) and is capped by a friction circle that
//!   drops a little once the tyre is properly sliding. Stable at a 4 ms step, holds still on a slope.
//! * An automatic with a torque converter: it creeps at idle, flares when floored and hauls lazily,
//!   like an old family van. A manual box can be had by turning `automatic` off.
//! * Driver aids that keep it easy to drive: ABS, traction control, a yaw damper that only catches
//!   the car when it rotates faster than the steering asks, speed-sensitive steering.
//! * Parked and left alone, the van sleeps until a pedal or a knock wakes it.
use crate::car_def::{CarDef, DriveLayout};
use crate::common::*;
use glam::{Mat3, Quat, Vec3};

#[cfg(test)]
mod tests;

const G: f32 = 9.81;
const RPM_PER_RAD: f32 = 60.0 / std::f32::consts::TAU;
const RAD_PER_RPM: f32 = std::f32::consts::TAU / 60.0;
/// Longest internal step; the game calls `step` with exactly this.
const MAX_SUBSTEP: f32 = 0.0042;
/// No pedals and nearly still for this long, and the van goes to sleep until something touches it.
const SLEEP_AFTER: f32 = 0.6;
/// Shell points from here on are the floor pan.
const SKID_PLATE: usize = 13;
/// How hard a bumper corner (the first four shell points) must hit the ground to count as a crash.
const BUMPER_KNOCK: f32 = 5.0;
/// Mid-air control: how long the wheels must be off the ground before it starts (s), the spin
/// rates it steers towards (rad/s), and how quickly it can change the spin (rad/s^2).
const AIR_DELAY: f32 = 0.12;
const AIR_PITCH_RATE: f32 = 1.5;
const AIR_YAW_RATE: f32 = 1.2;
const AIR_ROLL_RATE: f32 = 2.0;
const AIR_ACCEL: f32 = 4.0;
/// Grip left once a tyre slides hard, as a share of its peak.
const SLIDE_GRIP: f32 = 0.84;
/// Below this speed (m/s) slip is measured against this speed instead, so a standstill is calm.
const SLIP_FLOOR: f32 = 2.0;
/// Mud ploughing drag per wheel, as a fraction of its load per m/s of speed, and its cap.
const MUD_PLOUGH: f32 = 0.0045;
const MUD_PLOUGH_MAX: f32 = 0.09;

#[inline]
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn interp_curve(curve: &[[f32; 2]], x: f32) -> f32 {
    let Some(first) = curve.first() else { return 0.0 };
    if x <= first[0] { return first[1]; }
    for w in curve.windows(2) {
        if x <= w[1][0] {
            return w[0][1] + (w[1][1] - w[0][1]) * (x - w[0][0]) / (w[1][0] - w[0][0]).max(1e-6);
        }
    }
    curve[curve.len() - 1][1]
}

/// Constants derived once from the CarDef.
#[derive(Clone, Copy, Default)]
struct Consts {
    mass: f32,
    inertia: Vec3,
    inv_inertia: Vec3,
    cg_h: f32,
    a: f32, // cg to front axle
    wb: f32,
    radius: f32,
    shares: [f32; 4],
}

#[derive(Clone, Copy, Default)]
struct Wheel {
    mount: Vec3,
    front: bool,
    k: f32,
    c_bump: f32,
    c_reb: f32,
    omega: f32,
    spin: f32,
    comp: f32,
    comp_v: f32,
    steer: f32,
    load: f32,
    hub: Vec3,
    on_ground: bool,
    cp: Vec3,
    n: Vec3,
    grip: f32,
    soft: f32,
    surface: u8,
    slip_v: f32,
    slip_ratio: f32,
    slip_angle: f32,
}

pub struct Vehicle {
    def: CarDef,
    c: Consts,
    pos: Vec3,
    quat: Quat,
    vel: Vec3,
    ang: Vec3, // body frame angular velocity
    wheels: [Wheel; 4],
    static_comp: [f32; 4],
    steer_n: f32,
    counter: f32,
    shifts: u32,
    impact: f32,
    /// hardest hit this frame: (speed, where on the car)
    hit: (f32, Vec3),
    /// what the hardest hit of this frame was against (`hit::*`)
    hit_with: u8,
    brake_out: f32,
    /// brake line pressure 0..1 (lags the pedal)
    brake_line: f32,
    abs_act: f32,
    /// metal on the ground: sum of normal force x sliding speed (for audio)
    scrape: f32,
    /// points on the body shell that can touch the ground (body axes)
    shell: [Vec3; 16],
    air_t: f32,
    /// pedals and steering as they were on take-off: only a fresh press steers the car in the air
    air_hold: [f32; 3],
    hand_out: f32,
    /// seconds spent still and untouched
    still_t: f32,
    omega_e: f32,
    limiter_cut: f32,
    gear: i32,
    pending: i32,
    shift_timer: f32,
    since_shift: f32,
    rev_timer: f32,
    thr_eff: f32,
    thr_cmd: f32,
    state: VehicleState,
}

impl Vehicle {
    /// Spawn the car at `pos` (body origin = CG), facing -Z, resting on the ground.
    pub fn new(def: &CarDef, pos: Vec3) -> Self {
        let (b, s, t, d) = (&def.body, &def.suspension, &def.tires, &def.drivetrain);
        let inertia = Vec3::from_array(b.inertia);
        let fb = d.awd_front_bias.clamp(0.0, 1.0);
        let shares = match d.layout {
            DriveLayout::RWD => [0.0, 0.0, 0.5, 0.5],
            DriveLayout::FWD => [0.5, 0.5, 0.0, 0.0],
            DriveLayout::AWD => [fb * 0.5, fb * 0.5, (1.0 - fb) * 0.5, (1.0 - fb) * 0.5],
        };
        let c = Consts {
            mass: b.mass,
            inertia,
            inv_inertia: inertia.recip(),
            cg_h: b.cg_height,
            a: b.cg_to_front_axle,
            wb: b.wheelbase,
            radius: t.radius,
            shares,
        };
        // Static ride height: mounts placed so that the body sits level at cg_height.
        let l_rear = b.wheelbase - b.cg_to_front_axle;
        let xs_f = b.mass * G * l_rear / b.wheelbase * 0.5 / s.spring_front;
        let xs_r = b.mass * G * b.cg_to_front_axle / b.wheelbase * 0.5 / s.spring_rear;
        let my_f = -b.cg_height + t.radius + s.rest_length - xs_f - s.ride_height;
        let my_r = -b.cg_height + t.radius + s.rest_length - xs_r - s.ride_height;
        let (tf, tr) = (b.track_front * 0.5, b.track_rear * 0.5);
        let geo = [
            (Vec3::new(-tf, my_f, -c.a), true), (Vec3::new(tf, my_f, -c.a), true),
            (Vec3::new(-tr, my_r, l_rear), false), (Vec3::new(tr, my_r, l_rear), false),
        ];
        let wheels = std::array::from_fn(|i| {
            let (mount, front) = geo[i];
            Wheel {
                mount,
                front,
                k: if front { s.spring_front } else { s.spring_rear },
                c_bump: if front { s.damper_bump_front } else { s.damper_bump_rear },
                c_reb: if front { s.damper_rebound_front } else { s.damper_rebound_rear },
                ..Default::default()
            }
        });
        let mut v = Vehicle {
            def: def.clone(),
            c,
            pos,
            quat: Quat::IDENTITY,
            vel: Vec3::ZERO,
            ang: Vec3::ZERO,
            wheels,
            static_comp: [xs_f, xs_f, xs_r, xs_r],
            steer_n: 0.0,
            counter: 0.0,
            shifts: 0,
            impact: 0.0,
            hit: (0.0, Vec3::ZERO),
            hit_with: 0,
            brake_out: 0.0,
            brake_line: 0.0,
            abs_act: 0.0,
            scrape: 0.0,
            shell: {
                let [w, h, l] = b.size;
                let zc = b.wheelbase * 0.5 - b.cg_to_front_axle;
                let (sill, belt, roof) = (-b.cg_height + 0.22, -b.cg_height + 0.55 * h, -b.cg_height + h);
                let (hx, hz) = (0.5 * w, 0.5 * l);
                let (rx, rf, rr) = (0.36 * w, -0.22 * l, 0.28 * l);
                [
                    Vec3::new(-hx, sill, zc - hz), Vec3::new(hx, sill, zc - hz), Vec3::new(-hx, sill, zc + hz), Vec3::new(hx, sill, zc + hz),
                    Vec3::new(-hx, belt, zc - hz), Vec3::new(hx, belt, zc - hz), Vec3::new(-hx, belt, zc + hz), Vec3::new(hx, belt, zc + hz),
                    Vec3::new(-rx, roof, zc + rf), Vec3::new(rx, roof, zc + rf), Vec3::new(-rx, roof, zc + rr), Vec3::new(rx, roof, zc + rr),
                    Vec3::new(0.0, roof, zc),
                    // the floor pan between the wheels, which grounds out on a big stone or crest
                    Vec3::new(0.0, sill, zc - 0.25 * l), Vec3::new(0.0, sill, zc), Vec3::new(0.0, sill, zc + 0.25 * l),
                ]
            },
            air_t: 0.0,
            air_hold: [0.0; 3],
            hand_out: 0.0,
            still_t: 0.0,
            omega_e: def.engine.idle_rpm * RAD_PER_RPM,
            limiter_cut: 0.0,
            gear: 1,
            pending: 1,
            shift_timer: 0.0,
            since_shift: 10.0,
            rev_timer: 0.0,
            thr_eff: 0.0,
            thr_cmd: 0.0,
            state: VehicleState::default(),
        };
        v.reset(pos);
        v
    }

    /// Advance by `dt` seconds (substeps internally if needed).
    pub fn step(&mut self, dt: f32, input: &Input, ground: &dyn Ground) {
        if dt <= 0.0 { return; }
        let mut inp = *input;
        inp.throttle = inp.throttle.clamp(0.0, 1.0);
        inp.brake = inp.brake.clamp(0.0, 1.0);
        inp.handbrake = inp.handbrake.clamp(0.0, 1.0);
        inp.steer = inp.steer.clamp(-1.0, 1.0);
        // the handbrake is how a car is left, so it does not count as driving it
        // nor does the foot brake on a manual; on an automatic it is how reverse is picked
        let braking = inp.brake > 0.02 && self.def.drivetrain.automatic;
        let driving = inp.throttle > 0.02 || braking || inp.steer.abs() > 0.02 || inp.shift_up || inp.shift_down;
        if self.asleep() {
            if !driving && self.vel == Vec3::ZERO {
                self.write_state();
                return;
            }
            self.wake();
        }
        let n = ((dt / MAX_SUBSTEP).ceil() as usize).max(1);
        for _ in 0..n {
            self.substep(dt / n as f32, &inp, ground);
            inp.shift_up = false;
            inp.shift_down = false;
        }
        let calm = !driving && self.vel.length() < 0.06 && self.ang.length() < 0.03
            && self.wheels.iter().all(|w| w.on_ground && w.comp_v.abs() < 0.02);
        self.still_t = if calm { self.still_t + dt } else { 0.0 };
        if self.asleep() {
            self.vel = Vec3::ZERO;
            self.ang = Vec3::ZERO;
            for w in self.wheels.iter_mut() {
                w.omega = 0.0;
                w.slip_v = 0.0;
                w.slip_ratio = 0.0;
                w.slip_angle = 0.0;
                w.comp_v = 0.0;
            }
        }
        self.write_state();
    }

    /// Parked and at rest: `step` does nothing until a pedal, the wheel or a knock wakes it.
    pub fn asleep(&self) -> bool { self.still_t > SLEEP_AFTER }

    fn wake(&mut self) { self.still_t = 0.0; }

    pub fn state(&self) -> VehicleState { self.state }

    /// Call once per frame after reading `state()`: clears latched one-off events.
    pub fn clear_events(&mut self) {
        self.impact = 0.0;
        self.hit.0 = 0.0;
        self.scrape = 0.0;
    }

    /// Crash response against solid posts: (x, z, radius, top) each. Trees are taller than the car
    /// and push it sideways; a boulder is low, so it catches the car under the sill, lifts that
    /// side and can trip it into a roll.
    /// The car is treated as a box seen from above.
    pub fn collide<'a>(&mut self, posts: impl Iterator<Item = &'a (f32, f32, f32, f32)>) {
        let [w, _, l] = self.def.body.size;
        let (hx, hz) = (w * 0.5, l * 0.5);
        let zc = -self.c.a + self.c.wb * 0.5; // body centre relative to the centre of gravity
        let floor = -self.c.cg_h; // the ground under the car, in body height
        for &(px, pz, r, top) in posts {
            let inv = self.quat.inverse();
            let local = inv * (Vec3::new(px, self.pos.y, pz) - self.pos);
            let (x, z) = (local.x, local.z - zc);
            if x.abs() > hx + r || z.abs() > hz + r { continue; }
            // how far the obstacle reaches up the side of the car (body axes, 0 = centre of gravity)
            let reach = (top - self.pos.y).min(1e3);
            // too low to touch the body: the tyres ride over it
            if reach < floor + 0.18 { continue; }
            let (qx, qz) = (x.clamp(-hx, hx), z.clamp(-hz, hz));
            let (dx, dz) = (x - qx, z - qz);
            let d = (dx * dx + dz * dz).sqrt();
            // outward normal (car -> post) and penetration, in body axes
            let (n, depth, cx, cz) = if d > 1e-4 {
                if d >= r { continue; }
                (Vec3::new(dx / d, 0.0, dz / d), r - d, qx, qz)
            } else {
                let (ex, ez) = (hx - x.abs(), hz - z.abs());
                if ex < ez { (Vec3::X * x.signum(), ex + r, hx * x.signum(), z) } else { (Vec3::Z * z.signum(), ez + r, x, hz * z.signum()) }
            };
            let mut nw = self.quat * n;
            nw.y = 0.0;
            let nw_flat = nw.normalize_or_zero();
            // a low rock is struck low down and its rounded face shoves the car up as well as back
            // a thin post (guardrail, bridge railing) is a wall however high the car sits: only a fat
            // boulder can be low enough to ride up and over
            let low = reach < 0.0 && r > 0.21;
            let (nw, hit_y) = if low {
                let ramp = (1.25 - (reach - floor) / 0.8).clamp(0.45, 1.1);
                ((nw_flat - Vec3::Y * ramp).normalize(), (reach - 0.08).max(floor + 0.1))
            } else {
                (nw_flat, 0.0)
            };
            let arm_b = Vec3::new(cx, hit_y, cz + zc);
            let arm = self.quat * arm_b;
            self.pos -= nw_flat * depth;
            let v = self.vel + (self.quat * self.ang).cross(arm);
            let vn = v.dot(nw);
            if vn <= 0.0 { continue; }
            let inv_mass = |dir: Vec3| {
                let t = inv * arm.cross(dir);
                1.0 / self.c.mass + t.dot(self.c.inv_inertia * t)
            };
            let jn = if low { 1.3 } else { 1.22 } * vn / inv_mass(nw);
            // scraping along the trunk
            let vt = v - nw * vn;
            let td = vt.normalize_or_zero();
            let jt = (vt.length() / inv_mass(td).max(1e-6)).min(0.35 * jn);
            let j = -nw * jn - td * jt;
            self.vel += j / self.c.mass;
            self.ang += self.c.inv_inertia * (inv * arm.cross(j));
            if low {
                // a rock can throw the car over, never spin it like a top
                self.ang = self.ang.clamp_length_max(7.0);
                self.vel.y = self.vel.y.min(6.0);
            }
            self.impact += vn;
            if vn > self.hit.0 {
                self.hit = (vn, arm_b);
                // thin and with a top: a guardrail; low: a boulder; thin and endless: a bridge railing
                self.hit_with = if low {
                    crate::common::hit::ROCK
                } else if r < 0.21 && (top.is_finite() || r < 0.15) {
                    crate::common::hit::RAIL
                } else if top.is_finite() {
                    crate::common::hit::ROCK
                } else {
                    crate::common::hit::POST
                };
            }
        }
    }

    /// Bump into another car: a box `half` = (half width, half length) wide round `pos`, turned
    /// like `rot`, moving at `vel`, weighing `mass`. Only this car is pushed; in multiplayer the
    /// other player's game works out the same crash from its side and pushes theirs.
    ///
    /// The other car is only known from the network, a little late, so it does not react to our
    /// push straight away. So the bounce is worked out once, by whichever game sees the cars touch
    /// first: it returns the other car's change of velocity, for its game to apply. With `bounce`
    /// false the cars are only kept apart (for a moment after a crash, either side's).
    pub fn collide_car(&mut self, pos: Vec3, rot: Quat, vel: Vec3, half: (f32, f32), mass: f32, bounce: bool) -> Option<Vec3> {
        let [w, h, l] = self.def.body.size;
        let zc = -self.c.a + self.c.wb * 0.5;
        let centre = self.pos + self.quat * Vec3::new(0.0, 0.0, zc);
        // one sitting on top of the other (a jump) passes over
        if (pos.y - centre.y).abs() > h.max(1.0) * 1.1 {
            return None;
        }
        let flat = |q: Quat| {
            let mut f = q * Vec3::Z;
            f.y = 0.0;
            let f = f.normalize_or(Vec3::Z);
            (Vec3::new(f.z, 0.0, -f.x), f)
        };
        let (ax, az) = flat(self.quat);
        let (bx, bz) = flat(rot);
        let (ha, hb) = ((w * 0.5, l * 0.5), half);
        let mut d = pos - centre;
        d.y = 0.0;
        if d.length() > (ha.0 + ha.1 + hb.0 + hb.1) {
            return None;
        }
        // separating axes of two boxes on the ground: the smallest overlap is the way out
        let reach = |axis: Vec3, x: Vec3, z: Vec3, e: (f32, f32)| e.0 * x.dot(axis).abs() + e.1 * z.dot(axis).abs();
        let mut best = (f32::MAX, Vec3::ZERO);
        for axis in [ax, az, bx, bz] {
            let gap = reach(axis, ax, az, ha) + reach(axis, bx, bz, hb) - d.dot(axis).abs();
            if gap <= 0.0 {
                return None;
            }
            if gap < best.0 {
                best = (gap, if d.dot(axis) < 0.0 { -axis } else { axis });
            }
        }
        let (depth, n) = best;
        // where they touch: the corners of each that sit inside the other
        let inside = |p: Vec3, c: Vec3, x: Vec3, z: Vec3, e: (f32, f32)| {
            let r = p - c;
            r.dot(x).abs() <= e.0 + 0.02 && r.dot(z).abs() <= e.1 + 0.02
        };
        let corners = |c: Vec3, x: Vec3, z: Vec3, e: (f32, f32)| [c + x * e.0 + z * e.1, c + x * e.0 - z * e.1, c - x * e.0 + z * e.1, c - x * e.0 - z * e.1];
        let mut sum = Vec3::ZERO;
        let mut k = 0.0;
        let pos_flat = Vec3::new(pos.x, centre.y, pos.z);
        for p in corners(pos_flat, bx, bz, hb) {
            if inside(p, centre, ax, az, ha) {
                sum += p;
                k += 1.0;
            }
        }
        for p in corners(centre, ax, az, ha) {
            if inside(p, pos_flat, bx, bz, hb) {
                sum += p;
                k += 1.0;
            }
        }
        let contact = if k > 0.0 { sum / k } else { centre + d * 0.5 };
        // each game moves its own car half the way out
        self.pos -= n * depth * 0.5;
        let arm = contact - self.pos;
        let inv = self.quat.inverse();
        let v = self.vel + (self.quat * self.ang).cross(arm);
        let vn = (v - vel).dot(n);
        if vn <= 0.0 {
            return None;
        }
        if !bounce {
            // the other car has not moved off yet in what we have heard: just stay out of it
            return None;
        }
        let inv_mass = |dir: Vec3| {
            let t = inv * arm.cross(dir);
            1.0 / self.c.mass + t.dot(self.c.inv_inertia * t)
        };
        // a fairly dead bump, like two cars' crumple zones
        let jn = 1.3 * vn / (inv_mass(n) + 1.0 / mass.max(100.0));
        let vt = {
            let r = v - vel;
            r - n * r.dot(n)
        };
        let td = vt.normalize_or_zero();
        let jt = (vt.length() / inv_mass(td).max(1e-6)).min(0.3 * jn);
        let j = -n * jn - td * jt;
        self.vel += j / self.c.mass;
        self.ang += self.c.inv_inertia * (inv * arm.cross(j));
        self.ang = self.ang.clamp_length_max(6.0);
        self.impact += vn;
        if vn > self.hit.0 {
            self.hit = (vn, inv * arm);
            self.hit_with = crate::common::hit::CAR;
        }
        // the push the other car gets, equal and opposite, to send to its game
        Some(-j / mass.max(100.0))
    }

    /// A shove from outside: another player's game worked out a crash and sent our share.
    pub fn nudge(&mut self, dv: Vec3) {
        self.wake();
        let dv = dv.clamp_length_max(30.0);
        self.vel += dv;
        let speed = dv.length();
        self.impact += speed;
        if speed > self.hit.0 {
            // struck on the side the push came from
            let from = self.quat.inverse() * -dv.normalize_or_zero();
            let [w, _, l] = self.def.body.size;
            self.hit = (speed, Vec3::new(from.x * w * 0.5, 0.0, from.z * l * 0.5 - self.c.a + self.c.wb * 0.5));
            self.hit_with = crate::common::hit::CAR;
        }
    }

    /// A push from outside at a point on the car (world space, N s): water lifting it, a wave.
    pub fn push_at(&mut self, impulse: Vec3, at: Vec3) {
        self.wake();
        let arm = at - self.pos;
        self.vel += impulse / self.c.mass;
        self.ang += self.c.inv_inertia * (self.quat.inverse() * arm.cross(impulse));
    }

    /// Add to the spin about the body's own axes (rad/s).
    pub fn add_ang(&mut self, d: Vec3) {
        self.wake();
        self.ang += d;
    }

    /// Damp the spin about the body's own axes (x pitch, y yaw, z roll) by `k` per second each:
    /// water holding a hull steady.
    pub fn damp_ang(&mut self, k: Vec3, dt: f32) {
        self.ang *= Vec3::new((-k.x * dt).exp(), (-k.y * dt).exp(), (-k.z * dt).exp());
    }

    /// Velocity of a point on the car (world space).
    pub fn point_vel(&self, at: Vec3) -> Vec3 {
        self.vel + (self.quat * self.ang).cross(at - self.pos)
    }

    pub fn mass(&self) -> f32 { self.c.mass }

    /// Reset and place the car at `pos` with orientation `rot` (e.g. on a stage start line).
    pub fn place(&mut self, pos: Vec3, rot: Quat) {
        self.reset(pos);
        self.quat = rot;
        self.write_state();
    }

    /// Throw the car: it keeps where it is and how it is turned, and moves off at `vel`.
    pub fn launch(&mut self, vel: Vec3) {
        self.wake();
        self.vel = vel;
        self.write_state();
    }

    pub fn reset(&mut self, pos: Vec3) {
        self.wake();
        self.pos = pos;
        self.quat = Quat::IDENTITY;
        self.vel = Vec3::ZERO;
        self.ang = Vec3::ZERO;
        self.steer_n = 0.0;
        self.counter = 0.0;
        self.brake_line = 0.0;
        for i in 0..4 {
            let w = &mut self.wheels[i];
            w.omega = 0.0;
            w.comp = self.static_comp[i];
            w.comp_v = 0.0;
            w.steer = 0.0;
            w.load = 0.0;
            w.on_ground = true;
            w.slip_v = 0.0;
            w.slip_ratio = 0.0;
            w.slip_angle = 0.0;
        }
        self.omega_e = self.def.engine.idle_rpm * RAD_PER_RPM;
        self.limiter_cut = 0.0;
        self.gear = 1;
        self.pending = 1;
        self.shift_timer = 0.0;
        self.since_shift = 10.0;
        self.rev_timer = 0.0;
        self.thr_eff = 0.0;
        self.thr_cmd = 0.0;
        self.write_state();
    }

    /// Total ratio of a gear, engine to wheel (negative in reverse).
    fn ratio(&self, gear: i32) -> f32 {
        let d = &self.def.drivetrain;
        if gear > 0 {
            d.gear_ratios.get((gear as usize).min(d.gear_ratios.len()) - 1).copied().unwrap_or(1.0) * d.final_drive
        } else if gear < 0 {
            -d.reverse_ratio * d.final_drive
        } else {
            0.0
        }
    }

    fn start_shift(&mut self, to: i32) {
        if to == self.gear { return; }
        self.pending = to;
        self.shift_timer = self.def.drivetrain.shift_time.max(0.02);
        self.shifts += 1;
        self.since_shift = 0.0;
    }

    fn gearbox(&mut self, h: f32, input: &Input, vf: f32) {
        let ng = self.def.drivetrain.gear_ratios.len() as i32;
        self.since_shift += h;
        if self.shift_timer > 0.0 {
            self.shift_timer -= h;
            if self.shift_timer < 0.5 * self.def.drivetrain.shift_time { self.gear = self.pending; }
            return;
        }
        if !self.def.drivetrain.automatic {
            if input.shift_up {
                self.start_shift((self.gear + 1).min(ng));
            } else if input.shift_down && (self.gear > 0 || vf.abs() < 2.0) {
                self.start_shift((self.gear - 1).max(-1));
            }
            return;
        }
        if self.gear == -1 {
            if input.throttle > 0.05 && vf > -1.2 { self.start_shift(1); }
            return;
        }
        if self.gear == 0 {
            self.start_shift(1);
            return;
        }
        // only once stopped: braking to a halt should not drop it straight into reverse
        if input.brake > 0.05 && input.throttle < 0.05 && vf < 0.4 {
            self.rev_timer += h;
            if self.rev_timer > 0.5 {
                self.rev_timer = 0.0;
                self.start_shift(-1);
            }
            return;
        }
        self.rev_timer = 0.0;
        if self.since_shift < 0.6 { return; }
        // the box goes by road speed, so wheelspin does not send it up the gears
        let redline = self.def.engine.redline_rpm;
        let r = self.ratio(self.gear);
        let rpm = vf.abs() / self.c.radius * r * RPM_PER_RAD;
        let thr = input.throttle;
        let up = redline * (0.45 + 0.47 * thr.powf(1.5));
        let down = redline * (0.22 + 0.22 * thr.max(input.brake));
        if self.gear < ng && rpm > up && input.brake < 0.5 {
            self.start_shift(self.gear + 1);
        } else if self.gear > 1 && rpm < down && rpm * self.ratio(self.gear - 1) / r < redline * 0.9 {
            self.start_shift(self.gear - 1);
        }
    }

    /// The torque converter (or clutch) between the engine and the gearbox input, which turns at
    /// `wt` rad/s. Returns (load on the engine, torque into the box, how that torque changes per
    /// rad/s of input speed).
    fn coupling(&self, wt: f32) -> (f32, f32, f32) {
        let we = self.omega_e.max(1.0);
        let peak = self.def.engine.torque_curve.iter().fold(0.0f32, |m, p| m.max(p[1]));
        // sized to stall at about 2200 rpm on full torque
        let k = peak / (2200.0 * RAD_PER_RPM).powi(2);
        let sr = (wt / we).max(0.0);
        // above this the converter locks up progressively
        let lock = 9.0 * smoothstep(0.80, 0.92, sr) * smoothstep(1100.0, 1500.0, we * RPM_PER_RAD);
        let slip = we - wt;
        let fluid = k * we * we * (1.0 - sr * sr).max(-1.0);
        let pump = fluid + lock * slip;
        let mult = 1.0 + 0.9 * (1.0 - sr / 0.85).max(0.0);
        let turbine = fluid * mult + lock * slip;
        let slope = -(lock + 2.0 * k * wt.max(0.0) * mult + 0.9 / 0.85 * k * we * if sr < 0.85 { 1.0 } else { 0.0 });
        (pump, turbine, slope)
    }

    fn substep(&mut self, h: f32, input: &Input, ground: &dyn Ground) {
        let c = self.c;
        let rot = Mat3::from_quat(self.quat);
        let omega_w = rot * self.ang;
        let (up, fwd, right) = (rot.y_axis, -rot.z_axis, rot.x_axis);
        let vf = self.vel.dot(fwd);
        let speed = self.vel.length();
        let assists = self.def.assists.clone();

        // ---------------------------------------------------------------- steering
        let s = &self.def.steering;
        let (max_lock, ackermann) = (s.max_angle_deg.to_radians(), s.ackermann);
        let max_now = max_lock * (1.0 - s.speed_reduction * (speed * 3.6 / s.reduction_speed_kmh.max(1.0)).clamp(0.0, 1.0));
        let dmax = s.rate * 0.7 * h;
        self.steer_n += (input.steer - self.steer_n).clamp(-dmax, dmax);
        // no more lock than the front tyres can use at this speed
        let grip_av = 0.25 * self.wheels.iter().map(|w| if w.on_ground { w.grip } else { 1.0 }).sum::<f32>();
        let usable = if vf > 3.0 { (c.wb * grip_av.max(0.2) * self.def.tires.lat_d * G / (vf * vf)).atan() + 0.07 + assists.steer_margin } else { max_lock };
        let asked_lock = self.steer_n * max_now;
        let held = asked_lock.clamp(-usable, usable);
        let driver = asked_lock + (held - asked_lock) * assists.steer_limit.clamp(0.0, 1.0);
        // a little help into a slide
        let beta = if vf > 3.0 { (self.vel.dot(right) / vf).atan() } else { 0.0 };
        let dead = assists.counter_deadzone_deg.to_radians() + 0.05;
        let want = (assists.counter_steer * beta.signum() * (beta.abs() - dead).max(0.0)).clamp(-0.45, 0.45);
        self.counter += (want - self.counter) * (h / (0.08 + h));
        let steer = (driver + self.counter).clamp(-max_lock, max_lock);
        let td = steer.tan();
        for i in 0..4 {
            let side = if i == 0 { 0.5 } else { -0.5 };
            let inner = (c.wb * td / (c.wb + side * self.def.body.track_front * td)).atan();
            self.wheels[i].steer = if i < 2 { steer + (inner - steer) * ackermann } else { 0.0 };
        }

        // ---------------------------------------------------------------- gearbox and pedals
        self.gearbox(h, input, vf);
        let reversing = self.def.drivetrain.automatic && self.gear == -1;
        let (thr, brake) = if reversing {
            (input.brake, if vf < -0.5 { input.throttle } else { 0.0 })
        } else {
            (input.throttle, input.brake)
        };
        self.thr_cmd = thr;
        self.brake_out = brake;
        self.hand_out = input.handbrake;
        // a progressive pedal whose line pressure builds over a few hundredths
        let want = brake.powf(1.6);
        self.brake_line += (want - self.brake_line) * (h / (0.05 + h));

        // ---------------------------------------------------------------- struts
        let down = -up;
        let rest_len = self.def.suspension.rest_length;
        let travel = self.def.suspension.travel;
        let mut over = [0.0f32; 4];
        for i in 0..4 {
            let w = &mut self.wheels[i];
            let mount = self.pos + rot * w.mount;
            let mut p = mount;
            let mut n = ground.normal(p.x, p.z);
            let mut t = rest_len;
            for _ in 0..3 {
                let an = down.dot(n);
                if an > -0.2 { break; }
                let gp = Vec3::new(p.x, ground.height(p.x, p.z), p.z);
                t = ((gp - mount).dot(n) + c.radius) / an;
                p = mount + down * t;
                n = ground.normal(p.x, p.z);
            }
            let an = down.dot(n);
            let x = if an > -0.2 { -1.0 } else { rest_len - t };
            w.on_ground = x > 0.0;
            over[i] = x;
            let vm = self.vel + omega_w.cross(mount - self.pos);
            w.comp_v = if w.on_ground { n.dot(vm) / an } else { 0.0 };
            w.comp = x.clamp(0.0, travel);
            w.hub = mount + down * (rest_len - w.comp);
            if w.on_ground {
                w.n = n;
                w.cp = mount + down * t - n * c.radius;
                w.grip = ground.grip(w.cp.x, w.cp.z).max(0.0);
                w.soft = ground.drag(w.cp.x, w.cp.z);
                w.surface = ground.surface(w.cp.x, w.cp.z);
            }
        }
        let s = &self.def.suspension;
        let roll_f = (self.wheels[0].comp - self.wheels[1].comp) * s.anti_roll_front / self.def.body.track_front.powi(2);
        let roll_r = (self.wheels[2].comp - self.wheels[3].comp) * s.anti_roll_rear / self.def.body.track_rear.powi(2);
        let arb = [roll_f, -roll_f, roll_r, -roll_r];
        let mut f_tot = Vec3::new(0.0, -c.mass * G, 0.0);
        let mut tq_tot = Vec3::ZERO;
        for i in 0..4 {
            let w = &mut self.wheels[i];
            w.load = 0.0;
            if !w.on_ground { continue; }
            let mut fz = w.k * w.comp + if w.comp_v > 0.0 { w.c_bump } else { w.c_reb } * w.comp_v + arb[i];
            // bump stop: builds over the last 6 cm, then very stiff
            let pen = over[i] - (travel - 0.06);
            if pen > 0.0 {
                fz += w.k * 3.0 * pen * pen / 0.06 + if w.comp_v > 0.0 { 5000.0 * w.comp_v * (pen / 0.06).min(1.0) } else { 0.0 };
                fz += 400_000.0 * (over[i] - travel).max(0.0);
            }
            w.load = fz.max(0.0);
        }

        // ---------------------------------------------------------------- engine
        let e = &self.def.engine;
        let rpm = self.omega_e * RPM_PER_RAD;
        if self.limiter_cut > 0.0 { self.limiter_cut -= h; }
        if rpm >= e.limiter_rpm && self.limiter_cut <= 0.0 { self.limiter_cut = 0.05; }
        let shifting = self.shift_timer > 0.0;
        let idle_thr = ((e.idle_rpm - rpm) * 0.002 + 0.18).clamp(0.0, 0.6);
        let mut thr_eff = thr.powf(0.85).max(idle_thr);
        if self.limiter_cut > 0.0 { thr_eff = 0.0; } else if shifting { thr_eff *= 0.3; }
        self.thr_eff = thr_eff;
        let friction = e.friction_torque + e.friction_per_krpm * ((rpm - e.idle_rpm).max(0.0) * 0.001);
        let t_engine = (interp_curve(&e.torque_curve, rpm) + friction) * thr_eff - friction;

        // ---------------------------------------------------------------- driveline
        let ratio = self.ratio(self.gear);
        let w_in: f32 = (0..4).map(|i| c.shares[i] * self.wheels[i].omega).sum::<f32>() * ratio;
        let (pump, turbine, slope) = if ratio == 0.0 { (0.0, 0.0, 0.0) } else { self.coupling(w_in) };
        // handbrake on and no throttle: the van is in park, so the converter does not drag it along
        let parked_in_gear = input.handbrake > 0.5 && thr < 0.02;
        let engage = if parked_in_gear { 0.0 } else if shifting { 0.3 } else { 1.0 };
        self.omega_e += h * (t_engine - pump * engage) / e.inertia;
        self.omega_e = self.omega_e.clamp(e.idle_rpm * 0.7 * RAD_PER_RPM, e.limiter_rpm * 1.05 * RAD_PER_RPM);
        let eff = self.def.drivetrain.efficiency;
        let cap = self.def.drivetrain.clutch_max_torque;
        let box_torque = (turbine * engage).clamp(-cap, cap);

        // ---------------------------------------------------------------- tyres and wheels
        let tires = self.def.tires.clone();
        let d = &self.def.drivetrain;
        let (preload, lock_ratio) = (d.diff_preload, d.diff_lock_ratio);
        let mut abs_sum = 0.0;
        for i in 0..4 {
            let other = self.wheels[i ^ 1].omega;
            let w = &mut self.wheels[i];
            let share = c.shares[i];
            let mut drive = share * ratio * eff * box_torque;
            // how the drive torque falls as this wheel speeds up, solved with it
            let damping = -slope * engage * ratio * ratio * eff * share * share;
            let grip_force = if w.on_ground { w.grip * w.load * (1.0 - tires.load_sensitivity * (w.load - tires.nominal_load) * 0.001).clamp(0.35, 1.5) } else { 0.0 };
            // traction control: part throttle is held to what the tyre can use, a floored pedal may spin it
            if share > 0.0 && w.on_ground {
                let limit = grip_force * tires.long_d * c.radius * (1.0 + 0.15 * thr.powi(4));
                let trimmed = drive.clamp(-limit, limit);
                drive += (trimmed - drive) * assists.traction_control;
            }
            if share > 0.0 {
                let lim = preload + lock_ratio * drive.abs();
                drive -= (60.0 * (w.omega - other)).clamp(-lim, lim);
            }
            let inertia = tires.wheel_inertia + h * damping;

            let mut tb = self.brake_line * if w.front { self.def.brakes.max_torque_front } else { self.def.brakes.max_torque_rear };
            // ABS: the pedal never asks for more than the tyre can give, so it keeps rolling and steering
            if assists.abs && speed > 3.0 && w.on_ground {
                // leave the front tyres what the steering is asking of them
                let cornering = if w.front {
                    let (ss, cs) = w.steer.sin_cos();
                    let h_dir = rot * Vec3::new(ss, 0.0, -cs);
                    let side = (h_dir - w.n * h_dir.dot(w.n)).normalize_or(fwd).cross(w.n);
                    let vc = self.vel + omega_w.cross(w.cp - self.pos);
                    let demand = tires.lat_b * tires.lat_c * (vc.dot(side) / vc.length().max(SLIP_FLOOR)).abs() / tires.lat_d;
                    demand.min(0.75)
                } else {
                    0.0
                };
                let can = grip_force * tires.long_d * c.radius * 0.97 * (1.0 - cornering * cornering).sqrt();
                if tb > can {
                    abs_sum += 0.25;
                    tb = can;
                }
            }
            if !w.front { tb += input.handbrake * self.def.brakes.handbrake_torque; }

            if !w.on_ground {
                let free = w.omega + h * drive / inertia;
                w.omega = free.signum() * (free.abs() - tb * h / inertia).max(0.0);
                w.spin += w.omega * h;
                w.slip_v = 0.0;
                w.slip_ratio = 0.0;
                w.slip_angle = 0.0;
                continue;
            }
            let (ss, cs) = w.steer.sin_cos();
            let heading = rot * Vec3::new(ss, 0.0, -cs);
            let along = (heading - w.n * heading.dot(w.n)).normalize_or(fwd);
            let side = along.cross(w.n);
            let vc = self.vel + omega_w.cross(w.cp - self.pos);
            let (vx, vy) = (vc.dot(along), vc.dot(side));
            let denom = vx.abs().max(SLIP_FLOOR);
            // the share of the van's mass this tyre has to move
            let m = (w.load / G).max(50.0);
            // force per m/s of slip
            let kx = tires.long_b * tires.long_c * grip_force / denom;
            let ky = tires.lat_b * tires.lat_c * grip_force / denom;
            let rr = (tires.rolling_resistance + w.soft) * w.load * c.radius * (w.omega * c.radius / 0.5).tanh();
            let torque = drive - rr;
            let slip = w.omega * c.radius - vx + h * c.radius * torque / inertia;
            let mut fx = kx * slip / (1.0 + h * kx * (c.radius * c.radius / inertia + 1.0 / m));
            let mut fy = -ky * vy / (1.0 + h * ky / m);
            let (mx, my) = (grip_force * tires.long_d, grip_force * tires.lat_d);
            // the friction circle: a tyre asked for more than it has slides, and grips a little less
            let circle = |fx: &mut f32, fy: &mut f32| {
                let used = ((*fx / mx.max(1.0)).powi(2) + (*fy / my.max(1.0)).powi(2)).sqrt();
                if used > 1.0 {
                    let keep = (1.0 - (1.0 - SLIDE_GRIP) * smoothstep(1.0, 3.0, used)) / used;
                    *fx *= keep;
                    *fy *= keep;
                }
            };
            circle(&mut fx, &mut fy);
            // the wheel turns against only the force the ground can actually give it
            let mut omega = w.omega + h * (torque - c.radius * fx) / inertia;
            if tb > 0.0 {
                let dw = tb * h / inertia;
                if omega.abs() <= dw {
                    // held still by the brake
                    omega = 0.0;
                    fx = kx * -vx / (1.0 + h * kx / m);
                    fy = -ky * vy / (1.0 + h * ky / m);
                    circle(&mut fx, &mut fy);
                } else {
                    omega -= dw * omega.signum();
                }
            }
            w.omega = omega;
            w.spin += omega * h;
            w.slip_v = (omega * c.radius - vx).hypot(vy);
            w.slip_ratio = ((omega * c.radius - vx) / denom).clamp(-1.0, 1.0);
            w.slip_angle = (vy / denom).atan();
            let mut f = w.n * w.load + along * fx + side * fy;
            // a tyre in mud ploughs through it: drag that grows with speed, at the wheel
            if w.surface == crate::world::SURF_MUD {
                let v = self.vel - w.n * self.vel.dot(w.n);
                f -= v * (w.load * MUD_PLOUGH) * (MUD_PLOUGH_MAX / (MUD_PLOUGH * v.length()).max(MUD_PLOUGH_MAX)).min(1.0);
            }
            f_tot += f;
            tq_tot += (w.cp - self.pos).cross(f);
        }
        self.abs_act += ((abs_sum * 1.5f32).min(1.0) - self.abs_act) * (h / (0.06 + h));

        // ---------------------------------------------------------------- body shell on the ground
        // Rolled onto its roof or side, the shell rests and slides on the ground instead of falling
        // through it (and then being flung out when a strut finds the surface again).
        let mut scrape = 0.0;
        let k_sh = c.mass * G * 25.0;
        let c_sh = 2.0 * 0.8 * (k_sh * c.mass / 6.0).sqrt() / 2.0;
        for (k, p_b) in self.shell.into_iter().enumerate() {
            let p = self.pos + rot * p_b;
            let gy = ground.body_height(p.x, p.z);
            if p.y >= gy + 0.05 { continue; }
            let n = ground.normal(p.x, p.z);
            let depth = (gy - p.y) * n.y;
            if depth <= 0.0 { continue; }
            let r = p - self.pos;
            let vp = self.vel + omega_w.cross(r);
            let vn = vp.dot(n);
            let fn_ = (k_sh * depth.min(0.25) - c_sh * vn).max(0.0);
            if fn_ <= 0.0 { continue; }
            let vt = vp - n * vn;
            let st = vt.length();
            // metal and glass on dirt: it slides, but it drags hard
            let ft = if st > 1e-4 { -vt / st * (0.55 * fn_ * (st / 0.4).tanh()) } else { Vec3::ZERO };
            let f = n * fn_ + ft;
            f_tot += f;
            tq_tot += r.cross(f);
            scrape += fn_ * st;
            // the floor pan has a skid plate: grounding out on a rough road scrapes and thumps but
            // does no damage
            // nor does a bumper corner clipping a bump, unless it is driven in hard
            if k >= SKID_PLATE || (k < 4 && -vn < BUMPER_KNOCK) { continue; }
            if -vn > 1.5 && -vn > self.hit.0 {
                self.hit = (-vn, p_b);
                self.hit_with = crate::common::hit::GROUND;
            }
            if -vn > 1.5 { self.impact = self.impact.max(-vn); }
        }
        self.scrape = self.scrape.max(scrape);

        // ---------------------------------------------------------------- air
        f_tot += -self.vel * (0.5 * self.def.aero.air_density * self.def.aero.drag_cd * self.def.aero.frontal_area * speed);
        let lift = up * (0.25 * self.def.aero.air_density * self.def.aero.lift_cl * self.def.aero.frontal_area * self.vel.length_squared());
        let front = rot * Vec3::new(0.0, 0.0, -c.a);
        let rear = rot * Vec3::new(0.0, 0.0, c.wb - c.a);
        f_tot += lift * 2.0;
        tq_tot += front.cross(lift) + rear.cross(lift);

        // ---------------------------------------------------------------- yaw damper
        // only when it turns faster than the wheel asks for; the handbrake switches it off
        let grounded = self.wheels.iter().filter(|w| w.on_ground).count();
        if grounded >= 3 && vf > 4.0 && input.handbrake < 0.1 {
            let most = grip_av.max(0.2) * self.def.tires.lat_d * G / vf;
            let asked = (-vf * steer.tan() / c.wb).clamp(-most, most);
            let yaw = omega_w.dot(up);
            let excess = if yaw > asked.max(0.0) { yaw - asked.max(0.0) } else if yaw < asked.min(0.0) { yaw - asked.min(0.0) } else { 0.0 };
            tq_tot -= up * (excess * c.inertia.y * 6.0 * assists.stability.clamp(0.0, 1.0));
        }

        // ---------------------------------------------------------------- integrate body
        self.vel += f_tot * (h / c.mass);
        let tq_b = rot.transpose() * tq_tot;
        let gyro = self.ang.cross(self.ang * c.inertia);
        self.ang += (tq_b - gyro) * c.inv_inertia * h;
        self.air_control(h, input);
        self.pos += self.vel * h;
        self.quat = (self.quat * Quat::from_scaled_axis(self.ang * h)).normalize();
    }

    /// Mid-air adjusting: after a moment with all four wheels off the ground, a fresh press of
    /// throttle or brake tips the nose down or up, steering turns the car, and steering with the
    /// handbrake held rolls it. Arcade help, kept gentle: it nudges the body's spin towards a
    /// modest rate and leaves it be when nothing is pressed.
    fn air_control(&mut self, h: f32, input: &Input) {
        let airborne = self.wheels.iter().all(|w| !w.on_ground);
        let now = [input.throttle, input.brake, input.steer];
        if !airborne {
            self.air_t = 0.0;
            self.air_hold = now;
            return;
        }
        self.air_t += h;
        // a pedal let go of since take-off counts afresh the next time it is pressed
        let hold = &mut self.air_hold;
        hold[0] = hold[0].min(now[0]);
        hold[1] = hold[1].min(now[1]);
        hold[2] = if hold[2] * now[2] > 0.0 { hold[2].signum() * hold[2].abs().min(now[2].abs()) } else { 0.0 };
        let fresh = [(now[0] - hold[0]).max(0.0), (now[1] - hold[1]).max(0.0), now[2] - hold[2]];
        // a hop over a bump is not a jump
        let on = smoothstep(AIR_DELAY, AIR_DELAY + 0.1, self.air_t);
        if on <= 0.0 { return; }
        // body axes: +x pitches the nose up, +y turns left, +z rolls to the left
        let roll = input.handbrake.clamp(0.0, 1.0);
        let pitch = fresh[1] - fresh[0];
        let steer = fresh[2];
        let want = Vec3::new(pitch * AIR_PITCH_RATE, -steer * (1.0 - roll) * AIR_YAW_RATE, -steer * roll * AIR_ROLL_RATE);
        let active = [pitch.abs() > 0.05, steer.abs() * (1.0 - roll) > 0.05, steer.abs() * roll > 0.05];
        let step = AIR_ACCEL * h * on;
        let a = self.ang.to_array();
        let mut out = a;
        for k in 0..3 {
            if active[k] {
                out[k] = a[k] + (want[k] - a[k]).clamp(-step, step);
            }
        }
        self.ang = Vec3::from_array(out);
    }

    fn write_state(&mut self) {
        let s = &mut self.state;
        s.pos = self.pos;
        s.rot = self.quat;
        s.vel = self.vel;
        s.speed_kmh = self.vel.length() * 3.6;
        s.rpm = self.omega_e * RPM_PER_RAD;
        s.gear = self.gear;
        s.throttle = self.thr_cmd;
        s.engine_load = self.thr_eff.clamp(0.0, 1.0);
        s.on_limiter = self.limiter_cut > 0.0;
        s.brake = self.brake_out;
        s.handbrake = self.hand_out;
        s.boost = 0.0;
        s.shift_count = self.shifts;
        s.impact = self.impact;
        s.impact_at = self.hit.1;
        s.impact_with = self.hit_with;
        s.abs = self.abs_act;
        s.scrape = self.scrape;
        for i in 0..4 {
            let w = &self.wheels[i];
            s.wheels[i] = WheelState {
                pos: w.hub,
                steer_angle: w.steer,
                spin_angle: w.spin,
                compression: w.comp,
                load: w.load,
                slip_ratio: w.slip_ratio,
                slip_angle: w.slip_angle,
                on_ground: w.on_ground,
                surface: w.surface,
                slip_speed: w.slip_v,
                susp_vel: w.comp_v,
            };
        }
    }
}
