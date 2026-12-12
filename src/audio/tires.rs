//! Tyres on gravel, dirt, grass, tarmac and snow: granular synthesis driven by distance travelled.
//!
//! Every wheel schedules stone "events" at a rate proportional to the ground it covers. At walking
//! pace each event is a separate little cluster of clicks; as speed rises the events overlap into a
//! roar, helped by filtered noise beds for everything too dense to simulate one by one.
//! Tarmac has no stones: a smooth hum, thumps over the joints in the road, and rubber that squeals
//! when it slides or spins. Snow squeaks and crunches as it packs under the tyre.
use super::dsp::*;

#[derive(Default, Clone, Copy, Debug)]
pub struct WheelIn {
    pub load: f32,
    pub slip: f32,
    pub surface: f32,
    pub contact: f32,
}

/// Short filtered noise burst. `delay` lets an event start anywhere inside a block or later.
#[derive(Default, Clone, Copy)]
struct Grain {
    on: bool,
    delay: u32,
    env: f32,
    dec: f32,
    atk: f32,
    atk_dec: f32,
    f: Svf,
    l: f32,
    r: f32,
}
/// What to spawn. pan -1..1; `attack` 0 = instant click, otherwise seconds.
#[derive(Clone, Copy)]
pub struct Spec {
    pub f: f32,
    pub q: f32,
    pub t60: f32,
    pub attack: f32,
    pub amp: f32,
    pub pan: f32,
    pub delay: u32,
}
pub struct Grains<const N: usize> {
    g: [Grain; N],
    next: usize,
}
impl<const N: usize> Grains<N> {
    pub fn new() -> Self {
        Grains { g: [Grain::default(); N], next: 0 }
    }
    pub fn clear(&mut self) {
        self.g = [Grain::default(); N];
    }
    pub fn spawn(&mut self, sr: f32, s: Spec) {
        for _ in 0..8 {
            let i = self.next;
            self.next = (self.next + 1) % N;
            if !self.g[i].on {
                let a = s.amp * 2.2;
                self.g[i] = Grain {
                    on: true,
                    delay: s.delay,
                    env: 1.0,
                    dec: decay(s.t60, sr),
                    atk: if s.attack > 0.0 { 1.0 } else { 0.0 },
                    atk_dec: if s.attack > 0.0 { decay(s.attack * 3.0, sr) } else { 0.0 },
                    f: Svf::new(s.f, s.q, sr),
                    l: a * (0.5 * (1.0 - s.pan)).max(0.0).sqrt(),
                    r: a * (0.5 * (1.0 + s.pan)).max(0.0).sqrt(),
                };
                return;
            }
        }
    }
    #[inline]
    pub fn tick(&mut self, n: f32, out: &mut [f32; 2]) {
        for g in self.g.iter_mut() {
            if !g.on {
                continue;
            }
            if g.delay > 0 {
                g.delay -= 1;
                continue;
            }
            let y = g.f.bp(n * g.env * (1.0 - g.atk));
            g.env *= g.dec;
            g.atk *= g.atk_dec;
            out[0] += y * g.l;
            out[1] += y * g.r;
            if g.env < 5e-4 {
                g.on = false;
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Wheel {
    /// share of each sound bank: 0 gravel, 1 loose, 2 grass, 3 tarmac, 4 snow, 5 mud
    mix: [f32; 6],
    load: f32,
    slip: f32,
    next: f32,
    next_slip: f32,
}

struct Side {
    roar: Svf,
    mid: Svf,
    hiss: Svf,
    slide: Svf,
    spray: Svf,
    wet: Svf,
    rough: f32,
    grit: f32,
    sq: Svf,
    sq2: Svf,
    g_roar: f32,
    g_mid: f32,
    g_hiss: f32,
    g_slide: f32,
    g_spray: f32,
    g_wet: f32,
    g_sq: f32,
    g_sq2: f32,
    a_rough: f32,
    splash: f32,
}

/// Stereo outputs, before the mix table.
#[derive(Default, Clone, Copy)]
pub struct TireOut {
    pub crunch: [f32; 2],
    pub roar: [f32; 2],
    pub slide: [f32; 2],
    pub wet: [f32; 2],
}

pub struct Tires {
    sr: f32,
    rng: Rng,
    grains: Grains<112>,
    w: [Wheel; 4],
    side: [Side; 2],
    speed: f32,
    wet: f32,
    ping_next: f32,
    /// metres to the next joint in the tarmac
    seam: f32,
    /// 0..1 on a bridge deck: the planks drum under the tyres
    pub bridge: f32,
    plank: f32,
}

const PAN: [f32; 4] = [-0.55, 0.55, -0.7, 0.7];

impl Tires {
    pub fn new(sr: f32) -> Self {
        let mk = || Side {
            roar: Svf::new(200.0, 0.8, sr),
            mid: Svf::new(800.0, 0.7, sr),
            hiss: Svf::new(4000.0, 0.6, sr),
            slide: Svf::new(500.0, 0.9, sr),
            spray: Svf::new(3300.0, 0.7, sr),
            wet: Svf::new(5600.0, 0.5, sr),
            rough: 0.0,
            grit: 0.0,
            sq: Svf::new(950.0, 14.0, sr),
            sq2: Svf::new(1900.0, 18.0, sr),
            g_roar: 0.0,
            g_mid: 0.0,
            g_hiss: 0.0,
            g_slide: 0.0,
            g_spray: 0.0,
            g_wet: 0.0,
            g_sq: 0.0,
            g_sq2: 0.0,
            a_rough: 0.0,
            splash: 0.0,
        };
        Tires {
            sr,
            rng: Rng::new(0x7a31),
            grains: Grains::new(),
            w: [Wheel { mix: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0], load: 0.0, slip: 0.0, next: 0.5, next_slip: 0.5 }; 4],
            side: [mk(), mk()],
            speed: 0.0,
            wet: 0.0,
            ping_next: 1.0,
            seam: 6.0,
            bridge: 0.0,
            plank: 1.0,
        }
    }
    pub fn reset(&mut self) {
        self.grains.clear();
        for s in self.side.iter_mut() {
            for f in [&mut s.roar, &mut s.mid, &mut s.hiss, &mut s.slide, &mut s.spray, &mut s.wet, &mut s.sq, &mut s.sq2] {
                f.reset();
            }
        }
    }

    fn stone(&mut self, w: usize, v: f32, kick: f32) {
        let sr = self.sr;
        let wh = self.w[w];
        let heavy = (wh.load / 3500.0).clamp(0.1, 3.0).powf(0.6);
        let fast = clamp01(v / 25.0);
        let u = self.rng.uniform();
        let x = self.rng.uniform();
        let mut which = 0;
        let mut acc = 0.0;
        for (k, m) in wh.mix.iter().enumerate() {
            acc += m;
            which = k;
            if x < acc {
                break;
            }
        }
        let pan = PAN[w] + 0.2 * self.rng.white();
        let mut delay = self.rng.next_u32() % 64;
        if which == 3 {
            // tarmac: only the fine grit of the surface ticking past
            let amp = (0.012 + 0.02 * u) * heavy * (0.3 + 0.7 * fast);
            let (f, t60) = (self.rng.log_range(2500.0, 6500.0), self.rng.range(0.003, 0.008));
            self.grains.spawn(sr, Spec { f, q: 1.2, t60, attack: 0.0, amp, pan, delay });
            return;
        }
        if which == 5 {
            // mud: wet sucking squelches as the tread lets go, the odd splat of a thrown clod
            let amp = (0.10 + 0.16 * u) * heavy * (0.5 + 0.5 * fast) * kick;
            let (f, t60) = (self.rng.log_range(170.0, 520.0), self.rng.range(0.05, 0.12));
            self.grains.spawn(sr, Spec { f, q: 3.5, t60, attack: 0.012, amp, pan, delay });
            if u > 0.75 {
                delay += (self.rng.range(0.02, 0.08) * sr) as u32;
                let f = self.rng.log_range(700.0, 1500.0);
                self.grains.spawn(sr, Spec { f, q: 1.6, t60: 0.03, attack: 0.002, amp: 0.6 * amp, pan, delay });
            }
            return;
        }
        if which == 4 {
            // snow: packing crystals squeak, and the crust breaks with a soft crunch
            let amp = (0.08 + 0.14 * u) * heavy * (0.45 + 0.55 * fast) * kick;
            let (f, q, t60) = (self.rng.log_range(650.0, 2300.0), self.rng.range(2.5, 6.0), self.rng.range(0.012, 0.035));
            self.grains.spawn(sr, Spec { f, q, t60, attack: 0.003, amp, pan, delay });
            if u > 0.7 {
                delay += (self.rng.range(0.002, 0.01) * sr) as u32;
                let f = self.rng.range(160.0, 380.0);
                self.grains.spawn(sr, Spec { f, q: 1.0, t60: 0.045, attack: 0.004, amp: 0.9 * amp, pan, delay });
            }
            return;
        }
        if which == 2 {
            // grass: soft blades brushing past
            let amp = (0.03 + 0.07 * u) * heavy * (0.35 + 0.65 * fast);
            let (f, t60) = (self.rng.log_range(1500.0, 4200.0), self.rng.range(0.03, 0.09));
            self.grains.spawn(sr, Spec { f, q: 0.8, t60, attack: 0.008, amp, pan, delay });
            return;
        }
        let soft = if which == 1 { 0.62 } else { 1.0 };
        // most stones are small, a few are not
        let size = u.powf(lerp(3.0, 1.6, fast));
        let vel = lerp(1.15, 0.42, fast.sqrt());
        let a = (0.14 + 0.95 * size) * heavy * vel * kick * (1.0 - 0.3 * self.wet);
        let parts = 1 + (self.rng.uniform() * 4.0 * (1.0 - smoothstep(2.0, 12.0, v))) as u32;
        // a big stone under a loaded tyre also pops low down
        if size > 0.55 && v < 14.0 {
            let f = self.rng.range(170.0, 420.0);
            self.grains.spawn(sr, Spec { f, q: 2.2, t60: 0.03, attack: 0.0, amp: 0.8 * a, pan, delay });
        }
        for i in 0..parts {
            let base = self.rng.log_range(900.0, 4800.0) * (1.0 - 0.45 * size) * soft;
            let f = base * (0.72 + 0.75 * fast) * (1.0 - 0.25 * self.wet);
            let t60 = self.rng.range(0.004, 0.011) * (1.0 + 1.8 * size) / (0.6 + 0.4 * soft);
            let q = self.rng.range(1.1, 3.0);
            let amp = a * if i == 0 { 1.0 } else { self.rng.range(0.25, 0.8) };
            self.grains.spawn(sr, Spec { f, q, t60, attack: 0.0, amp, pan, delay });
            delay += (self.rng.range(0.0015, 0.011) * sr) as u32;
        }
    }

    /// Returns Some(strength 0..1) if a stone hit the underbody during this block.
    pub fn control(&mut self, wheels: &[WheelIn; 4], speed: f32, wet: f32, dt: f32) -> Option<f32> {
        let sr = self.sr;
        self.speed += alpha(0.06, dt) * (speed - self.speed);
        self.wet += alpha(0.3, dt) * (wet - self.wet);
        let v = self.speed;
        let a = alpha(0.035, dt);
        let mut max_slip: f32 = 0.0;
        let mut contact = 0.0;
        for i in 0..4 {
            let x = wheels[i];
            let w = &mut self.w[i];
            for (s, m) in w.mix.iter_mut().enumerate() {
                let t = if x.surface.round() as usize == s { 1.0 } else { 0.0 };
                *m += a * (t - *m);
            }
            w.load += a * (x.load * x.contact - w.load);
            w.slip += a * (x.slip * x.contact - w.slip);
            let (ld, sl) = (w.load, w.slip);
            max_slip = max_slip.max(sl);
            contact += 0.25 * x.contact;
            if ld < 60.0 {
                continue;
            }
            // rolling
            let rate = if v < 0.06 { 0.0 } else { (6.0 * v).min(230.0 - 160.0 * w.mix[2] - 120.0 * w.mix[3] - 100.0 * w.mix[4]) };
            w.next = (w.next - rate * dt).max(-4.0);
            let mut guard = 0;
            while self.w[i].next <= 0.0 && guard < 6 {
                self.stone(i, v, 1.0);
                self.w[i].next += self.rng.expo();
                guard += 1;
            }
            // sliding ploughs up far more stones
            let rs = if sl < 0.4 { 0.0 } else { (22.0 * sl).min(170.0) * (1.0 - 0.9 * self.w[i].mix[3]) };
            self.w[i].next_slip = (self.w[i].next_slip - rs * dt).max(-4.0);
            guard = 0;
            while self.w[i].next_slip <= 0.0 && guard < 4 {
                self.stone(i, v.max(sl), 1.15);
                self.w[i].next_slip += self.rng.expo();
                guard += 1;
            }
        }

        // joints in the tarmac: front axle, then the rear one a wheelbase later
        let tarmac = 0.25 * self.w.iter().map(|w| w.mix[3]).sum::<f32>();
        if tarmac > 0.5 && v > 3.0 {
            self.seam -= v * dt;
            if self.seam <= 0.0 {
                self.seam = self.rng.range(6.0, 14.0);
                let amp = 0.35 * smoothstep(3.0, 25.0, v) * contact;
                let f = self.rng.range(80.0, 130.0);
                for (i, &(wh, d)) in [(0usize, 0.0f32), (1, 0.0), (2, 2.5), (3, 2.5)].iter().enumerate() {
                    let delay = ((d / v + 0.002 * i as f32) * sr) as u32;
                    let heavy = (self.w[wh].load / 3500.0).clamp(0.2, 2.0).sqrt();
                    self.grains.spawn(sr, Spec { f, q: 1.4, t60: 0.06, attack: 0.002, amp: amp * heavy, pan: PAN[wh], delay });
                    self.grains.spawn(sr, Spec { f: 4.5 * f, q: 2.0, t60: 0.015, attack: 0.0, amp: 0.3 * amp * heavy, pan: PAN[wh], delay });
                }
            }
        }

        // bridge deck: hollow drumming as each axle crosses the planks
        if self.bridge > 0.5 && v > 1.0 {
            self.plank -= v * dt;
            if self.plank <= 0.0 {
                self.plank = self.rng.range(0.9, 1.4);
                let amp = 5.0 * smoothstep(1.0, 15.0, v).max(0.3) * contact;
                let f = self.rng.range(65.0, 105.0);
                for (i, &(wh, d)) in [(0usize, 0.0f32), (1, 0.0), (2, 2.5), (3, 2.5)].iter().enumerate() {
                    let delay = ((d / v + 0.003 * i as f32) * sr) as u32;
                    let heavy = (self.w[wh].load / 3500.0).clamp(0.2, 2.0).sqrt();
                    self.grains.spawn(sr, Spec { f, q: 1.6, t60: 0.12, attack: 0.003, amp: amp * heavy, pan: PAN[wh], delay });
                    self.grains.spawn(sr, Spec { f: self.rng.range(380.0, 650.0), q: 2.0, t60: 0.03, attack: 0.0, amp: 0.15 * amp * heavy, pan: PAN[wh], delay });
                }
            }
        }

        // noise beds, left and right
        for s in 0..2 {
            let (a0, b0) = (self.w[s], self.w[s + 2]);
            let mix = |k: usize| 0.5 * (a0.mix[k] + b0.mix[k]);
            let (gv, gd, gs, gt, gn) = (mix(0), mix(1) + mix(5), mix(2), mix(3), mix(4));
            let ld = ((a0.load + b0.load) / 7000.0).clamp(0.0, 2.5).sqrt();
            let sl_w = |w: &Wheel| clamp01((w.slip - 0.5) / 7.0).powf(0.75) * (w.load / 3500.0).clamp(0.0, 2.2).sqrt();
            let sl = sl_w(&a0) + sl_w(&b0);
            let slip = a0.slip.max(b0.slip).min(25.0);
            let vn = (v / 30.0).min(2.0);
            let sd = &mut self.side[s];
            sd.roar.set(110.0 + 9.0 * v, 0.8, sr);
            sd.mid.set((420.0 + 30.0 * v) * (1.0 - 0.3 * gd) * (1.0 + 0.6 * gs) * (1.0 - 0.35 * gn), 0.6, sr);
            sd.hiss.set((2600.0 + 85.0 * v) * (1.0 - 0.25 * gd) * (1.0 - 0.4 * gn), 0.5, sr);
            // tarmac: a smooth hum and a hiss of rubber; snow: muffled, the crunch carries it
            sd.g_roar = ld * vn.powf(0.9) * (gv + 1.3 * gd + 0.6 * gs + 0.55 * gt + 0.7 * gn) * 4.5;
            sd.g_mid = ld * vn.powf(1.05) * (gv + 0.85 * gd + 0.35 * gs + 0.7 * gt + 0.3 * gn) * 1.7;
            sd.g_hiss = ld * vn.powf(1.4) * (0.95 * gv + 0.55 * gd + 0.2 * gs + 1.1 * gt + 0.12 * gn) * (1.0 + 0.3 * self.wet);
            sd.slide.set(330.0 + 26.0 * slip, 0.8, sr);
            sd.spray.set(2600.0 + 90.0 * slip, 0.6, sr);
            sd.g_slide = sl * (gv + 0.9 * gd + 0.6 * gs + 0.12 * gt + 0.75 * gn) * 2.2;
            sd.g_spray = sl * (0.8 * gv + 0.55 * gd + 0.35 * gs + 0.05 * gt + 0.5 * gn);
            sd.g_wet = self.wet * (ld * vn.powf(1.2) * 1.1 + sl * 0.5);
            // gravel does not squeal; keep only a ghost of rubber on the packed road. Tarmac does:
            // it starts at a small slip, rises in pitch the harder the tyre slides, and wavers.
            let sq_w = |w: &Wheel| clamp01((w.slip - 0.6) / 4.0).powf(0.6) * (w.load / 3500.0).clamp(0.0, 2.0).sqrt();
            let sqt = (sq_w(&a0) + sq_w(&b0)) * gt;
            let f_sq = (760.0 + 22.0 * slip.min(20.0)) * (1.0 + 0.035 * self.rng.white());
            sd.sq.set(f_sq, 14.0, sr);
            sd.sq2.set(f_sq * 1.93, 20.0, sr);
            sd.g_sq = (0.12 * sl * gv * smoothstep(3.0, 9.0, v) + 2.2 * sqt) * (1.0 - 0.7 * self.wet);
            sd.g_sq2 = 0.9 * sqt * (1.0 - 0.8 * self.wet);
            sd.a_rough = lp_coef((1.0 + 1.6 * v).min(90.0), sr);
            sd.splash *= 1.0 - alpha(0.12, dt);
            if self.rng.uniform() < self.wet * (v / 10.0).min(2.0) * 0.9 * dt {
                sd.splash = self.rng.range(0.4, 1.3) * vn.sqrt();
            }
        }

        // stones thrown at the underbody
        let loose = 1.0 - 0.25 * self.w.iter().map(|w| w.mix[2] + w.mix[3] + 0.8 * w.mix[4]).sum::<f32>();
        let rate = loose * contact * (0.006 * v * v).min(5.0) + loose * (0.55 * (max_slip - 1.5).max(0.0)).min(6.0);
        self.ping_next -= rate * dt;
        if self.ping_next <= 0.0 {
            self.ping_next = self.rng.expo();
            let u = self.rng.uniform();
            let e = clamp01(0.25 + 0.75 * v.max(max_slip) / 28.0);
            return Some((0.12 + 0.88 * u * u * u) * e);
        }
        None
    }

    #[inline]
    pub fn tick(&mut self) -> TireOut {
        let mut o = TireOut::default();
        let gn = self.rng.white();
        self.grains.tick(gn, &mut o.crunch);
        for s in 0..2 {
            let n = self.rng.white();
            let m = self.rng.white();
            let sd = &mut self.side[s];
            sd.rough += sd.a_rough * (m - sd.rough);
            sd.grit += 0.02 * (m - sd.grit);
            // unevenness of the road passing under the tyre
            let rough = (1.0 + 1.1 * sd.rough / sd.a_rough.max(1e-4).sqrt()).clamp(0.3, 2.2);
            o.roar[s] = (sd.roar.lp(n) * sd.g_roar + sd.mid.bp(m) * sd.g_mid) * rough + sd.hiss.bp(n) * sd.g_hiss;
            let grit = (sd.grit.abs() * 14.0).min(2.5);
            let sq = if sd.g_sq > 1e-4 { sd.sq.bp(m) * sd.g_sq * 3.0 + sd.sq2.bp(n) * sd.g_sq2 * 3.0 } else { 0.0 };
            o.slide[s] = sd.slide.bp(n) * sd.g_slide * (0.35 + grit) + sd.spray.bp(m) * sd.g_spray * (0.6 + 0.5 * grit) + sq;
            o.wet[s] = sd.wet.bp(m) * (sd.g_wet + 0.9 * sd.splash);
        }
        o
    }
}
