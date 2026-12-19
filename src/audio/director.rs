//! Game-thread side: turns the vehicle state into smooth parameters and one-off sound events.
use super::dsp::*;
use crate::car_def::CarDef;
use crate::common::{Env, Sfx, VehicleState};

macro_rules! params {
    ($($f:ident),* $(,)?) => {
        /// Continuous parameters, mailed to the audio thread as plain floats.
        #[derive(Default, Clone, Copy, Debug, PartialEq)]
        pub struct Params { $(pub $f: f32,)* pub load4: [f32; 4], pub slip4: [f32; 4], pub surf4: [f32; 4], pub con4: [f32; 4] }
        impl Params {
            pub const N: usize = [$(stringify!($f)),*].len() + 16;
            pub fn to_array(self) -> [f32; Self::N] {
                let mut a = [0.0; Self::N];
                let wheels = self.load4.into_iter().chain(self.slip4).chain(self.surf4).chain(self.con4);
                for (d, v) in a.iter_mut().zip([$(self.$f),*].into_iter().chain(wheels)) { *d = v; }
                a
            }
            pub fn from_array(a: &[f32; Self::N]) -> Self {
                let mut p = Params::default();
                let mut it = a.iter().copied();
                $( p.$f = it.next().unwrap_or(0.0); )*
                for x in [&mut p.load4, &mut p.slip4, &mut p.surf4, &mut p.con4] {
                    for v in x.iter_mut() { *v = it.next().unwrap_or(0.0); }
                }
                p.sanitized()
            }
        }
    };
}
params!(rpm, throttle, load, cut, boost, speed, gear, brake, abs, scrape, rough, grounded, rain, wet, night, inside, forest, tunnel, bridge, water, shore, horn, master, paused);

impl Params {
    /// Replace anything non-finite or out of range.
    pub fn sanitized(mut self) -> Self {
        let c = |x: &mut f32, lo: f32, hi: f32| *x = sane(*x, lo).clamp(lo, hi);
        c(&mut self.rpm, 0.0, 20000.0);
        c(&mut self.speed, 0.0, 120.0);
        c(&mut self.rough, 0.0, 4.0);
        self.gear = sane(self.gear, 0.0).clamp(-1.0, 12.0);
        for x in [
            &mut self.throttle, &mut self.load, &mut self.cut, &mut self.boost, &mut self.brake, &mut self.grounded, &mut self.rain,
            &mut self.wet, &mut self.night, &mut self.inside, &mut self.forest, &mut self.horn, &mut self.master, &mut self.paused,
            &mut self.abs, &mut self.scrape, &mut self.tunnel, &mut self.bridge, &mut self.water, &mut self.shore,
        ] {
            c(x, 0.0, 1.0);
        }
        for i in 0..4 {
            c(&mut self.load4[i], 0.0, 20000.0);
            c(&mut self.slip4[i], 0.0, 60.0);
            c(&mut self.surf4[i], 0.0, 5.0);
            c(&mut self.con4[i], 0.0, 1.0);
        }
        self
    }
}

/// One-off events, packed into a u64 for the lock-free ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Sfx(Sfx),
    Voice(u8),
    VoiceFlush,
    Thump(u8, f32),
    Bottom(u8, f32),
    Land(f32),
    Crash(f32),
    /// what a crash was against (`common::hit::*`) and how hard, sent just after its `Crash`
    Impact(u8, f32),
    Handbrake(bool),
    Clunk(f32),
    Shift,
    /// play a cutscene clip (cine::Clip as u8) at this gain
    Cine(u8, f32),
    /// push the game's own sound down under a cutscene, 0..1
    CineDuck(f32),
    /// fade the cutscene out over this many seconds
    CineStop(f32),
}
const SFX: [Sfx; 9] =
    [Sfx::CountBeep, Sfx::CountGo, Sfx::Checkpoint, Sfx::Finish, Sfx::NewRecord, Sfx::Thunder, Sfx::UiTick, Sfx::Reset, Sfx::ThunderFar];

