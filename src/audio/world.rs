//! Everything that is not engine or tyres: chassis, collisions, weather, forest, horn, jingles.
use super::dsp::*;
use super::tires::{Grains, Spec};
use crate::common::Sfx;
use std::f32::consts::TAU;

/// Which bus a voice is mixed into.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bus {
    /// Structure-borne: louder in the cabin.
    Int,
    /// Outside the car: gets muffled in the cabin and echoes off the trees.
    Ext,
}

/// Up to four damped resonances plus a filtered noise burst: bangs, pings, clicks.
#[derive(Clone, Copy)]
struct Modal {
    on: bool,
    delay: u32,
    c: [f32; 4],
    r2: [f32; 4],
    y1: [f32; 4],
    y2: [f32; 4],
    nenv: f32,
    ndec: f32,
    nf: Svf,
    low: bool,
    life: u32,
    l: f32,
    r: f32,
    bus: Bus,
}
impl Default for Modal {
    fn default() -> Self {
        Modal {
            on: false,
            delay: 0,
            c: [0.0; 4],
            r2: [0.0; 4],
            y1: [0.0; 4],
            y2: [0.0; 4],
            nenv: 0.0,
            ndec: 0.0,
            nf: Svf::default(),
            low: false,
            life: 0,
            l: 0.0,
            r: 0.0,
            bus: Bus::Int,
        }
    }
}

/// Sine whose pitch falls: the body of a thump.
#[derive(Clone, Copy, Default)]
struct Thud {
    on: bool,
    ph: f32,
    f: f32,
    f_end: f32,
    fa: f32,
    env: f32,
    dec: f32,
    pan: f32,
}

#[derive(Clone, Copy, Default)]
struct Note {
    on: bool,
    delay: u32,
    ph: f32,
    inc: f32,
    env: f32,
    dec: f32,
    hold: u32,
    atk: f32,
    amp: f32,
    bell: bool,
}

#[derive(Clone, Copy, Default)]
struct Bird {
    wait: f32,
    left: u32,
    kind: u32,
    t: f32,
    dur: f32,
    gap: f32,
    f0: f32,
    f1: f32,
    trill: f32,
    ph: f32,
    amp: f32,
    l: f32,
    r: f32,
    sounding: bool,
}

#[derive(Default, Clone, Copy)]
pub struct WorldIn {
    pub speed: f32,
    pub brake: f32,
    /// 0..1 ABS activity
    pub abs: f32,
    /// 0..1 body dragging on the ground
    pub scrape: f32,
    pub rough: f32,
    pub grounded: f32,
    pub rain: f32,
    /// how much of the synthesised rain hiss to keep (less when a recording of rain is playing)
    pub rain_bed: f32,
    pub night: f32,
    pub inside: f32,
    pub forest: f32,
    pub horn: f32,
}

#[derive(Default, Clone, Copy)]
pub struct WorldOut {
    pub int: [f32; 2],
    pub ext: [f32; 2],
    pub rattle: f32,
    pub brake: f32,
    pub wind: [f32; 2],
    pub rain_out: [f32; 2],
    pub rain_roof: [f32; 2],
    pub thunder: [f32; 2],
    pub birds: [f32; 2],
    pub crickets: [f32; 2],
    pub breeze: [f32; 2],
    pub horn: f32,
}

pub struct World {
    sr: f32,
    rng: Rng,
    modal: [Modal; 48],
    /// seconds since the glass last broke (it only shatters once in a while)
    glass_t: f32,
    /// windscreen wiper cycle, seconds
    wiper: f32,
    thuds: [Thud; 10],
    notes: [Note; 16],
    birds: [Bird; 3],
    drops: Grains<56>,
    crunch: Grains<40>,
    crunch_t: f32,
    crunch_amp: f32,
    drop_next: f32,
    rattle_env: f32,
    rattle_bp: Svf,
    rattle_next: f32,
    g_rattle: f32,
    // brakes
    br_on: f32,
    br_ph: [f32; 2],
    abs_ph: f32,
    g_scr: f32,
    scr_grit: f32,
    scr_lo: Svf,
    scr_hi: Svf,
    g_abs: f32,
    abs_bp: Svf,
    br_f: f32,
    br_bp: Svf,
    g_scrub: f32,
    g_squeal: f32,
    wheel_ph: f32,
    wheel_inc: f32,
    // weather
    wind_f: [Svf; 2],
    whistle: Svf,
    gust: f32,
    g_wind: f32,
    g_whistle: f32,
    rain_hp: [Svf; 2],
    rain_lo: [Svf; 2],
    rain: f32,
    rain_bed: f32,
    roof_lp: [Svf; 2],
    breeze_bp: [Svf; 2],
    breeze_hi: [Svf; 2],
    breeze: f32,
    breeze_t: f32,
    g_breeze: f32,
    quiet: f32,
    // thunder
    th_t: f32,
    th_bumps: [(f32, f32, f32); 6],
    th_lp: [Svf; 2],
    th_crack: Svf,
    th_env: f32,
    th_crack_env: f32,
    // crickets
    cr_t: [f32; 2],
    cr_ph: [f32; 2],
    g_cricket: f32,
    // horn
    horn_ph: [f32; 2],
    horn_env: f32,
    horn_to: f32,
    horn_bp: Svf,
    inside: f32,
}

