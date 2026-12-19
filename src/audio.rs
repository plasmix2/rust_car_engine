//! Procedural game audio.
//!
//!   game thread  : [`AudioEngine`] -> [`director::Director`] (parameters + one-off events)
//!                      | atomics (continuous values) and a lock-free SPSC ring (events)
//!   audio thread : [`Mixer`] = engine.rs + tires.rs + world.rs + voice.rs -> reverb -> limiter
//!
//! The audio callback takes no locks, allocates nothing and cannot panic on bad input.
//! All loudness decisions live in [`MIX`] below. Sub-modules use explicit paths so this file can
//! also be pulled into an example with `#[path]`.
use crate::car_def::CarDef;
use crate::common::{Env, Sfx, VehicleState};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

#[path = "audio/cine.rs"]
pub mod cine;
#[path = "audio/director.rs"]
pub mod director;
#[path = "audio/dsp.rs"]
pub mod dsp;
#[path = "audio/engine.rs"]
pub mod engine;
#[path = "audio/tires.rs"]
pub mod tires;
#[path = "audio/samples.rs"]
pub mod samples;
#[path = "audio/voice.rs"]
pub mod voice;
#[path = "audio/world.rs"]
pub mod world;

use director::{Director, Event, Params};
use dsp::*;

// ---------------------------------------------------------------------------------------------
// THE MIX TABLE. Everything in dB. Turn things up or down here.
// ---------------------------------------------------------------------------------------------
pub struct Mix {
    pub master: f32,
    // engine
    pub exhaust: f32,
    pub intake: f32,
    pub mechanical: f32,
    pub turbo: f32,
    pub blow_off: f32,
    pub gear_whine: f32,
    // tyres
    pub stones: f32, // individual crunches
    pub roar: f32,   // rolling noise bed
    pub slide: f32,  // ploughing and spray
    pub wet: f32,
    pub gravel: f32, // recorded tyres-on-gravel loop (assets/audio/sfx/gravel_1.wav)
    // car body
    pub body: f32, // thumps, pings, crashes, gear clunks
    pub rattle: f32,
    pub brakes: f32,
    pub horn: f32,
    // world
    pub wind: f32,
    pub rain_outside: f32,
    pub rain_roof: f32,
    pub thunder: f32,
    pub birds: f32,
    pub crickets: f32,
    pub breeze: f32,
    pub reverb: f32,
    // on top
    pub sfx: f32,
    pub voice: f32,
    /// How far the engine / everything else drop while the co-driver talks.
    pub duck_engine: f32,
    pub duck_rest: f32,
    /// In-car camera: level of outside sounds, of the added cabin boom, and boosts for gear whine and body knocks.
    pub cabin_outside: f32,
    pub cabin_boom: f32,
    pub cabin_gear: f32,
    pub cabin_body: f32,
}
pub const MIX: Mix = Mix {
    master: 1.0,
    exhaust: -7.5,
    intake: -16.0,
    mechanical: -31.0,
    turbo: -28.0,
    blow_off: -12.0,
    gear_whine: -32.0,
    stones: -11.0,
    roar: -21.0,
    slide: -21.5,
    wet: -18.0,
    gravel: -12.0,
    body: -10.0,
    rattle: -24.0,
    brakes: -26.0,
    horn: -14.0,
    wind: -22.0,
    rain_outside: -22.0,
    rain_roof: -18.0,
    thunder: -8.0,
    birds: -23.0,
    crickets: -30.0,
    breeze: -27.0,
    reverb: -14.0,
    sfx: -14.0,
    voice: -2.0,
    duck_engine: -8.0,
    duck_rest: -4.0,
    cabin_outside: -5.0,
    cabin_boom: -6.0,
    cabin_gear: 4.0,
    cabin_body: 3.0,
};

/// Level of the cutscene's music and effects (they are mastered loud, near full scale).
const CINE_GAIN: f32 = 0.5;

/// Control-rate block length in frames.
const SUB: usize = 32;

