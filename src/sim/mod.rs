//! Vehicle simulation. OWNER: physics agent. Pure math, no window/GPU/audio dependencies.
//!
//! Model overview
//! * 6-DOF rigid body (f32, body-frame inertia tensor, gyroscopic term, semi-implicit Euler,
//!   exponential-map quaternion update).
//! * 4 massless-hub wheels on raycast struts: spring, bump/rebound damper, bump stop, anti-roll bars.
//!   Tyre forces are applied at the contact patch, so weight transfer emerges from body dynamics.
//! * Tyres: Pacejka MF with generalised-slip combination, load sensitivity, per-surface grip and
//!   relaxation-length lag (implicit). The lag states double as stick-slip anchors at standstill,
//!   plus a low-speed damping term, so the car can stand on a slope without creeping/jitter.
//! * Wheel spin handled implicitly (tyre slope linearised), brakes are exact Coulomb clamps.
//! * Engine with torque curve, throttle map, friction, limiter, idle controller, slipping clutch with
//!   implicit engine/driveline coupling, automatic/manual gearbox, RWD/FWD/AWD, LSD on each driven axle.
//! * Aero drag + downforce (split front/rear).
use crate::car_def::{CarDef, DriveLayout};
use crate::common::*;
use glam::{Mat3, Quat, Vec3};

mod tire;
use tire::TireModel;
#[cfg(test)]
mod tests;

const G: f32 = 9.81;
const RPM_PER_RAD: f32 = 60.0 / std::f32::consts::TAU;
const RAD_PER_RPM: f32 = std::f32::consts::TAU / 60.0;
/// Longest internal step. The tyres, wheels and clutch are solved implicitly, so 4 ms is stable and
/// costs a quarter of the 1 ms the first engine needed.
const MAX_SUBSTEP: f32 = 0.0042;
/// Parked: no input and nearly still for this long and the van goes to sleep until something touches it.
const SLEEP_AFTER: f32 = 0.6;
/// Mid-air control: how long the wheels must be off the ground before it starts (s), the spin
/// rates it steers towards (rad/s), and how quickly it can change the spin (rad/s^2).
/// Shell points from here on are the floor pan.
const SKID_PLATE: usize = 13;
/// How hard a bumper corner (the first four shell points) must hit the ground to count as a crash.
const BUMPER_KNOCK: f32 = 5.0;
const AIR_DELAY: f32 = 0.12;
const AIR_PITCH_RATE: f32 = 1.5;
const AIR_YAW_RATE: f32 = 1.2;
const AIR_ROLL_RATE: f32 = 2.0;
const AIR_ACCEL: f32 = 4.0;
/// Mud ploughing drag per wheel, as a fraction of its load per m/s of speed, and its cap.
const MUD_PLOUGH: f32 = 0.0045;
const MUD_PLOUGH_MAX: f32 = 0.09;

#[inline]
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Scalar constants derived once from the CarDef.
#[derive(Clone, Copy, Default)]
struct Consts {
    mass: f32,
    inertia: Vec3,
    inv_inertia: Vec3,
    #[allow(dead_code)]
    cg_h: f32,
    a: f32, // cg to front axle
    wb: f32,
    track_f: f32,
    // suspension
    rest_len: f32,
    travel: f32,
    arb_f: f32,
    arb_r: f32,
    // tyre
    radius: f32,
    iw: f32,
    crr: f32,
    sigma: f32,
    // engine
    idle: f32,
    redline: f32,
    limiter: f32,
    ie: f32,
    f0: f32,
    f1: f32,
    // drivetrain
    final_drive: f32,
    rev_ratio: f32,
    eff: f32,
    shift_time: f32,
    clutch_max: f32,
    preload: f32,
    lock_ratio: f32,
    shares: [f32; 4],
    automatic: bool,
    // brakes
    brk_f: f32,
    brk_r: f32,
    brk_hand: f32,
    // aero
    cda_half: f32, // 0.5 rho Cd A
    cla_half: f32, // 0.5 rho Cl A (negative = downforce)
    // steering
    max_steer: f32,
    steer_red: f32,
    steer_red_speed: f32,
    ackermann: f32,
    steer_rate: f32,
}

#[derive(Clone, Copy, Default)]
struct Wheel {
    // geometry/constant
    mount: Vec3,
    front: bool,
    k: f32,
    c_bump: f32,
    c_reb: f32,
    // dynamic
    omega: f32,
    spin: f32,
    kappa: f32,   // lagged longitudinal slip
    alpha: f32,   // lagged tan(slip angle)
    comp: f32,    // clamped compression (m)
    steer: f32,
    // outputs
    load: f32,
    hub: Vec3,
    on_ground: bool,
    // scratch
    xu: f32,
    xd: f32,
    cp: Vec3,
    n: Vec3,
    grip: f32,
    soft: f32, // extra rolling resistance of the ground
    surface: u8,
    slip_v: f32,
    fg: Vec3,
    lg: Vec3,
    fx: f32,
    fy: f32,
    kk: f32,
}

