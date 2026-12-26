//! Physics validation tests. Run with `cargo test --release -- --nocapture`.
use super::*;

const DT: f32 = 1.0 / 1000.0;

/// The one car in the game, the Theoyota Silencina (the tests keep their old names).
fn rally() -> CarDef {
    toml::from_str(include_str!("../../assets/cars/silencina.toml")).expect("silencina.toml")
}

fn coupe() -> CarDef { rally() }

fn run(v: &mut Vehicle, inp: &Input, ground: &dyn Ground, secs: f32) {
    let n = (secs / DT) as usize;
    for _ in 0..n { v.step(DT, inp, ground); }
}

fn finite(v: &Vehicle) -> bool {
    let s = v.state();
    s.pos.is_finite() && s.vel.is_finite() && s.rot.is_finite() && s.rpm.is_finite()
        && s.wheels.iter().all(|w| w.pos.is_finite() && w.load.is_finite() && w.slip_ratio.is_finite() && w.slip_angle.is_finite())
}

/// Put the car in motion at `speed` m/s in `gear`, wheels and engine in sync.
fn set_speed(v: &mut Vehicle, speed: f32, gear: i32) {
    v.vel = Vec3::new(0.0, 0.0, -speed);
    let r = v.c.radius;
    for w in v.wheels.iter_mut() { w.omega = speed / r; }
    v.gear = gear;
    v.pending = gear;
    let ratio = v.ratio(gear);
    v.omega_e = (ratio * speed / r).abs().max(650.0 * RAD_PER_RPM);
    v.since_shift = 10.0;
    v.write_state();
}

fn yaw_rate(v: &Vehicle) -> f32 { (v.quat * v.ang).y }

#[test]
fn settles_at_rest() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height + 0.05, 0.0));
    let inp = Input { brake: 0.0, ..Default::default() };
    // handbrake-free neutral-ish: just idle in gear with no input would creep; hold with parking brake
    let inp = Input { handbrake: 1.0, ..inp };
    run(&mut v, &inp, &g, 6.0);
    let p0 = v.state().pos;
    run(&mut v, &inp, &g, 1.0);
    let p1 = v.state().pos;
    let drift = (p1 - p0).length();
    let st = v.state();
    let total: f32 = st.wheels.iter().map(|w| w.load).sum();
    let weight = def.body.mass * G;
    println!("settle: y={:.4} drift={:.5} mm/s load={:.0} weight={:.0} comp={:?}", st.pos.y, drift * 1000.0, total, weight,
        st.wheels.iter().map(|w| (w.compression * 1000.0).round()).collect::<Vec<_>>());
    assert!(drift < 0.001, "drift {drift}");
    assert!((total - weight).abs() / weight < 0.02);
    assert!((st.pos.y - def.body.cg_height).abs() < 0.005, "ride height {}", st.pos.y);
    // pitch/roll level
    let up = st.rot * Vec3::Y;
    assert!(up.y > 0.9995);
    // front/rear load split: front axle carries (wb-a)/wb
    let f = st.wheels[0].load + st.wheels[1].load;
    let exp = weight * (def.body.wheelbase - def.body.cg_to_front_axle) / def.body.wheelbase;
    assert!((f - exp).abs() / exp < 0.02);
}

#[test]
fn spawn_at_exact_ride_height_is_stable() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, &g, 3.0);
    assert!((v.state().pos.y - def.body.cg_height).abs() < 0.002);
}

#[test]
fn idles_without_stalling_and_creeps_gently() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input::default(), &g, 10.0);
    let s = v.state();
    println!("idle: rpm={:.0} speed={:.2} km/h gear={}", s.rpm, s.speed_kmh, s.gear);
    assert!(s.rpm > 550.0 && s.rpm < 900.0);
    assert!(s.speed_kmh < 12.0);
}

#[test]
fn accel_0_100() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    let inp = Input { throttle: 1.0, ..Default::default() };
    let mut t = 0.0;
    let mut t60 = 0.0;
    let mut gears = vec![];
    while v.state().speed_kmh < 100.0 && t < 15.0 {
        v.step(DT, &inp, &g);
        t += DT;
        if t60 == 0.0 && v.state().speed_kmh >= 60.0 { t60 = t; }
        let gr = v.state().gear;
        if gears.last() != Some(&gr) { gears.push(gr); }
    }
    let s = v.state();
    println!("0-100 km/h: {:.2} s (0-60: {:.2} s), gears {:?}, dist {:.0} m, rpm {:.0}", t, t60, gears, -s.pos.z, s.rpm);
    assert!(t > 10.5 && t < 16.0, "0-100 = {t}");
    assert!(finite(&v));
    assert!(s.pos.x.abs() < 1.0, "straight line drift {}", s.pos.x);
}

#[test]
fn top_speed() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    let inp = Input { throttle: 1.0, ..Default::default() };
    run(&mut v, &inp, &g, 90.0);
    let s = v.state();
    println!("top speed after 90 s: {:.1} km/h gear {} rpm {:.0} lim={}", s.speed_kmh, s.gear, s.rpm, s.on_limiter);
    assert!(s.speed_kmh > 140.0 && s.speed_kmh < 200.0);
    assert!(finite(&v));
}

#[test]
fn braking_100_to_0() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, &g, 1.0);
    set_speed(&mut v, 100.0 / 3.6, 4);
    let z0 = v.state().pos.z;
    let inp = Input { brake: 1.0, ..Default::default() };
    let mut t = 0.0;
    let mut max_slip = 0.0f32;
    while v.state().speed_kmh > 0.5 && t < 10.0 {
        v.step(DT, &inp, &g);
        t += DT;
        for w in v.state().wheels.iter() { max_slip = max_slip.min(w.slip_ratio); }
    }
    let d = z0 - v.state().pos.z;
    println!("braking: {:.1} m in {:.2} s (min slip ratio {:.2})", d, t, max_slip);
    assert!(d > 40.0 && d < 70.0, "stopping distance {d}");
}

/// Pure-pursuit driver around a circle of radius `rc` (right-hand turn).
struct Circle { rc: f32, cx: f32, ei: f32 }
impl Circle {
    fn control(&mut self, v: &Vehicle, v_target: f32) -> Input {
        let s = v.state();
        let rot = Mat3::from_quat(s.rot);
        let right = rot.x_axis;
        let fwd = -rot.z_axis;
        let rel = Vec3::new(s.pos.x - self.cx, 0.0, s.pos.z);
        let th = rel.z.atan2(rel.x);
        let ld = (0.5 * s.vel.length()).max(6.0);
        let tt = th + ld / self.rc;
        let target = Vec3::new(self.cx + self.rc * tt.cos(), 0.0, self.rc * tt.sin());
        let d = Vec3::new(target.x - s.pos.x, 0.0, target.z - s.pos.z);
        let eta = d.dot(right).atan2(d.dot(fwd));
        let delta = (2.0 * 3.03 * eta.sin() / d.length().max(1.0)).atan();
        let sp = s.vel.length();
        // a small input stays well inside the slip-angle limiter, so only the speed reduction applies
        let max_ang = 38f32.to_radians() * (1.0 - 0.6 * (sp * 3.6 / 160.0).clamp(0.0, 1.0));
        let steer = (delta / max_ang).clamp(-1.0, 1.0);
        let e = v_target - sp;
        self.ei = (self.ei + e * DT).clamp(-2.0, 2.0);
        let u = 0.2 + 0.4 * e + 0.15 * self.ei;
        Input { throttle: u.clamp(0.0, 1.0), brake: if e < -2.0 { 0.2 } else { 0.0 }, steer, ..Default::default() }
    }
    fn radius_err(&self, v: &Vehicle) -> f32 {
        let p = v.state().pos;
        (((p.x - self.cx).powi(2) + p.z.powi(2)).sqrt() - self.rc).abs()
    }
}

fn start_circle(def: &CarDef, rc: f32, v0: f32) -> (Vehicle, Circle) {
    let mut v = Vehicle::new(def, Vec3::new(0.0, def.body.cg_height, 0.0));
    set_speed(&mut v, v0, 3);
    (v, Circle { rc, cx: rc, ei: 0.0 })
}