// ---------------------------------------------------------------------------------------------
// Reverb: tree-line echoes plus a short diffuse tail
// ---------------------------------------------------------------------------------------------
struct Reverb {
    line: Line,
    taps: [[(usize, f32); 5]; 2],
    lp: [Lp; 2],
    fdn: [Line; 4],
    fl: [usize; 4],
    flp: [Lp; 4],
    forest: f32,
    /// 0..1 inside a tunnel: hard walls close by, a long ringing tail
    tunnel: f32,
}
impl Reverb {
    fn new(sr: f32) -> Self {
        let t = |s: f32| ((s * sr) as usize).max(1);
        let fl = [t(0.0531), t(0.0617), t(0.0733), t(0.0871)];
        Reverb {
            line: Line::new(t(0.4)),
            taps: [
                [(t(0.023), 0.45), (t(0.047), -0.38), (t(0.083), 0.34), (t(0.131), 0.28), (t(0.214), 0.22)],
                [(t(0.029), 0.45), (t(0.041), -0.36), (t(0.097), 0.33), (t(0.149), 0.27), (t(0.187), 0.23)],
            ],
            lp: [Lp::new(2600.0, sr); 2],
            fdn: [Line::new(fl[0]), Line::new(fl[1]), Line::new(fl[2]), Line::new(fl[3])],
            fl,
            flp: [Lp::new(2200.0, sr); 4],
            forest: 0.0,
            tunnel: 0.0,
        }
    }
    fn clear(&mut self) {
        self.line.clear();
        self.fdn.iter_mut().for_each(|l| l.clear());
        self.lp.iter_mut().chain(self.flp.iter_mut()).for_each(|l| l.y = 0.0);
    }
    #[inline]
    fn tick(&mut self, x: f32) -> [f32; 2] {
        let mut o = [0.0; 2];
        for c in 0..2 {
            let mut s = 0.0;
            for (d, g) in self.taps[c] {
                s += self.line.read(d) * g;
            }
            o[c] = self.lp[c].tick(s) * (0.15 + 0.85 * self.forest + 2.0 * self.tunnel);
        }
        self.line.push(x + 1e-18);
        let mut y = [0.0; 4];
        for i in 0..4 {
            y[i] = self.flp[i].tick(self.fdn[i].read(self.fl[i]));
        }
        let half = 0.5 * (y[0] + y[1] + y[2] + y[3]);
        let fb = (0.55 + 0.2 * self.forest + 0.3 * self.tunnel).min(0.86);
        for i in 0..4 {
            self.fdn[i].push(x * (0.35 + 0.5 * self.tunnel) + fb * (y[i] - half));
        }
        o[0] += 0.5 * (y[0] + y[2]);
        o[1] += 0.5 * (y[1] + y[3]);
        o
    }
}

// ---------------------------------------------------------------------------------------------
// Mixer: the whole synthesiser, hardware independent and deterministic
// ---------------------------------------------------------------------------------------------

/// Bits for `Mixer::solo`, used to measure layers separately.
#[allow(dead_code)]
pub mod layer {
    pub const ENGINE: u32 = 1;
    pub const TURBO: u32 = 2;
    pub const GEAR: u32 = 4;
    pub const TIRES: u32 = 8;
    pub const BODY: u32 = 16;
    pub const WORLD: u32 = 32;
    pub const VOICE: u32 = 64;
    pub const SFX: u32 = 128;
}

/// `MIX` as linear gains.
struct G {
    exhaust: f32,
    intake: f32,
    mech: f32,
    turbo: f32,
    bov: f32,
    gear: f32,
    stones: f32,
    roar: f32,
    slide: f32,
    wet: f32,
    gravel: f32,
    body: f32,
    rattle: f32,
    brakes: f32,
    horn: f32,
    wind: f32,
    rain_out: f32,
    rain_roof: f32,
    thunder: f32,
    birds: f32,
    crickets: f32,
    breeze: f32,
    reverb: f32,
    sfx: f32,
    voice: f32,
    master: f32,
}

pub struct Mixer {
    sr: f32,
    eng: engine::Engine,
    tires: tires::Tires,
    world: world::World,
    voice: voice::Voice,
    rec: samples::Player,
    /// recorded-sound bookkeeping: scraping now, and each wheel's run up to its next snow crunch
    scraping: bool,
    was_water: f32,
    snow_run: [f32; 4],
    rng: Rng,
    /// the cutscene's music and effects
    cine: cine::Player,
    rev: Reverb,
    p: Params,
    g: G,
    solo: u32,
    /// Skip the limiter (measurements only).
    raw: bool,
    talk: f32,
    duck: [f32; 2],
    master: f32,
    run: f32,
    inside: f32,
    c_out: f32,
    c_boom: f32,
    c_gear: f32,
    c_body: f32,
    cab: [Svf; 2],
    boom: Svf,
    dc: [Lp; 2],
    // limiter
    look: [Line; 2],
    look_n: usize,
    env: f32,
    lim: f32,
    lim_rel: f32,
    lim_atk: f32,
}

