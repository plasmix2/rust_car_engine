//! `cargo test --release` also renders every scenario to target/audio/*.wav.
use super::dsp::Rng;
use super::*;
use std::f32::consts::TAU;

const SR: f32 = 48000.0;

fn car(name: &str) -> CarDef {
    CarDef::load(&format!("{}/assets/cars/{name}.toml", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn clips(sr: f32) -> Vec<Vec<f32>> {
    voice::load_clips("assets/audio", sr)
}

/// Car rolling on gravel at `v` m/s.
fn rolling(v: f32) -> VehicleState {
    let mut s = VehicleState { speed_kmh: v * 3.6, rpm: 1100.0, gear: if v > 0.5 { 1 } else { 0 }, ..Default::default() };
    for w in s.wheels.iter_mut() {
        w.on_ground = true;
        w.load = 3100.0;
    }
    s
}
/// Rally car at `v` m/s, full throttle in a sensible gear.
fn driving(v: f32, throttle: f32) -> VehicleState {
    let mut s = rolling(v);
    let ratios = [3.30, 2.25, 1.68, 1.33, 1.08, 0.90];
    for (g, r) in ratios.iter().enumerate() {
        s.gear = g as i32 + 1;
        s.rpm = (v / 0.325 * r * 3.9 * 60.0 / TAU).max(1100.0);
        if s.rpm < 6800.0 {
            break;
        }
    }
    s.throttle = throttle;
    s.engine_load = throttle;
    s.boost = if s.rpm > 3000.0 { throttle } else { 0.2 * throttle };
    s
}

#[derive(Clone, Copy)]
struct Opt {
    solo: u32,
    sr: f32,
    raw: bool,
    /// load the recorded effects in assets/audio/sfx
    rec: bool,
}
const ALL: Opt = Opt { solo: !0, sr: SR, raw: false, rec: false };
fn solo(bits: u32) -> Opt {
    Opt { solo: bits, raw: true, ..ALL }
}

/// Run the game-side logic at 60 fps and the mixer for `secs`; `f(t)` gives state, surroundings and extra events.
fn run(car: &CarDef, secs: f32, o: Opt, mut f: impl FnMut(f32) -> (VehicleState, Env, Vec<Event>)) -> Vec<f32> {
    let mut m = Mixer::new(car, o.sr, clips(o.sr));
    m.solo = o.solo;
    m.raw = o.raw;
    if o.rec {
        m.set_recordings(super::samples::Bank::load(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/audio"), o.sr));
    }
    let mut d = Director::new(car);
    let block = (o.sr / 60.0) as usize;
    let n = (secs * 60.0) as usize;
    let mut out = vec![0.0; n * block * 2];
    for (i, b) in out.chunks_mut(block * 2).enumerate() {
        let (s, e, ev) = f(i as f32 / 60.0);
        let p = d.step(&s, &e, 1.0 / 60.0, &mut |e| m.event(e));
        m.set_params(&p);
        ev.into_iter().for_each(|e| m.event(e));
        m.render(b);
    }
    out
}
fn steady(car: &CarDef, secs: f32, o: Opt, s: VehicleState, e: Env) -> Vec<f32> {
    let x = run(car, secs + 1.0, o, |_| (s, e, vec![]));
    x[(2.0 * o.sr) as usize..].to_vec()
}

fn stats(x: &[f32]) -> (f32, f32) {
    let mut pk = 0.0f32;
    let mut e = 0.0f64;
    for &v in x {
        assert!(v.is_finite());
        pk = pk.max(v.abs());
        e += (v * v) as f64;
    }
    (pk, (e / x.len().max(1) as f64).sqrt() as f32)
}
fn dbfs(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}
fn rms_db(x: &[f32]) -> f32 {
    dbfs(stats(x).1)
}
fn left(x: &[f32]) -> Vec<f32> {
    x.chunks_exact(2).map(|f| f[0]).collect()
}
/// Cheap brightness measure: rms frequency from the first difference.
fn bright_hz(x: &[f32]) -> f32 {
    let l = left(x);
    let d: Vec<f32> = l.windows(2).map(|w| w[1] - w[0]).collect();
    stats(&d).1 / stats(&l).1 * SR / TAU
}

fn write_wav(name: &str, data: &[f32]) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/audio");
    std::fs::create_dir_all(&dir).unwrap();
    let n = (data.len() * 2) as u32;
    let sr = SR as u32;
    let mut b = Vec::with_capacity(44 + data.len() * 2);
    b.extend(b"RIFF");
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(sr.to_le_bytes());
    b.extend((sr * 4).to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    for v in data {
        b.extend(((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(dir.join(format!("{name}.wav")), b).unwrap();
}

// ------------------------------------------------------------------------------------ tests

#[test]
fn bounded_with_random_and_broken_input() {
    for (name, sr) in [("rally", 48000.0), ("rally", 44100.0), ("coupe", 48000.0), ("coupe", 44100.0)] {
        let car = car(name);
        let mut m = Mixer::new(&car, sr, clips(sr));
        let mut r = Rng::new(42);
        let mut buf = vec![0.0; 2 * 400];
        for i in 0..2500 {
            let mut a = [0.0; Params::N];
            for (j, v) in a.iter_mut().enumerate() {
                let x = r.uniform();
                *v = match j {
                    0 => x * 9000.0,
                    5 => x * 80.0,
                    6 => (x * 8.0).floor() - 1.0,
                    18..22 => x * 12000.0,
                    22..26 => x * 25.0,
                    26..30 => (x * 3.0).floor(),
                    _ => x,
                };
                if i % 7 == 0 && r.uniform() < 0.1 {
                    *v = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1e30, 1e30][(r.next_u32() % 5) as usize];
                }
            }
            a[16] = 1.0;
            a[17] = if r.uniform() < 0.02 { 1.0 } else { 0.0 };
            m.set_params(&Params::from_array(&a));
            for _ in 0..r.next_u32() % 3 {
                let x = (r.next_u32() as u64 % 12) << 40 | (r.next_u32() as u64 % 40) << 32 | (r.uniform() * 20.0).to_bits() as u64;
                if let Some(e) = Event::unpack(x) {
                    m.event(e);
                }
            }
            m.render(&mut buf);
            let (pk, _) = stats(&buf);
            assert!(pk <= 0.981, "{name} {sr}: peak {pk}");
        }
    }
}

#[test]
fn odd_buffer_sizes_and_rates() {
    for sr in [22050.0, 44100.0, 96000.0, 192000.0] {
        let mut m = Mixer::new(&car("rally"), sr, vec![]);
        m.set_params(&Params { rpm: 4000.0, throttle: 1.0, load: 1.0, speed: 20.0, master: 1.0, load4: [3000.0; 4], con4: [1.0; 4], ..Default::default() });
        for len in [0usize, 1, 2, 3, 62, 66, 130, 1000, 1001, 20000] {
            let mut b = vec![0.0; len];
            m.render(&mut b);
            assert!(stats(&b).0 <= 0.981);
        }
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "slow: use --release")]
fn engine_pitch_follows_rpm() {
    for name in ["rally", "coupe"] {
        let car = car(name);
        for rpm in [1500.0f32, 2500.0, 4000.0, 5500.0, 7000.0] {
            let s = VehicleState { rpm, throttle: 1.0, engine_load: 1.0, ..Default::default() };
            let x = left(&steady(&car, 1.0, solo(layer::ENGINE), s, Env::default()));
            let lvl = rms_db(&x);
            let fire = rpm / 60.0 * car.engine.cylinders as f32 / 2.0;
            // the sound repeats every 720 degrees of crank
            let ac = |lag: usize| -> f32 { x[..24000].iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f32>() };
            let t = SR / fire * car.engine.cylinders as f32;
            let best = ((0.94 * t) as usize..(1.06 * t) as usize + 1).max_by(|&a, &b| ac(a).total_cmp(&ac(b))).unwrap();
            let err = (best as f32 / t - 1.0).abs();
            let cyc = ac(best) / ac(0);
            // and the firing frequency with its multiples stands far above the gaps between orders
            let pow = |f: f32| -> f32 {
                let (mut a, mut b) = (0.0f32, 0.0f32);
                for (i, v) in x[..24000].iter().enumerate() {
                    let (s, c) = (TAU * f * i as f32 / SR).sin_cos();
                    a += v * c;
                    b += v * s;
                }
                a * a + b * b
            };
            let on: f32 = [1.0, 2.0, 3.0].iter().map(|k| pow(fire * k)).sum();
            let off: f32 = [1.11, 2.11, 3.11].iter().map(|k| pow(fire * k)).sum();
            let sep = 10.0 * (on / off).log10();
            println!("{name} {rpm} rpm: cycle {:.2} Hz, measured {:.2} Hz, correlation {cyc:.2}, firing orders {sep:.0} dB above gaps, {lvl:.1} dBFS", SR / t, SR / best as f32);
            assert!(err < 0.01, "{name} {rpm}: {err}");
            assert!(cyc > 0.4 && sep > 15.0);
        }
    }
}

#[test]
fn engine_load_and_rpm_change_level_and_colour() {
    let car = car("rally");
    let e = |rpm, thr| {
        let s = VehicleState { rpm, throttle: thr, engine_load: thr, ..Default::default() };
        let x = steady(&car, 2.0, solo(layer::ENGINE), s, Env::default());
        (rms_db(&x), bright_hz(&x))
    };
    let (idle, on_lo, on_hi, off_hi) = (e(1100.0, 0.0), e(3000.0, 1.0), e(6500.0, 1.0), e(6500.0, 0.0));
    println!("engine dB/brightness Hz: idle {idle:?} 3000on {on_lo:?} 6500on {on_hi:?} 6500off {off_hi:?}");
    assert!(on_hi.0 > off_hi.0 + 4.0);
    assert!(on_hi.0 > idle.0 + 5.0);
    assert!(on_hi.1 > 1.3 * off_hi.1 || on_hi.0 > off_hi.0 + 8.0);
}

#[test]
fn slow_rolling_is_sparse_fast_rolling_is_a_roar() {
    let car = car("rally");
    let t = |v| {
        let x = steady(&car, 4.0, solo(layer::TIRES), rolling(v), Env::default());
        let (pk, rms) = stats(&x);
        // share of 5 ms windows that hold hardly any energy
        let l = left(&x);
        let win: Vec<f32> = l.chunks(240).map(|c| stats(c).1).collect();
        let quiet = win.iter().filter(|&&w| w < 0.25 * rms).count() as f32 / win.len() as f32;
        println!("tyres {v} m/s: {:.1} dBFS peak {:.1} crest {:.1} dB, quiet windows {:.0}%, {:.0} Hz", dbfs(rms), dbfs(pk), dbfs(pk / rms), 100.0 * quiet, bright_hz(&x));
        (dbfs(rms), dbfs(pk / rms), quiet, bright_hz(&x))
    };
    let (slow, mid, fast) = (t(1.0), t(8.0), t(30.0));
    let still = steady(&car, 1.0, solo(layer::TIRES), rolling(0.0), Env::default());
    assert!(rms_db(&still) < -90.0);
    assert!(slow.1 > 22.0, "slow crest {}", slow.1);
    assert!(slow.2 > 0.4);
    assert!(fast.1 < 17.0, "fast crest {}", fast.1);
    assert!(fast.2 < 0.02);
    assert!(mid.0 > slow.0 + 4.0 && fast.0 > mid.0 + 4.0);
    assert!(t(15.0).3 < fast.3, "brighter with speed");
}

#[test]
fn surfaces_and_sliding_differ() {
    let car = car("rally");
    let t = |surf: u8, slip: f32, wet: f32| {
        let mut s = rolling(15.0);
        for w in s.wheels.iter_mut() {
            w.surface = surf;
            w.slip_speed = slip;
        }
        let x = steady(&car, 3.0, solo(layer::TIRES), s, Env { wet, ..Default::default() });
        println!("15 m/s surface {surf} slip {slip} wet {wet}: {:.1} dBFS, {:.0} Hz", rms_db(&x), bright_hz(&x));
        (rms_db(&x), bright_hz(&x))
    };
    let (gravel, dirt, grass) = (t(0, 0.0, 0.0), t(1, 0.0, 0.0), t(2, 0.0, 0.0));
    let (slide, wet) = (t(0, 8.0, 0.0), t(0, 0.0, 1.0));
    assert!(grass.0 < gravel.0 - 3.0);
    assert!(dirt.1 < gravel.1);
    assert!(slide.0 > gravel.0 + 3.0);
    assert!(wet.0 > gravel.0 + 1.0 && wet.1 > gravel.1);
    // tarmac: quieter rolling than gravel, but the tyres squeal when they slide or spin
    let (tarmac, squeal, spin) = (t(3, 0.0, 0.0), t(3, 6.0, 0.0), t(3, 2.5, 0.0));
    assert!(tarmac.0 < gravel.0 - 2.0);
    assert!(squeal.0 > tarmac.0 + 6.0 && spin.0 > tarmac.0 + 2.0);
    // snow: duller than gravel
    let snow = t(5, 0.0, 0.0);
    assert!(snow.1 < gravel.1);
}

/// The new effects can be heard: tunnel echo, ABS chatter, bridge planks.
#[test]
fn tunnel_abs_and_bridge_are_heard() {
    let car = car("rally");
    let lv = |o: Opt, s: VehicleState, e: Env| rms_db(&steady(&car, 3.0, o, s, e));
    let (open, tunnel) = (lv(ALL, driving(20.0, 1.0), Env::default()), lv(ALL, driving(20.0, 1.0), Env { tunnel: 1.0, ..Default::default() }));
    let braking = |abs: f32| { let mut s = rolling(15.0); s.brake = 1.0; s.abs = abs; lv(solo(layer::BODY), s, Env::default()) };
    let (no_abs, abs) = (braking(0.0), braking(1.0));
    let (road, deck) = (lv(solo(layer::TIRES), rolling(8.0), Env::default()), lv(solo(layer::TIRES), rolling(8.0), Env { bridge: 1.0, ..Default::default() }));
    println!("open {open:.1} / tunnel {tunnel:.1} dBFS; braking {no_abs:.1} / with ABS {abs:.1}; road {road:.1} / bridge {deck:.1}");
    assert!(tunnel > open + 1.5);
    assert!(abs > no_abs + 3.0);
    assert!(deck > road + 2.0);
    // a big crash breaks glass: more high end than a small knock
    let hit = |dv: f32| {
        let x = run(&car, 2.0, solo(layer::BODY), |t| { let mut s = rolling(0.0); if (t - 0.5).abs() < 0.005 { s.impact = dv; } (s, Env::default(), vec![]) });
        bright_hz(&x[(0.5 * SR) as usize * 2..])
    };
    let (knock, smash) = (hit(4.0), hit(14.0));
    // wipers in the rain from the cabin
    let cab = |rain: f32| lv(solo(layer::BODY), rolling(0.0), Env { rain, inside: 1.0, ..Default::default() });
    let (dry_cab, wipers) = (cab(0.0), cab(1.0));
    // mud squelches: darker than gravel
    let mud = { let mut s = rolling(8.0); s.wheels.iter_mut().for_each(|w| w.surface = 4); bright_hz(&steady(&car, 2.0, solo(layer::TIRES), s, Env::default())) };
    let gravel = bright_hz(&steady(&car, 2.0, solo(layer::TIRES), rolling(8.0), Env::default()));
    println!("crash brightness {knock:.0} / {smash:.0} Hz; cabin dry {dry_cab:.1} / wipers {wipers:.1} dBFS; tyres gravel {gravel:.0} / mud {mud:.0} Hz");
    assert!(smash > knock * 1.2);
    assert!(wipers > dry_cab + 3.0);
    assert!(mud < gravel * 0.8);
    // on its roof, the shell grinds along the ground
    let roof = |scrape: f32| { let mut s = rolling(0.0); s.scrape = scrape; lv(solo(layer::BODY), s, Env::default()) };
    let (still, grinding) = (roof(0.0), roof(60000.0));
    println!("roof still {still:.1} / grinding {grinding:.1} dBFS");
    assert!(grinding > still + 10.0);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "slow: use --release")]
fn layer_balance() {
    let car = car("rally");
    let dry = Env { forest: 0.7, ..Default::default() };
    let lv = |o: Opt, s: VehicleState, e: Env| rms_db(&steady(&car, 3.0, o, s, e));
    println!("layer RMS dBFS        engine  turbo   gear  tyres   body  world  |  full mix");
    let mut rows = vec![];
    for (name, s, e) in [
        ("idle", rolling(0.0), dry),
        ("crawl 1 m/s", rolling(1.0), dry),
        ("10 m/s full", driving(10.0, 1.0), dry),
        ("30 m/s full", driving(30.0, 1.0), dry),
        ("30 m/s coast", driving(30.0, 0.0), dry),
        ("30 m/s inside", driving(30.0, 1.0), Env { inside: 1.0, ..dry }),
        ("30 m/s rain", driving(30.0, 1.0), Env { rain: 1.0, wet: 1.0, ..dry }),
        ("parked rain inside", rolling(0.0), Env { rain: 1.0, wet: 1.0, inside: 1.0, ..dry }),
    ] {
        let l: Vec<f32> = (0..6).map(|b| lv(solo(1 << b), s, e)).collect();
        let full = steady(&car, 3.0, ALL, s, e);
        println!("{name:20} {:6.1} {:6.1} {:6.1} {:6.1} {:6.1} {:6.1}  | {:6.1} peak {:.2}", l[0], l[1], l[2], l[3], l[4], l[5], rms_db(&full), stats(&full).0);
        rows.push(l);
    }
    for r in &rows[2..4] {
        for k in 1..6 {
            assert!(r[0] > r[k] + 2.0, "engine must lead: {r:?}");
        }
    }
    // co-driver over a ducked engine
    let words = ["hairpin", "left", "caution", "two_hundred", "tightens"];
    let ev = |t: f32| if t < 0.001 { words.iter().map(|w| Event::Voice(voice::word_id(w).unwrap())).collect() } else { vec![] };
    let cut = |x: Vec<f32>| x[(0.3 * SR) as usize * 2..(1.8 * SR) as usize * 2].to_vec();
    let v = cut(run(&car, 2.0, solo(layer::VOICE), |t| (driving(30.0, 1.0), dry, ev(t))));
    let d = cut(run(&car, 2.0, solo(!layer::VOICE), |t| (driving(30.0, 1.0), dry, ev(t))));
    println!("co-driver {:.1} dBFS over ducked car {:.1} dBFS", rms_db(&v), rms_db(&d));
    assert!(rms_db(&v) > rms_db(&d) + 4.0);
}

#[test]
fn every_one_off_is_audible_and_ends() {
    let car = car("rally");
    let all: Vec<(&str, Vec<Event>, f32)> = vec![
        ("bump", vec![Event::Thump(0, 0.7)], 1.0),
        ("bump stop", vec![Event::Bottom(1, 0.8)], 1.0),
        ("landing", vec![Event::Land(0.9)], 1.5),
        ("light crash", vec![Event::Crash(1.5)], 1.5),
        ("heavy crash", vec![Event::Crash(12.0)], 3.0),
        ("handbrake on", vec![Event::Handbrake(true)], 1.0),
        ("handbrake off", vec![Event::Handbrake(false)], 1.0),
        ("driveline clunk", vec![Event::Clunk(0.8)], 1.0),
        ("gear shift", vec![Event::Shift], 1.0),
        ("thunder", vec![Event::Sfx(Sfx::Thunder)], 14.0),
        ("finish", vec![Event::Sfx(Sfx::Finish)], 5.0),
        ("ui tick", vec![Event::Sfx(Sfx::UiTick)], 0.5),
    ];
    let mut pk = std::collections::HashMap::new();
    for (name, ev, secs) in all {
        let o = solo(layer::BODY | layer::WORLD | layer::SFX);
        let x = run(&car, secs + 0.5, o, |t| (VehicleState::default(), Env::default(), if (t - 0.3).abs() < 0.005 { ev.clone() } else { vec![] }));
        let i = (0.29 * SR) as usize * 2;
        let (p, r) = stats(&x[i..]);
        let tail = stats(&x[x.len() - 9600..]).0;
        println!("{name:16} peak {:6.1} dBFS rms {:6.1}, tail {:6.1}", dbfs(p), dbfs(r), dbfs(tail));
        assert!(dbfs(p) > -30.0, "{name} inaudible");
        assert!(dbfs(tail) < dbfs(p) - 25.0, "{name} never ends");
        pk.insert(name, p);
    }
    assert!(pk["heavy crash"] > 1.8 * pk["light crash"]);
    // throttle lift on boost: blow-off flutter
    let x = run(&car, 3.0, solo(layer::TURBO), |t| {
        let on = t < 2.0;
        let s = VehicleState { rpm: 6000.0, throttle: on as u8 as f32, engine_load: on as u8 as f32, boost: if on { 1.0 } else { 0.0 }, ..Default::default() };
        (s, Env::default(), vec![])
    });
    let at = |a: f32, b: f32| rms_db(&x[(a * SR) as usize * 2..(b * SR) as usize * 2]);
    println!("whistle {:.1} dBFS, blow-off {:.1}, after {:.1}", at(1.0, 1.9), at(2.05, 2.4), at(2.9, 3.0));
    assert!(at(2.05, 2.4) > -42.0 && at(2.9, 3.0) < at(2.05, 2.4) - 12.0);
}

#[test]
fn director_events() {
    let car = car("rally");
    let mut d = Director::new(&car);
    let mut ev = vec![];
    let env = Env::default();
    let mut go = |d: &mut Director, s: &VehicleState, ev: &mut Vec<Event>| {
        ev.clear();
        for _ in 0..40 {
            d.step(s, &env, 1.0 / 60.0, &mut |_| {});
        }
        d.step(s, &env, 1.0 / 60.0, &mut |e| ev.push(e));
    };
    let mut s = rolling(10.0);
    s.shift_count = 7;
    go(&mut d, &s, &mut ev);
    assert!(ev.is_empty());
    let mut one = |d: &mut Director, s: &VehicleState| {
        let mut v = vec![];
        d.step(s, &env, 1.0 / 60.0, &mut |e| v.push(e));
        v
    };
    s.shift_count = 8;
    assert_eq!(one(&mut d, &s), vec![Event::Shift]);
    s.handbrake = 1.0;
    assert_eq!(one(&mut d, &s), vec![Event::Handbrake(true)]);
    s.handbrake = 0.0;
    assert_eq!(one(&mut d, &s), vec![Event::Handbrake(false)]);
    s.impact = 5.0;
    s.impact_with = crate::common::hit::ROCK;
    assert!(matches!(one(&mut d, &s)[..], [Event::Crash(a), Event::Impact(crate::common::hit::ROCK, b)] if a > 4.0 && a == b));
    s.impact = 0.0;
    s.wheels[1].susp_vel = 1.5;
    assert!(matches!(one(&mut d, &s)[..], [Event::Thump(1, _)]));
    s.wheels[1].susp_vel = 0.0;
    s.wheels.iter_mut().for_each(|w| w.on_ground = false);
    for _ in 0..30 {
        assert!(one(&mut d, &s).is_empty());
    }
    s.wheels.iter_mut().for_each(|w| w.on_ground = true);
    assert!(matches!(one(&mut d, &s)[..], [Event::Land(_)]));
    s.throttle = 1.0;
    assert_eq!(one(&mut d, &s), vec![Event::Clunk(0.8)]);
}

#[test]
fn ring_params_and_events_round_trip() {
    let sh = Shared::new();
    for round in 0..5 {
        for i in 0..RING + 20 {
            sh.push(Event::Thump((i % 4) as u8, i as f32 * 0.01 + round as f32));
        }
        for i in 0..RING {
            assert_eq!(sh.pop(), Some(Event::Thump((i % 4) as u8, i as f32 * 0.01 + round as f32)));
        }
        assert_eq!(sh.pop(), None);
    }
    for s in [Sfx::CountBeep, Sfx::CountGo, Sfx::Checkpoint, Sfx::Finish, Sfx::NewRecord, Sfx::Thunder, Sfx::ThunderFar, Sfx::UiTick, Sfx::Reset] {
        assert_eq!(Event::unpack(Event::Sfx(s).pack()), Some(Event::Sfx(s)));
    }
    assert_eq!(Event::unpack(Event::Impact(4, 7.5).pack()), Some(Event::Impact(4, 7.5)));
    let p = Params { rpm: 4321.0, paused: 1.0, load4: [1.0, 2.0, 3.0, 4.0], con4: [0.0, 1.0, 0.0, 1.0], ..Default::default() };
    sh.store(&p);
    assert_eq!(sh.load(), p);
}

#[test]
fn co_driver_clips_queue_and_missing_files() {
    let c = clips(SR);
    for (w, x) in voice::WORDS.iter().zip(&c) {
        assert!(x.len() > 4000, "clip {w} missing or too short");
    }
    let mut v = voice::Voice::new(vec![vec![0.5; 100]; 3], 1000.0);
    v.push(2);
    v.push(77); // unknown
    v.push(0);
    assert!((v.pending() - 0.26).abs() < 0.01);
    for _ in 0..50 {
        v.tick();
    }
    v.flush();
    assert!((v.pending() - 0.05).abs() < 0.01);
    for _ in 0..200 {
        v.tick();
    }
    assert!(!v.active());
    // no clips at all
    let mut m = Mixer::new(&car("rally"), SR, vec![]);
    m.event(Event::Voice(3));
    let mut b = [0.0; 64];
    m.render(&mut b);
    assert!(voice::word_id("banana").is_none());
}

#[test]
fn pause_and_master_fade_to_silence() {
    let mut m = Mixer::new(&car("rally"), SR, vec![]);
    let mut p = Params { rpm: 5000.0, throttle: 1.0, load: 1.0, master: 1.0, ..Default::default() };
    let mut b = vec![0.0; 48000];
    m.set_params(&p);
    m.render(&mut b);
    assert!(stats(&b).1 > 0.02);
    p.paused = 1.0;
    m.set_params(&p);
    m.render(&mut b);
    m.render(&mut b);
    assert!(stats(&b).0 < 1e-3);
    p.paused = 0.0;
    m.set_params(&p);
    m.render(&mut b);
    assert!(stats(&b).1 > 0.02);
    p.master = 0.0;
    m.set_params(&p);
    m.render(&mut b);
    m.render(&mut b);
    assert!(stats(&b).0 < 1e-3);
}

#[test]
fn cpu_cost() {
    let mut m = Mixer::new(&car("rally"), SR, clips(SR));
    let mut s = driving(35.0, 1.0);
    s.wheels.iter_mut().for_each(|w| w.slip_speed = 6.0);
    let e = Env { rain: 1.0, wet: 1.0, night: 1.0, forest: 1.0, inside: 0.5, tunnel: 1.0, bridge: 1.0, water: 1.0, shore: 1.0 };
    let mut d = Director::new(&car("rally"));
    let mut b = vec![0.0; 1024];
    let n = 1000;
    let mut blocks = vec![];
    let t = Instant::now();
    for i in 0..n {
        s.impact = if i % 20 == 0 { 8.0 } else { 0.0 };
        s.wheels[i % 4].susp_vel = if i % 9 == 0 { 2.0 } else { 0.0 };
        let p = d.step(&s, &e, 0.0107, &mut |e| m.event(e));
        m.set_params(&p);
        m.event(Event::Voice((i % 30) as u8));
        let t = Instant::now();
        m.render(&mut b);
        blocks.push(t.elapsed().as_secs_f32() / (512.0 / SR));
    }
    blocks.sort_by(f32::total_cmp);
    let load = t.elapsed().as_secs_f32() / (n as f32 * 512.0 / SR);
    println!("CPU, everything at once: {:.2}% of real time (median block {:.2}%)", 100.0 * load, 100.0 * blocks[n / 2]);
    if !cfg!(debug_assertions) {
        assert!(load < 0.15, "audio uses {load} of real time");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "slow: use --release")]
fn render_scenarios() {
    let rally = car("rally");
    let coupe = car("coupe");
    let dry = Env { forest: 0.7, ..Default::default() };
    let none = || Vec::<Event>::new();
    let mut save = |name: &str, x: Vec<f32>| {
        let (pk, rms) = stats(&x);
        println!("{name:18} {:5.1} s  rms {:6.1} dBFS  peak {:6.1} dBFS", x.len() as f32 / 2.0 / SR, dbfs(rms), dbfs(pk));
        assert!(pk <= 0.981 && rms > 1e-4, "{name}");
        write_wav(name, &x);
    };

    // engine alone: idle, pull, limiter, lift
    let rev = |car: &CarDef, t: f32| {
        let (idle, lim) = (car.engine.idle_rpm, car.engine.limiter_rpm);
        let mut s = VehicleState { rpm: idle, ..Default::default() };
        if (2.0..8.0).contains(&t) {
            s.rpm = idle + (lim - idle) * (t - 2.0) / 6.0;
            s.throttle = 1.0;
        } else if (8.0..9.5).contains(&t) {
            let x = (t * 14.0).fract();
            s.rpm = lim - 150.0 * x;
            s.throttle = 1.0;
            s.on_limiter = x > 0.4;
        } else if t >= 9.5 {
            s.rpm = (lim - (t - 9.5) * 2000.0).max(idle);
        }
        s.engine_load = if s.on_limiter { 0.0 } else { s.throttle };
        if car.engine.turbo > 0.0 {
            s.boost = if s.throttle > 0.0 { ((s.rpm - 1800.0) / 2500.0).clamp(0.0, 1.0) } else { 0.0 };
        }
        (s, Env::default(), vec![])
    };
    save("engine_rally", run(&rally, 13.0, ALL, |t| rev(&rally, t)));
    save("engine_coupe", run(&coupe, 13.0, ALL, |t| rev(&coupe, t)));

    // a real pull through the gears with shifts, then lift and brake
    let mut shifts = (0u32, 1i32);
    save(
        "drive",
        run(&rally, 18.0, ALL, |t| {
            let v = if t < 12.0 { 40.0 * (1.0 - (-t / 7.0f32).exp()) } else { (32.0 - (t - 12.0) * 6.0).max(0.0) };
            let mut s = driving(v, if t < 12.0 { 1.0 } else { 0.0 });
            if s.gear != shifts.1 {
                shifts = (shifts.0 + 1, s.gear);
            }
            s.shift_count = shifts.0;
            s.brake = if t > 13.0 { 0.8 } else { 0.0 };
            s.handbrake = if t > 17.0 { 1.0 } else { 0.0 };
            let bump = (t * 3.7).sin() * (t * 11.3).sin();
            for (i, w) in s.wheels.iter_mut().enumerate() {
                w.susp_vel = if v > 1.0 { bump * 1.1 * ((t * 5.0 + i as f32 * 2.0).sin()).max(0.0) } else { 0.0 };
                w.slip_speed = if t < 2.0 { 5.0 - 2.0 * t } else { 0.3 };
            }
            (s, dry, none())
        }),
    );
    save("tyres_crawl_solo", run(&rally, 6.0, solo(layer::TIRES), |_| (rolling(1.0), dry, none())));
    save("crawl", run(&rally, 6.0, ALL, |_| (rolling(1.0), dry, none())));
    save("tyres_30ms_solo", run(&rally, 6.0, solo(layer::TIRES), |_| (rolling(30.0), dry, none())));
    save("tyres_0_to_30_solo", run(&rally, 15.0, solo(layer::TIRES), |t| (rolling(2.0 * t), dry, none())));
    save("gravel_slide", run(&rally, 6.0, ALL, |t| {
        let mut s = driving(16.0, 0.7);
        s.wheels.iter_mut().for_each(|w| w.slip_speed = 8.0 * (0.5 - 0.5 * (t * 1.5).cos()));
        (s, dry, none())
    }));
    save("surfaces", run(&rally, 9.0, solo(layer::TIRES), |t| {
        let mut s = rolling(14.0);
        s.wheels.iter_mut().for_each(|w| w.surface = (t / 3.0) as u8);
        (s, dry, none())
    }));
    save("tarmac_squeal", run(&rally, 8.0, ALL, |t| {
        let mut s = driving(18.0, 0.6);
        s.wheels.iter_mut().for_each(|w| { w.surface = 3; w.slip_speed = 7.0 * (0.5 - 0.5 * (t * 1.2).cos()); });
        (s, dry, none())
    }));
    save("tunnel", run(&rally, 8.0, ALL, |t| (driving(12.0 + 2.0 * t, 1.0), Env { tunnel: if t > 3.0 { 1.0 } else { 0.0 }, ..dry }, none())));
    save("bridge", run(&rally, 6.0, ALL, |t| (driving(12.0, 0.4), Env { bridge: if t > 2.0 { 1.0 } else { 0.0 }, ..dry }, none())));
    save("abs_stop", run(&rally, 5.0, ALL, |t| {
        let mut s = driving((25.0 - 8.0 * t).max(0.0), 0.0);
        s.brake = if t > 0.5 { 1.0 } else { 0.0 };
        s.abs = if t > 0.6 && t < 3.0 { 0.8 } else { 0.0 };
        (s, dry, none())
    }));
    save("glass_crash", run(&rally, 4.0, ALL, |t| { let mut s = driving(15.0, 0.5); if (t - 1.0).abs() < 0.005 { s.impact = 14.0; } (s, dry, none()) }));
    save("mud", run(&rally, 6.0, ALL, |t| { let mut s = driving(6.0 + t, 0.8); s.wheels.iter_mut().for_each(|w| { w.surface = 4; w.slip_speed = if t > 3.0 { 5.0 } else { 0.5 }; }); (s, dry, none()) }));
    save("wipers_rain", run(&rally, 6.0, ALL, |_| (driving(10.0, 0.3), Env { rain: 1.0, wet: 1.0, inside: 1.0, ..dry }, none())));
    save("rollover", run(&rally, 6.0, ALL, |t| {
        let mut s = driving((18.0 - 4.0 * t).max(0.0), 0.0);
        if (t - 0.8).abs() < 0.005 { s.impact = 9.0; }
        if (t - 1.6).abs() < 0.005 { s.impact = 6.0; }
        s.scrape = if t > 1.6 && t < 4.5 { 80000.0 * (4.5 - t) / 2.9 } else { 0.0 };
        if t > 0.8 { s.wheels.iter_mut().for_each(|w| w.on_ground = false); }
        (s, dry, none())
    }));
    save("big_landing", run(&rally, 4.0, ALL, |t| {
        let mut s = driving(20.0, 0.6);
        if (0.5..1.5).contains(&t) { s.wheels.iter_mut().for_each(|w| { w.on_ground = false; w.load = 0.0; }); }
        if (t - 1.5).abs() < 0.02 { s.wheels.iter_mut().for_each(|w| { w.susp_vel = 3.0; w.compression = 0.27; }); }
        (s, dry, none())
    }));
    save("snow", run(&rally, 8.0, ALL, |t| {
        let mut s = driving(4.0 + 2.5 * t, 0.6);
        s.wheels.iter_mut().for_each(|w| { w.surface = 5; w.slip_speed = if t > 5.0 { 6.0 } else { 0.3 }; });
        (s, dry, none())
    }));
    let wet = Env { rain: 1.0, wet: 1.0, forest: 0.7, ..Default::default() };
    save("rain_outside", run(&rally, 8.0, ALL, |t| (if t < 4.0 { rolling(0.0) } else { driving(20.0, 0.6) }, wet, none())));
    save("rain_inside_thunder", run(&rally, 10.0, ALL, |t| {
        (rolling(0.0), Env { inside: 1.0, ..wet }, if (t - 1.0).abs() < 0.005 { vec![Event::Sfx(Sfx::Thunder)] } else { none() })
    }));
    save("cabin", run(&rally, 8.0, ALL, |t| (driving(5.0 + 4.0 * t, 1.0), Env { inside: 1.0, ..dry }, none())));
    let parked = |night: f32| move |_: f32| (VehicleState { rpm: 1100.0, ..rolling(0.0) }, Env { forest: 1.0, night, ..Default::default() }, vec![]);
    save("forest_day", run(&rally, 15.0, Opt { solo: layer::WORLD, ..ALL }, parked(0.0)));
    save("forest_night", run(&rally, 20.0, Opt { solo: layer::WORLD, ..ALL }, parked(1.0)));
    save("body", run(&rally, 14.0, ALL, |t| {
        let mut s = rolling(if t < 8.0 { 10.0 } else { 3.0 });
        let at = |x: f32| (t - x).abs() < 0.005;
        if at(1.0) || at(1.5) { s.wheels[0].susp_vel = 1.0; }
        if at(2.0) { s.wheels[1].susp_vel = 3.0; s.wheels[1].compression = 0.27; }
        if (3.0..3.8).contains(&t) { s.wheels.iter_mut().for_each(|w| w.on_ground = false); }
        if at(5.0) { s.impact = 2.0; }
        if at(6.5) { s.impact = 12.0; }
        if t > 9.0 && t < 11.0 { s.brake = 0.8; }
        if t > 11.5 && t < 12.5 { s.handbrake = 1.0; }
        if t > 13.0 { s.shift_count = 1; }
        (s, dry, none())
    }));
    save("co_driver", run(&rally, 8.0, ALL, |t| {
        let say = |w: &[&str]| w.iter().map(|w| Event::Voice(voice::word_id(w).unwrap())).collect::<Vec<_>>();
        let e = if (t - 0.5).abs() < 0.005 {
            say(&["one_hundred", "hairpin", "left", "tightens", "dont_cut"])
        } else if (t - 4.5).abs() < 0.005 {
            say(&["fifty", "right", "four", "long", "into", "crest"])
        } else {
            none()
        };
        (driving(25.0, 1.0), dry, e)
    }));
    save("sfx", run(&rally, 14.0, Opt { solo: layer::SFX, ..ALL }, |t| {
        let i = (t * 60.0).round() as i32;
        let e = match i {
            0 | 60 | 120 => Some(Sfx::CountBeep),
            180 => Some(Sfx::CountGo),
            300 => Some(Sfx::Checkpoint),
            420 => Some(Sfx::Finish),
            600 => Some(Sfx::NewRecord),
            720 => Some(Sfx::UiTick),
            750 => Some(Sfx::Reset),
            _ => None,
        };
        (VehicleState::default(), Env::default(), e.map(Event::Sfx).into_iter().collect())
    }));
    // horn
    let mut m = Mixer::new(&rally, SR, vec![]);
    m.set_params(&Params { rpm: 1100.0, master: 1.0, horn: 1.0, forest: 1.0, ..Default::default() });
    let mut x = vec![0.0; 96000 * 2];
    m.render(&mut x[..96000]);
    m.set_params(&Params { rpm: 1100.0, master: 1.0, forest: 1.0, ..Default::default() });
    m.render(&mut x[96000..]);
    save("horn", x);
}

/// Recordings in `sfx/` are loaded and play in place of the synthesised crash.
#[test]
fn recordings_replace_synth() {
    let dir = std::env::temp_dir().join(format!("apex_sfx_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sfx")).unwrap();
    // a 440 Hz "recording", 0.5 s, 22.05 kHz 16-bit mono
    let sr0 = 22050u32;
    let pcm: Vec<u8> = (0..sr0 / 2).flat_map(|i| (((i as f32 * 440.0 * TAU / sr0 as f32).sin() * 12000.0) as i16).to_le_bytes()).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + pcm.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(sr0.to_le_bytes());
    wav.extend((sr0 * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((pcm.len() as u32).to_le_bytes());
    wav.extend(&pcm);
    std::fs::write(dir.join("sfx/hit_light_1.wav"), &wav).unwrap();
    let bank = super::samples::Bank::load(&dir.to_string_lossy(), SR);
    assert!(bank.has(super::samples::Kind::HitLight));
    assert!(!bank.has(super::samples::Kind::Glass));
    let car = car("rally");
    let mut m = Mixer::new(&car, SR, vec![]);
    m.set_recordings(bank);
    m.solo = layer::BODY;
    m.raw = true;
    let mut out = vec![0.0; (SR as usize / 2) * 2];
    m.set_params(&Params { master: 1.0, ..Default::default() });
    m.render(&mut out[..1024]);
    m.event(Event::Crash(4.0));
    m.render(&mut out);
    let hz = bright_hz(&out);
    println!("recorded crash: {:.1} dBFS, {hz:.0} Hz", rms_db(&out));
    assert!(rms_db(&out) > -40.0 && (300.0..700.0).contains(&hz), "{hz}");
    std::fs::remove_dir_all(&dir).ok();
}

/// The recordings shipped in assets/audio/sfx all load, and play at about the level of the
/// synthesised sounds they replace (so a crash is not suddenly far louder or quieter).
#[test]
fn shipped_recordings_sit_with_the_synth() {
    let bank = super::samples::Bank::load(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/audio"), SR);
    for (k, name) in super::samples::KINDS {
        assert!(bank.has(k), "no {name} recordings");
    }
    let car = car("rally");
    let ev: Vec<(&str, Event, f32)> = vec![
        ("bump stop", Event::Bottom(1, 0.8), 1.0),
        ("landing soft", Event::Land(0.4), 1.5),
        ("landing hard", Event::Land(1.5), 1.5),
        ("light crash", Event::Crash(1.5), 1.5),
        ("crash", Event::Crash(5.0), 2.0),
        ("heavy crash", Event::Crash(12.0), 3.0),
    ];
    let mut lv = std::collections::HashMap::new();
    for (name, e, secs) in ev {
        let mut r = [0.0; 2];
        for rec in [false, true] {
            let o = Opt { rec, ..solo(layer::BODY) };
            let x = run(&car, secs + 0.5, o, |t| (VehicleState::default(), Env::default(), if (t - 0.3).abs() < 0.005 { vec![e] } else { vec![] }));
            let x = &x[(0.29 * SR) as usize * 2..];
            let (p, rms) = stats(x);
            r[rec as usize] = dbfs(rms);
            println!("{name:13} {}: peak {:6.1} dBFS, rms {:6.1}", if rec { "recorded" } else { "synth   " }, dbfs(p), dbfs(rms));
            if rec {
                write_wav(&format!("rec_{}", name.replace(' ', "_")), x);
            }
        }
        assert!((r[1] - r[0]).abs() < 6.0, "{name}: recorded {:.1} vs synth {:.1} dBFS rms", r[1], r[0]);
        lv.insert(name, r[1]);
    }
    assert!(lv["heavy crash"] > lv["light crash"] + 6.0);
    assert!(lv["landing hard"] > lv["landing soft"] + 6.0);
    // roof / body dragging along the ground
    let scrape = |rec: bool| {
        let mut s = rolling(8.0);
        s.scrape = 12000.0;
        rms_db(&steady(&car, 3.0, Opt { rec, ..solo(layer::BODY) }, s, Env::default()))
    };
    let (synth, rec) = (scrape(false), scrape(true));
    println!("scrape: synth {synth:.1} dBFS, recorded {rec:.1}");
    assert!((rec - synth).abs() < 6.0);
    // tyres on gravel: the recorded bed adds to the synthesised stones without burying them
    let gravel = |rec: bool| rms_db(&steady(&car, 3.0, Opt { rec, ..solo(layer::TIRES) }, rolling(20.0), Env::default()));
    let (synth, both) = (gravel(false), gravel(true));
    println!("gravel at 20 m/s: synth {synth:.1} dBFS, with recording {both:.1}");
    assert!(both > synth + 1.0 && both < synth + 8.0);
    write_wav("rec_gravel", &steady(&car, 4.0, Opt { rec: true, ..ALL }, rolling(20.0), Env::default()));
}

#[test]
fn recorded_weather_snow_and_impacts() {
    use super::samples::{Bank, Kind};
    use crate::common::hit;
    let bank = Bank::load(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/audio"), SR);
    // plenty to pick from, so no two crashes sound alike
    for (k, n) in [(Kind::HitLight, 8), (Kind::HitHeavy, 8), (Kind::HitRock, 4), (Kind::Grind, 6), (Kind::Thunder, 5), (Kind::ThunderFar, 4), (Kind::Snow, 12)] {
        assert!(bank.takes(k) >= n, "{k:?}: only {} takes", bank.takes(k));
    }
    let car = car("rally");
    let rec = |o: Opt| Opt { rec: true, ..o };
    let at = |t: f32, x: f32| (t - x).abs() < 0.005;

    // thunder: the recordings sit about where the synth did, the far ones well below the close ones
    let thunder = |s: Sfx, r: bool| {
        let x = run(&car, 14.0, Opt { rec: r, ..solo(layer::WORLD) }, |t| (rolling(0.0), Env::default(), if at(t, 0.5) { vec![Event::Sfx(s)] } else { vec![] }));
        if r {
            write_wav(&format!("rec_{s:?}").to_lowercase(), &x);
        }
        rms_db(&x)
    };
    let (synth, near, far) = (thunder(Sfx::Thunder, false), thunder(Sfx::Thunder, true), thunder(Sfx::ThunderFar, true));
    println!("thunder: synth {synth:.1} dBFS, recorded close {near:.1}, far {far:.1}");
    assert!((near - synth).abs() < 6.0);
    assert!(far < near - 3.0 && far > near - 18.0);

    // rain: the recording replaces most of the synthesised hiss, at about the same level, in and out
    let wet = Env { rain: 1.0, wet: 1.0, ..Default::default() };
    for inside in [0.0, 1.0] {
        let e = Env { inside, ..wet };
        let synth = rms_db(&steady(&car, 4.0, solo(layer::WORLD), rolling(0.0), e));
        let both = rms_db(&steady(&car, 4.0, rec(solo(layer::WORLD)), rolling(0.0), e));
        println!("rain, inside {inside}: synth {synth:.1} dBFS, with recording {both:.1}");
        assert!((both - synth).abs() < 5.0);
    }
    write_wav("rec_rain_inside", &steady(&car, 6.0, rec(ALL), rolling(0.0), Env { inside: 1.0, ..wet }));

    // snow: the crunches come with speed and sit on top of the synthesised tyres without burying them
    let on_snow = |v: f32, slip: f32| {
        let mut s = rolling(v);
        s.wheels.iter_mut().for_each(|w| { w.surface = 5; w.slip_speed = slip; });
        s
    };
    let (synth, both) = (
        rms_db(&steady(&car, 3.0, solo(layer::TIRES), on_snow(12.0, 0.3), Env::default())),
        rms_db(&steady(&car, 3.0, rec(solo(layer::TIRES)), on_snow(12.0, 0.3), Env::default())),
    );
    println!("snow at 12 m/s: synth {synth:.1} dBFS, with recordings {both:.1}");
    assert!(both > synth + 1.0 && both < synth + 9.0);
    let slow = rms_db(&steady(&car, 3.0, rec(solo(layer::TIRES)), on_snow(2.0, 0.0), Env::default()));
    assert!(slow < both - 6.0, "snow at 2 m/s {slow:.1} vs 12 m/s {both:.1}");
    write_wav("rec_snow", &run(&car, 8.0, rec(ALL), |t| (on_snow(3.0 + 3.0 * t, if t > 5.0 { 6.0 } else { 0.3 }), Env::default(), vec![])));

    // what was hit: a boulder or a guardrail adds its own sound on top of the crash
    let crash = |with: u8| {
        let x = run(&car, 2.5, rec(solo(layer::BODY)), |t| {
            let mut s = rolling(0.0);
            if at(t, 0.3) {
                s.impact = 6.0;
                s.impact_with = with;
            }
            (s, Env::default(), vec![])
        });
        write_wav(&format!("rec_hit_{with}"), &x);
        rms_db(&x)
    };
    let (post, rock, rail) = (crash(hit::POST), crash(hit::ROCK), crash(hit::RAIL));
    println!("crash at 6 m/s into a post {post:.1} dBFS, a rock {rock:.1}, a guardrail {rail:.1}");
    assert!(rock > post + 1.0 && rail > post + 1.0);
    assert!(rock < post + 9.0 && rail < post + 9.0);

    // scraping starts with a screech
    let scrape = rms_db(&run(&car, 1.0, rec(solo(layer::BODY)), |t| {
        let mut s = rolling(8.0);
        s.scrape = if t > 0.5 { 12000.0 } else { 0.0 };
        (s, Env::default(), vec![])
    })[(0.5 * SR) as usize * 2..]);
    assert!(scrape > -40.0, "scrape start {scrape:.1} dBFS");
}