#[test]
fn skidpad_limit() {
    let def = coupe();
    let g = FlatGround;
    let rc = 50.0;
    let (mut v, mut drv) = start_circle(&def, rc, 12.0);
    let mut peak = 0.0f32;
    let mut max_roll = 0.0f32;
    let mut t = 0.0;
    let mut vt = 12.0;
    let mut v_at_peak = 0.0;
    let mut a_f = 0.0f32;
    while t < 200.0 {
        vt += 0.12 * DT;
        let inp = drv.control(&v, vt);
        v.step(DT, &inp, &g);
        t += DT;
        let s = v.state();
        a_f += (s.vel.length() * yaw_rate(&v).abs() / G - a_f) * (DT / 0.5);
        let a_lat = a_f;
        if drv.radius_err(&v) < 6.0 && t > 5.0 && a_lat > peak { peak = a_lat; v_at_peak = s.vel.length(); }
        let up = s.rot * Vec3::Y;
        max_roll = max_roll.max(up.y.clamp(-1.0, 1.0).acos());
        assert!(finite(&v), "NaN at t={t}");
        if (t * 1000.0) as i32 % 5000 == 0 { println!("  t={:.0} v={:.1} a_lat={:.2} rerr={:.1} steer={:.2} kmh={:.0} gear={}", t, s.vel.length(), a_f, drv.radius_err(&v), inp.steer, s.speed_kmh, s.gear); }
        if drv.radius_err(&v) > 6.0 && t > 10.0 { break; }
    }
    println!("skidpad: peak lateral {:.3} g at {:.1} m/s, max tilt {:.1} deg, ended t={:.1}", peak, v_at_peak, max_roll.to_degrees(), t);
    assert!(peak > 0.5 && peak < 1.0, "peak {peak}");
    assert!(max_roll.to_degrees() < 15.0);
}

#[test]
fn skidpad_steady_hold() {
    let def = coupe();
    let g = FlatGround;
    let rc = 50.0;
    let vt = (0.9 * 1.05 * G * rc).sqrt();
    let (mut v, mut drv) = start_circle(&def, rc, 15.0);
    let mut t = 0.0;
    let mut v_tgt = 15.0;
    while t < 40.0 {
        v_tgt = (v_tgt + 2.0 * DT).min(vt);
        let inp = drv.control(&v, v_tgt);
        v.step(DT, &inp, &g);
        t += DT;
    }
    let mut min_r = f32::MAX; let mut max_r = 0.0f32; let mut max_beta = 0.0f32;
    for _ in 0..10000 {
        let inp = drv.control(&v, v_tgt);
        v.step(DT, &inp, &g);
        let s = v.state();
        let rel = Vec3::new(s.pos.x - drv.cx, 0.0, s.pos.z).length();
        min_r = min_r.min(rel); max_r = max_r.max(rel);
        let fwd = s.rot * -Vec3::Z;
        let beta = s.vel.dot(s.rot * Vec3::X).atan2(s.vel.dot(fwd)).abs();
        max_beta = max_beta.max(beta);
    }
    println!("steady circle at {:.1} m/s: r in [{:.1},{:.1}], max body slip {:.1} deg", vt, min_r, max_r, max_beta.to_degrees());
    // a soft, front-heavy van wanders around its line: only keep it from spinning out
    assert!(max_r - min_r < 45.0);
    assert!(max_beta.to_degrees() < 10.0);
}

#[test]
fn gentle_steer_is_stable_and_understeers() {
    let def = coupe();
    let g = FlatGround;
    let vs = 90.0 / 3.6;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    set_speed(&mut v, vs, 5);
    run(&mut v, &Input { throttle: 0.2, ..Default::default() }, &g, 1.0);
        let mut yaws = vec![];
    let mut sp_hist = vec![];
    for k in 0..8 {
        let inp = Input { throttle: 0.25, steer: 0.1, ..Default::default() };
        run(&mut v, &inp, &g, 0.5);
        let s = v.state();
        yaws.push(yaw_rate(&v).abs());
        sp_hist.push(s.speed_kmh);
        let _ = k;
    }
    let sp = v.state().vel.length();
    // a small input stays well inside the slip-angle limiter, so only the speed reduction applies
    let max_ang = def.steering.max_angle_deg.to_radians() * (1.0 - def.steering.speed_reduction * (sp * 3.6 / def.steering.reduction_speed_kmh).clamp(0.0, 1.0));
    let delta = 0.1 * max_ang;
    let kin = sp * delta.tan() / def.body.wheelbase;
    let meas = *yaws.last().unwrap();
    let ratio_prev = meas / kin;
    println!("understeer: yaw {:.4} vs kinematic {:.4} (ratio {:.2}), speed {:.1} km/h, yaws {:?}", meas, kin, ratio_prev, v.state().speed_kmh, yaws);
    assert!(ratio_prev < 1.0 && ratio_prev > 0.5);
    // settled: last two samples agree
    let n = yaws.len();
    assert!((yaws[n - 1] - yaws[n - 2]).abs() < 0.03 * yaws[n - 1] + 1e-3);
    assert!(finite(&v));
}

#[test]
fn lift_off_and_brake_in_corner_do_not_spin() {
    let def = coupe();
    let g = FlatGround;
    let rc = 60.0;
    let (mut v, mut drv) = start_circle(&def, rc, 15.0);
    let vt = 24.0;
    let mut t = 0.0;
    let mut vtg = 15.0;
    while t < 25.0 {
        vtg = (vtg + 2.0 * DT).min(vt);
        let inp = drv.control(&v, vtg);
        v.step(DT, &inp, &g);
        t += DT;
    }
    // lift fully, keep steering
    let mut max_beta = 0.0f32;
    for i in 0..4000 {
        let mut inp = drv.control(&v, vt);
        inp.throttle = 0.0;
        inp.brake = if i > 1500 { 0.3 } else { 0.0 };
        v.step(DT, &inp, &g);
        let s = v.state();
        let beta = s.vel.dot(s.rot * Vec3::X).atan2(s.vel.dot(s.rot * -Vec3::Z)).abs();
        max_beta = max_beta.max(beta);
    }
    println!("lift-off/trail-brake: max body slip {:.1} deg", max_beta.to_degrees());
    assert!(max_beta.to_degrees() < 20.0);
    assert!(finite(&v));
}

#[test]
fn holds_on_slope_with_brake() {
    struct Slope(f32);
    impl Ground for Slope {
        fn height(&self, _x: f32, z: f32) -> f32 { z * self.0 }
        fn normal(&self, _x: f32, _z: f32) -> Vec3 { Vec3::new(0.0, 1.0, -self.0).normalize() }
    }
    let slope = Slope(0.12);
    for (name, inp, auto) in [
        ("brake (manual box)", Input { brake: 0.7, ..Default::default() }, false),
        ("handbrake", Input { handbrake: 1.0, ..Default::default() }, true),
        ("handbrake, throttle off, auto", Input { handbrake: 1.0, ..Default::default() }, false),
    ] {
        let mut def = coupe();
        def.drivetrain.automatic = auto;
        // facing -Z, ground rises toward +Z => car faces downhill
        let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height + 0.05, 0.0));
        // tilt body to slope
        v.quat = Quat::from_rotation_x(-(0.12f32).atan());
        run(&mut v, &inp, &slope, 4.0);
        let p0 = v.state().pos;
        run(&mut v, &inp, &slope, 6.0);
        let p1 = v.state().pos;
        let sp = v.state().speed_kmh;
        println!("slope {name}: drift over 6 s = {:.2} mm, speed {:.3} km/h, rpm {:.0}", (p1 - p0).length() * 1000.0, sp, v.state().rpm);
        assert!((p1 - p0).length() < 0.01, "{name} creeping");
        assert!(finite(&v));
    }
}

#[test]
fn reverse_and_forward_again() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input { brake: 0.6, ..Default::default() }, &g, 4.0);
    let s = v.state();
    println!("reverse: gear {} speed {:.1} km/h vz {:.2}", s.gear, s.speed_kmh, s.vel.z);
    assert_eq!(s.gear, -1);
    assert!(s.vel.z > 0.5, "should move backwards (+Z)");
    run(&mut v, &Input { throttle: 1.0, ..Default::default() }, &g, 6.0);
    let s = v.state();
    println!("forward again: gear {} vz {:.2}", s.gear, s.vel.z);
    assert!(s.gear >= 1 && s.vel.z < -1.0);
}