impl Mixer {
    pub fn new(car: &CarDef, sr: f32, clips: Vec<Vec<f32>>) -> Self {
        let m = &MIX;
        let look_n = ((0.0015 * sr) as usize).max(2);
        let eg = sane(car.audio.engine_gain, 1.0).clamp(0.0, 4.0);
        Mixer {
            sr,
            eng: engine::Engine::new(engine::Tuning::from_car(car), sr),
            tires: tires::Tires::new(sr),
            world: world::World::new(sr),
            voice: voice::Voice::new(clips, sr),
            rec: samples::Player::new(samples::Bank::default(), sr),
            scraping: false,
            was_water: 0.0,
            snow_run: [0.0; 4],
            rng: Rng::new(0x51ed),
            cine: cine::Player::new(sr),
            rev: Reverb::new(sr),
            p: Params { master: 1.0, rpm: car.engine.idle_rpm, ..Default::default() },
            g: G {
                exhaust: db(m.exhaust) * eg,
                intake: db(m.intake) * eg,
                mech: db(m.mechanical),
                turbo: db(m.turbo),
                bov: db(m.blow_off),
                gear: db(m.gear_whine),
                stones: db(m.stones),
                roar: db(m.roar),
                slide: db(m.slide),
                wet: db(m.wet),
                gravel: db(m.gravel),
                body: db(m.body),
                rattle: db(m.rattle),
                brakes: db(m.brakes),
                horn: db(m.horn),
                wind: db(m.wind),
                rain_out: db(m.rain_outside),
                rain_roof: db(m.rain_roof),
                thunder: db(m.thunder),
                birds: db(m.birds),
                crickets: db(m.crickets),
                breeze: db(m.breeze),
                reverb: db(m.reverb),
                sfx: db(m.sfx),
                voice: db(m.voice),
                master: db(m.master),
            },
            solo: !0,
            raw: false,
            talk: 0.0,
            duck: [1.0; 2],
            master: 1.0,
            run: 0.0,
            inside: 0.0,
            c_out: 1.0,
            c_boom: 0.0,
            c_gear: 1.0,
            c_body: 1.0,
            cab: [Svf::new(18000.0, 0.7, sr); 2],
            boom: Svf::new(88.0, 1.2, sr),
            dc: [Lp::new(12.0, sr); 2],
            look: [Line::new(look_n), Line::new(look_n)],
            look_n,
            env: 0.0,
            lim: 1.0,
            lim_rel: 1.0 - alpha(0.18, 1.0 / sr),
            lim_atk: alpha(0.0004, 1.0 / sr),
        }
    }

    /// Recorded sound effects to use in place of the synthesised ones they cover.
    /// A different car: its engine, built off the audio thread (see [`CarSound`]).
    fn swap_car(&mut self, c: CarSound) {
        self.eng = c.eng;
        self.g.exhaust = c.exhaust;
        self.g.intake = c.intake;
    }
    pub fn set_recordings(&mut self, b: samples::Bank) {
        self.rec = samples::Player::new(b, self.sr);
    }
    pub fn set_cine(&mut self, b: cine::Bank) {
        self.cine.set_bank(b);
    }

    pub fn set_params(&mut self, p: &Params) {
        self.p = p.sanitized();
    }
    pub fn voice_pending(&self) -> f32 {
        self.voice.pending()
    }

    pub fn event(&mut self, e: Event) {
        let paused = self.p.paused > 0.5;
        match e {
            Event::Cine(c, g) => {
                if let Some(c) = cine::Clip::from_u8(c) {
                    self.cine.play(c, g);
                }
            }
            Event::CineDuck(d) => self.cine.set_duck(d),
            Event::CineStop(t) => self.cine.stop(t, self.sr),
            Event::Sfx(Sfx::Thunder | Sfx::ThunderFar) if paused => {}
            Event::Sfx(s @ (Sfx::Thunder | Sfx::ThunderFar)) => {
                use samples::Kind;
                let (k, g) = if s == Sfx::Thunder { (Kind::Thunder, 1.0) } else { (Kind::ThunderFar, 0.8) };
                let pan = 0.6 * self.rng.white();
                // a touch of pitch spread on top of the player's own: no two storms sound the same
                let rate = self.rng.range(0.88, 1.08);
                if !self.rec.play_at(k, g * self.rng.range(0.75, 1.0), pan, 0.0, rate, self.sr) {
                    self.world.sfx(s);
                }
            }
            Event::Sfx(s) => self.world.sfx(s),
            Event::Voice(i) => self.voice.push(i),
            Event::VoiceFlush => self.voice.flush(),
            _ if paused => {}
            Event::Thump(w, a) => self.world.thump(a.min(2.0), if w & 1 == 0 { -1.0 } else { 1.0 }),
            Event::Bottom(w, a) => {
                let pan = if w & 1 == 0 { -0.6 } else { 0.6 };
                if !self.rec.play(samples::Kind::Bottom, 1.2 * a.min(2.0), pan, 0.0, self.sr) {
                    self.world.bottom(a.min(2.0), 1.6 * pan);
                }
            }
            Event::Land(a) => {
                if !self.rec.play(samples::Kind::Land, 1.8 * a.min(2.0), 0.0, 0.0, self.sr) {
                    self.world.land(a.min(2.0));
                }
            }
            Event::Crash(a) => {
                use samples::Kind;
                let k = if a > 6.0 && self.rec.has(Kind::HitHeavy) { Kind::HitHeavy } else { Kind::HitLight };
                // the synth crash is compressed (soft knocks still carry), so follow it
                let g = (1.6 * (a / 5.0).max(0.0).powf(0.6)).clamp(0.3, 2.4);
                let pan = 0.25 * self.rng.white();
                if self.rec.play(k, g, pan, 0.0, self.sr) {
                    // a middling knock sometimes has a second panel give a moment later
                    if (2.5..6.0).contains(&a) && self.rng.uniform() < 0.4 {
                        self.rec.play(Kind::HitLight, 0.45 * g, -pan, self.rng.range(0.03, 0.09), self.sr);
                    }
                    if a > 7.0 {
                        self.rec.play(Kind::Glass, g, 0.2, 0.01, self.sr);
                    }
                    // a big one sheds bits that clatter down after it
                    if a > 9.0 {
                        let d = self.rng.range(0.12, 0.3);
                        self.rec.play(Kind::Debris, 0.5 * g, 0.5 * self.rng.white(), d, self.sr);
                    }
                } else {
                    self.world.crash(a);
                }
            }
            Event::Impact(with, a) => {
                use crate::common::hit;
                use samples::Kind;
                // on top of the crash: what it was against
                let g = (1.4 * (a / 5.0).max(0.0).powf(0.6)).clamp(0.25, 2.2);
                let pan = 0.3 * self.rng.white();
                match with {
                    hit::ROCK => {
                        self.rec.play(Kind::HitRock, g, pan, 0.0, self.sr);
                    }
                    hit::RAIL => {
                        self.rec.play(Kind::Grind, 0.9 * g, pan, 0.02, self.sr);
                    }
                    hit::CAR => {
                        self.rec.play(Kind::HitLight, 0.6 * g, pan, self.rng.range(0.01, 0.04), self.sr);
                    }
                    hit::GROUND if a > 3.0 => {
                        self.rec.play(Kind::Land, 0.8 * g, pan, 0.0, self.sr);
                    }
                    _ => {}
                }
            }
            Event::Handbrake(on) => self.world.handbrake(on),
            Event::Clunk(a) => self.world.clunk(a.min(2.0)),
            Event::Shift => {
                self.eng.shift();
                self.world.shift();
            }
        }
    }