impl Event {
    pub fn pack(self) -> u64 {
        let (code, b, f) = match self {
            Event::Sfx(s) => (0u64, SFX.iter().position(|x| *x == s).unwrap_or(0) as u8, 0.0f32),
            Event::Voice(i) => (1, i, 0.0),
            Event::VoiceFlush => (2, 0, 0.0),
            Event::Thump(w, a) => (3, w, a),
            Event::Bottom(w, a) => (4, w, a),
            Event::Land(a) => (5, 0, a),
            Event::Crash(a) => (6, 0, a),
            Event::Handbrake(on) => (7, on as u8, 0.0),
            Event::Clunk(a) => (8, 0, a),
            Event::Shift => (9, 0, 0.0),
            Event::Impact(m, a) => (10, m, a),
            Event::Cine(c, g) => (11, c, g),
            Event::CineDuck(d) => (12, 0, d),
            Event::CineStop(t) => (13, 0, t),
        };
        code << 40 | (b as u64) << 32 | f.to_bits() as u64
    }
    pub fn unpack(x: u64) -> Option<Event> {
        let b = (x >> 32) as u8;
        let a = sane(f32::from_bits(x as u32), 0.0).clamp(0.0, 40.0);
        Some(match x >> 40 {
            0 => Event::Sfx(*SFX.get(b as usize)?),
            1 => Event::Voice(b),
            2 => Event::VoiceFlush,
            3 => Event::Thump(b, a),
            4 => Event::Bottom(b, a),
            5 => Event::Land(a),
            6 => Event::Crash(a),
            7 => Event::Handbrake(b != 0),
            8 => Event::Clunk(a),
            9 => Event::Shift,
            10 => Event::Impact(b, a),
            11 => Event::Cine(b, a),
            12 => Event::CineDuck(a),
            13 => Event::CineStop(a),
            _ => return None,
        })
    }
}

pub struct Director {
    travel: f32,
    last_shift: Option<u32>,
    air_t: f32,
    lock: [f32; 4],
    run: [f32; 4],
    hb: bool,
    driving: bool,
    clunk_lock: f32,
    crash_acc: f32,
    crash_lock: f32,
    crash_last: f32,
    /// what the hardest hit gathered so far was against, and how hard it was
    crash_with: (u8, f32),
    rough: f32,
}

impl Director {
    pub fn new(car: &CarDef) -> Self {
        Director {
            travel: car.suspension.travel.max(0.05),
            last_shift: None,
            air_t: 0.0,
            lock: [0.5; 4],
            run: [0.0; 4],
            hb: false,
            driving: false,
            clunk_lock: 0.0,
            crash_acc: 0.0,
            crash_lock: 0.0,
            crash_last: 0.0,
            crash_with: (0, 0.0),
            rough: 0.0,
        }
    }

