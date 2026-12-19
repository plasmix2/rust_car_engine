//! Engine, turbo and gearbox synthesis.
//!
//! Each cylinder is followed through its own 720 degree cycle. When its exhaust valve opens it
//! injects a blowdown pulse into a waveguide runner; the runners meet at a lossy scattering
//! junction (collector), then comes pipe -> expansion chamber (silencer) -> tailpipe with an open,
//! mostly inverted reflection. What leaves the open end is what you hear. Nothing in here is a
//! looped oscillator bank: pitch, half-order "lumpiness" and the rise in brightness with load all
//! come out of the firing events and the pipes.
use super::dsp::*;
use crate::car_def::CarDef;
use std::f32::consts::{PI, TAU};

const MAX_CYL: usize = 12;
/// Speed of sound in hot exhaust gas, m/s.
const C_HOT: f32 = 520.0;

#[derive(Clone, Debug)]
pub struct Tuning {
    pub idle: f32,
    pub redline: f32,
    pub cylinders: usize,
    pub four_stroke: bool,
    pub turbo: bool,
    /// Open competition exhaust and straight-cut gears.
    pub race: bool,
    pub ratios: Vec<f32>,
    pub reverse: f32,
    pub final_drive: f32,
    pub wheel_r: f32,
    pub shift_time: f32,
    pub gear_whine: f32,
    pub pops: f32,
    pub wheeze: f32,
}
impl Tuning {
    pub fn from_car(c: &CarDef) -> Self {
        Tuning {
            idle: sane(c.engine.idle_rpm, 900.0).clamp(300.0, 5000.0),
            redline: sane(c.engine.redline_rpm, 7000.0).clamp(5500.0, 20000.0),
            cylinders: (c.engine.cylinders as usize).clamp(1, MAX_CYL),
            four_stroke: c.engine.four_stroke,
            turbo: c.engine.turbo > 0.0,
            race: c.audio.open_exhaust,
            ratios: c.drivetrain.gear_ratios.clone(),
            reverse: c.drivetrain.reverse_ratio,
            final_drive: c.drivetrain.final_drive,
            wheel_r: c.tires.radius.max(0.1),
            shift_time: c.drivetrain.shift_time.clamp(0.05, 0.4),
            gear_whine: sane(c.audio.gear_whine, 1.0).clamp(0.0, 3.0),
            pops: sane(c.audio.pops, 1.0).clamp(0.0, 3.0),
            wheeze: sane(c.audio.wheeze, 0.0).clamp(0.0, 2.0),
        }
    }
}

/// Firing order (cylinder indices in the order they fire).
fn firing_order(n: usize) -> [usize; MAX_CYL] {
    let mut o = [0usize; MAX_CYL];
    for (i, v) in o.iter_mut().enumerate() {
        *v = i;
    }
    let known: &[usize] = match n {
        3 => &[0, 2, 1],
        4 => &[0, 2, 3, 1],
        5 => &[0, 1, 3, 4, 2],
        6 => &[0, 4, 2, 5, 1, 3],
        8 => &[0, 7, 3, 2, 5, 4, 6, 1],
        _ => &[],
    };
    o[..known.len()].copy_from_slice(known);
    o
}

struct Cyl {
    ph: f32, // degrees since exhaust valve opening
    fixed: f32,
    amp: f32,
    width: f32,
    f: Line, // towards the collector
    b: Line, // back towards the valve
    arr: f32,
    lp: f32,
    len: usize,
    ticked: u8,
}

/// Mono outputs of one sample, before the mix table is applied.
#[derive(Default, Clone, Copy)]
pub struct EngOut {
    pub exhaust: f32,
    pub intake: f32,
    pub mech: f32,
    pub turbo: f32,
    pub bov: f32,
    pub gear: f32,
}

#[derive(Default, Clone, Copy)]
pub struct EngIn {
    pub rpm: f32,
    pub throttle: f32,
    pub load: f32,
    pub cut: f32,
    pub boost: f32,
    pub speed: f32,
    pub gear: f32,
}