    fn control(&mut self, n: usize) {
        let dt = n as f32 / self.sr;
        let p = self.p;
        let a = |t| alpha(t, dt);
        self.master += a(0.03) * (p.master - self.master);
        self.run = if p.paused > 0.5 { (self.run - dt / 0.15).max(0.0) } else { (self.run + dt / 0.25).min(1.0) };
        if self.run <= 0.0 {
            return;
        }
        self.inside += a(0.08) * (p.inside - self.inside);
        let wi = self.inside;
        let speaking = self.voice.active();
        self.talk += a(if speaking { 0.05 } else { 0.25 }) * ((speaking as u8) as f32 - self.talk);
        self.duck = [db(MIX.duck_engine * self.talk), db(MIX.duck_rest * self.talk)];
        self.c_out = db(MIX.cabin_outside * wi);
        self.c_boom = db(MIX.cabin_boom) * wi;
        self.c_gear = db(MIX.cabin_gear * wi);
        self.c_body = db(MIX.cabin_body * wi);
        for f in self.cab.iter_mut() {
            f.set(18000.0 * (1700.0f32 / 18000.0).powf(wi), 0.65, self.sr);
        }
        self.rev.forest += a(0.3) * (p.forest - self.rev.forest);
        self.rev.tunnel += a(0.25) * (p.tunnel - self.rev.tunnel);
        self.tires.bridge = p.bridge;
        self.rec.set_loop(samples::Kind::Scrape, 1.5 * p.scrape, 0.85 + 0.3 * (p.speed / 10.0).min(1.0));
        let fast = (p.speed / 25.0).min(1.0);
        // metal meeting the ground: a screech as the drag starts
        if !self.scraping && p.scrape > 0.15 && p.paused < 0.5 {
            self.scraping = true;
            self.rec.play(samples::Kind::Grind, (1.6 * p.scrape).min(1.4), 0.4 * self.rng.white(), 0.0, self.sr);
        } else if self.scraping && p.scrape < 0.04 {
            self.scraping = false;
        }
        // real rain: all around outside, and drumming on the roof in the cabin
        let rain_rec = self.rec.has(samples::Kind::Rain);
        self.rec.set_loop(samples::Kind::Rain, 1.9 * p.rain, 1.0);
        self.rec.set_loop(samples::Kind::RainRoof, 1.3 * p.rain * wi, 1.0);
        // water: the rush of tyres ploughing through it, a splash on the way in, surf near the sea
        self.rec.set_loop(samples::Kind::WaterBed, 1.1 * p.water * smoothstep(0.5, 8.0, p.speed), 0.8 + 0.5 * fast);
        self.rec.set_loop(samples::Kind::Surf, 1.0 * p.shore * (1.0 - 0.55 * p.inside), 1.0);
        if p.water > 0.2 && self.was_water < 0.2 && p.speed > 2.0 && p.paused < 0.5 {
            self.rec.play(samples::Kind::Splash, (0.5 + 0.9 * (p.speed / 25.0).min(1.0)) * (0.6 + 0.4 * p.water), 0.0, 0.0, self.sr);
        }
        self.was_water = p.water;
        // snow: a bed of hiss and creak, and a crunch every so often under each wheel on snow
        let on_snow = |i: usize| p.con4[i] * (p.surf4[i].round() == 4.0) as u8 as f32;
        let snow = (0..4).map(on_snow).sum::<f32>() / 4.0;
        self.rec.set_loop(samples::Kind::SnowBed, 0.3 * snow * smoothstep(0.3, 5.0, p.speed) * (0.35 + 0.65 * fast), 0.8 + 0.4 * fast);
        if self.rec.has(samples::Kind::Snow) && p.paused < 0.5 {
            let mean = (p.load4.iter().sum::<f32>() / 4.0).max(1.0);
            for i in 0..4 {
                if on_snow(i) < 0.5 || p.speed < 0.2 {
                    continue;
                }
                // the tread packs a fresh patch every few tens of centimetres; sliding grinds faster
                let v = p.speed + 0.6 * p.slip4[i];
                let before = self.snow_run[i];
                self.snow_run[i] -= v * dt;
                if self.snow_run[i] <= 0.0 {
                    let delay = (before / v.max(0.1)).clamp(0.0, dt);
                    self.snow_run[i] = self.rng.range(0.25, 0.55) * (1.0 + 0.02 * p.speed);
                    let heavy = (p.load4[i] / mean).sqrt().min(1.6);
                    let g = 0.18 * heavy * self.rng.range(0.6, 1.0) * smoothstep(0.2, 3.0, p.speed) * (0.6 + 0.4 * fast);
                    let slide = (p.slip4[i] / 6.0).min(1.0);
                    // faster, and squeakier when sliding: the crunches shorten and rise
                    let rate = self.rng.range(1.0, 1.35) * (1.0 + 0.3 * fast + 0.25 * slide);
                    self.rec.play_at(samples::Kind::Snow, g * (1.0 + 0.5 * slide), [-0.6, 0.6, -0.6, 0.6][i], delay, rate, self.sr);
                }
            }
        }
        // recorded tyres-on-gravel bed under the synthesised stones, for wheels down on gravel
        let gravel = (0..4).map(|i| p.con4[i] * (p.surf4[i].round() <= 1.0) as u8 as f32).sum::<f32>() / 4.0;
        self.rec.set_loop(samples::Kind::Gravel, gravel * smoothstep(0.3, 4.0, p.speed) * (0.3 + 0.7 * fast), 0.75 + 0.45 * fast);

        self.eng.control(
            &engine::EngIn { rpm: p.rpm, throttle: p.throttle, load: p.load, cut: p.cut, boost: p.boost, speed: p.speed, gear: p.gear },
            dt,
        );
        let w: [tires::WheelIn; 4] =
            std::array::from_fn(|i| tires::WheelIn { load: p.load4[i], slip: p.slip4[i], surface: p.surf4[i], contact: p.con4[i] });
        if let Some(e) = self.tires.control(&w, p.speed, p.wet, dt) {
            self.world.ping(e);
        }
        self.world.control(
            &world::WorldIn {
                speed: p.speed,
                brake: p.brake,
                abs: p.abs,
                scrape: if self.rec.has(samples::Kind::Scrape) { 0.0 } else { p.scrape },
                rough: p.rough * (p.speed / 3.0).min(1.0),
                grounded: p.grounded,
                rain: p.rain,
                rain_bed: if rain_rec { 0.35 } else { 1.0 },
                night: p.night,
                inside: wi,
                forest: p.forest,
                horn: p.horn,
            },
            dt,
        );
    }