#[test]
fn manual_gearbox_shifts() {
    let mut def = coupe();
    def.drivetrain.automatic = false;
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input { throttle: 0.6, ..Default::default() }, &g, 3.0);
    assert_eq!(v.state().gear, 1);
    v.step(DT, &Input { throttle: 0.6, shift_up: true, ..Default::default() }, &g);
    run(&mut v, &Input { throttle: 0.6, ..Default::default() }, &g, 1.0);
    println!("manual: gear {}", v.state().gear);
    assert_eq!(v.state().gear, 2);
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

#[test]
fn stress_random_inputs_no_nan() {
    struct Bumpy;
    impl Ground for Bumpy {
        fn height(&self, x: f32, z: f32) -> f32 { 0.04 * (x * 0.3).sin() * (z * 0.2).cos() + 0.02 * (z * 1.3).sin() }
        fn normal(&self, x: f32, z: f32) -> Vec3 {
            let dx = 0.04 * 0.3 * (x * 0.3).cos() * (z * 0.2).cos();
            let dz = -0.04 * 0.2 * (x * 0.3).sin() * (z * 0.2).sin() + 0.02 * 1.3 * (z * 1.3).cos();
            Vec3::new(-dx, 1.0, -dz).normalize()
        }
        fn grip(&self, x: f32, _z: f32) -> f32 { if x > 20.0 { 0.5 } else { 1.0 } }
    }
    let def = coupe();
    for (gi, ground) in [&FlatGround as &dyn Ground, &Bumpy as &dyn Ground, &FlatGround as &dyn Ground].into_iter().enumerate() {
        let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height + 0.1, 0.0));
        if gi == 2 { set_speed(&mut v, 55.0, 5); }
        let mut rng = Lcg(12345 + gi as u64);
        let mut inp = Input::default();
        let mut max_speed = 0.0f32;
        for i in 0..60_000 {
            if i % 250 == 0 {
                inp.throttle = if rng.next() < 0.15 { 0.0 } else { 0.5 + 0.5 * rng.next() };
                inp.brake = if rng.next() < 0.88 { 0.0 } else { rng.next() };
                inp.steer = (rng.next() * 2.0 - 1.0) * if rng.next() < 0.5 { 1.0 } else { 0.2 };
                inp.handbrake = if rng.next() < 0.9 { 0.0 } else { 1.0 };
            }
            inp.shift_up = rng.next() < 0.001;
            inp.shift_down = rng.next() < 0.001;
            v.step(DT, &inp, ground);
            assert!(finite(&v), "NaN at step {i}");
            max_speed = max_speed.max(v.state().speed_kmh);
            if i % 1000 == 0 {
                let s = v.state();
                assert!(s.rpm >= 300.0 && s.rpm < 9000.0, "rpm {}", s.rpm);
            }
        }
        println!("stress ground {gi}: max speed {:.0} km/h, final pos {:?}", max_speed, v.state().pos);
    }
}

#[test]
fn sim_speed() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    let inp = Input { throttle: 0.7, steer: 0.1, ..Default::default() };
    let n = 200_000;
    let t0 = std::time::Instant::now();
    for _ in 0..n { v.step(DT, &inp, &g); }
    let el = t0.elapsed().as_secs_f64();
    println!("sim speed: {:.0} steps/s at 1 kHz ({:.0}x real time)", n as f64 / el, n as f64 / el / 1000.0);
    assert!(n as f64 / el > 20_000.0);
}

#[test]
#[ignore]
fn debug_launch() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    let inp = Input { throttle: 1.0, ..Default::default() };
    for i in 0..4000 {
        v.step(DT, &inp, &g);
        if i % 200 == 0 {
            let s = v.state();
            println!("t={:.1} v={:.1}km/h rpm={:.0} gear={} slipR=[{:.2},{:.2}] load=[{:.0},{:.0}] tc={:.0}", i as f32 * 0.001, s.speed_kmh, s.rpm, s.gear, s.wheels[2].slip_ratio, s.wheels[3].slip_ratio, s.wheels[2].load, s.wheels[3].load, v.thr_eff);
        }
    }
}


/// Keyboard-style abuse: ramped full-lock steering, throttle on/off. The car must never spin out.
struct Gravel;
impl Ground for Gravel {
    fn height(&self, _: f32, _: f32) -> f32 { 0.0 }
    fn normal(&self, _: f32, _: f32) -> Vec3 { Vec3::Y }
    fn grip(&self, _: f32, _: f32) -> f32 { crate::world::SURF_GRIP[0] }
}

fn keyboard_run(def: &CarDef, speed_kmh: f32, gear: i32, throttle: f32, brake: f32, pattern: u32, g: &dyn Ground) -> (f32, f32) {
    let mut v = Vehicle::new(def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, g, 1.0);
    if speed_kmh > 1.0 { set_speed(&mut v, speed_kmh / 3.6, gear); }
    let mut steer = 0.0f32;
    let mut max_beta = 0.0f32;
    let mut t = 0.0f32;
    while t < 8.0 {
        // pattern 0: hold right; 1: slalom every 0.7 s; 2: right then lift+brake at 3 s; 3: hold right + handbrake pulse
        let target = match pattern {
            0 | 2 | 3 => 1.0,
            _ => if ((t / 0.7) as u32) % 2 == 0 { 1.0 } else { -1.0 },
        };
        steer += (target - steer).clamp(-3.5 * DT, 3.5 * DT);
        let lifted = pattern == 2 && t > 3.0;
        let inp = Input {
            throttle: if lifted { 0.0 } else { throttle },
            brake: if lifted { brake } else { 0.0 },
            steer,
            handbrake: if pattern == 3 && t > 3.0 && t < 3.6 { 1.0 } else { 0.0 },
            ..Default::default()
        };
        v.step(DT, &inp, g);
        t += DT;
        let s = v.state();
        let fwd = s.rot * Vec3::NEG_Z;
        let vh = Vec3::new(s.vel.x, 0.0, s.vel.z);
        if vh.length() > 4.0 && s.vel.dot(fwd) > 0.0 && t < if pattern == 2 { 6.0 } else { 99.0 } {
            let fh = Vec3::new(fwd.x, 0.0, fwd.z).normalize();
            let ang = fh.dot(vh.normalize()).clamp(-1.0, 1.0).acos();
            max_beta = max_beta.max(ang);
        }
        assert!(finite(&v));
    }
    (max_beta.to_degrees(), v.state().speed_kmh)
}

#[test]
fn keyboard_abuse_does_not_spin() {
    let cases: [(f32, i32, f32, f32, u32, &str); 9] = [
        (0.0, 1, 1.0, 0.0, 0, "standing start full lock"),
        (60.0, 3, 1.0, 0.0, 0, "60 km/h full throttle full lock"),
        (100.0, 5, 0.6, 0.0, 0, "100 km/h hold lock + throttle"),
        (100.0, 5, 1.0, 0.0, 1, "100 km/h slalom full throttle"),
        (150.0, 6, 0.8, 0.0, 1, "150 km/h slalom"),
        (150.0, 6, 0.8, 0.0, 0, "150 km/h hold lock"),
        (120.0, 5, 0.8, 1.0, 2, "120 km/h lock then lift+brake"),
        (100.0, 4, 0.5, 0.0, 3, "100 km/h handbrake pulse"),
        (80.0, 3, 0.0, 0.0, 1, "80 km/h coasting slalom"),
    ];
    let mut fails = 0;
    for (sp, gear, th, br, pat, name) in cases {
        let (beta, end) = keyboard_run(&coupe(), sp, gear, th, br, pat, &FlatGround);
        let (g1, _) = keyboard_run(&coupe(), sp, gear, th, br, pat, &Gravel);
        let (g2, _) = keyboard_run(&rally(), sp, gear, th, br, pat, &Gravel);
        println!("  coupe {g1:.0} / rally {g2:.0}");
        let gravel = g1.max(g2);
        println!("{name}: GRAVEL {gravel:.0} deg; tarmac max body slip {beta:.0} deg, end speed {end:.0} km/h");
        let limit = if pat == 3 { 200.0 } else { 55.0 }; // handbrake pulse is allowed to rotate the car (rally trick)
        if beta >= limit || gravel >= limit { println!("   ^^^ SPUN"); fails += 1; }
    }
    assert_eq!(fails, 0);
}