pub struct Engine {
    t: Tuning,
    sr: f32,
    rng: Rng,
    cyl: Vec<Cyl>,
    cycle: f32,
    // pipes
    p1f: Line,
    p1b: Line,
    chf: Line,
    chb: Line,
    tlf: Line,
    tlb: Line,
    l1: usize,
    lc: usize,
    lt: usize,
    k: f32,
    y1: f32,
    turb_lp: Lp,
    ch_lp: Lp,
    open_lp: Lp,
    hp: Lp,
    edge_lp: Lp,
    edge_lp2: Lp,
    drive: f32,
    // smoothed state
    rpm: f32,
    thr: f32,
    load: f32,
    boost: f32,
    boost_hold: f32,
    thr_hold: f32,
    over_t: f32,
    cut_t: f32,  // remaining ignition cut from a gear change
    lim_on: f32, // how long the limiter flag has been on
    was_cut: bool,
    hunt: f32,
    hunt_f: f32,
    // derived, control rate
    dth: f32,
    a_blow: f32,
    a_push: f32,
    w_deg: f32,
    sigma: f32,
    noise_amt: f32,
    steep: f32,
    overrun: f32,
    idle_w: f32,
    // pops
    pop_s: f32,
    pop_f: f32,
    bang: f32,
    bang_bp: Svf,
    dec_s: f32,
    dec_f: f32,
    // intake
    in_bp: [Svf; 3],
    // mechanical
    tick_env: f32,
    tick_bp: Svf,
    knock_bp: [Svf; 2],
    knock: f32,
    dec_tick: f32,
    dec_knock: f32,
    // turbo
    whis_ph: f32,
    whis_f: f32,
    whis_jit: f32,
    whoosh: Svf,
    bov_t: f32,
    bov_amp: f32,
    bov_ph: f32,
    bov_bp: Svf,
    // gears
    g_ph: f32,
    g2_ph: f32,
    gs_ph: f32,
    g_hz: f32,
    g2_hz: f32,
    gs_hz: f32,
    g_gain: f32,
}

impl Engine {
    pub fn new(t: Tuning, sr: f32) -> Self {
        let n = t.cylinders;
        let cycle = if t.four_stroke { 720.0 } else { 360.0 };
        let order = firing_order(n);
        let mut rng = Rng::new(0x51f3);
        let samples = |m: f32| ((m / C_HOT * sr) as usize).max(2);
        let cyl = (0..n)
            .map(|c| {
                let slot = order[..n].iter().position(|&x| x == c).unwrap_or(c);
                // unequal runners: the far cylinders have longer pipes, a six has two banks of three
                let bank = if n >= 6 && c >= n / 2 { 0.22 } else { 0.0 };
                let len = samples(0.48 + if n == 4 { 0.11 } else { 0.06 } * ((c * 5 + 2) % 4) as f32 + bank);
                Cyl {
                    ph: cycle - (slot as f32 + 0.5) * cycle / n as f32,
                    fixed: 1.0 + if n == 4 { 1.0 } else { 0.45 } * (0.08 * rng.white() + [0.11, -0.08, 0.04, -0.11][c % 4]),
                    amp: 1.0,
                    width: 1.0,
                    f: Line::new(len),
                    b: Line::new(len),
                    arr: 0.0,
                    lp: 0.0,
                    len,
                    ticked: 0,
                }
            })
            .collect();
        let (l1, lc, lt) = if t.race {
            (samples(1.75), samples(0.38), samples(0.45))
        } else {
            (samples(2.1), samples(0.62), samples(0.7))
        };
        let area = if t.race { 2.2 } else { 2.7 };
        Engine {
            cycle,
            rng,
            cyl,
            p1f: Line::new(l1 + 2),
            p1b: Line::new(l1),
            chf: Line::new(lc),
            chb: Line::new(lc),
            tlf: Line::new(lt),
            tlb: Line::new(lt),
            l1,
            lc,
            lt,
            k: (1.0 - area) / (1.0 + area),
            y1: 0.0,
            turb_lp: Lp::new(if t.turbo { 3800.0 } else { 9000.0 }, sr),
            ch_lp: Lp::new(if t.race { 3200.0 } else { 1500.0 }, sr),
            open_lp: Lp::new(1500.0, sr),
            hp: Lp::new(55.0, sr),
            edge_lp: Lp::new(5000.0, sr),
            edge_lp2: Lp::new(if t.race { 13000.0 } else { 9000.0 }, sr),
            drive: 4.0,
            rpm: t.idle,
            thr: 0.0,
            load: 0.0,
            boost: 0.0,
            boost_hold: 0.0,
            thr_hold: 0.0,
            over_t: 0.0,
            cut_t: 0.0,
            lim_on: 0.0,
            was_cut: false,
            hunt: 0.0,
            hunt_f: 0.0,
            dth: 0.0,
            a_blow: 0.0,
            a_push: 0.0,
            w_deg: 15.0,
            sigma: 0.1,
            noise_amt: 0.1,
            steep: 0.0,
            overrun: 0.0,
            idle_w: 1.0,
            pop_s: 0.0,
            pop_f: 0.0,
            bang: 0.0,
            bang_bp: Svf::new(1300.0, 0.7, sr),
            dec_s: 1.0 - 1.0 / (0.007 * sr),
            dec_f: 1.0 - 1.0 / (0.0009 * sr),
            in_bp: [Svf::new(190.0, 2.0, sr), Svf::new(430.0, 2.2, sr), Svf::new(1050.0, 1.4, sr)],
            tick_env: 0.0,
            tick_bp: Svf::new(3900.0, 1.6, sr),
            knock_bp: [Svf::new(760.0, 4.0, sr), Svf::new(1750.0, 4.0, sr)],
            knock: 0.0,
            dec_tick: 1.0 - 1.0 / (0.0035 * sr),
            dec_knock: 1.0 - 1.0 / (0.0014 * sr),
            whis_ph: 0.0,
            whis_f: 2000.0,
            whis_jit: 0.0,
            whoosh: Svf::new(2500.0, 1.0, sr),
            bov_t: 9.0,
            bov_amp: 0.0,
            bov_ph: 0.0,
            bov_bp: Svf::new(1000.0, 1.6, sr),
            g_ph: 0.0,
            g2_ph: 0.0,
            gs_ph: 0.0,
            g_hz: 0.0,
            g2_hz: 0.0,
            gs_hz: 0.0,
            g_gain: 0.0,
            t,
            sr,
        }
    }