pub struct Vehicle {
    def: CarDef,
    c: Consts,
    tire: TireModel,
    torque_curve: Vec<[f32; 2]>,
    gear_ratios: Vec<f32>,
    // rigid body
    pos: Vec3,
    quat: Quat,
    vel: Vec3,
    ang: Vec3, // body frame angular velocity
    wheels: [Wheel; 4],
    static_comp: [f32; 4],
    // steering
    steer_n: f32,
    cs: f32,
    boost: f32,
    shifts: u32,
    impact: f32,
    /// hardest hit this frame: (speed, where on the car)
    hit: (f32, Vec3),
    /// what the hardest hit of this frame was against (`hit::*`)
    hit_with: u8,
    brake_out: f32,
    /// brake line pressure 0..1 (lags the pedal)
    brk_p: f32,
    abs_act: f32,
    /// metal on the ground: sum of normal force x sliding speed (for audio)
    scrape: f32,
    /// points on the body shell that can touch the ground (body axes)
    shell: [Vec3; 16],
    /// how long all four wheels have been off the ground
    air_t: f32,
    /// throttle, brake and steer as they were on take-off: held on through a jump they do
    /// nothing, only a fresh press steers the car in the air
    air_hold: [f32; 3],
    hand_out: f32,
    /// seconds spent still and untouched; asleep once past `SLEEP_AFTER`
    still_t: f32,
    // engine / drivetrain
    omega_e: f32,
    idle_i: f32,
    cut_timer: f32,
    gear: i32,
    pending: i32,
    shift_timer: f32,
    since_shift: f32,
    ramp: f32,
    rev_timer: f32,
    last_tc: f32,
    thr_eff: f32,
    thr_cmd: f32,
    state: VehicleState,
}

fn interp_curve(curve: &[[f32; 2]], x: f32) -> f32 {
    let n = curve.len();
    if n == 0 { return 0.0; }
    if x <= curve[0][0] { return curve[0][1]; }
    for i in 1..n {
        if x <= curve[i][0] {
            let (x0, y0) = (curve[i - 1][0], curve[i - 1][1]);
            let (x1, y1) = (curve[i][0], curve[i][1]);
            let t = (x - x0) / (x1 - x0).max(1e-6);
            return y0 + (y1 - y0) * t;
        }
    }
    curve[n - 1][1]
}

impl Vehicle {
    /// Spawn the car at `pos` (body origin = CG), facing -Z, resting on the ground.
    pub fn new(def: &CarDef, pos: Vec3) -> Self {
        let b = &def.body;
        let s = &def.suspension;
        let t = &def.tires;
        let e = &def.engine;
        let d = &def.drivetrain;
        let inertia = Vec3::from_array(b.inertia);
        let front_bias = d.awd_front_bias.clamp(0.0, 1.0);
        let shares = match d.layout {
            DriveLayout::RWD => [0.0, 0.0, 0.5, 0.5],
            DriveLayout::FWD => [0.5, 0.5, 0.0, 0.0],
            DriveLayout::AWD => [front_bias * 0.5, front_bias * 0.5, (1.0 - front_bias) * 0.5, (1.0 - front_bias) * 0.5],
        };
        let c = Consts {
            mass: b.mass,
            inertia,
            inv_inertia: Vec3::new(1.0 / inertia.x, 1.0 / inertia.y, 1.0 / inertia.z),
            cg_h: b.cg_height,
            a: b.cg_to_front_axle,
            wb: b.wheelbase,
            track_f: b.track_front,
            rest_len: s.rest_length,
            travel: s.travel,
            arb_f: s.anti_roll_front,
            arb_r: s.anti_roll_rear,
            radius: t.radius,
            iw: t.wheel_inertia,
            crr: t.rolling_resistance,
            sigma: t.relaxation_length.max(0.05),
            idle: e.idle_rpm * RAD_PER_RPM,
            redline: e.redline_rpm * RAD_PER_RPM,
            limiter: e.limiter_rpm * RAD_PER_RPM,
            ie: e.inertia,
            f0: e.friction_torque,
            f1: e.friction_per_krpm,
            final_drive: d.final_drive,
            rev_ratio: d.reverse_ratio,
            eff: d.efficiency,
            shift_time: d.shift_time.max(0.02),
            clutch_max: d.clutch_max_torque,
            preload: d.diff_preload,
            lock_ratio: d.diff_lock_ratio,
            shares,
            automatic: d.automatic,
            brk_f: def.brakes.max_torque_front,
            brk_r: def.brakes.max_torque_rear,
            brk_hand: def.brakes.handbrake_torque,
            cda_half: 0.5 * def.aero.air_density * def.aero.drag_cd * def.aero.frontal_area,
            cla_half: 0.5 * def.aero.air_density * def.aero.lift_cl * def.aero.frontal_area,
            max_steer: def.steering.max_angle_deg.to_radians(),
            steer_red: def.steering.speed_reduction,
            steer_red_speed: def.steering.reduction_speed_kmh.max(1.0),
            ackermann: def.steering.ackermann,
            // `rate` is steering-wheel slew; map to normalised steer units per second.
            steer_rate: def.steering.rate * 0.7,
        };

        // Static ride height: mount points chosen so that the body sits level at cg_height.
        let l_rear = b.wheelbase - b.cg_to_front_axle;
        let w_front = b.mass * G * l_rear / b.wheelbase * 0.5;
        let w_rear = b.mass * G * b.cg_to_front_axle / b.wheelbase * 0.5;
        let xs_f = w_front / s.spring_front;
        let xs_r = w_rear / s.spring_rear;
        // a raised ride height lifts the body on its wheels: the hubs sit that much lower
        let my_f = -b.cg_height + t.radius + s.rest_length - xs_f - s.ride_height;
        let my_r = -b.cg_height + t.radius + s.rest_length - xs_r - s.ride_height;
        let zf = -b.cg_to_front_axle;
        let zr = l_rear;
        let mut wheels = [Wheel::default(); 4];
        let tf = b.track_front * 0.5;
        let tr = b.track_rear * 0.5;
        let geo = [
            (Vec3::new(-tf, my_f, zf), true, s.spring_front, s.damper_bump_front, s.damper_rebound_front),
            (Vec3::new(tf, my_f, zf), true, s.spring_front, s.damper_bump_front, s.damper_rebound_front),
            (Vec3::new(-tr, my_r, zr), false, s.spring_rear, s.damper_bump_rear, s.damper_rebound_rear),
            (Vec3::new(tr, my_r, zr), false, s.spring_rear, s.damper_bump_rear, s.damper_rebound_rear),
        ];
        for i in 0..4 {
            wheels[i].mount = geo[i].0;
            wheels[i].front = geo[i].1;
            wheels[i].k = geo[i].2;
            wheels[i].c_bump = geo[i].3;
            wheels[i].c_reb = geo[i].4;
        }
        let static_comp = [xs_f, xs_f, xs_r, xs_r];

        let mut v = Vehicle {
            def: def.clone(),
            c,
            tire: TireModel::new(t),
            torque_curve: e.torque_curve.clone(),
            gear_ratios: d.gear_ratios.clone(),
            pos,
            quat: Quat::IDENTITY,
            vel: Vec3::ZERO,
            ang: Vec3::ZERO,
            wheels,
            static_comp,
            steer_n: 0.0,
            cs: 0.0,
            boost: 0.0,
            shifts: 0,
            impact: 0.0,
            hit: (0.0, Vec3::ZERO),
            hit_with: 0,
            brake_out: 0.0,
            brk_p: 0.0,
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
            omega_e: c.idle,
            idle_i: 0.12,
            cut_timer: 0.0,
            gear: 1,
            pending: 1,
            shift_timer: 0.0,
            since_shift: 10.0,
            ramp: 1.0,
            rev_timer: 0.0,
            last_tc: 0.0,
            thr_eff: 0.0,
            thr_cmd: 0.0,
            state: VehicleState::default(),
        };
        v.reset(pos);
        v
    }