    fn reset(&mut self) {
        self.eng.reset();
        self.tires.reset();
        self.world.reset();
        self.rec.clear();
        self.cine.clear();
        self.rev.clear();
        self.cab.iter_mut().for_each(|f| f.reset());
        self.boom.reset();
        self.dc.iter_mut().for_each(|f| f.y = 0.0);
        self.look.iter_mut().for_each(|l| l.clear());
        self.env = 0.0;
        self.lim = 1.0;
    }

    /// One stereo frame of everything except the jingles.
    #[inline]
    fn world_frame(&mut self) -> [f32; 2] {
        let g = &self.g;
        let solo = self.solo;
        let on = |bit: u32| if solo & bit != 0 { 1.0f32 } else { 0.0 };
        let (l_eng, l_tur, l_gear) = (on(layer::ENGINE), on(layer::TURBO), on(layer::GEAR));
        let (l_tire, l_body, l_world) = (on(layer::TIRES), on(layer::BODY), on(layer::WORLD));
        let e = self.eng.tick();
        let t = self.tires.tick();
        let w = self.world.tick();
        let r = self.rec.tick();
        let (rc, rt) = (r.body, r.tire);
        let wi = self.inside;
        let [de, dr] = self.duck;

        let exhaust = e.exhaust * g.exhaust * l_eng * de;
        let mech = e.mech * g.mech * l_eng * de;
        let mono_ext = exhaust
            + e.intake * g.intake * l_eng * de
            + mech * (1.0 - 0.6 * wi)
            + (e.turbo * g.turbo + e.bov * g.bov) * l_tur * de
            + (w.brake * g.brakes + w.horn * g.horn) * l_body * dr;
        let boom = self.boom.bp(exhaust) * self.c_boom;
        let mono_int = boom
            + e.gear * g.gear * self.c_gear * l_gear * de
            + mech * 0.8 * wi
            + w.rattle * g.rattle * l_body * (0.3 + 0.7 * wi) * dr;

        // echoes: only what is loud and outside
        let send = exhaust
            + (0.5 * (w.ext[0] + w.ext[1]) * g.body + w.horn * g.horn) * l_body
            + 0.2 * (t.crunch[0] + t.crunch[1]) * g.stones * l_tire
            + (0.4 * (w.thunder[0] + r.amb[0] + r.amb[1]) * g.thunder + 1.2 * (w.birds[0] + w.birds[1]) * g.birds) * l_world
            // in a tunnel the walls throw back everything, tyres and engine included
            + self.rev.tunnel * (0.6 * exhaust + e.intake * g.intake * l_eng * de + 0.5 * (t.roar[0] + t.roar[1]) * g.roar * l_tire);
        let rv = self.rev.tick(send);

        let mut o = [0.0; 2];
        for c in 0..2 {
            let tire = t.crunch[c] * g.stones + t.roar[c] * g.roar + t.slide[c] * g.slide + t.wet[c] * g.wet + rt[c] * g.gravel;
            let amb = w.wind[c] * g.wind
                + w.rain_out[c] * g.rain_out
                + w.thunder[c] * g.thunder
                + r.amb[c] * g.thunder
                + r.rain[c] * g.rain_out
                + w.birds[c] * g.birds
                + w.crickets[c] * g.crickets
                + w.breeze[c] * g.breeze;
            let ext = mono_ext + (tire * l_tire + (w.ext[c] + rc[c]) * g.body * l_body + amb * l_world) * dr + rv[c] * g.reverb * (1.0 + 1.2 * self.rev.tunnel);
            // cabin: outside sounds have to come through the bodywork
            let ext = if wi > 0.01 { self.cab[c].lp(ext) * self.c_out } else { ext };
            let int = mono_int + (w.int[c] * g.body * self.c_body * l_body + (w.rain_roof[c] * wi + r.roof[c]) * g.rain_roof * l_world) * dr;
            o[c] = ext + int;
        }
        let v = self.voice.tick() * g.voice * on(layer::VOICE);
        [o[0] + v, o[1] + v]
    }