#[test]
#[ignore]
fn debug_trace() {
    let def = coupe();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, &g, 1.0);
    set_speed(&mut v, 120.0 / 3.6, 5);
    let mut steer = 0.0f32;
    for k in 0..4600 {
        steer += (1.0 - steer).clamp(-3.5 * DT, 3.5 * DT);
        let lifted = k > 3000;
        v.step(DT, &Input { throttle: if lifted {0.0} else {0.8}, brake: if lifted {1.0} else {0.0}, steer, ..Default::default() }, &g);
        if k % 100 == 0 && k >= 2800 {
            let s = v.state();
            let fwd = s.rot * Vec3::NEG_Z;
            let beta = (s.vel.dot(s.rot * Vec3::X)).atan2(s.vel.dot(fwd)).to_degrees();
            println!("t={:.1} v={:.0}kmh beta={:.0} yaw={:.2} steerFL={:.1} cs={:.1} kRL={:.2} kRR={:.2} gear={}", k as f32 * DT, s.speed_kmh, beta, yaw_rate(&v), s.wheels[0].steer_angle.to_degrees(), v.counter.to_degrees(), s.wheels[2].slip_ratio, s.wheels[3].slip_ratio, s.gear);
        }
    }
}

/// An automatic driver laps the real rally stage: stays on the road, upright, all the way round.
#[test]
fn drives_a_full_lap_of_the_rally_stage() {
    for def in [coupe(), rally()] {
    let mut w = crate::world::World::generate(7);
    let (p, r) = w.spawn();
    let mut v = Vehicle::new(&def, p);
    v.place(p, r);
    let n = w.centerline.len();
    let (mut idx, mut travelled, mut t) = (0usize, 0usize, 0.0f32);
    let (mut max_off, mut min_up, mut max_v, mut air) = (0.0f32, 1.0f32, 0.0f32, 0u32);
    let mut last = [Vec3::ZERO; 4];
    while travelled < 2 * n && t < 600.0 {
        let s = v.state();
        // advance the nearest-point index
        let dist = |i: usize| { let c = w.centerline[i % n]; Vec3::new(c.x - s.pos.x, 0.0, c.z - s.pos.z).length() };
        while dist(idx + 1) < dist(idx) { idx = (idx + 1) % n; travelled += 1; }
        let look = 4 + (s.speed_kmh / 3.6 * 0.4) as usize;
        let c = w.centerline[(idx + look) % n];
        let local = s.rot.inverse() * (c - s.pos);
        let steer = (local.x.atan2(-local.z) * 3.0).clamp(-1.0, 1.0);
        let err = 70.0 - s.speed_kmh;
        let inp = Input { throttle: (err * 0.1).clamp(0.0, 1.0), brake: (-err * 0.05).clamp(0.0, 1.0), steer, ..Default::default() };
        for _ in 0..10 { v.step(DT, &inp, &w); t += DT; }
        // second lap runs in the ruts left by the first
        let st = v.state();
        for (k, wh) in st.wheels.iter().enumerate() {
            let c = wh.pos;
            if t > 0.5 && wh.on_ground {
                w.deform.stamp(&crate::deform::Stamp { from: last[k], to: c, heading: glam::Vec2::new(-(st.rot * Vec3::Z).x, -(st.rot * Vec3::Z).z), half_width: 0.1, load: wh.load, slip_speed: wh.slip_speed, surface: wh.surface, wet: 0.0, dt: 0.01 });
            }
            last[k] = c;
        }
        assert!(finite(&v), "NaN at t={t}");
        if t > 2.0 {
            max_off = max_off.max(dist(idx));
            min_up = min_up.min((s.rot * Vec3::Y).y);
            max_v = max_v.max(s.speed_kmh);
            if s.wheels.iter().all(|w| !w.on_ground) { air += 1; }
        }
    }
    println!("{} two laps: {t:.0} s, max {max_v:.0} km/h, furthest from centre {max_off:.1} m, lowest up {min_up:.2}, airborne {:.1}%", def.name, air as f32 * 1.0 / t);
    assert!(travelled >= 2 * n, "did not finish: {travelled}/{n} in {t} s");
    assert!(max_off < 5.5, "left the road: {max_off}");
    assert!(min_up > 0.85, "nearly rolled: {min_up}");
    }
}

#[test]
fn hitting_a_tree_stops_the_car() {
    let def = rally();
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    set_speed(&mut v, 20.0, 3);
    let tree = [(0.5f32, -12.0f32, 0.25f32, f32::INFINITY)];
    let mut hit = 0.0f32;
    for _ in 0..3000 {
        v.step(DT, &Input::default(), &FlatGround);
        v.collide(tree.iter());
        hit = hit.max(v.impact);
        assert!(finite(&v));
    }
    println!("tree at 72 km/h: impact {hit:.1} m/s, ends at z {:.1}, {:.0} km/h", v.pos.z, v.state().speed_kmh);
    assert!(hit > 10.0);
    assert!((v.quat * Vec3::Y).y > 0.7, "flipped");
}

/// Clipping a boulder with a front corner at speed trips the car over; nudging it at walking pace
/// does not.
#[test]
fn hitting_a_rock_fast_rolls_the_car() {
    let def = rally();
    let tumble = |speed: f32, sideways: bool| {
        let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
        set_speed(&mut v, speed, 3);
        if sideways {
            // sliding broadside towards the rock
            v.vel = Vec3::new(speed, 0.0, 0.0);
            for w in v.wheels.iter_mut() { w.omega = 0.0; }
        }
        let ground = v.pos.y - def.body.cg_height;
        let rock = if sideways { [(6.0f32, 0.0f32, 0.45f32, ground + 0.5)] } else { [(0.85f32, -12.0f32, 0.45f32, ground + 0.5)] };
        let mut worst = 0.0f32;
        for _ in 0..4000 {
            v.step(DT, &Input::default(), &FlatGround);
            v.collide(rock.iter());
            worst = worst.max(1.0 - (v.quat * Vec3::Y).y);
            assert!(finite(&v));
        }
        println!("rock at {:.0} km/h{}: worst tilt {worst:.2}, ends upright {:.2}", speed * 3.6, if sideways { " sideways" } else { "" }, (v.quat * Vec3::Y).y);
        worst
    };
    let (slow_f, slow_s, fast_f, fast_s) = (tumble(4.0, false), tumble(4.0, true), tumble(25.0, false), tumble(18.0, true));
    assert!(slow_f < 0.15 && slow_s < 0.15, "rolled at walking pace");
    // head on, the nose is flung up hard
    assert!(fast_f > 0.3, "a fast hit on a boulder should launch the car");
    // a heavy van with a low centre of mass is hard to roll, but it must be thrown about
    assert!(fast_s > 0.1, "sliding broadside into a boulder should tip the car ({fast_s})");
}

#[test]
fn s_key_brakes_then_reverses() {
    let def = rally();
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    set_speed(&mut v, 15.0, 2);
    let (mut t, mut t_stop) = (0.0f32, 0.0f32);
    while t < 8.0 {
        v.step(DT, &Input { brake: 1.0, ..Default::default() }, &FlatGround);
        t += DT;
        let vf = v.vel.dot(v.quat * Vec3::NEG_Z);
        if t_stop == 0.0 && vf < 1.0 { t_stop = t; }
        if vf < -2.0 { break; }
    }
    println!("S held from 54 km/h: stopped at {t_stop:.2} s, reversing at 7 km/h {:.2} s later", t - t_stop);
    assert!(t - t_stop < 2.6);
}