    /// One game frame. Events go to `emit`; horn/master/paused are left for the caller to fill in.
    pub fn step(&mut self, s: &VehicleState, e: &Env, dt: f32, emit: &mut impl FnMut(Event)) -> Params {
        let dt = sane(dt, 0.016).clamp(0.001, 0.1);
        let speed = sane(s.speed_kmh, 0.0).abs() / 3.6;

        if self.last_shift.is_some_and(|n| n != s.shift_count) {
            emit(Event::Shift);
        }
        self.last_shift = Some(s.shift_count);

        // suspension
        let mut max_sv: f32 = 0.0;
        let mut mean = 0.0;
        for (i, w) in s.wheels.iter().enumerate() {
            let sv = sane(w.susp_vel, 0.0).abs().min(8.0);
            max_sv = max_sv.max(sv);
            mean += 0.25 * sv;
            self.lock[i] -= dt;
            // on a washboard only the bumps that stand out get their own thump
            if self.lock[i] <= 0.0 && sv > (2.2 * self.run[i]).max(0.35) {
                if sv > 1.8 && w.compression > 0.85 * self.travel {
                    emit(Event::Bottom(i as u8, (sv / 4.0).min(1.2)));
                } else {
                    emit(Event::Thump(i as u8, ((sv - 0.25) / 1.6).clamp(0.1, 1.3)));
                }
                self.lock[i] = 0.1;
            }
            self.run[i] += alpha(0.5, dt) * (sv - self.run[i]);
        }
        self.rough += alpha(0.15, dt) * (mean - self.rough);

        // flying and landing
        let grounded = s.wheels.iter().filter(|w| w.on_ground).count();
        if grounded == 0 {
            self.air_t += dt;
        } else {
            if self.air_t > 0.15 {
                emit(Event::Land((0.2 + 0.8 * self.air_t + 0.15 * max_sv).min(1.5)));
            }
            self.air_t = 0.0;
        }

        // handbrake lever
        let hb = sane(s.handbrake, 0.0);
        if !self.hb && hb > 0.2 {
            self.hb = true;
            emit(Event::Handbrake(true));
        } else if self.hb && hb < 0.1 {
            self.hb = false;
            emit(Event::Handbrake(false));
        }

        // driveline backlash
        self.clunk_lock -= dt;
        let driving = s.throttle > if self.driving { 0.05 } else { 0.2 };
        if driving != self.driving {
            self.driving = driving;
            if speed > 1.0 && s.gear != 0 && self.clunk_lock <= 0.0 {
                emit(Event::Clunk(if driving { 0.8 } else { 0.5 }));
                self.clunk_lock = 0.3;
            }
        }

        // collisions: gather the last few frames, then hit once
        let hit = sane(s.impact, 0.0).clamp(0.0, 40.0);
        self.crash_lock -= dt;
        self.crash_acc = self.crash_acc * (1.0 - alpha(0.1, dt)) + hit;
        if self.crash_lock <= 0.0 {
            self.crash_last = 0.0;
        }
        if self.crash_acc < 0.05 {
            self.crash_with = (0, 0.0);
        }
        if hit > self.crash_with.1 {
            self.crash_with = (s.impact_with, hit);
        }
        if hit > 0.0 && self.crash_acc > 0.5 && self.crash_acc > 1.6 * self.crash_last {
            emit(Event::Crash(self.crash_acc));
            emit(Event::Impact(self.crash_with.0, self.crash_acc));
            self.crash_with = (0, 0.0);
            self.crash_last = self.crash_acc;
            self.crash_lock = 0.15;
            self.crash_acc = 0.0;
        }

        let mut p = Params {
            rpm: s.rpm,
            throttle: s.throttle,
            load: s.engine_load,
            cut: s.on_limiter as u8 as f32,
            boost: s.boost,
            speed,
            gear: s.gear as f32,
            brake: s.brake,
            abs: s.abs,
            // ~1 = a car's weight dragging along at 3 m/s
            scrape: (sane(s.scrape, 0.0) / 36000.0).sqrt().min(1.0),
            rough: self.rough,
            grounded: grounded as f32 / 4.0,
            rain: e.rain * (1.0 - e.tunnel), // a tunnel roof keeps the rain off
            wet: e.wet,
            night: e.night,
            inside: e.inside,
            forest: e.forest,
            tunnel: e.tunnel,
            bridge: e.bridge,
            water: e.water,
            shore: e.shore * (1.0 - e.tunnel),
            master: 1.0,
            ..Default::default()
        };
        for (i, w) in s.wheels.iter().enumerate() {
            p.load4[i] = w.load;
            p.slip4[i] = w.slip_speed.abs();
            // the tyre-noise banks: 0 gravel, 1 loose shoulder, 2 grass, 3 tarmac, 4 snow, 5 mud
            p.surf4[i] = match w.surface {
                3 /* world::SURF_ASPHALT */ => 3.0,
                4 /* world::SURF_MUD */ => 5.0,
                5 /* world::SURF_SNOW */ => 4.0,
                s => s as f32,
            };
            p.con4[i] = w.on_ground as u8 as f32;
        }
        p.sanitized()
    }
}