    /// Render interleaved stereo (even length; a trailing odd sample is zeroed).
    pub fn render(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        if out.len() % 2 == 1 {
            if let Some(l) = out.last_mut() {
                *l = 0.0;
            }
        }
        let g_sfx = if self.solo & layer::SFX != 0 { self.g.sfx } else { 0.0 };
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(SUB);
            let run0 = self.run;
            self.control(n);
            let drun = (self.run - run0) / n as f32;
            let m = self.master * self.g.master;
            let mut bad = false;
            for i in 0..n {
                let mut x = [0.0; 2];
                if self.run > 0.0 || run0 > 0.0 {
                    let r = run0 + drun * i as f32;
                    x = self.world_frame().map(|v| v * r);
                }
                let s = self.world.sfx_tick() * g_sfx;
                // a cutscene pushes the game down and plays over it
                let cs = self.cine.tick();
                let keep = 1.0 - 0.97 * self.cine.duck;
                for c in 0..2 {
                    x[c] = (x[c] * keep + s + cs[c] * CINE_GAIN) * m;
                    x[c] -= self.dc[c].tick(x[c]);
                }
                let y = if self.raw { x } else { self.limit(x) };
                bad |= !(y[0].is_finite() && y[1].is_finite());
                out[2 * (done + i)] = y[0];
                out[2 * (done + i) + 1] = y[1];
            }
            if bad {
                self.reset();
                out[2 * done..2 * (done + n)].fill(0.0);
            }
            done += n;
        }
    }

    /// Look-ahead peak limiter, then a soft knee that can never exceed 0.98.
    #[inline]
    fn limit(&mut self, x: [f32; 2]) -> [f32; 2] {
        const THR: f32 = 0.82;
        let pk = x[0].abs().max(x[1].abs());
        self.env = pk.max(self.env * self.lim_rel);
        let want = if self.env > THR { THR / self.env } else { 1.0 };
        let k = if want < self.lim { self.lim_atk } else { 0.02 };
        self.lim += k * (want - self.lim);
        let mut o = [0.0; 2];
        for c in 0..2 {
            let d = self.look[c].read(self.look_n) * self.lim;
            self.look[c].push(x[c]);
            let a = d.abs();
            o[c] = if a <= 0.85 { d } else { d.signum() * (0.85 + 0.13 * ((a - 0.85) / 0.13).tanh()) };
        }
        o
    }
}

// ---------------------------------------------------------------------------------------------
// Lock-free mailbox between the threads
// ---------------------------------------------------------------------------------------------
const RING: usize = 128;
/// The parts of the sound that belong to one car. Built on a worker thread and handed to the
/// running stream, so changing cars never stops the audio device (on Windows, tearing the stream
/// down and opening a new one blocked the game for a long moment).
struct CarSound {
    eng: engine::Engine,
    exhaust: f32,
    intake: f32,
}
impl CarSound {
    fn new(car: &CarDef, sr: f32) -> Self {
        let eg = sane(car.audio.engine_gain, 1.0).clamp(0.0, 4.0);
        CarSound { eng: engine::Engine::new(engine::Tuning::from_car(car), sr), exhaust: db(MIX.exhaust) * eg, intake: db(MIX.intake) * eg }
    }
}