    pub fn reset(&mut self) {
        for l in [&mut self.p1f, &mut self.p1b, &mut self.chf, &mut self.chb, &mut self.tlf, &mut self.tlb] {
            l.clear();
        }
        for c in self.cyl.iter_mut() {
            c.f.clear();
            c.b.clear();
            (c.arr, c.lp) = (0.0, 0.0);
        }
        for s in self.in_bp.iter_mut().chain(self.knock_bp.iter_mut()) {
            s.reset();
        }
        for s in [&mut self.bang_bp, &mut self.tick_bp, &mut self.whoosh, &mut self.bov_bp] {
            s.reset();
        }
        for l in [&mut self.turb_lp, &mut self.ch_lp, &mut self.open_lp, &mut self.hp, &mut self.edge_lp] {
            l.y = 0.0;
        }
        (self.y1, self.pop_s, self.pop_f, self.bang) = (0.0, 0.0, 0.0, 0.0);
        (self.tick_env, self.knock) = (0.0, 0.0);
    }

    /// Unburnt mixture going off in the exhaust.
    fn pop(&mut self, amp: f32) {
        self.pop_s += amp;
        self.pop_f += amp;
        self.bang += amp;
    }

    /// Gear change: short ignition cut, crack out of the exhaust, boost dump.
    pub fn shift(&mut self) {
        self.cut_t = self.t.shift_time;
        let r = self.rpm / self.t.redline;
        if self.thr > 0.4 && r > 0.45 && self.t.pops > 0.0 {
            let a = self.rng.range(0.8, 1.6) * r * self.t.pops.min(1.5);
            self.pop(if self.t.race { a } else { 0.5 * a });
        }
        if self.boost_hold > 0.5 {
            let a = 0.5 * self.boost_hold;
            self.trigger_bov(a);
        }
    }

    fn trigger_bov(&mut self, amp: f32) {
        if self.t.turbo && self.bov_t > 0.35 {
            self.bov_t = 0.0;
            self.bov_amp = amp;
            self.bov_ph = 0.0;
        }
    }