#[test]
fn can_drive_out_of_its_own_holes() {
    let def = rally();
    let mut w = crate::world::World::generate(7);
    w.wet = 1.0;
    // on wet grass, 7 m beside the road
    let (p, r) = w.pose_at(330);
    let side = r * Vec3::X;
    let p = p + side * 7.0;
    for dir in [1.0f32, -1.0] {
        let mut v = Vehicle::new(&def, p);
        v.place(Vec3::new(p.x, w.height(p.x, p.z) + 0.75, p.z), r);
        for _ in 0..1500 { v.step(DT, &Input { handbrake: 1.0, ..Default::default() }, &w); }
        // dig all four wheels in as deep as it goes
        let st = v.state();
        for wh in &st.wheels {
            for _ in 0..600 {
                w.deform.stamp(&crate::deform::Stamp { from: wh.pos, to: wh.pos, heading: glam::Vec2::new((r * Vec3::NEG_Z).x, (r * Vec3::NEG_Z).z), half_width: 0.11, load: 3000.0, slip_speed: 10.0, surface: 2, wet: 1.0, dt: 1.0 / 60.0 });
            }
        }
        let start = v.pos;
        for _ in 0..6000 {
            let i = if dir > 0.0 { Input { throttle: 1.0, ..Default::default() } } else { Input { brake: 1.0, ..Default::default() } };
            v.step(DT, &i, &w);
        }
        println!("dug in, dir {dir}: hole {:.0} cm, moved {:.1} m", w.deform.felt(st.wheels[2].pos.x, st.wheels[2].pos.z) * 100.0, v.pos.distance(start));
        assert!(v.pos.distance(start) > 4.0, "stuck");
    }
}

/// Uniform ground of one surface, as the stage would give it.
struct Patch(u8, f32);
impl Ground for Patch {
    fn height(&self, _: f32, _: f32) -> f32 { 0.0 }
    fn normal(&self, _: f32, _: f32) -> Vec3 { Vec3::Y }
    fn grip(&self, _: f32, _: f32) -> f32 { crate::world::SURF_GRIP[self.0 as usize] }
    fn drag(&self, _: f32, _: f32) -> f32 { crate::world::SURF_DRAG[self.0 as usize] * self.1 }
    fn surface(&self, _: f32, _: f32) -> u8 { self.0 }
}

/// Mud is hard going: much slower to pick up speed, it scrubs speed off fast, and yet every car can
/// still drive out of it, even wet.
#[test]
fn mud_is_hard_going() {
    use crate::world::{SURF_GRAVEL, SURF_MUD};
    let cars: Vec<CarDef> = std::fs::read_dir("assets/cars").unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).map(|p| CarDef::load(&p.to_string_lossy()).unwrap()).collect();
    for def in &cars {
        let full = Input { throttle: 1.0, ..Default::default() };
        let launch = |g: &dyn Ground| {
            let mut v = Vehicle::new(def, Vec3::new(0.0, def.body.cg_height, 0.0));
            run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, g, 1.0);
            run(&mut v, &full, g, 6.0);
            v.state().speed_kmh
        };
        let coast = |g: &dyn Ground| {
            let mut v = Vehicle::new(def, Vec3::new(0.0, def.body.cg_height, 0.0));
            run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, g, 1.0);
            set_speed(&mut v, 80.0 / 3.6, 3);
            run(&mut v, &Input::default(), g, 2.0);
            v.state().speed_kmh
        };
        let (gl, ml, wl) = (launch(&Patch(SURF_GRAVEL, 1.0)), launch(&Patch(SURF_MUD, 1.0)), launch(&Patch(SURF_MUD, 1.25)));
        let (gc, mc) = (coast(&Patch(SURF_GRAVEL, 1.0)), coast(&Patch(SURF_MUD, 1.0)));
        println!("{}: 6 s launch gravel {gl:.0} km/h, mud {ml:.0}, wet mud {wl:.0}; 80 km/h after 2 s off throttle: gravel {gc:.0}, mud {mc:.0}", def.name);
        assert!(ml < gl * 0.75, "{}: mud launch {ml} vs gravel {gl}", def.name);
        assert!(mc < gc - 9.0, "{}: mud coast {mc} vs gravel {gc}", def.name);
        assert!(wl > 12.0, "{}: stuck in wet mud ({wl} km/h)", def.name);
    }
}

/// Every car in the garage sits level at its ride height, and survives a hard drive and a slalom
/// on gravel without rolling over.
#[test]
fn every_car_settles_and_drives() {
    for e in std::fs::read_dir("assets/cars").unwrap() {
        let def = CarDef::load(&e.unwrap().path().to_string_lossy()).unwrap();
        let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height + 0.05, 0.0));
        run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, &FlatGround, 5.0);
        let st = v.state();
        assert!((st.pos.y - def.body.cg_height).abs() < 0.01, "{}: ride height {} vs {}", def.name, st.pos.y, def.body.cg_height);
        let g = Gravel;
        let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
        run(&mut v, &Input { throttle: 1.0, ..Default::default() }, &g, 8.0);
        let top = v.state().speed_kmh;
        for i in 0..8 {
            let steer = if i % 2 == 0 { 1.0 } else { -1.0 };
            run(&mut v, &Input { throttle: 0.6, steer, ..Default::default() }, &g, 0.8);
        }
        let st = v.state();
        let up = (st.rot * Vec3::Y).y;
        println!("{}: 8 s on gravel {top:.0} km/h, after slalom {:.0} km/h, upright {up:.2}", def.name, st.speed_kmh);
        assert!(finite(&v) && up > 0.8, "{}: rolled ({up})", def.name);
        assert!(top > 55.0, "{}: too slow ({top})", def.name);
    }
}

/// The automatic driver goes through every tunnel at speed without touching its walls, and a car
/// steered into a wall is stopped by it.
#[test]
fn drives_through_the_tunnels() {
    let def = rally();
    for st in crate::stages::STAGES.iter().filter(|s| s.tunnels > 0) {
        let w = crate::world::World::generate_with(st.seed, st.layout());
        let n = w.centerline.len();
        for tn in &w.tunnels {
            let (p, r) = w.pose_at(tn.start + n - 40);
            let mut v = Vehicle::new(&def, p);
            v.place(p, r);
            let (mut idx, mut t, mut hit, mut max_off) = ((tn.start + n - 40) % n, 0.0f32, 0.0f32, 0.0f32);
            while (idx + n - tn.start) % n < tn.len + 20 || (idx + n - tn.start) % n > n / 2 {
                let s = v.state();
                let dist = |i: usize| { let c = w.centerline[i % n]; Vec3::new(c.x - s.pos.x, 0.0, c.z - s.pos.z).length() };
                while dist(idx + 1) < dist(idx) { idx = (idx + 1) % n; }
                let c = w.centerline[(idx + 4 + (s.speed_kmh / 3.6 * 0.4) as usize) % n];
                let local = s.rot.inverse() * (c - s.pos);
                let err = 75.0 - s.speed_kmh;
                let inp = Input { throttle: (err * 0.1).clamp(0.0, 1.0), brake: (-err * 0.05).clamp(0.0, 1.0), steer: (local.x.atan2(-local.z) * 3.0).clamp(-1.0, 1.0), ..Default::default() };
                for _ in 0..10 {
                    v.step(DT, &inp, &w);
                    let near: Vec<_> = w.solids_near(v.pos.x, v.pos.z).copied().collect();
                    v.collide(near.iter());
                    hit = hit.max(v.impact);
                    t += DT;
                }
                if tn.contains(idx, n) { max_off = max_off.max(dist(idx)); }
                assert!(finite(&v) && t < 60.0, "{}: stuck before the tunnel exit", st.name);
            }
            println!("{}: through the tunnel in {t:.1} s, {:.0} km/h, {max_off:.1} m off centre, hardest knock {hit:.1} m/s", st.name, v.state().speed_kmh);
            assert!(hit < 1.0, "{}: hit the tunnel", st.name);
            assert!((v.quat * Vec3::Y).y > 0.9);

            // straight into the wall halfway along
            let mid = tn.start + tn.len / 2;
            let (p, r) = w.pose_at(mid);
            let mut v = Vehicle::new(&def, p);
            v.place(p, r * Quat::from_rotation_y(1.2));
            set_speed(&mut v, 12.0, 2);
            let mut furthest = 0.0f32;
            for _ in 0..3000 {
                v.step(DT, &Input::default(), &w);
                let near: Vec<_> = w.solids_near(v.pos.x, v.pos.z).copied().collect();
                v.collide(near.iter());
                // sideways from the road, wherever along the tunnel the car has slid to
                let off = tn.path.windows(2).map(|q| {
                    let (a, d) = (glam::Vec2::new(q[0].x, q[0].z), glam::Vec2::new(q[1].x - q[0].x, q[1].z - q[0].z));
                    let p = glam::Vec2::new(v.pos.x, v.pos.z);
                    (p - (a + d * ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0))).length()
                }).fold(f32::MAX, f32::min);
                furthest = furthest.max(off);
            }
            println!("  into the wall: got {furthest:.1} m from the centre");
            assert!(furthest < crate::world::TUNNEL_HALF, "{}: drove through the tunnel wall", st.name);
        }
    }
}