struct Shared {
    /// a new car's sound, waiting for the audio thread to pick it up
    swap: std::sync::Mutex<Option<CarSound>>,
    /// the cutscene clips, once a worker has decoded them
    cine: std::sync::Mutex<Option<cine::Bank>>,
    params: [AtomicU32; Params::N],
    slots: [AtomicU64; RING],
    head: AtomicUsize,  // written by the game thread
    tail: AtomicUsize,  // written by the audio thread
    pending: AtomicU32, // seconds of co-driver speech still queued (f32 bits)
}
impl Shared {
    fn new() -> Self {
        Shared {
            swap: std::sync::Mutex::new(None),
            cine: std::sync::Mutex::new(None),
            params: [const { AtomicU32::new(0) }; Params::N],
            slots: [const { AtomicU64::new(0) }; RING],
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            pending: AtomicU32::new(0),
        }
    }
    fn store(&self, p: &Params) {
        for (a, v) in self.params.iter().zip(p.to_array()) {
            a.store(v.to_bits(), Ordering::Relaxed);
        }
    }
    fn load(&self) -> Params {
        let mut a = [0.0; Params::N];
        for (v, s) in a.iter_mut().zip(&self.params) {
            *v = f32::from_bits(s.load(Ordering::Relaxed));
        }
        Params::from_array(&a)
    }
    /// Game thread only. Events are dropped when the ring is full.
    fn push(&self, e: Event) {
        let h = self.head.load(Ordering::Relaxed);
        if h.wrapping_sub(self.tail.load(Ordering::Acquire)) < RING {
            self.slots[h % RING].store(e.pack(), Ordering::Relaxed);
            self.head.store(h.wrapping_add(1), Ordering::Release);
        }
    }
    /// Audio thread only.
    fn pop(&self) -> Option<Event> {
        loop {
            let t = self.tail.load(Ordering::Relaxed);
            if t == self.head.load(Ordering::Acquire) {
                return None;
            }
            let e = self.slots[t % RING].load(Ordering::Relaxed);
            self.tail.store(t.wrapping_add(1), Ordering::Release);
            if let Some(e) = Event::unpack(e) {
                return Some(e);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Public interface
// ---------------------------------------------------------------------------------------------
pub struct AudioEngine {
    shared: Arc<Shared>,
    director: Director,
    last: Option<Instant>,
    params: Params,
    horn: bool,
    master: f32,
    paused: bool,
    sr: f32,
    _stream: cpal::Stream,
}

fn build_stream<T>(device: &cpal::Device, cfg: cpal::StreamConfig, shared: Arc<Shared>, mut mixer: Mixer) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let ch = (cfg.channels as usize).max(1);
    let mut scratch = [0.0f32; 512];
    device.build_output_stream(
        cfg,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            // never wait on the game thread here: if it holds the lock, pick the car up next time
            if let Some(c) = shared.swap.try_lock().ok().and_then(|mut s| s.take()) {
                mixer.swap_car(c);
            }
            if let Some(b) = shared.cine.try_lock().ok().and_then(|mut s| s.take()) {
                mixer.set_cine(b);
            }
            for chunk in data.chunks_mut(256 * ch) {
                mixer.set_params(&shared.load());
                while let Some(e) = shared.pop() {
                    mixer.event(e);
                }
                let n = chunk.len() / ch;
                let buf = &mut scratch[..2 * n];
                mixer.render(buf);
                for (frame, s) in chunk.chunks_mut(ch).zip(buf.chunks_exact(2)) {
                    for (c, v) in frame.iter_mut().enumerate() {
                        *v = match (ch, c) {
                            (1, _) => T::from_sample(0.5 * (s[0] + s[1])),
                            (_, 0) => T::from_sample(s[0]),
                            (_, 1) => T::from_sample(s[1]),
                            _ => T::EQUILIBRIUM,
                        };
                    }
                }
            }
            shared.pending.store(mixer.voice_pending().to_bits(), Ordering::Relaxed);
        },
        |e| eprintln!("audio stream error: {e}"),
        None,
    )
}

#[allow(dead_code)]
impl AudioEngine {
    /// Returns None if no audio device is available (the game must still run).
    pub fn new(car: &CarDef) -> Option<Self> {
        let fail = |what: String| {
            eprintln!("audio: {what}; running silent");
            None
        };
        let Some(device) = cpal::default_host().default_output_device() else {
            return fail("no default output device".into());
        };
        let supported = match device.default_output_config() {
            Ok(c) => c,
            Err(e) => return fail(format!("no output config: {e}")),
        };
        let fmt = supported.sample_format();
        let cfg: cpal::StreamConfig = supported.into();
        let sr = cfg.sample_rate as f32;
        let mut mixer = Mixer::new(car, sr, voice::load_clips(&car.audio.sample_dir, sr));
        mixer.set_recordings(samples::Bank::load(&car.audio.sample_dir, sr));
        let shared = Arc::new(Shared::new());
        let params = Params { master: 1.0, rpm: car.engine.idle_rpm, ..Default::default() };
        shared.store(&params);
        let (d, sh) = (&device, shared.clone());
        let stream = match fmt {
            SampleFormat::F32 => build_stream::<f32>(d, cfg, sh, mixer),
            SampleFormat::I16 => build_stream::<i16>(d, cfg, sh, mixer),
            SampleFormat::U16 => build_stream::<u16>(d, cfg, sh, mixer),
            SampleFormat::I32 => build_stream::<i32>(d, cfg, sh, mixer),
            SampleFormat::U32 => build_stream::<u32>(d, cfg, sh, mixer),
            SampleFormat::I8 => build_stream::<i8>(d, cfg, sh, mixer),
            SampleFormat::U8 => build_stream::<u8>(d, cfg, sh, mixer),
            SampleFormat::F64 => build_stream::<f64>(d, cfg, sh, mixer),
            other => return fail(format!("unsupported sample format {other:?}")),
        };
        let stream = match stream {
            Ok(s) => s,
            Err(e) => return fail(format!("failed to build stream: {e}")),
        };
        if let Err(e) = stream.play() {
            return fail(format!("failed to start stream: {e}"));
        }
        // the cutscene's music and effects: a few MB of Vorbis, decoded off the game thread
        {
            let (dir, sh) = (car.audio.sample_dir.clone(), shared.clone());
            let _ = std::thread::Builder::new().name("cutscene audio".into()).spawn(move || {
                let b = cine::Bank::load(&dir, sr);
                if let Ok(mut s) = sh.cine.lock() {
                    *s = Some(b);
                }
            });
        }
        Some(AudioEngine { shared, director: Director::new(car), last: None, params, horn: false, master: 1.0, paused: false, sr, _stream: stream })
    }

    /// Switch to another car's sound without touching the audio device: its engine is built on a
    /// worker thread and the stream swaps it in between two buffers.
    pub fn set_car(&mut self, car: &CarDef) {
        self.director = Director::new(car);
        self.params.rpm = car.engine.idle_rpm;
        let (car, sr, shared) = (car.clone(), self.sr, self.shared.clone());
        let _ = std::thread::Builder::new().name("car sound".into()).spawn(move || {
            let c = CarSound::new(&car, sr);
            if let Ok(mut s) = shared.swap.lock() {
                *s = Some(c);
            }
        });
    }

    /// Once per frame.
    pub fn update(&mut self, s: &VehicleState, env: &Env) {
        let now = Instant::now();
        let dt = self.last.map_or(0.016, |t| (now - t).as_secs_f32());
        self.last = Some(now);
        let sh = &self.shared;
        self.params = self.director.step(s, env, dt, &mut |e| sh.push(e));
        self.publish();
    }

    pub fn sfx(&mut self, s: Sfx) {
        self.shared.push(Event::Sfx(s));
    }

    /// Play a cutscene clip (linear gain).
    pub fn cine(&mut self, c: cine::Clip, gain: f32) {
        self.shared.push(Event::Cine(c as u8, gain));
    }
    /// Push the game's own sound down under a cutscene: 0 normal .. 1 nearly silent.
    pub fn cine_duck(&mut self, d: f32) {
        self.shared.push(Event::CineDuck(d));
    }
    /// Fade the cutscene's sound out over `secs` and bring the game back up.
    pub fn cine_stop(&mut self, secs: f32) {
        self.shared.push(Event::CineStop(secs));
    }

    /// Queue co-driver words. If more than two seconds of older notes are still waiting they are
    /// stale by now and get dropped (the word being spoken finishes).
    pub fn say(&mut self, words: &[&str]) {
        if f32::from_bits(self.shared.pending.load(Ordering::Relaxed)) > 2.0 {
            self.shared.push(Event::VoiceFlush);
        }
        for id in words.iter().filter_map(|w| voice::word_id(w)).take(10) {
            self.shared.push(Event::Voice(id));
        }
    }

    pub fn set_horn(&mut self, on: bool) {
        self.horn = on;
        self.publish();
    }
    /// 0..1
    pub fn set_master(&mut self, v: f32) {
        self.master = sane(v, 1.0).clamp(0.0, 1.0);
        self.publish();
    }
    /// Fade the world and the co-driver to silence and freeze them. Jingles and UiTick still play.
    pub fn set_paused(&mut self, on: bool) {
        self.paused = on;
        self.publish();
    }

    fn publish(&mut self) {
        self.params.horn = self.horn as u8 as f32;
        self.params.master = self.master;
        self.params.paused = self.paused as u8 as f32;
        self.shared.store(&self.params);
    }
}

#[cfg(test)]
#[path = "audio/tests.rs"]
mod tests;