    /// Advance by `dt` seconds (caller uses a fixed small dt, e.g. 1/1000 s; substeps internally if needed).
    pub fn step(&mut self, dt: f32, input: &Input, ground: &dyn Ground) {
        if dt <= 0.0 { return; }
        let n = ((dt / MAX_SUBSTEP).ceil() as usize).max(1);
        let h = dt / n as f32;
        let mut inp = *input;
        inp.throttle = inp.throttle.clamp(0.0, 1.0);
        inp.brake = inp.brake.clamp(0.0, 1.0);
        inp.handbrake = inp.handbrake.clamp(0.0, 1.0);
        if self.asleep() {
            let pushed = inp.throttle > 0.02 || inp.brake > 0.02 || inp.steer.abs() > 0.02 || inp.handbrake > 0.02 || inp.shift_up || inp.shift_down;
            if !pushed && self.vel.length_squared() < 1e-6 {
                // parked: hold still, but follow the ground if it moves (a ramp, a lift)
                self.write_state();
                return;
            }
            self.still_t = 0.0;
        }
        for _ in 0..n {
            self.substep(h, &inp, ground);
            inp.shift_up = false;
            inp.shift_down = false;
        }
        let calm = inp.throttle < 0.02 && inp.brake < 0.02 && inp.steer.abs() < 0.02 && self.vel.length() < 0.12 && self.ang.length() < 0.08
            && self.wheels.iter().all(|w| w.on_ground);
        if calm { self.still_t += dt; } else { self.still_t = 0.0; }
        if self.asleep() {
            // settle exactly: no creep, no jitter
            self.vel = Vec3::ZERO;
            self.ang = Vec3::ZERO;
            for w in self.wheels.iter_mut() { w.omega = 0.0; }
        }
        self.write_state();
    }

    /// Parked and at rest: `step` does nothing until a pedal, the wheel or a push wakes it.
    pub fn asleep(&self) -> bool { self.still_t > SLEEP_AFTER }