/// Flooring it from a standstill lights up the driven tyres (revs up, wheels spin) instead of
/// bogging down, and the car still gets going on every surface.
#[test]
fn floored_launch_spins_the_tyres() {
    use crate::world::{SURF_ASPHALT, SURF_GRAVEL, SURF_MUD, SURF_SNOW};
    for e in std::fs::read_dir("assets/cars").unwrap() {
        let def = CarDef::load(&e.unwrap().path().to_string_lossy()).unwrap();
        for s in [SURF_GRAVEL, SURF_ASPHALT, SURF_MUD, SURF_SNOW] {
            let g = Patch(s, 1.0);
            let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
            run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, &g, 1.0);
            let (mut spin, mut rpm) = (0.0f32, 0.0f32);
            for _ in 0..1000 {
                v.step(DT, &Input { throttle: 1.0, ..Default::default() }, &g);
                let st = v.state();
                spin = spin.max(st.wheels.iter().map(|w| w.slip_ratio).fold(0.0, f32::max));
                rpm = rpm.max(st.rpm);
            }
            let kmh = v.state().speed_kmh;
            println!("{} on {s}: 1 s floored: peak slip {spin:.2}, peak {rpm:.0} rpm, {kmh:.0} km/h", def.name);
            // the converter lets the engine flare to its stall speed
            assert!(rpm > 2000.0, "{} bogged on {s}: {rpm} rpm", def.name);
            assert!(kmh > 2.0, "{} did not move on {s}", def.name);
            if s != SURF_ASPHALT {
                assert!(spin > 0.3 || def.drivetrain.layout == crate::car_def::DriveLayout::AWD, "{} no wheelspin on {s}: {spin}", def.name);
            }
        }
    }
}

/// With ABS the front tyres keep enough grip to turn under full braking.
#[test]
fn abs_steers_while_braking() {
    let def = rally();
    let g = Patch(crate::world::SURF_GRAVEL, 1.0);
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, &g, 0.5);
    set_speed(&mut v, 80.0 / 3.6, 3);
    let h0 = Mat3::from_quat(v.quat).z_axis;
    run(&mut v, &Input { brake: 1.0, steer: 1.0, ..Default::default() }, &g, 1.2);
    let turned = h0.angle_between(Mat3::from_quat(v.quat).z_axis).to_degrees();
    let kmh = v.state().speed_kmh;
    println!("80 km/h, full brake + full lock for 1.2 s: turned {turned:.0} deg, now {kmh:.0} km/h");
    assert!(turned > 12.0, "only turned {turned} deg");
    assert!(kmh < 65.0, "barely slowed: {kmh}");
}

/// Two cars as two multiplayer games see them: each sees the other 60 ms late and moves only
/// itself. Whichever sees the crash first works out the bounce for both and sends the other its
/// share, which arrives 60 ms later; for a moment after a crash neither bounces off the other again.
/// A rear-ends B at 15 m/s: B is shoved forward, A slows, they don't sink into each other.
#[test]
fn cars_bump_each_other() {
    let def = rally();
    let g = FlatGround;
    let y = def.body.cg_height;
    let mut a = Vehicle::new(&def, Vec3::new(0.0, y, 0.0));
    let mut b = Vehicle::new(&def, Vec3::new(0.0, y, -9.0));
    run(&mut a, &Input::default(), &g, 0.5);
    run(&mut b, &Input::default(), &g, 0.5);
    set_speed(&mut a, 15.0, 2);
    let half = (def.body.size[0] * 0.5, def.body.size[2] * 0.5);
    let zc = -a.c.a + a.c.wb * 0.5;
    let body = |v: &Vehicle| (v.pos + v.quat * Vec3::new(0.0, 0.0, zc), v.quat, v.vel);
    const LAG: usize = 60;
    let (mut seen_a, mut seen_b) = (std::collections::VecDeque::new(), std::collections::VecDeque::new());
    // bumps on their way: (arrives at step, velocity change)
    let (mut to_a, mut to_b): (Vec<(usize, Vec3)>, Vec<(usize, Vec3)>) = (Vec::new(), Vec::new());
    let (mut cool_a, mut cool_b) = (0.0f32, 0.0f32);
    let mut closest = f32::MAX;
    let mut first: Option<usize> = None;
    let mut after = (0.0, 0.0);
    for i in 0..2000 {
        seen_a.push_back(body(&a));
        seen_b.push_back(body(&b));
        let (la, lb) = (seen_a[seen_a.len().saturating_sub(LAG + 1)], seen_b[seen_b.len().saturating_sub(LAG + 1)]);
        a.step(DT, &Input::default(), &g);
        b.step(DT, &Input::default(), &g);
        cool_a -= DT;
        cool_b -= DT;
        for (v, inbox, cool) in [(&mut a, &mut to_a, &mut cool_a), (&mut b, &mut to_b, &mut cool_b)] {
            inbox.retain(|&(t, dv)| {
                if t == i {
                    v.vel += dv;
                    *cool = 0.3;
                }
                t > i
            });
        }
        if let Some(dv) = a.collide_car(lb.0, lb.1, lb.2, half, def.body.mass, cool_a <= 0.0) {
            cool_a = 0.3;
            to_b.push((i + LAG, dv));
        }
        if let Some(dv) = b.collide_car(la.0, la.1, la.2, half, def.body.mass, cool_b <= 0.0) {
            cool_b = 0.3;
            to_a.push((i + LAG, dv));
        }
        if first.is_none() && (a.impact > 0.0 || b.impact > 0.0) {
            first = Some(i);
        }
        a.clear_events();
        b.clear_events();
        closest = closest.min(body(&a).0.distance(body(&b).0));
        if first.is_some_and(|t| i == t + 300) {
            after = (-a.vel.z, -b.vel.z);
        }
    }
    let (va, vb) = after;
    println!("0.3 s after the bump: A {va:.1} m/s, B {vb:.1} m/s, closest centres {closest:.2} m (car {:.2} m long)", def.body.size[2]);
    assert!(finite(&a) && finite(&b));
    assert!(first.is_some(), "never touched");
    assert!(vb > 6.0, "B was not pushed: {vb}");
    assert!(va < 8.0, "A did not slow: {va}");
    assert!(vb > va, "B should be ahead and pulling away: {va} {vb}");
    assert!(closest > def.body.size[2] * 0.85, "drove into each other: {closest}");
    assert!((a.quat * Vec3::Y).y > 0.9 && (b.quat * Vec3::Y).y > 0.9, "a gentle shunt rolled a car");
}

/// The brake pedal is progressive: a light touch trails the brakes, the last part of the travel
/// does the real stopping.
#[test]
fn brake_pedal_is_progressive() {
    let def = rally();
    let g = Patch(crate::world::SURF_ASPHALT, 1.0);
    let decel = |p: f32| {
        let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
        run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, &g, 0.5);
        set_speed(&mut v, 80.0 / 3.6, 3);
        run(&mut v, &Input { brake: p, ..Default::default() }, &g, 0.2);
        let v0 = v.vel.length();
        run(&mut v, &Input { brake: p, ..Default::default() }, &g, 0.5);
        (v0 - v.vel.length()) / 0.5 / 9.81
    };
    let (light, half, full) = (decel(0.2), decel(0.5), decel(1.0));
    println!("brake 20%: {light:.2} g, 50%: {half:.2} g, 100%: {full:.2} g");
    assert!(light < 0.25 && half < 0.65 && full > 0.6);
}