    /// Update everything that moves slowly. `dt` is the length of one control block.
    pub fn control(&mut self, p: &EngIn, dt: f32) {
        let sr = self.sr;
        let a = |tau| alpha(tau, dt);
        self.rpm += a(0.012) * (p.rpm - self.rpm);
        self.thr += a(0.02) * (p.throttle - self.thr);
        self.load += a(0.03) * (p.load.max(0.85 * p.throttle) - self.load);
        self.boost += a(if p.boost > self.boost { 0.06 } else { 0.18 }) * (p.boost - self.boost);
        self.boost_hold = p.boost.max(self.boost_hold - dt / 0.6);
        self.thr_hold = p.throttle.max(self.thr_hold - dt / 0.25);

        let (idle, red) = (self.t.idle, self.t.redline);
        let r = clamp01((self.rpm - idle) / (red - idle));
        self.idle_w = clamp01(1.0 - (self.rpm - idle) / (0.45 * idle)) * (1.0 - self.thr);

        // closing the throttle on boost: compressor surge
        if p.throttle < 0.25 && self.thr_hold > 0.45 && self.boost_hold > 0.25 {
            let amp = self.boost_hold;
            self.trigger_bov(amp);
        }
        self.bov_t = (self.bov_t + dt).min(9.0);

        // overrun
        let off = p.throttle < 0.08 && self.rpm > idle * 1.6;
        self.over_t = if off { self.over_t + dt } else { 0.0 };
        self.overrun += a(0.05) * ((off as u32) as f32 - self.overrun);
        if off && self.t.pops > 0.0 && self.thr_hold < 0.5 {
            let fresh = (-self.over_t / 0.9).exp();
            let rate = smoothstep(0.30, 0.65, r) * (3.0 + 16.0 * fresh) * self.t.pops;
            if self.rng.uniform() < rate * dt {
                let u = self.rng.uniform();
                self.pop((0.15 + 0.75 * u * u) * (0.5 + 0.5 * r));
            }
            if self.t.turbo && r > 0.5 && self.rng.uniform() < 2.6 * (0.35 + fresh) * dt * self.t.pops {
                let b = self.rng.range(1.2, 2.4);
                self.pop(b);
            }
        }

        // hard-cut limiter: follow the flag, but never hold a flat silence if the flag stays up
        self.cut_t = (self.cut_t - dt).max(0.0);
        self.lim_on = if p.cut > 0.5 { self.lim_on + dt } else { 0.0 };
        let cut = self.cut_t > 0.0 || (self.lim_on > 0.0 && (self.lim_on % 0.075) < 0.045);
        if self.was_cut && !cut && self.lim_on + p.cut > 0.0 && self.rng.uniform() < 0.45 && self.t.pops > 0.0 {
            let b = self.rng.range(0.4, 1.1);
            self.pop(b);
        }
        self.was_cut = cut;

        // idle hunting: slow wander of the speed, plus lumpy cycles
        let w = self.rng.white();
        self.hunt += a(0.25) * (w * 14.0 - self.hunt);
        self.hunt_f += a(0.05) * (self.hunt - self.hunt_f);
        let rpm = (self.rpm * (1.0 + self.idle_w * 0.035 * self.hunt_f.clamp(-1.0, 1.0))).clamp(60.0, 20000.0);
        let dps = rpm * 6.0;
        self.dth = dps / sr;

        // combustion strength
        self.drive = 5.0 + 2.5 * self.load;
        let mut blow = lerp(0.38 + 0.30 * self.idle_w, 1.0, self.load.powf(0.8)) * (1.0 + 0.30 * self.boost) * (0.8 + 0.2 * r);
        blow *= 1.0 - 0.25 * self.overrun;
        if cut {
            blow = 0.08;
        }
        self.a_blow = blow;
        self.a_push = 0.16 + 0.10 * r;
        self.w_deg = 6.5 + 0.00034 * dps;
        self.sigma = lerp(0.045, 0.22, self.idle_w) + 0.12 * self.overrun + 0.07 * self.t.wheeze;
        self.noise_amt = 0.08 + 0.22 * self.load + 0.10 * r;
        self.steep = 0.00024 * sr * (0.25 + 0.75 * self.load);
        let bright = clamp01(0.25 * r + 0.75 * self.load * (1.0 - 0.8 * self.overrun));
        self.edge_lp.a = lp_coef(lerp(2400.0, if self.t.race { 11000.0 } else { 4800.0 }, bright), sr);

        // turbo
        let w = clamp01(self.boost) * (0.35 + 0.65 * r);
        let wn = self.rng.white();
        self.whis_jit += 0.05 * (wn - self.whis_jit);
        self.whis_f = (2300.0 + 5200.0 * w.sqrt()) * (1.0 + 0.02 * self.whis_jit);
        self.whoosh.set(0.5 * self.whis_f, 0.9, sr);
        let bt = self.bov_t;
        self.bov_bp.set(1500.0 * (-bt / 0.35).exp() + 650.0, 1.3, sr);

        // gearbox: mesh frequency is output-shaft speed times the gear's tooth count
        let g = p.gear.round() as i32;
        let ratio = if g > 0 {
            self.t.ratios.get(g as usize - 1).copied().unwrap_or(1.0)
        } else if g < 0 {
            self.t.reverse
        } else {
            0.0
        };
        let shaft = p.speed / (TAU * self.t.wheel_r) * self.t.final_drive;
        let teeth = (48.0 * ratio / (1.0 + ratio)).round();
        self.g_hz += a(0.015) * (shaft * teeth - self.g_hz);
        self.g2_hz += a(0.015) * (shaft * 11.0 - self.g2_hz);
        self.gs_hz = shaft;
        let engaged = if g == 0 || self.cut_t > 0.0 { 0.0 } else { 1.0 };
        let torque = 0.35 + 0.65 * self.load;
        let tg = engaged * torque * smoothstep(1.0, 22.0, p.speed) * self.t.gear_whine;
        self.g_gain += a(0.02) * (tg - self.g_gain);
    }