impl World {
    pub fn new(sr: f32) -> Self {
        let two = |f: f32, q: f32| [Svf::new(f, q, sr), Svf::new(f * 1.07, q, sr)];
        World {
            sr,
            rng: Rng::new(0xbeef),
            modal: [Modal::default(); 48],
            glass_t: 10.0,
            wiper: 0.0,
            thuds: [Thud::default(); 10],
            notes: [Note::default(); 16],
            birds: [Bird { wait: 1.0, ..Default::default() }, Bird { wait: 2.6, ..Default::default() }, Bird { wait: 6.0, ..Default::default() }],
            drops: Grains::new(),
            crunch: Grains::new(),
            crunch_t: 9.0,
            crunch_amp: 0.0,
            drop_next: 1.0,
            rattle_env: 0.0,
            rattle_bp: Svf::new(2100.0, 3.0, sr),
            rattle_next: 1.0,
            g_rattle: 0.0,
            br_on: 0.0,
            br_ph: [0.0; 2],
            abs_ph: 0.0,
            g_scr: 0.0,
            scr_grit: 0.0,
            scr_lo: Svf::new(900.0, 1.2, sr),
            scr_hi: Svf::new(2900.0, 6.0, sr),
            g_abs: 0.0,
            abs_bp: Svf::new(190.0, 2.5, sr),
            br_f: 1900.0,
            br_bp: Svf::new(620.0, 1.0, sr),
            g_scrub: 0.0,
            g_squeal: 0.0,
            wheel_ph: 0.0,
            wheel_inc: 0.0,
            wind_f: two(400.0, 0.5),
            whistle: Svf::new(1300.0, 7.0, sr),
            gust: 0.0,
            g_wind: 0.0,
            g_whistle: 0.0,
            rain_hp: two(4200.0, 0.4),
            rain_lo: two(900.0, 0.6),
            rain: 0.0,
            rain_bed: 1.0,
            roof_lp: two(520.0, 0.8),
            breeze_bp: two(480.0, 0.5),
            breeze_hi: two(3600.0, 0.5),
            breeze: 0.0,
            breeze_t: 0.0,
            g_breeze: 0.0,
            quiet: 1.0,
            th_t: 99.0,
            th_bumps: [(0.0, 0.0, 1.0); 6],
            th_lp: two(200.0, 0.6),
            th_crack: Svf::new(1800.0, 0.5, sr),
            th_env: 0.0,
            th_crack_env: 0.0,
            cr_t: [0.0, 0.21],
            cr_ph: [0.0; 2],
            g_cricket: 0.0,
            horn_ph: [0.0; 2],
            horn_env: 0.0,
            horn_to: 0.0,
            horn_bp: Svf::new(1500.0, 0.7, sr),
            inside: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.modal = [Modal::default(); 48];
        self.thuds = [Thud::default(); 10];
        self.drops.clear();
        self.crunch.clear();
        for p in [&mut self.wind_f, &mut self.rain_hp, &mut self.rain_lo, &mut self.roof_lp, &mut self.breeze_bp, &mut self.breeze_hi, &mut self.th_lp] {
            p[0].reset();
            p[1].reset();
        }
        for f in [&mut self.rattle_bp, &mut self.br_bp, &mut self.whistle, &mut self.th_crack, &mut self.horn_bp] {
            f.reset();
        }
    }

    // ---- voice spawners --------------------------------------------------------------------

    /// `partials`: (Hz, seconds to -60 dB, level). `noise`: (Hz, Q, seconds, level, low-pass?).
    #[allow(clippy::too_many_arguments)]
    fn modal(&mut self, delay: f32, partials: &[(f32, f32, f32)], noise: (f32, f32, f32, f32, bool), amp: f32, pan: f32, bus: Bus) {
        let sr = self.sr;
        // free slot, else the one closest to finishing
        let mut slot = 0;
        let mut best = u32::MAX;
        for (i, m) in self.modal.iter().enumerate() {
            let left = if m.on { m.life.saturating_add(m.delay) } else { 0 };
            if left < best {
                best = left;
                slot = i;
            }
        }
        let mut m = Modal { on: true, delay: (delay * sr) as u32, bus, ..Default::default() };
        let mut longest: f32 = noise.2;
        for (i, &(f, t60, a)) in partials.iter().take(4).enumerate() {
            let w = TAU * f.clamp(20.0, 0.42 * sr) / sr;
            let rr = decay(t60, sr);
            m.c[i] = 2.0 * rr * w.cos();
            m.r2[i] = rr * rr;
            m.y1[i] = 0.0;
            m.y2[i] = -a * amp * w.sin() / m.r2[i];
            longest = longest.max(t60);
        }
        m.nenv = noise.3 * amp;
        m.ndec = decay(noise.2, sr);
        m.nf = Svf::new(noise.0, noise.1, sr);
        m.low = noise.4;
        m.life = (longest * sr) as u32;
        m.l = (1.0 - pan.max(0.0)).min(1.0);
        m.r = (1.0 + pan.min(0.0)).min(1.0);
        self.modal[slot] = m;
    }

    fn thud(&mut self, f: f32, f_end: f32, t60: f32, amp: f32, pan: f32) {
        let sr = self.sr;
        let i = self.thuds.iter().position(|t| !t.on).unwrap_or(0);
        self.thuds[i] = Thud { on: true, ph: 0.0, f, f_end, fa: alpha(0.03, 1.0 / sr), env: amp, dec: decay(t60, sr), pan };
    }

    fn note(&mut self, delay: f32, f: f32, hold: f32, t60: f32, amp: f32, bell: bool) {
        let sr = self.sr;
        if let Some(n) = self.notes.iter_mut().find(|n| !n.on) {
            *n = Note {
                on: true,
                delay: (delay * sr) as u32,
                ph: 0.0,
                inc: f / sr,
                env: 1.0,
                dec: decay(t60, sr),
                hold: (hold * sr) as u32,
                atk: 0.0,
                amp,
                bell,
            };
        }
    }

    /// A stone hitting the floor or a wheel arch.
    pub fn ping(&mut self, e: f32) {
        let k = self.rng.range(0.75, 1.5);
        let pan = 0.7 * self.rng.white();
        if self.rng.uniform() < 0.4 {
            // arch liner: dull
            let f = 260.0 * k;
            self.modal(0.0, &[(f, 0.07, 0.6), (f * 2.3, 0.05, 0.35)], (900.0, 0.8, 0.025, 0.9, false), e, pan, Bus::Int);
        } else {
            // steel floor / sump guard: bright, inharmonic
            let f = 620.0 * k;
            let t = 0.06 + 0.22 * e;
            self.modal(
                0.0,
                &[(f, t, 0.35), (f * 1.59, t * 0.8, 0.4), (f * 2.83, t * 0.6, 0.35), (f * 4.17, t * 0.4, 0.25)],
                (3500.0, 1.0, 0.012, 0.8, false),
                e,
                pan,
                Bus::Int,
            );
        }
    }

    /// Suspension bump, `a` 0..1.5, wheel pan -1..1.
    pub fn thump(&mut self, a: f32, pan: f32) {
        let f = self.rng.range(85.0, 115.0);
        self.thud(f, 48.0, 0.16, 0.7 * a, 0.4 * pan);
        let r = self.rng.range(0.85, 1.2);
        self.modal(0.004, &[(210.0 * r, 0.07, 0.3), (395.0 * r, 0.05, 0.18)], (330.0, 0.7, 0.05, 1.1, true), a, 0.5 * pan, Bus::Int);
        self.rattle_env += 0.5 * a;
    }

    /// Bump stop hit.
    pub fn bottom(&mut self, a: f32, pan: f32) {
        self.thud(120.0, 45.0, 0.25, a, 0.4 * pan);
        let r = self.rng.range(0.9, 1.15);
        self.modal(0.0, &[(340.0 * r, 0.16, 0.5), (787.0 * r, 0.12, 0.35), (1430.0 * r, 0.08, 0.25)], (1200.0, 0.6, 0.03, 1.0, false), a, 0.5 * pan, Bus::Int);
        self.rattle_env += 1.2 * a;
    }

    pub fn land(&mut self, a: f32) {
        self.thud(95.0, 36.0, 0.42, 1.3 * a, 0.0);
        // big landings: the springs sing, the sump guard clangs, loose things jump in the boot
        if a > 0.6 {
            let r = self.rng.range(0.9, 1.1);
            self.modal(0.02, &[(72.0 * r, 0.5, 0.4), (161.0 * r, 0.35, 0.2)], (300.0, 0.7, 0.02, 0.2, true), 0.8 * a, 0.0, Bus::Ext);
            self.modal(0.006, &[(640.0 * r, 0.25, 0.4), (1010.0 * r, 0.2, 0.35), (1790.0 * r, 0.14, 0.25)], (2400.0, 0.8, 0.03, 0.8, false), 0.7 * a, 0.0, Bus::Ext);
            for i in 0..3 {
                let d = 0.03 + 0.05 * i as f32 + self.rng.range(0.0, 0.04);
                let f = self.rng.range(220.0, 480.0);
                let pa = 0.4 * self.rng.white();
                self.modal(d, &[(f, 0.06, 0.4), (f * 2.3, 0.04, 0.2)], (900.0, 0.8, 0.02, 0.6, true), 0.4 * a, pa, Bus::Int);
            }
        }
        self.modal(0.0, &[(155.0, 0.18, 0.5), (290.0, 0.12, 0.3)], (420.0, 0.7, 0.11, 1.6, true), a, 0.0, Bus::Ext);
        self.modal(0.012, &[(460.0, 0.14, 0.4), (1130.0, 0.10, 0.25)], (2200.0, 0.6, 0.06, 0.6, false), a, 0.0, Bus::Int);
        self.rattle_env += 2.0 * a;
    }

    /// Body collision, `dv` m/s of speed lost.
    pub fn crash(&mut self, dv: f32) {
        let a = (dv / 8.0).clamp(0.05, 1.6).powf(0.65);
        self.thud(105.0, 38.0, 0.25 + 0.2 * a, 1.5 * a, 0.0);
        self.modal(0.0, &[(180.0, 0.2, 0.5), (327.0, 0.2, 0.4), (611.0, 0.15, 0.3)], (700.0, 0.5, 0.16, 2.4, true), a, 0.0, Bus::Ext);
        let k = self.rng.range(0.85, 1.2);
        self.modal(0.003, &[(905.0 * k, 0.28, 0.35), (1490.0 * k, 0.22, 0.3), (2310.0 * k, 0.18, 0.25), (3770.0 * k, 0.12, 0.2)], (2600.0, 0.5, 0.09, 1.2, false), a, 0.2, Bus::Ext);
        self.crunch_t = 0.0;
        self.crunch_amp = self.crunch_amp.max(a);
        // panels folding: a low, tearing crumple; the bumper's plastic cracks
        if dv > 2.5 {
            let pb = 0.15 * self.rng.white();
            self.modal(0.004, &[(95.0, 0.3, 0.3), (143.0, 0.25, 0.25)], (380.0, 0.5, 0.3 + 0.15 * a, 1.6, true), a, pb, Bus::Ext);
            let k = self.rng.range(0.9, 1.15);
            let pc = 0.3 * self.rng.white();
            self.modal(0.0, &[(1180.0 * k, 0.03, 0.4), (1920.0 * k, 0.02, 0.3)], (1500.0 * k, 1.4, 0.035, 1.2, false), 0.8 * a, pc, Bus::Ext);
        }
        self.rattle_env += 2.5 * a;
        // a big hit breaks glass: a sharp crack, then shards tinkling down for a second
        if dv > 7.0 && self.glass_t > 2.5 {
            self.glass_t = 0.0;
            let g = ((dv - 7.0) / 8.0).clamp(0.4, 1.0);
            self.modal(0.002, &[(2650.0, 0.05, 0.5), (4370.0, 0.04, 0.4), (6900.0, 0.03, 0.35)], (5200.0, 0.6, 0.06, 1.6, false), g, 0.0, Bus::Ext);
            for i in 0..18 {
                let d = 0.02 + self.rng.uniform().powf(1.6) * 1.1 + 0.01 * i as f32;
                let f = self.rng.log_range(2800.0, 9500.0);
                let e = g * self.rng.range(0.12, 0.45) * (1.0 - 0.5 * d);
                let p = 0.9 * self.rng.white();
                self.modal(d, &[(f, 0.05, 0.45), (f * 1.73, 0.035, 0.3), (f * 2.41, 0.025, 0.2)], (f, 1.5, 0.008, 0.5, false), e, p, Bus::Ext);
            }
        }
        // bits falling off
        let n = if dv > 3.0 { ((dv - 2.0) * 0.8).min(8.0) as u32 } else { 0 };
        for _ in 0..n {
            let d = self.rng.range(0.15, 1.3);
            let f = self.rng.log_range(1300.0, 4800.0);
            let e = 0.35 * a * self.rng.uniform();
            let p = 0.8 * self.rng.white();
            self.modal(d, &[(f, 0.09, 0.4), (f * 1.47, 0.07, 0.3), (f * 2.09, 0.05, 0.25)], (f, 1.0, 0.02, 0.8, false), e, p, Bus::Ext);
        }
    }

    /// Gear lever / dog engagement.
    pub fn shift(&mut self) {
        let r = self.rng.range(0.94, 1.06);
        self.thud(130.0, 70.0, 0.09, 0.55, 0.0);
        self.modal(0.0, &[(410.0 * r, 0.06, 0.4), (980.0 * r, 0.05, 0.35), (2150.0 * r, 0.035, 0.3)], (1800.0, 0.7, 0.018, 0.9, false), 0.9, 0.0, Bus::Int);
        self.modal(0.045, &[(330.0 * r, 0.07, 0.4), (1240.0 * r, 0.04, 0.3)], (1100.0, 0.7, 0.02, 0.6, false), 0.6, 0.0, Bus::Int);
    }

    /// Backlash taken up in the driveline.
    pub fn clunk(&mut self, a: f32) {
        self.thud(140.0, 85.0, 0.08, 0.5 * a, 0.0);
        self.modal(0.0, &[(270.0, 0.09, 0.4), (590.0, 0.06, 0.25)], (700.0, 0.8, 0.02, 0.6, true), a, 0.0, Bus::Int);
    }

    pub fn handbrake(&mut self, on: bool) {
        if on {
            for i in 0..5 {
                let r = self.rng.range(0.93, 1.08);
                let t = 0.028 * i as f32;
                self.modal(t, &[(2350.0 * r, 0.02, 0.5), (4100.0 * r, 0.012, 0.35), (900.0 * r, 0.015, 0.2)], (3800.0, 1.0, 0.006, 1.0, false), 0.55 + 0.08 * i as f32, 0.1, Bus::Int);
            }
        } else {
            self.modal(0.0, &[(2000.0, 0.02, 0.4)], (3000.0, 1.0, 0.008, 0.8, false), 0.6, 0.1, Bus::Int);
            self.modal(0.06, &[(310.0, 0.06, 0.6), (850.0, 0.05, 0.4)], (900.0, 0.8, 0.02, 0.9, true), 0.9, 0.1, Bus::Int);
        }
    }

    pub fn sfx(&mut self, s: Sfx) {
        match s {
            Sfx::CountBeep => self.note(0.0, 740.0, 0.16, 0.12, 1.0, false),
            Sfx::CountGo => {
                self.note(0.0, 1480.0, 0.5, 0.25, 1.0, false);
                self.note(0.0, 1110.0, 0.5, 0.25, 0.6, false);
            }
            Sfx::Checkpoint => {
                self.note(0.0, 1046.5, 0.0, 0.5, 0.7, true);
                self.note(0.09, 1568.0, 0.0, 0.8, 0.8, true);
            }
            Sfx::Finish => {
                for (i, f) in [523.3, 659.3, 784.0, 1046.5].into_iter().enumerate() {
                    self.note(0.13 * i as f32, f, 0.05, 0.7, 0.7, true);
                }
                for f in [523.3, 784.0, 1318.5] {
                    self.note(0.56, f, 0.35, 1.6, 0.5, true);
                }
            }
            Sfx::NewRecord => {
                for (i, f) in [784.0, 987.8, 1174.7, 1568.0, 1975.5, 2349.3].into_iter().enumerate() {
                    self.note(0.075 * i as f32, f, 0.0, 0.9, 0.6, true);
                }
            }
            Sfx::UiTick => self.note(0.0, 1900.0, 0.004, 0.03, 0.5, false),
            Sfx::Reset => {
                self.note(0.0, 520.0, 0.04, 0.12, 0.5, false);
                self.note(0.08, 390.0, 0.04, 0.18, 0.5, false);
            }
            Sfx::Thunder | Sfx::ThunderFar => {
                // far off: no crack, and a softer, longer roll
                let far = s == Sfx::ThunderFar;
                self.th_t = 0.0;
                self.th_crack_env = if far { 0.0 } else { self.rng.range(0.3, 1.0) };
                let mut t = 0.02;
                let a = if far { 0.35 } else { 1.0 };
                for b in self.th_bumps.iter_mut() {
                    *b = (t, a * self.rng.range(0.35, 1.0) * (-t / 4.0_f32).exp(), self.rng.range(0.4, 1.3));
                    t += self.rng.range(0.25, 1.1);
                }
            }
        }
    }

    // ---- per control block -----------------------------------------------------------------

    pub fn control(&mut self, p: &WorldIn, dt: f32) {
        let sr = self.sr;
        let v = p.speed;
        self.inside = p.inside;

        // loose trim on rough ground
        self.rattle_env = (self.rattle_env * (1.0 - alpha(0.09, dt))).min(4.0);
        let energy = p.rough * 0.8 + self.rattle_env;
        self.rattle_next -= (energy * 16.0).min(60.0) * dt;
        if self.rattle_next <= 0.0 {
            self.rattle_next = self.rng.expo();
            self.g_rattle = (0.3 + 0.7 * self.rng.uniform()) * energy.min(1.6);
            let f = self.rng.log_range(1100.0, 3600.0);
            self.rattle_bp.set(f, 3.5, sr);
        }

        // brakes
        let press = p.brake;
        if press > 0.15 && self.br_on <= 0.15 {
            self.br_f = self.rng.range(1650.0, 2300.0);
        }
        self.br_on = press;
        let on = smoothstep(0.1, 0.5, press) * p.grounded;
        let low = smoothstep(0.25, 1.0, v) * (1.0 - smoothstep(4.0, 8.0, v));
        self.g_squeal += alpha(0.06, dt) * (on * low - self.g_squeal);
        let sc = on * smoothstep(0.3, 2.0, v) * (1.0 - 0.75 * smoothstep(8.0, 30.0, v));
        self.g_scrub += alpha(0.05, dt) * (sc - self.g_scrub);
        self.br_bp.set(420.0 + 22.0 * v, 0.9, sr);
        self.g_scr += alpha(0.04, dt) * (p.scrape - self.g_scr);
        self.scr_hi.set(self.rng.range(2300.0, 3600.0), 6.0, sr);
        self.g_abs += alpha(0.03, dt) * (p.abs * smoothstep(1.0, 4.0, v) * p.grounded - self.g_abs);
        self.wheel_inc = v / 2.05 / sr;

        // wind
        let w = self.rng.white();
        self.gust += alpha(0.5, dt) * (w * 18.0 - self.gust);
        self.g_wind = (v / 45.0).powi(2).min(1.8) * (1.0 + 0.25 * self.gust.clamp(-1.0, 1.0));
        self.g_whistle = smoothstep(22.0, 55.0, v) * p.inside;
        for (c, f) in self.wind_f.iter_mut().enumerate() {
            f.set(230.0 + 14.0 * v + 25.0 * c as f32, 0.5, sr);
        }
        self.whistle.set(900.0 + 12.0 * v, 8.0, sr);

        // rain: individual drops on the bodywork
        self.rain += alpha(0.4, dt) * (p.rain - self.rain);
        self.rain_bed = p.rain_bed;
        self.glass_t += dt;
        // windscreen wipers in the rain, heard from the cabin: a swish each way, a thunk at each end
        if self.rain > 0.25 && p.inside > 0.5 {
            let period = if self.rain > 0.7 { 1.1 } else { 1.6 };
            let before = self.wiper;
            self.wiper = (self.wiper + dt) % period;
            let stroke = 0.45;
            for (at, way) in [(0.0f32, -0.3f32), (stroke, 0.3)] {
                if before <= at && self.wiper > at || (at == 0.0 && self.wiper < before) {
                    let r = self.rng.range(0.95, 1.05);
                    self.modal(0.0, &[(190.0 * r, 0.06, 0.4), (520.0 * r, 0.04, 0.2)], (1500.0, 0.6, 0.38, 0.35, false), 0.9, way, Bus::Int);
                    self.modal(stroke - 0.02, &[(150.0 * r, 0.05, 0.45), (860.0 * r, 0.03, 0.2)], (600.0, 0.8, 0.02, 0.3, true), 1.0, -way, Bus::Int);
                }
            }
        } else {
            self.wiper = 0.0;
        }
        self.drop_next -= self.rain * 170.0 * (1.0 + v / 40.0) * dt;
        let mut guard = 0;
        while self.drop_next <= 0.0 && guard < 4 && self.rain > 0.01 {
            guard += 1;
            self.drop_next += self.rng.expo();
            let u = self.rng.uniform();
            let f = if p.inside > 0.5 { self.rng.log_range(330.0, 1500.0) } else { self.rng.log_range(1200.0, 5000.0) };
            let amp = 0.12 + 0.75 * u * u * u * u;
            let pan = 0.9 * self.rng.white();
            let t60 = self.rng.range(0.008, 0.03);
            self.drops.spawn(sr, Spec { f, q: 2.0, t60, attack: 0.0, amp, pan, delay: 0 });
        }
        if self.rain <= 0.01 {
            self.drop_next = 1.0;
        }

        // forest, hidden by speed and rain
        self.quiet = p.forest / (1.0 + (v / 9.0).powi(2)) * (1.0 - 0.6 * p.inside);
        self.breeze_t -= dt;
        if self.breeze_t <= 0.0 {
            self.breeze_t = self.rng.range(1.5, 4.0);
            self.breeze = self.rng.range(0.25, 1.0);
        }
        self.g_breeze += alpha(1.2, dt) * (self.breeze * (0.25 + 0.75 * p.forest) / (1.0 + (v / 12.0).powi(2)) - self.g_breeze);
        self.g_cricket += alpha(0.5, dt) * (smoothstep(0.5, 0.9, p.night) * (1.0 - clamp01(p.rain * 2.0)) * self.quiet - self.g_cricket);
        let day = (1.0 - smoothstep(0.25, 0.6, p.night)) * (1.0 - clamp01(p.rain * 1.5));
        let night = smoothstep(0.6, 0.95, p.night) * (1.0 - clamp01(p.rain * 1.5));
        for i in 0..self.birds.len() {
            let owl = i == 2;
            let want = if owl { night } else { day };
            let b = &mut self.birds[i];
            if b.left > 0 {
                continue;
            }
            b.wait -= dt;
            if b.wait > 0.0 {
                continue;
            }
            if want < 0.3 || self.quiet < 0.02 {
                b.wait = self.rng.range(0.5, 2.0);
                continue;
            }
            let kind = if owl { 4 } else { [0, 0, 1, 2, 3, 3][(self.rng.next_u32() % 6) as usize] };
            let pan = 0.9 * self.rng.white();
            b.kind = kind;
            b.left = match kind {
                0 => 3 + self.rng.next_u32() % 5,
                1 => 4 + 2 * (self.rng.next_u32() % 3),
                2 => 1,
                3 => 2 + self.rng.next_u32() % 3,
                _ => 4,
            };
            b.wait = if owl { self.rng.range(9.0, 18.0) } else { self.rng.range(1.2, 5.0) };
            b.amp = self.rng.range(0.25, 1.0) * if kind == 1 { 0.6 } else { 1.0 };
            b.l = (0.5 * (1.0 - pan)).sqrt();
            b.r = (0.5 * (1.0 + pan)).sqrt();
            b.f0 = self.rng.range(0.9, 1.12); // this individual's pitch
            b.t = 0.0;
            b.sounding = false;
            b.gap = 0.0;
        }

        // thunder envelope
        if self.th_t < 12.0 {
            self.th_t += dt;
            let t = self.th_t;
            let mut e = 0.0;
            for &(t0, a, tau) in &self.th_bumps {
                if t > t0 {
                    let x = t - t0;
                    e += a * (x / 0.08).min(1.0) * (-x / tau).exp();
                }
            }
            self.th_env += alpha(0.02, dt) * (e - self.th_env);
            self.th_crack_env *= 1.0 - alpha(0.12, dt);
            for f in self.th_lp.iter_mut() {
                f.set(60.0 + 420.0 * (-t / 0.7).exp(), 0.6, sr);
            }
        } else {
            self.th_env = 0.0;
            self.th_crack_env = 0.0;
        }

        self.horn_to = p.horn;

        // crash crunch: a burst of small metallic breaks
        if self.crunch_t < 0.35 {
            let k = 1.0 - self.crunch_t / 0.35;
            self.crunch_t += dt;
            if self.rng.uniform() < 130.0 * k * dt {
                let f = self.rng.log_range(500.0, 3800.0);
                let t60 = self.rng.range(0.01, 0.05);
                let amp = self.crunch_amp * k * self.rng.range(0.3, 1.0);
                let pan = 0.6 * self.rng.white();
                self.crunch.spawn(sr, Spec { f, q: 2.5, t60, attack: 0.0, amp, pan, delay: 0 });
            }
        } else {
            self.crunch_amp = 0.0;
        }
    }

    #[inline]
    fn bird(b: &mut Bird, rng: &mut Rng, sr: f32) -> f32 {
        if b.left == 0 {
            return 0.0;
        }
        b.t += 1.0 / sr;
        if !b.sounding {
            if b.t < b.gap {
                return 0.0;
            }
            b.t = 0.0;
            b.sounding = true;
            let p = b.f0;
            (b.dur, b.gap, b.f0, b.f1, b.trill) = match b.kind {
                0 => (0.07, rng.range(0.05, 0.09), p, 0.66, 0.0),
                1 => (0.22, if b.left % 2 == 0 { 0.16 } else { 0.8 }, p, 1.0, 0.0),
                2 => (0.9, 0.0, p, 0.95, 27.0),
                3 => (0.16, rng.range(0.08, 0.2), p, 1.6, 0.0),
                _ => ([0.45, 0.2, 0.2, 0.7][(b.left % 4) as usize], 0.22, p, 0.95, 0.0),
            };
        }
        let x = b.t / b.dur;
        if x >= 1.0 {
            b.t = 0.0;
            b.sounding = false;
            b.left -= 1;
            return 0.0;
        }
        let base = match b.kind {
            0 => 5000.0,
            1 => if b.left % 2 == 0 { 660.0 } else { 545.0 },
            2 => 4300.0,
            3 => 2600.0,
            _ => 360.0,
        };
        let mut f = base * b.f0 * lerp(1.0, b.f1, x);
        let mut env = (x * 12.0).min(1.0) * ((1.0 - x) * 4.0).min(1.0);
        if b.trill > 0.0 {
            let s = (TAU * b.trill * b.t).sin();
            f *= 1.0 + 0.08 * s;
            env *= 0.6 + 0.4 * s;
        }
        b.ph = (b.ph + f / sr).fract();
        let s = (TAU * b.ph).sin();
        (s + if b.kind >= 4 || b.kind == 1 { 0.12 * (2.0 * TAU * b.ph).sin() } else { 0.0 }) * env * b.amp
    }

    /// Jingles and menu ticks only (keeps working while the world is paused).
    #[inline]
    pub fn sfx_tick(&mut self) -> f32 {
        let mut out = 0.0;
        let a_atk = 1.0 / (0.003 * self.sr);
        for n in self.notes.iter_mut() {
            if !n.on {
                continue;
            }
            if n.delay > 0 {
                n.delay -= 1;
                continue;
            }
            n.atk = (n.atk + a_atk).min(1.0);
            n.ph = (n.ph + n.inc).fract();
            let w = TAU * n.ph;
            let s = if n.bell {
                w.sin() + 0.35 * n.env * (2.0 * w).sin() + 0.18 * n.env * n.env * (3.0 * w).sin()
            } else {
                w.sin() + 0.25 * (3.0 * w).sin() + 0.1 * (5.0 * w).sin()
            };
            out += s * n.env * n.atk * n.amp;
            if n.hold > 0 {
                n.hold -= 1;
            } else {
                n.env *= n.dec;
                if n.env < 1e-3 {
                    n.on = false;
                }
            }
        }
        out
    }

    #[inline]
    pub fn tick(&mut self) -> WorldOut {
        let mut o = WorldOut::default();
        let sr = self.sr;
        let n = [self.rng.white(), self.rng.white()];
        let m = [self.rng.white(), self.rng.white()];

        for v in self.modal.iter_mut() {
            if !v.on {
                continue;
            }
            if v.delay > 0 {
                v.delay -= 1;
                continue;
            }
            let mut y = 0.0;
            for i in 0..4 {
                let t = v.c[i] * v.y1[i] - v.r2[i] * v.y2[i];
                v.y2[i] = v.y1[i];
                v.y1[i] = t;
                y += t;
            }
            let (lp, bp, _) = v.nf.tick(n[0] * v.nenv);
            y += if v.low { lp } else { bp };
            v.nenv *= v.ndec;
            let out = if v.bus == Bus::Int { &mut o.int } else { &mut o.ext };
            out[0] += y * v.l;
            out[1] += y * v.r;
            if v.life == 0 {
                v.on = false;
            } else {
                v.life -= 1;
            }
        }
        for t in self.thuds.iter_mut() {
            if !t.on {
                continue;
            }
            t.f += t.fa * (t.f_end - t.f);
            t.ph = (t.ph + t.f / sr).fract();
            let y = (TAU * t.ph).sin() * t.env;
            t.env *= t.dec;
            o.int[0] += y * (1.0 - 0.5 * t.pan.max(0.0));
            o.int[1] += y * (1.0 + 0.5 * t.pan.min(0.0));
            if t.env < 1e-3 {
                t.on = false;
            }
        }
        self.crunch.tick(m[0], &mut o.ext);

        // rattles
        self.g_rattle *= 1.0 - 1.0 / (0.010 * sr);
        o.rattle = self.rattle_bp.bp(n[1] * self.g_rattle) * 2.0;

        // brakes
        self.wheel_ph = (self.wheel_ph + self.wheel_inc).fract();
        let disc = 0.75 + 0.25 * (TAU * self.wheel_ph).sin();
        let scrub = self.br_bp.bp(m[1]) * self.g_scrub * disc;
        let mut squeal = 0.0;
        if self.g_squeal > 1e-3 {
            let f = self.br_f * (1.0 + 0.004 * n[0] + 0.012 * (disc - 0.75));
            self.br_ph[0] = (self.br_ph[0] + f / sr).fract();
            self.br_ph[1] = (self.br_ph[1] + f * 1.503 / sr).fract();
            squeal = ((TAU * self.br_ph[0]).sin() + 0.4 * (TAU * self.br_ph[1]).sin()) * self.g_squeal * self.g_squeal * disc;
        }
        // ABS: the pump and valves chattering at about 15 Hz, a buzz you feel through the pedal
        let mut abs = 0.0;
        if self.g_abs > 1e-3 {
            self.abs_ph = (self.abs_ph + 15.0 / sr).fract();
            let pulse = (1.0 - self.abs_ph * 4.0).max(0.0);
            abs = (self.abs_bp.bp(n[0]) * 3.0 + 0.5 * (TAU * 55.0 * self.abs_ph).sin()) * pulse * pulse * self.g_abs;
        }
        o.brake = scrub + 0.45 * squeal + 2.5 * abs;
        // metal dragging on the ground: a grinding roar, a screech on top, and grit catching
        if self.g_scr > 1e-3 {
            self.scr_grit += 0.004 * (m[0] - self.scr_grit);
            let grit = (0.5 + 12.0 * self.scr_grit.abs()).min(2.0);
            let y = (self.scr_lo.bp(n[1]) * 1.6 + self.scr_hi.bp(m[1]) * 0.7) * grit * self.g_scr * 1.4;
            o.ext[0] += y;
            o.ext[1] += y;
        }

        for c in 0..2 {
            o.wind[c] = self.wind_f[c].lp(n[c]) * 2.2 * self.g_wind;
            let hp = self.rain_hp[c].bp(m[c]);
            let lo = self.rain_lo[c].bp(m[c]);
            o.rain_out[c] = (hp * 0.8 + lo * 0.35) * self.rain * self.rain_bed;
            o.rain_roof[c] = self.roof_lp[c].lp(m[1 - c]) * 1.6 * self.rain * self.rain_bed;
            o.breeze[c] = (self.breeze_bp[c].bp(n[c]) + 0.35 * self.breeze_hi[c].bp(m[c])) * self.g_breeze;
        }
        let wh = self.whistle.bp(n[0]) * self.g_whistle;
        o.wind[0] += wh;
        o.wind[1] += wh;
        let mut d = [0.0; 2];
        self.drops.tick(m[0], &mut d);
        let wi = self.inside;
        for c in 0..2 {
            o.rain_out[c] += d[c] * (1.0 - wi) * 0.5;
            o.rain_roof[c] += d[c] * wi;
        }

        if self.th_env > 1e-4 || self.th_crack_env > 1e-4 {
            let ck = self.th_crack.tick(n[0]).1 * self.th_crack_env * self.th_crack_env;
            for c in 0..2 {
                o.thunder[c] = self.th_lp[c].lp(0.7 * n[0] + 0.5 * m[c]) * self.th_env * 6.0 + ck;
            }
        }

        // forest
        if self.quiet > 1e-3 {
            for i in 0..3 {
                let s = Self::bird(&mut self.birds[i], &mut self.rng, sr) * self.quiet;
                o.birds[0] += s * self.birds[i].l;
                o.birds[1] += s * self.birds[i].r;
            }
        }
        if self.g_cricket > 1e-3 {
            for c in 0..2 {
                self.cr_t[c] += 1.0 / sr;
                let period = [0.62, 0.71][c];
                if self.cr_t[c] > period {
                    self.cr_t[c] -= period;
                }
                let t = self.cr_t[c];
                if t < 0.26 {
                    let pulse = (TAU * 29.0 * t * 0.5).sin();
                    let env = pulse * pulse * (t * 30.0).min(1.0) * ((0.26 - t) * 20.0).min(1.0);
                    self.cr_ph[c] = (self.cr_ph[c] + [4450.0, 4120.0][c] / sr).fract();
                    let s = (TAU * self.cr_ph[c]).sin() * env * self.g_cricket;
                    o.crickets[c] += s;
                    o.crickets[1 - c] += 0.3 * s;
                }
            }
        }

        // horn: two detuned reeds
        self.horn_env += (self.horn_to - self.horn_env) * (1.0 / (0.012 * sr));
        if self.horn_env > 1e-3 {
            let mut x = 0.0;
            for (i, f) in [415.0, 522.0].into_iter().enumerate() {
                self.horn_ph[i] = (self.horn_ph[i] + f / sr).fract();
                let s = (TAU * self.horn_ph[i]).sin();
                x += (2.8 * s + 0.6 * s * s).tanh();
            }
            o.horn = (0.5 * x + self.horn_bp.bp(x)) * 0.5 * self.horn_env;
        }
        o
    }
}