/// Rolled over by a rock, the car lands on its roof and slides to a stop on it: it does not fall
/// through the ground, and it is not flung back out when the wheels find the surface again.
#[test]
fn rolled_car_rests_on_its_roof() {
    for (speed, f) in [(18.0f32, "silencina"), (24.0, "silencina")] {
        let def = CarDef::load(&format!("assets/cars/silencina.toml")).unwrap();
        let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
        set_speed(&mut v, speed, 3);
        v.vel = Vec3::new(speed, 0.0, 0.0);
        for w in v.wheels.iter_mut() { w.omega = 0.0; }
        let rock = [(6.0f32, 0.0f32, 0.45f32, 0.5f32)];
        let (mut low, mut fast_late, mut scraped) = (f32::MAX, 0.0f32, 0.0f32);
        for k in 0..8000 {
            v.step(DT, &Input::default(), &FlatGround);
            v.collide(rock.iter());
            scraped = scraped.max(v.state().scrape);
            v.clear_events();
            assert!(finite(&v));
            low = low.min(v.pos.y);
            if k > 3000 { fast_late = fast_late.max(v.vel.length()); }
        }
        let up = (v.quat * Vec3::Y).y;
        println!("{f} at {speed} m/s: lowest CG {low:.2} m, ends up {up:.2} at {:.2} m, speed after 3 s at most {fast_late:.1}, scrape {scraped:.0}", v.pos.y);
        assert!(low > 0.3, "{f}: fell into the ground ({low})");
        assert!(fast_late < 0.35 * speed, "{f}: flung about after the roll ({fast_late} m/s)");
    }
}

/// Flat ground strewn with stones, felt the way the stages feel them.
struct Stony(crate::world::Stones);
impl Ground for Stony {
    fn height(&self, x: f32, z: f32) -> f32 { self.0.at(x, z).0 }
    fn normal(&self, x: f32, z: f32) -> Vec3 { self.0.tilt(Vec3::Y, x, z) }
    fn grip(&self, _: f32, _: f32) -> f32 { crate::world::SURF_GRIP[0] }
    fn body_height(&self, x: f32, z: f32) -> f32 { 0.5 * self.0.at(x, z).0 }
}

/// Speed kept and worst tilt driving straight at 72 km/h with one wheel (or the middle of the car)
/// over a stone of `scale`, and the hardest knock.
fn over_stone(def: &CarDef, scale: f32, x: f32, speed: f32) -> (f32, f32, f32) {
    let g = Stony(crate::world::Stones::new(&[(Vec3::new(x, 0.0, -14.0), scale, 0.0)]));
    let mut v = Vehicle::new(def, Vec3::new(0.0, def.body.cg_height, 0.0));
    set_speed(&mut v, speed, 3);
    // hold the speed it had, as a driver would: compare against the same run with no stone
    let base = Input { throttle: 0.35, ..Default::default() };
    let inp = base;
    let mut free = Vehicle::new(def, Vec3::new(0.0, def.body.cg_height, 0.0));
    set_speed(&mut free, speed, 3);
    let (mut worst, mut knock) = (0.0f32, 0.0f32);
    for _ in 0..2500 {
        // the driver keeps it pointing down the road
        let head = v.quat * Vec3::new(0.0, 0.0, -1.0);
        let steer = (head.x * 4.0 + v.pos.x * 0.15 + v.vel.x * 0.1).clamp(-1.0, 1.0);
        let inp = Input { steer: -steer, ..inp };
        v.step(DT, &inp, &g);
        free.step(DT, &base, &FlatGround);
        knock = knock.max(v.impact);
        v.clear_events();
        worst = worst.max(1.0 - (v.quat * Vec3::Y).y);
        assert!(finite(&v));
    }
    (v.vel.length() / free.vel.length(), worst, knock)
}

/// A small stone is driven over: the wheel rides up it on the suspension and the car keeps its
/// speed (it used to act like a wall and stop the car dead). A bigger one is a real jolt, but
/// still not a crash.
#[test]
fn small_rocks_are_driven_over() {
    for f in ["silencina"] {
        let def = CarDef::load(&format!("assets/cars/silencina.toml")).unwrap();
        let track = def.body.size[0] * 0.5 - 0.15;
        for (scale, x) in [(0.4f32, track), (0.6, track), (0.6, 0.0), (0.8, track), (0.9, track), (0.9, 0.0)] {
            let (kept, tilt, knock) = over_stone(&def, scale, x, 20.0);
            println!("{f}: stone {:.2} m tall {}: keeps {:.0}% of its speed, worst tilt {tilt:.2}, knock {knock:.1} m/s", scale * 0.58, if x == 0.0 { "under the middle" } else { "under a wheel" }, kept * 100.0);
            assert!(kept > 0.93, "{f}: a {scale} stone took too much speed ({kept})");
            assert!(tilt < 0.15, "{f}: a {scale} stone nearly rolled the car ({tilt})");
        }
    }
}

/// In the air, a fresh press of brake lifts the nose and throttle drops it, steering turns the car
/// and steering with the handbrake rolls it. A pedal held from take-off does nothing, nor does
/// anything on the ground.
#[test]
fn mid_air_adjusting() {
    let def = rally();
    let fly = |held: Input, press: Input| {
        let mut v = Vehicle::new(&def, Vec3::new(0.0, 30.0, 0.0));
        set_speed(&mut v, 20.0, 3);
        v.vel.y = 0.0;
        // take off holding `held`, then after 0.3 s switch to `press`
        v.air_hold = [held.throttle, held.brake, held.steer];
        for k in 0..900 {
            v.step(DT, if k < 300 { &held } else { &press }, &FlatGround);
        }
        (v.quat * Vec3::new(0.0, 0.0, -1.0), v.quat * Vec3::X)
    };
    let none = Input::default();
    let (f0, r0) = fly(none, none);
    let (f_brake, _) = fly(none, Input { brake: 1.0, ..none });
    let (f_thr, _) = fly(none, Input { throttle: 1.0, ..none });
    let (f_held, _) = fly(Input { throttle: 1.0, ..none }, Input { throttle: 1.0, ..none });
    let (f_right, _) = fly(none, Input { steer: 1.0, ..none });
    let (_, r_roll) = fly(none, Input { steer: 1.0, handbrake: 1.0, ..none });
    println!("nose: none {:.2}, brake {:.2}, throttle {:.2}, held throttle {:.2}; steer right heading x {:.2}; roll right x.y {:.2}", f0.y, f_brake.y, f_thr.y, f_held.y, f_right.x, r_roll.y);
    assert!(f0.y.abs() < 0.05 && r0.y.abs() < 0.05);
    assert!(f_brake.y > 0.4, "brake should lift the nose");
    assert!(f_thr.y < -0.4, "throttle should drop the nose");
    assert!(f_held.y.abs() < 0.05, "throttle held from take-off should do nothing");
    assert!(f_right.x > 0.3, "steering right should turn right");
    assert!(r_roll.y < -0.4, "steer right + handbrake should roll right side down");
    // and it is gentle: half a second of full brake is well short of a flip
    assert!(f_brake.y < 0.85);
}

/// The Rock Garden is a suspension test: far bumpier than an ordinary stage, the wheels working
/// hard and leaving the ground now and then, but a car can still drive a full lap at a fair pace
/// without rolling, rocks and all.
#[test]
fn rock_garden_shakes_but_is_drivable() {
    let drive = |id: &str, f: &str| {
        let def = CarDef::load(&format!("assets/cars/silencina.toml")).unwrap();
        let st = crate::stages::STAGES.iter().find(|s| s.id == id).unwrap();
        let w = crate::world::World::generate_with(st.seed, st.layout());
        let (p, r) = w.spawn();
        let mut v = Vehicle::new(&def, p);
        v.place(p, r);
        let n = w.centerline.len();
        let (mut idx, mut travelled, mut t) = (0usize, 0usize, 0.0f32);
        let (mut min_up, mut air, mut work, mut samples, mut hit, mut dmg) = (1.0f32, 0u32, 0.0f32, 0u32, 0.0f32, 0.0f32);
        while travelled < n && t < 400.0 {
            let s = v.state();
            let dist = |i: usize| { let c = w.centerline[i % n]; Vec3::new(c.x - s.pos.x, 0.0, c.z - s.pos.z).length() };
            while dist(idx + 1) < dist(idx) { idx = (idx + 1) % n; travelled += 1; }
            let c = w.centerline[(idx + 4 + (s.speed_kmh / 3.6 * 0.4) as usize) % n];
            let local = s.rot.inverse() * (c - s.pos);
            let err = 65.0 - s.speed_kmh;
            let inp = Input { throttle: (err * 0.1).clamp(0.0, 1.0), brake: (-err * 0.05).clamp(0.0, 1.0), steer: (local.x.atan2(-local.z) * 3.0).clamp(-1.0, 1.0), ..Default::default() };
            for _ in 0..10 {
                v.step(DT, &inp, &w);
                let near: Vec<_> = w.solids_near(v.pos.x, v.pos.z).copied().collect();
                v.collide(near.iter());
                t += DT;
            }
            // the game takes the hardest knock each frame (here every 10 ms) as damage
            hit = hit.max(v.impact);
            if v.impact > 3.0 { dmg += ((v.impact - 3.0) / 32.0).min(0.6); }
            v.clear_events();
            assert!(finite(&v));
            if t > 3.0 {
                let s = v.state();
                min_up = min_up.min((s.rot * Vec3::Y).y);
                if s.wheels.iter().all(|w| !w.on_ground) { air += 1; }
                work += s.wheels.iter().map(|w| w.susp_vel.abs()).sum::<f32>() * 0.25;
                samples += 1;
            }
        }
        let work = work / samples.max(1) as f32;
        println!("{id} with the {f}: {:.0}% of a lap in {t:.0} s, suspension speed {work:.2} m/s avg, airborne {:.1}%, lowest up {min_up:.2}, hardest knock {hit:.1}, damage {dmg:.2}", travelled as f32 / n as f32 * 100.0, air as f32 / samples.max(1) as f32 * 100.0);
        (travelled >= n, work, min_up, dmg)
    };
    let (_, calm, _, _) = drive("stage1", "rally");
    for f in ["silencina"] {
        let (done, work, up, dmg) = drive("rocks", f);
        assert!(done, "{f}: did not finish the Rock Garden");
        assert!(up > 0.5, "{f}: rolled on the Rock Garden");
        // bumpers clip the bumps and the floor grounds out, but a lap at a steady pace is no wreck
        assert!(dmg < 1.6, "{f}: a lap of the Rock Garden wrecks the car ({dmg})");
        assert!(work > 4.0 * calm, "{f}: the Rock Garden should work the suspension far harder ({work} vs {calm})");
    }
}