    #[inline]
    pub fn tick(&mut self) -> EngOut {
        let n0 = self.rng.white();
        let n1 = self.rng.white();
        let at = 1.5f32;
        let inv = 2.0 / (self.cyl.len() as f32 + at);

        // --- collector junction ---
        let mut sum = 0.0;
        for c in self.cyl.iter_mut() {
            c.arr = c.f.read(c.len);
            sum += c.arr;
        }
        let pt = self.p1b.read(self.l1);
        let pop = (self.pop_s - self.pop_f) * (0.75 + 0.5 * n0);
        self.pop_s *= self.dec_s;
        self.pop_f *= self.dec_f;
        let pj = (sum + pt * at) * inv + pop;

        // --- cylinders ---
        let (mut intake_flow, mut tick, mut knock) = (0.0f32, 0.0f32, 0.0f32);
        let to720 = 720.0 / self.cycle;
        for c in self.cyl.iter_mut() {
            c.ph += self.dth;
            if c.ph >= self.cycle {
                c.ph -= self.cycle;
                if c.ph >= self.cycle {
                    c.ph = 0.0;
                }
                c.ticked = 0;
                let mut a = c.fixed * (1.0 + self.sigma * self.rng.gauss());
                if self.idle_w > 0.3 && self.rng.uniform() < 0.07 * self.idle_w {
                    a *= 0.25; // lean misfire
                }
                c.amp = a.max(0.0);
                c.width = 1.0 + 0.5 * self.sigma * self.rng.white();
                tick += 0.5;
            }
            let ph = c.ph * to720;
            let to_valve = c.b.read(c.len);
            c.b.push((pj - c.arr) * 0.97);
            c.lp += 0.55 * (to_valve - c.lp);
            let (src, refl) = if ph < 240.0 {
                let x = ph / (self.w_deg * c.width);
                let blow = self.a_blow * c.amp * x * (1.0 - x).exp();
                let s = (PI * ph / 240.0).sin();
                (blow + self.a_push * s * s + n1 * self.noise_amt * blow, 0.35)
            } else {
                (0.0, 0.66)
            };
            c.f.push(src + refl * c.lp);
            // intake stroke
            let pi = ph - 215.0;
            if (0.0..230.0).contains(&pi) {
                let s = (PI * pi / 230.0).sin();
                intake_flow += s * s * s;
            }
            // valve seating ticks and combustion knock
            if c.ticked == 0 && ph > 245.0 {
                c.ticked = 1;
                tick += 0.8;
            } else if c.ticked == 1 && ph > 455.0 {
                c.ticked = 2;
                tick += 1.0;
            } else if c.ticked == 2 && ph > 585.0 {
                c.ticked = 3;
                knock += c.amp * (0.25 + 0.75 * self.load) * self.a_blow;
            }
        }

        // --- pipe, silencer, tailpipe ---
        let mut to_pipe = self.turb_lp.tick(pj - pt);
        if self.t.turbo {
            to_pipe *= 0.85;
        }
        self.p1f.push(to_pipe);
        // loud pulses travel faster than quiet ones, so their fronts steepen
        let x1 = self.p1f.read_frac(self.l1 as f32 - self.steep * self.y1.clamp(-1.0, 2.0));
        self.y1 = x1;
        let x2b = self.chb.read(self.lc);
        let k = self.k;
        self.p1b.push((k * x1 + (1.0 - k) * x2b) * 0.85);
        self.chf.push((1.0 + k) * x1 - k * x2b);
        let y = self.chf.read(self.lc);
        let y = 0.92 * lerp(y, self.ch_lp.tick(y), if self.t.race { 0.45 } else { 0.75 });
        let x3b = self.tlb.read(self.lt);
        self.chb.push((-k * y + (1.0 + k) * x3b) * 0.95);
        self.tlf.push((1.0 - k) * y + k * x3b);
        let z = self.tlf.read(self.lt) + 1e-18;
        let back = self.open_lp.tick(z);
        self.tlb.push(-0.66 * back);
        let raw = z - 0.6 * back;
        let raw = raw - self.hp.tick(raw);
        let bang = self.bang_bp.bp(n1 * self.bang) * 0.5;
        self.bang *= self.dec_s;
        // the silencer shell and the microphone both compress; slightly lopsided, as pressure is
        let ex = self.edge_lp2.tick(self.edge_lp.tick(raw * self.drive)) + bang;
        let exhaust = ex / (1.0 + if ex > 0.0 { 0.45 } else { 0.7 } * ex.abs());

        // --- intake ---
        let open = 0.06 + self.thr * self.thr.max(0.0).sqrt();
        let fl = intake_flow * (1.0 + (0.8 + 1.6 * self.t.wheeze) * n0) * open;
        let intake = self.in_bp[0].bp(fl) * 0.7 + self.in_bp[1].bp(fl) + self.in_bp[2].bp(fl) * 0.9;

        // --- block ---
        self.tick_env = (self.tick_env + tick) * self.dec_tick;
        self.knock = (self.knock + knock) * self.dec_knock;
        let mech = self.tick_bp.bp(n0 * self.tick_env) * 0.5
            + self.knock_bp[0].bp(n1 * self.knock + knock) * 0.9
            + self.knock_bp[1].bp(n1 * self.knock + knock) * 0.6;

        // --- turbo ---
        let (mut turbo, mut bov) = (0.0, 0.0);
        if self.t.turbo {
            let w = self.boost;
            self.whis_ph = (self.whis_ph + self.whis_f / self.sr).fract();
            let s = (TAU * self.whis_ph).sin();
            turbo = (s + 0.25 * (2.0 * TAU * self.whis_ph).sin()) * w * w * 0.5 + self.whoosh.bp(n1) * w * 0.8;
            if self.bov_t < 1.2 {
                let t = self.bov_t;
                let rate = 13.0 + 16.0 * (-t / 0.25).exp();
                self.bov_ph = (self.bov_ph + rate / self.sr).fract();
                let x = self.bov_ph;
                let puff = (x * 30.0).min(1.0) * (-x * 4.5).exp();
                let hiss = (-t / 0.10).exp() * 0.6;
                bov = self.bov_bp.bp(n0) * self.bov_amp * (puff * (-t / 0.30).exp() + hiss) * 2.5;
            }
        }

        // --- straight-cut gears ---
        self.g_ph = (self.g_ph + self.g_hz / self.sr).fract();
        self.g2_ph = (self.g2_ph + self.g2_hz / self.sr).fract();
        self.gs_ph = (self.gs_ph + self.gs_hz / self.sr).fract();
        let am = 1.0 + 0.22 * (TAU * self.gs_ph).sin();
        let top = if self.g_hz < 0.15 * self.sr { 0.35 * (2.0 * TAU * self.g_ph).sin() } else { 0.0 };
        let g3 = if self.g_hz < 0.1 * self.sr { 0.15 * (3.0 * TAU * self.g_ph).sin() } else { 0.0 };
        let gear = self.g_gain
            * am
            * ((TAU * self.g_ph).sin() + top + g3 + 0.5 * (TAU * self.g2_ph).sin() + 0.2 * (2.0 * TAU * self.g2_ph).sin());

        EngOut { exhaust, intake, mech, turbo, bov, gear }
    }
}