    /// Wake it for a push from outside.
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
        self.still_t = 0.0;
        self.pos = pos;
        self.quat = Quat::IDENTITY;
        self.vel = Vec3::ZERO;
        self.ang = Vec3::ZERO;
        self.steer_n = 0.0;
        self.cs = 0.0;
        self.brk_p = 0.0;
        for i in 0..4 {
            let w = &mut self.wheels[i];
            w.omega = 0.0;
            w.kappa = 0.0;
            w.alpha = 0.0;
            w.comp = self.static_comp[i];
            w.steer = 0.0;
            w.load = 0.0;
            w.on_ground = true;
            w.fx = 0.0;
            w.fy = 0.0;
        }
        self.omega_e = self.c.idle;
        self.idle_i = 0.12;
        self.cut_timer = 0.0;
        self.gear = 1;
        self.pending = 1;
        self.shift_timer = 0.0;
        self.since_shift = 10.0;
        self.ramp = 1.0;
        self.rev_timer = 0.0;
        self.last_tc = 0.0;
        self.thr_eff = 0.0;
        self.thr_cmd = 0.0;
        self.write_state();
    }

    fn signed_ratio(&self, gear: i32) -> f32 {
        if gear > 0 {
            let i = (gear as usize - 1).min(self.gear_ratios.len().saturating_sub(1));
            self.gear_ratios.get(i).copied().unwrap_or(1.0) * self.c.final_drive
        } else if gear < 0 {
            -self.c.rev_ratio * self.c.final_drive
        } else {
            0.0
        }
    }

    fn gear_ratio_abs(&self, gear: i32) -> f32 { self.signed_ratio(gear).abs() }

    fn start_shift(&mut self, to: i32) {
        if to == self.gear { return; }
        self.pending = to;
        self.shift_timer = self.c.shift_time;
        self.shifts += 1;
        self.since_shift = 0.0;
        self.ramp = 0.0;
    }

    /// Gearbox state machine. `w_wheel` = signed sum(share_i * omega_i), vf = forward speed.
    fn gearbox(&mut self, h: f32, input: &Input, vf: f32, w_wheel: f32) {
        let ng = self.gear_ratios.len() as i32;
        self.since_shift += h;
        if self.shift_timer > 0.0 {
            self.shift_timer -= h;
            if self.pending != self.gear && self.shift_timer < 0.5 * self.c.shift_time {
                self.gear = self.pending;
            }
            if self.shift_timer <= 0.0 {
                self.gear = self.pending;
            }
            self.ramp = 0.0;
            return;
        }
        self.ramp = (self.ramp + h * 10.0).min(1.0);

        if !self.c.automatic {
            if input.shift_up {
                let to = (self.gear + 1).min(ng);
                // reverse -> neutral -> 1st
                self.start_shift(to);
            } else if input.shift_down {
                let to = if self.gear <= 0 {
                    if self.gear == 0 && vf.abs() < 2.0 { -1 } else { self.gear }
                } else {
                    self.gear - 1
                };
                self.start_shift(to);
            }
            return;
        }

        // Automatic
        let thr = input.throttle;
        if self.gear >= 1 {
            // Brake held at standstill with no throttle -> reverse
            // (near enough stopped: go straight into reverse)
            // (only once stopped: braking to a halt should not drop it straight into reverse)
            if input.brake > 0.05 && thr < 0.05 && vf < 0.4 {
                self.rev_timer += h;
                if self.rev_timer > 0.5 {
                    self.rev_timer = 0.0;
                    self.start_shift(-1);
                    return;
                }
            } else {
                self.rev_timer = 0.0;
            }
            if self.since_shift < 0.35 { return; }
            let r_cur = self.gear_ratio_abs(self.gear);
            let _ = w_wheel;
            let rpm = vf.abs() / self.c.radius * r_cur * RPM_PER_RAD;
            // rally style: hang on to the revs, and drop down the box under braking
            let lazy = self.def.engine.redline_rpm * 0.60;
            let up_rpm = lazy + (self.def.engine.redline_rpm - 400.0 - lazy) * thr.powf(0.8);
            // shift points scale with the engine, so a low-revving diesel still changes up
            let scale = (self.def.engine.redline_rpm / 7200.0).min(1.0);
            let down_rpm = (2000.0 + 1400.0 * thr.max(input.brake)) * scale;
            if self.gear < ng {
                let r_next = self.gear_ratio_abs(self.gear + 1);
                let rpm_after = rpm * r_next / r_cur;
                if rpm > up_rpm && rpm_after > down_rpm + 800.0 * scale && input.brake < 0.5 {
                    self.start_shift(self.gear + 1);
                    return;
                }
            }
            if self.gear > 1 {
                let r_prev = self.gear_ratio_abs(self.gear - 1);
                let rpm_after = rpm * r_prev / r_cur;
                if rpm < down_rpm && rpm_after < self.def.engine.redline_rpm * 0.9 {
                    self.start_shift(self.gear - 1);
                }
            }
        } else if self.gear == -1 {
            if input.throttle > 0.05 && vf > -1.2 {
                self.start_shift(1);
            }
        } else {
            self.start_shift(1);
        }
    }

    fn substep(&mut self, h: f32, input: &Input, ground: &dyn Ground) {
        let c = self.c;
        let rot = Mat3::from_quat(self.quat);
        let omega_w = rot * self.ang;
        let up = rot.y_axis;
        let fwd = -rot.z_axis;
        let vf = self.vel.dot(fwd);
        let speed = self.vel.length();

        // ---------------------------------------------------------------- steering
        let a = &self.def.assists;
        let right = rot.x_axis;
        let vlat = self.vel.dot(right);
        let beta = if vf > 1.5 { (vlat / vf).atan() } else { 0.0 }; // body slip, + = velocity right of heading
        let v_ms = speed.max(0.1);
        let max_ang = c.max_steer * (1.0 - c.steer_red * (speed * 3.6 / c.steer_red_speed).clamp(0.0, 1.0));
        let target = input.steer.clamp(-1.0, 1.0);
        let dmax = c.steer_rate * h;
        self.steer_n += (target - self.steer_n).clamp(-dmax, dmax);
        let mut d_drv = self.steer_n * max_ang;
        if a.steer_limit > 0.0 && vf > 3.0 {
            // keep the front tyres at (just past) their peak slip angle: winding on more lock than that
            // only scrubs the nose wide. The window follows where the front axle is actually heading,
            // so it still lets you steer into a slide.
            let vy_f = (self.vel + omega_w.cross(fwd * c.a)).dot(right);
            let heading = (vy_f / vf).atan();
            let l = self.tire.alpha_peak.atan() + 0.35 * a.steer_margin;
            let lim = d_drv.clamp(heading - l, heading + l);
            d_drv += (lim - d_drv) * a.steer_limit.min(1.0) * smoothstep(3.0, 8.0, vf);
        }
        let _ = v_ms;
        // automatic counter-steer into a slide
        // a car on its tyres' grip peak runs some body slip in a normal corner: only catch a real slide
        let dz = a.counter_deadzone_deg.to_radians() + 0.6 * self.tire.alpha_peak.atan();
        let cs_t = if a.counter_steer > 0.0 { (a.counter_steer * beta.signum() * (beta.abs() - dz).max(0.0)).clamp(-0.5, 0.5) } else { 0.0 };
        self.cs += (cs_t - self.cs) * (1.0 - (-h / 0.05).exp());
        let d = (d_drv + self.cs).clamp(-c.max_steer, c.max_steer);
        let td = d.tan();
        let dl = (c.wb * td / (c.wb + 0.5 * c.track_f * td)).atan();
        let dr = (c.wb * td / (c.wb - 0.5 * c.track_f * td)).atan();
        self.wheels[0].steer = d + (dl - d) * c.ackermann;
        self.wheels[1].steer = d + (dr - d) * c.ackermann;
        self.wheels[2].steer = 0.0;
        self.wheels[3].steer = 0.0;

        // ---------------------------------------------------------------- gearbox / pedals
        let mut w_wheel = 0.0;
        for i in 0..4 { w_wheel += c.shares[i] * self.wheels[i].omega; }
        self.gearbox(h, input, vf, w_wheel);
        let reverse_auto = c.automatic && self.gear == -1;
        let (thr_cmd, brk_cmd) = if reverse_auto {
            (input.brake, if vf < -0.5 { input.throttle } else { 0.0 })
        } else {
            (input.throttle, input.brake)
        };
        self.thr_cmd = thr_cmd;
        self.brake_out = brk_cmd;
        // a real brake pedal is progressive: the first part of the travel just trails the brakes,
        // most of the stopping power is at the bottom; pressure builds over a few hundredths
        let want = brk_cmd.clamp(0.0, 1.0).powf(1.8);
        let tau = if want > self.brk_p { 0.07 } else { 0.04 };
        self.brk_p += (want - self.brk_p) * (1.0 - (-h / tau).exp());
        let brk_cmd = self.brk_p;
        self.hand_out = input.handbrake;

        // ---------------------------------------------------------------- suspension geometry
        let a_dir = -up;
        for i in 0..4 {
            let w = &mut self.wheels[i];
            let mount_w = self.pos + rot * w.mount;
            let vm = self.vel + omega_w.cross(mount_w - self.pos);
            let mut gp = Vec3::new(mount_w.x, ground.height(mount_w.x, mount_w.z), mount_w.z);
            let mut n = ground.normal(mount_w.x, mount_w.z);
            let mut t = c.rest_len;
            let mut ok = true;
            for _ in 0..2 {
                let an = a_dir.dot(n);
                if an > -0.2 { ok = false; break; }
                t = ((gp - mount_w).dot(n) + c.radius) / an;
                let p = mount_w + a_dir * t;
                gp = Vec3::new(p.x, ground.height(p.x, p.z), p.z);
                n = ground.normal(p.x, p.z);
            }
            let an = a_dir.dot(n);
            if !ok || an > -0.2 {
                w.xu = -1.0;
                w.xd = 0.0;
                w.on_ground = false;
                w.comp = 0.0;
                w.hub = mount_w + a_dir * c.rest_len;
                continue;
            }
            w.xu = c.rest_len - t;
            w.xd = n.dot(vm) / an;
            w.n = n;
            w.cp = mount_w + a_dir * t - n * c.radius;
            w.grip = ground.grip(w.cp.x, w.cp.z).max(0.0);
            w.soft = ground.drag(w.cp.x, w.cp.z);
            w.surface = ground.surface(w.cp.x, w.cp.z);
            w.on_ground = w.xu > 0.0;
            w.comp = w.xu.clamp(0.0, c.travel);
            w.hub = mount_w + a_dir * (c.rest_len - w.comp);
        }

        // ---------------------------------------------------------------- suspension forces
        let mut arb = [0.0f32; 4];
        {
            let tf = self.wheels[1].mount.x - self.wheels[0].mount.x;
            let tr = self.wheels[3].mount.x - self.wheels[2].mount.x;
            let df = (self.wheels[0].comp - self.wheels[1].comp) * c.arb_f / (tf * tf);
            let dr = (self.wheels[2].comp - self.wheels[3].comp) * c.arb_r / (tr * tr);
            arb[0] = df;
            arb[1] = -df;
            arb[2] = dr;
            arb[3] = -dr;
        }
        let mut f_tot = Vec3::new(0.0, -c.mass * G, 0.0);
        let mut tq_tot = Vec3::ZERO;

        // ---------------------------------------------------------------- tyres
        let mut rest = [0.0f32; 4];
        let mut fx_s = [0.0f32; 4];
        let r = c.radius;
        for i in 0..4 {
            let w = &mut self.wheels[i];
            w.fx = 0.0;
            w.fy = 0.0;
            w.kk = 0.0;
            w.load = 0.0;
            w.slip_v = 0.0;
            if !w.on_ground {
                w.kappa *= 0.98;
                w.alpha *= 0.98;
                rest[i] = 0.0;
                continue;
            }
            // suspension normal force
            let damp = if w.xd > 0.0 { w.c_bump } else { w.c_reb };
            let mut fz = w.k * w.comp + damp * w.xd + arb[i];
            let pen = w.xu - (c.travel - 0.02);
            if pen > 0.0 {
                fz += 250_000.0 * pen;
                if w.xu > c.travel { fz += 1_200_000.0 * (w.xu - c.travel); }
                if w.xd > 0.0 { fz += 6000.0 * w.xd * (pen / 0.02).min(1.0); }
            }
            let fz = fz.max(0.0);
            w.load = fz;

            // wheel frame
            let (ss, cs) = w.steer.sin_cos();
            let hf = rot * Vec3::new(ss, 0.0, -cs);
            let mut fg = hf - w.n * hf.dot(w.n);
            let l = fg.length();
            fg = if l > 1e-4 { fg / l } else { fwd };
            let lg = fg.cross(w.n);
            w.fg = fg;
            w.lg = lg;
            let vc = self.vel + omega_w.cross(w.cp - self.pos);
            let vx = vc.dot(fg);
            let vy = vc.dot(lg);
            let r_om = w.omega * r;
            w.slip_v = ((r_om - vx).powi(2) + vy * vy).sqrt();

            // relaxation (implicit)
            let sig_x = 0.5 * c.sigma;
            let sig_y = c.sigma;
            let ax = vx.abs() / sig_x;
            let ay = vx.abs() / sig_y;
            w.kappa = ((w.kappa + h * (r_om - vx) / sig_x) / (1.0 + ax * h)).clamp(-1.5, 1.5);
            w.alpha = ((w.alpha + h * vy / sig_y) / (1.0 + ay * h)).clamp(-4.0, 4.0);

            let out = self.tire.eval(w.kappa, w.alpha, fz, w.grip);
            // low-speed damping blend (stand-still stability)
            let vt = (vx * vx + vy * vy).sqrt();
            let wls = 1.0 - smoothstep(1.5, 5.0, vt);
            let cd = 2.5 * fz * wls;
            let mut fx = out.fx + cd * (r_om - vx);
            let mut fy = out.fy - cd * vy;
            let mag = (fx * fx + fy * fy).sqrt();
            if mag > out.fmax && mag > 1e-6 {
                let s = out.fmax / mag;
                fx *= s;
                fy *= s;
            }
            w.fx = fx;
            w.fy = fy;
            w.kk = out.slope_x * h * r / (sig_x * (1.0 + ax * h)) + cd * r;
            let rr = (c.crr + w.soft) * fz * r * (r_om / 0.5).tanh();
            rest[i] = -rr - r * fx;
            fx_s[i] = fx;
        }

        // ---------------------------------------------------------------- engine
        let rpm = self.omega_e * RPM_PER_RAD;
        let ratio = if self.shift_timer > 0.0 && self.pending != self.gear {
            0.0
        } else {
            self.signed_ratio(self.gear)
        };
        let shifting = self.shift_timer > 0.0;
        // limiter
        if self.cut_timer > 0.0 { self.cut_timer -= h; }
        if self.omega_e >= c.limiter && self.cut_timer <= 0.0 { self.cut_timer = 0.05; }
        let cut = self.cut_timer > 0.0;
        // idle controller
        let err = self.def.engine.idle_rpm - rpm;
        self.idle_i = (self.idle_i + h * 0.0025 * err).clamp(0.0, 0.4);
        let idle_thr = (self.idle_i + 0.0008 * err).clamp(0.0, 0.5);
        // Stability control: how badly is the car over-rotating? (0..1). The handbrake switches it off so
        // deliberate rally turns still work.
        let yaw = omega_w.dot(up);
        let beta = if vf > 3.0 { (self.vel.dot(rot.x_axis) / vf).atan() } else { 0.0 };
        let grip_av = 0.25 * self.wheels.iter().map(|w| w.grip).sum::<f32>();
        let yaw_max = grip_av.max(0.2) * 9.81 / speed.max(6.0);
        let mut esc_lvl = 0.0f32;
        if vf > 4.0 && input.handbrake < 0.1 {
            let sliding = if beta * yaw > 0.0 { smoothstep(0.07, 0.25, beta.abs()) } else { 0.0 };
            let spinning = smoothstep(0.05, 0.35, yaw.abs() - yaw_max);
            esc_lvl = self.def.assists.stability.clamp(0.0, 1.0) * sliding.max(spinning);
        }
        // brake the outside front wheel to pull the nose back towards the direction of travel
        let esc_wheel = if yaw < 0.0 { 0 } else { 1 };
        let mut kmax = 0.0f32;
        for i in 0..4 { if c.shares[i] > 0.0 { kmax = kmax.max(self.wheels[i].kappa); } }
        // traction control trims part throttle, but a floored pedal is allowed to light up the tyres
        let floor = thr_cmd * thr_cmd;
        let tc_lo = 0.10 + 0.38 * floor;
        let tcs = 1.0 - self.def.assists.traction_control * (1.0 - 0.5 * floor) * smoothstep(tc_lo, tc_lo + 0.25, kmax);
        let esc = (1.0 - self.def.assists.stability * smoothstep(0.20, 0.50, if input.handbrake > 0.1 { 0.0 } else { beta.abs() })) * (1.0 - 0.9 * esc_lvl);
        let pedal = (thr_cmd * tcs * esc).powf(0.85);
        let mut thr_eff = 1.0 - (1.0 - pedal) * (1.0 - idle_thr);
        if cut || (shifting && ratio == 0.0 && self.gear >= 1 && self.pending > self.gear) { thr_eff = 0.0; }
        self.thr_eff = thr_eff;
        let t_fric = c.f0 + c.f1 * ((rpm - self.def.engine.idle_rpm).max(0.0) * 0.001);
        let t_wot = interp_curve(&self.torque_curve, rpm);
        // turbo: spools with exhaust flow, collapses as soon as the throttle closes
        let turbo = self.def.engine.turbo;
        if turbo > 0.0 {
            let want = smoothstep(1900.0, 3900.0, rpm) * thr_eff;
            let tau = if want > self.boost { self.def.engine.turbo_lag.max(0.05) } else { 0.12 };
            self.boost += (want - self.boost) * (1.0 - (-h / tau).exp());
        }
        let t_wot = t_wot * (1.0 + turbo * self.boost);
        let t_net = (t_wot + t_fric) * thr_eff - t_fric;

        // clutch capacity
        let mut w_in0 = 0.0;
        for i in 0..4 { w_in0 += c.shares[i] * self.wheels[i].omega; }
        let rpm_in = (ratio * w_in0).abs() * RPM_PER_RAD;
        // launch: the harder the pedal, the more the engine revs before the clutch bites, so flooring
        // it from a standstill dumps the clutch at high revs and spins the tyres instead of bogging
        let cen = smoothstep(1000.0 + 1900.0 * thr_cmd, 3400.0 + 900.0 * thr_cmd, rpm);
        let lock_rpm = 1100.0 + 1900.0 * thr_cmd;
        let lock = smoothstep(lock_rpm, lock_rpm + 300.0, rpm_in);
        let eng = 0.028f32.max(cen).max(lock) * smoothstep(500.0, 800.0, rpm);
        let cap = c.clutch_max * eng * self.ramp;

        // ---------------------------------------------------------------- LSD (explicit, bounded)
        let t_axle_f = (c.shares[0] + c.shares[1]) * ratio * c.eff * self.last_tc;
        let t_axle_r = (c.shares[2] + c.shares[3]) * ratio * c.eff * self.last_tc;
        let kd = 500.0f32.min(0.3 * c.iw / h);
        for (l, rr_, ta, sh) in [(0usize, 1usize, t_axle_f, c.shares[0] + c.shares[1]), (2, 3, t_axle_r, c.shares[2] + c.shares[3])] {
            if sh <= 0.0 { continue; }
            let lim = c.preload + c.lock_ratio * ta.abs();
            let tl = (kd * (self.wheels[l].omega - self.wheels[rr_].omega)).clamp(-lim, lim);
            rest[l] -= tl;
            rest[rr_] += tl;
        }

        // ---------------------------------------------------------------- clutch + implicit driveline solve
        let mut ie_w = [0.0f32; 4];
        for i in 0..4 { ie_w[i] = c.iw + h * r * self.wheels[i].kk; }
        let mut tc = 0.0f32;
        if ratio != 0.0 && cap > 0.0 && !shifting {
            let mut sum_a = 0.0;
            let mut b = 0.0;
            for i in 0..4 {
                let s = c.shares[i];
                if s > 0.0 {
                    sum_a += s * rest[i] / ie_w[i];
                    b += s * s / ie_w[i];
                }
            }
            let a_ = ratio * (w_in0 + h * sum_a);
            let bb = ratio * ratio * c.eff * h * b;
            let x = self.omega_e + h * t_net / c.ie - a_;
            let k = 5000.0;
            tc = (k * x / (1.0 + k * (h / c.ie + bb))).clamp(-cap, cap);
        }
        self.last_tc = tc;
        self.omega_e += h * (t_net - tc) / c.ie;
        if shifting && self.pending != 0 {
            // synchroniser / rev-match: engine speed follows the target of the new gear
            let tgt = (self.signed_ratio(self.pending) * w_in0).abs().clamp(c.idle, c.redline);
            self.omega_e += (tgt - self.omega_e) * (1.0 - (-h / 0.04).exp());
        }
        self.omega_e = self.omega_e.max(0.5 * c.idle);

        // ---------------------------------------------------------------- wheels
        let handbrake = input.handbrake;
        let mut body_f = [Vec3::ZERO; 4];
        let mut abs_sum = 0.0;
        for i in 0..4 {
            let w = &mut self.wheels[i];
            let drive = c.shares[i] * ratio * c.eff * tc;
            let dw = h * (rest[i] + drive) / ie_w[i];
            let mut om = w.omega + dw;
            // brake torque (exact Coulomb clamp)
            // ABS holds each tyre near its peak slip, so the fronts still steer while braking hard
            let kp = self.tire.kappa_peak;
            let abs_f = if self.def.assists.abs && speed > 3.0 { ((w.kappa + 1.5 * kp) / (0.45 * kp)).clamp(0.0, 1.0) } else { 1.0 };
            if brk_cmd > 0.2 && w.on_ground { abs_sum += 0.25 * (1.0 - abs_f); }
            let brk_cmd = (if i == esc_wheel { brk_cmd.max(0.7 * esc_lvl) } else if i >= 2 { brk_cmd * (1.0 - 0.85 * esc_lvl) } else { brk_cmd }) * abs_f;
            let tb = if w.front {
                brk_cmd * c.brk_f
            } else {
                brk_cmd * c.brk_r + handbrake * c.brk_hand
            };
            if tb > 0.0 {
                let dec = tb * h / c.iw;
                om = om.signum() * (om.abs() - dec).max(0.0);
            }
            w.omega = om;
            w.spin += om * h;
            if w.on_ground {
                let fx = fx_s[i] + w.kk * dw;
                body_f[i] = w.n * w.load + w.fg * fx + w.lg * w.fy;
            }
        }
        for i in 0..4 {
            let w = &self.wheels[i];
            if w.on_ground {
                let mut f = body_f[i];
                // a tyre in mud ploughs through it: drag that grows with speed, at the wheel, so one
                // side in a bog pulls the car towards it
                if w.surface == crate::world::SURF_MUD {
                    let v = self.vel - w.n * self.vel.dot(w.n);
                    f -= v * (w.load * MUD_PLOUGH) * (MUD_PLOUGH_MAX / (MUD_PLOUGH * v.length()).max(MUD_PLOUGH_MAX)).min(1.0);
                }
                f_tot += f;
                tq_tot += (w.cp - self.pos).cross(f);
            }
        }

        // how busy the ABS is, smoothed (it cycles far faster than a frame)
        let busy = (abs_sum * 4.0f32).min(1.0);
        self.abs_act += (busy - self.abs_act) * (1.0 - (-h / 0.06).exp());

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

        // ---------------------------------------------------------------- aero
        let v2 = self.vel.length_squared();
        f_tot += -self.vel * (c.cda_half * speed);
        let down = up * (c.cla_half * v2 * 0.5);
        let pf = self.pos + rot * Vec3::new(0.0, 0.0, -c.a);
        let pr = self.pos + rot * Vec3::new(0.0, 0.0, c.wb - c.a);
        f_tot += down * 2.0;
        tq_tot += (pf - self.pos).cross(down) + (pr - self.pos).cross(down);

        // ---------------------------------------------------------------- integrate body
        self.vel += f_tot * (h / c.mass);
        let tq_b = rot.transpose() * tq_tot;
        let iw_b = self.ang * c.inertia;
        let gyro = self.ang.cross(iw_b);
        self.ang += (tq_b - gyro) * c.inv_inertia * h;
        self.air_control(h, input);
        self.pos += self.vel * h;
        let dq = Quat::from_scaled_axis(self.ang * h);
        self.quat = (self.quat * dq).normalize();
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
        let c = &self.c;
        let s = &mut self.state;
        s.pos = self.pos;
        s.rot = self.quat;
        s.vel = self.vel;
        s.speed_kmh = self.vel.length() * 3.6;
        s.rpm = self.omega_e * RPM_PER_RAD;
        s.gear = self.gear;
        s.throttle = self.thr_cmd;
        s.engine_load = if self.cut_timer > 0.0 { 0.0 } else { self.thr_eff.clamp(0.0, 1.0) };
        s.on_limiter = self.cut_timer > 0.0;
        s.brake = self.brake_out;
        s.handbrake = self.hand_out;
        s.boost = self.boost;
        s.shift_count = self.shifts;
        s.impact = self.impact;
        s.impact_at = self.hit.1;
        s.impact_with = self.hit_with;
        s.abs = self.abs_act;
        s.scrape = self.scrape;
        let _ = c;
        for i in 0..4 {
            let w = &self.wheels[i];
            s.wheels[i] = WheelState {
                pos: w.hub,
                steer_angle: w.steer,
                spin_angle: w.spin,
                compression: w.comp,
                load: w.load,
                slip_ratio: w.kappa.clamp(-1.0, 1.0),
                slip_angle: w.alpha.atan(),
                on_ground: w.on_ground,
                surface: w.surface,
                slip_speed: w.slip_v,
                susp_vel: if w.on_ground { w.xd } else { 0.0 },
            };
        }
    }
}