/// A car that runs wide into a guardrail is held on the road, not launched over it or let through.
#[test]
fn guardrails_hold_the_car() {
    let def = rally();
    let mut tried = 0;
    for st in crate::stages::STAGES.iter() {
        let w = crate::world::World::generate_with(st.seed, st.layout());
        let n = w.centerline.len();
        for g in w.guardrails.iter().filter(|g| g.pts.len() > 20).take(2) {
            let q = g.pts[g.pts.len() / 2];
            let i = (0..n).min_by(|&a, &b| (w.centerline[a] - q).length().total_cmp(&(w.centerline[b] - q).length())).unwrap();
            let (p, r) = w.pose_at(i);
            let out = g.out[g.pts.len() / 2];
            // turned 35 degrees towards the rail at 60 km/h
            let fwd = r * -Vec3::Z;
            let turn = if fwd.cross(out).y > 0.0 { 0.6 } else { -0.6 };
            let mut v = Vehicle::new(&def, p);
            v.place(p, r * Quat::from_rotation_y(turn));
            set_speed(&mut v, 16.7, 3);
            v.vel = v.quat * Vec3::new(0.0, 0.0, -16.7);
            let mut furthest = 0.0f32;
            for _ in 0..3000 {
                v.step(DT, &Input { brake: 0.3, ..Default::default() }, &w);
                let near: Vec<_> = w.solids_near(v.pos.x, v.pos.z).copied().collect();
                v.collide(near.iter());
                let off = (v.pos - w.centerline[i]).dot(out);
                furthest = furthest.max(off);
                assert!(finite(&v), "{}: blew up", st.name);
            }
            println!("{}: into the guardrail, got {furthest:.1} m out (rail at {:.1})", st.name, crate::world::RAIL_OFF);
            assert!(furthest < crate::world::RAIL_OFF + 0.3, "{}: went through the guardrail", st.name);
            tried += 1;
        }
    }
    assert!(tried > 5);
}

/// The Theoyota Silencina (a worn-out 2009 minivan) has to feel like one: slow, heavy, leaning.
#[test]
fn silencina_is_a_bad_car() {
    let def: CarDef = toml::from_str(include_str!("../../assets/cars/silencina.toml")).expect("silencina.toml");
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    run(&mut v, &Input { handbrake: 1.0, ..Default::default() }, &g, 3.0);
    assert!(finite(&v));
    let inp = Input { throttle: 1.0, ..Default::default() };
    let (mut t, mut t60) = (0.0, 0.0);
    while v.state().speed_kmh < 100.0 && t < 40.0 {
        v.step(DT, &inp, &g);
        t += DT;
        if t60 == 0.0 && v.state().speed_kmh >= 60.0 { t60 = t; }
    }
    { let st = v.state(); println!("silencina dbg: {:.0} km/h gear {} rpm {:.0} t {t:.1}", st.speed_kmh, st.gear, st.rpm); }
    println!("silencina 0-60: {t60:.2} s, 0-100: {t:.2} s");
    assert!(t > 10.5 && t < 20.0, "0-100 = {t}");
    run(&mut v, &inp, &g, 120.0);
    let top = v.state().speed_kmh;
    println!("silencina top speed {top:.0} km/h");
    assert!(top > 140.0 && top < 190.0, "top speed {top}");
    assert!(finite(&v));
}

/// The game steps the van every 4 ms (`PHYSICS_DT` in main.rs). At that step it must behave like it
/// does at 1 ms: same settling, same acceleration, same cornering, no blow-ups.
#[test]
fn game_step_matches_fine_step() {
    let def = rally();
    let g = FlatGround;
    let go = |dt: f32| {
        let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
        let n = (3.0 / dt) as usize;
        for _ in 0..n { v.step(dt, &Input { handbrake: 1.0, ..Default::default() }, &g); }
        let rest = v.state().pos.y;
        let full = Input { throttle: 1.0, ..Default::default() };
        for _ in 0..(8.0 / dt) as usize { v.step(dt, &full, &g); }
        let kmh = v.state().speed_kmh;
        // then a hard swerve at speed
        for i in 0..(4.0 / dt) as usize {
            let steer = if (i as f32 * dt) < 1.0 { 0.0 } else if ((i as f32 * dt) as i32) % 2 == 1 { 1.0 } else { -1.0 };
            v.step(dt, &Input { throttle: 0.5, steer, ..Default::default() }, &g);
            assert!(finite(&v), "blew up at dt {dt}");
        }
        (rest, kmh, (v.state().rot * Vec3::Y).y)
    };
    let (r1, k1, u1) = go(0.001);
    let (r4, k4, u4) = go(0.004);
    println!("1 ms: rest {r1:.3} m, {k1:.1} km/h after 8 s, up {u1:.2}; 4 ms: rest {r4:.3} m, {k4:.1} km/h, up {u4:.2}");
    assert!((r1 - r4).abs() < 0.004, "ride height differs");
    assert!((k1 - k4).abs() < 3.0, "acceleration differs: {k1} vs {k4}");
    assert!(u4 > 0.9, "swerve at 4 ms rolled the van");
}

/// Parked, the van goes to sleep and stays exactly where it is; a pedal wakes it.
#[test]
fn parked_van_sleeps_and_wakes() {
    let def = rally();
    let g = FlatGround;
    let mut v = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    for _ in 0..2000 { v.step(0.004, &Input::default(), &g); }
    assert!(!v.asleep(), "an automatic left in gear creeps");
    for _ in 0..2000 { v.step(0.004, &Input { handbrake: 1.0, ..Default::default() }, &g); }
    assert!(v.asleep(), "should be asleep on the handbrake");
    let p = v.state().pos;
    for _ in 0..500 { v.step(0.004, &Input::default(), &g); }
    assert_eq!(v.state().pos, p, "a sleeping van does not move");
    for _ in 0..250 { v.step(0.004, &Input { throttle: 1.0, ..Default::default() }, &g); }
    assert!(!v.asleep() && v.state().speed_kmh > 3.0, "throttle wakes it");
    v.nudge(Vec3::ZERO);
    let mut v2 = Vehicle::new(&def, Vec3::new(0.0, def.body.cg_height, 0.0));
    for _ in 0..2000 { v2.step(0.004, &Input { handbrake: 1.0, ..Default::default() }, &g); }
    v2.nudge(Vec3::new(3.0, 0.0, 0.0));
    v2.step(0.004, &Input::default(), &g);
    assert!(!v2.asleep() && v2.state().vel.x > 1.0, "a shove wakes it");
}
