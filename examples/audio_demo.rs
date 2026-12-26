//! Audible tour of the game's sounds: `cargo run --release --example audio_demo [silencina]`
#![allow(dead_code)]
#[path = "../src/audio.rs"]
mod audio;
#[path = "../src/car_def.rs"]
mod car_def;
#[path = "../src/common.rs"]
mod common;

use common::{Env, Sfx, VehicleState};
use std::time::{Duration, Instant};

fn main() {
    let name = std::env::args().nth(1).unwrap_or_else(|| "silencina".into());
    let car = car_def::CarDef::load(&format!("{}/assets/cars/{name}.toml", env!("CARGO_MANIFEST_DIR"))).expect("load car");
    let Some(mut a) = audio::AudioEngine::new(&car) else {
        eprintln!("no audio device");
        return;
    };
    let (idle, lim) = (car.engine.idle_rpm, car.engine.limiter_rpm);
    let turbo = if car.engine.turbo > 0.0 { 1.0 } else { 0.0 };
    let stages: &[(&str, f32)] = &[
        ("idle", 3.0),
        ("pull to the limiter", 5.0),
        ("limiter", 1.0),
        ("lift off: overrun, blow-off", 3.0),
        ("crawling on gravel", 4.0),
        ("rolling 0 to 30 m/s, coasting", 8.0),
        ("gravel slide", 3.0),
        ("grass", 2.0),
        ("jump and landing, then a crash", 4.0),
        ("forest by day", 8.0),
        ("forest by night", 10.0),
        ("rain from inside, thunder", 7.0),
        ("countdown and co-driver", 9.0),
        ("horn, jingles", 6.0),
    ];
    let mut s = VehicleState::default();
    for &(stage, len) in stages {
        println!("{stage}");
        let start = Instant::now();
        let mut fired = 0;
        loop {
            let t = start.elapsed().as_secs_f32();
            if t >= len {
                break;
            }
            let x = t / len;
            s = VehicleState { rpm: idle, shift_count: s.shift_count, ..Default::default() };
            let mut e = Env { forest: 0.6, ..Default::default() };
            for w in s.wheels.iter_mut() {
                w.on_ground = true;
                w.load = 3100.0;
            }
            let mut once = |n: i32, at: f32| {
                let hit = fired < n && t >= at;
                if hit {
                    fired = n;
                }
                hit
            };
            match stage {
                "pull to the limiter" => {
                    (s.rpm, s.throttle, s.engine_load) = (idle + (lim - idle) * x, 1.0, 1.0);
                    s.boost = turbo * (2.0 * x).min(1.0);
                    s.gear = 2;
                    s.speed_kmh = 90.0 * x;
                }
                "limiter" => {
                    (s.rpm, s.throttle, s.boost) = (lim, 1.0, turbo);
                    s.on_limiter = (t * 12.0).fract() < 0.5;
                }
                "lift off: overrun, blow-off" => s.rpm = lim - 4000.0 * x,
                "crawling on gravel" => s.speed_kmh = 3.6,
                "rolling 0 to 30 m/s, coasting" => {
                    s.speed_kmh = 108.0 * x;
                    for w in s.wheels.iter_mut() {
                        w.susp_vel = 0.6 * (t * 31.0).sin() * (t * 7.0).sin();
                    }
                }
                "gravel slide" | "grass" => {
                    s.speed_kmh = 60.0;
                    for w in s.wheels.iter_mut() {
                        if stage == "grass" {
                            w.surface = 2;
                        } else {
                            w.slip_speed = 9.0 * (3.1 * x).sin();
                        }
                    }
                }
                "jump and landing, then a crash" => {
                    s.speed_kmh = 70.0;
                    if t < 0.8 {
                        s.wheels.iter_mut().for_each(|w| w.on_ground = false);
                    }
                    s.impact = if once(1, 2.0) { 10.0 } else { 0.0 };
                }
                "forest by day" => e.forest = 1.0,
                "forest by night" => (e.forest, e.night) = (1.0, 1.0),
                "rain from inside, thunder" => {
                    (e.rain, e.wet, e.inside) = (1.0, 1.0, 1.0);
                    if once(1, 1.0) {
                        a.sfx(Sfx::Thunder);
                    }
                }
                "countdown and co-driver" => {
                    for n in 0..3 {
                        if once(n + 1, n as f32) {
                            a.sfx(Sfx::CountBeep);
                        }
                    }
                    if once(4, 3.0) {
                        a.sfx(Sfx::CountGo);
                    }
                    if once(5, 4.0) {
                        a.say(&["one_hundred", "hairpin", "left", "tightens", "dont_cut"]);
                    }
                    if once(6, 7.0) {
                        a.say(&["fifty", "right", "four", "into", "crest"]);
                    }
                    if t > 3.0 {
                        (s.rpm, s.throttle, s.engine_load) = (5500.0, 1.0, 1.0);
                        s.speed_kmh = 80.0;
                        s.gear = 3;
                        s.boost = turbo;
                    }
                }
                "horn, jingles" => {
                    a.set_horn(t < 0.8);
                    for (n, (at, f)) in [(2.0, Sfx::Checkpoint), (3.0, Sfx::Finish), (5.0, Sfx::NewRecord)].into_iter().enumerate() {
                        if once(n as i32 + 1, at) {
                            a.sfx(f);
                        }
                    }
                }
                _ => {}
            }
            a.update(&s, &e);
            std::thread::sleep(Duration::from_millis(8));
        }
    }
    a.set_paused(true);
    std::thread::sleep(Duration::from_millis(400));
}
