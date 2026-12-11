//! Small allocation-free DSP blocks shared by the synth modules, plus WAV reading.
use std::f32::consts::PI;

#[inline]
pub fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}
#[inline]
pub fn sane(x: f32, default: f32) -> f32 {
    if x.is_finite() { x } else { default }
}
#[inline]
pub fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}
/// One-pole coefficient for a time constant `tau` seconds at step `dt`.
pub fn alpha(tau: f32, dt: f32) -> f32 {
    1.0 - (-dt / tau.max(1e-5)).exp()
}
/// One-pole low-pass coefficient for a cutoff in Hz.
pub fn lp_coef(fc: f32, sr: f32) -> f32 {
    1.0 - (-2.0 * PI * fc / sr).exp()
}
/// Per-sample multiplier of an exponential decay that falls 60 dB in `t60` seconds.
pub fn decay(t60: f32, sr: f32) -> f32 {
    (-6.91 / (t60.max(1e-4) * sr)).exp()
}

/// xorshift32 noise.
#[derive(Clone, Debug)]
pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.max(1))
    }
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// [-1, 1)
    #[inline]
    pub fn white(&mut self) -> f32 {
        (self.next_u32() as i32) as f32 * (1.0 / 2147483648.0)
    }
    /// [0, 1)
    #[inline]
    pub fn uniform(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16777216.0)
    }
    #[inline]
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.uniform()
    }
    /// Log-uniform between a and b.
    pub fn log_range(&mut self, a: f32, b: f32) -> f32 {
        a * (b / a).powf(self.uniform())
    }
    /// Exponentially distributed waiting time with mean 1.
    pub fn expo(&mut self) -> f32 {
        -(1.0 - self.uniform()).max(1e-6).ln()
    }
    /// Roughly Gaussian, sigma 1.
    pub fn gauss(&mut self) -> f32 {
        (self.white() + self.white() + self.white() + self.white()) * 0.866
    }
}

/// One-pole low-pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lp {
    pub a: f32,
    pub y: f32,
}
impl Lp {
    pub fn new(fc: f32, sr: f32) -> Self {
        Lp { a: lp_coef(fc, sr), y: 0.0 }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.y += self.a * (x - self.y);
        self.y
    }
}

/// Topology-preserving state variable filter (stable under fast modulation).
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    ic1: f32,
    ic2: f32,
}
impl Svf {
    pub fn new(fc: f32, q: f32, sr: f32) -> Self {
        let mut s = Svf::default();
        s.set(fc, q, sr);
        s
    }
    pub fn set(&mut self, fc: f32, q: f32, sr: f32) {
        let fc = sane(fc, 1000.0).clamp(10.0, 0.45 * sr);
        let q = sane(q, 0.7).max(0.2);
        let g = (PI * fc / sr).tan();
        self.k = 1.0 / q;
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
    /// (low-pass, band-pass with unity centre gain, high-pass)
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1 * self.k, x - self.k * v1 - v2)
    }
    #[inline]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.tick(x).0
    }
    #[inline]
    pub fn bp(&mut self, x: f32) -> f32 {
        self.tick(x).1
    }
}

/// Power-of-two delay line. Allocates only in `new`.
pub struct Line {
    buf: Vec<f32>,
    mask: usize,
    pos: usize,
}
impl Line {
    pub fn new(min_len: usize) -> Self {
        let n = (min_len + 4).next_power_of_two();
        Line { buf: vec![0.0; n], mask: n - 1, pos: 0 }
    }
    #[inline]
    pub fn read(&self, d: usize) -> f32 {
        self.buf[self.pos.wrapping_sub(d) & self.mask]
    }
    #[inline]
    pub fn read_frac(&self, d: f32) -> f32 {
        let d = d.max(1.0);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.read(i);
        a + (self.read(i + 1) - a) * f
    }
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.buf[self.pos & self.mask] = x;
        self.pos = self.pos.wrapping_add(1);
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// Decode a PCM16 WAV to mono f32. Returns (samples, sample rate).
pub fn decode_wav(b: &[u8]) -> Option<(Vec<f32>, f32)> {
    let u16at = |o: usize| b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let u32at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    if b.get(0..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut o, mut ch, mut sr, mut bits) = (12usize, 0usize, 0u32, 0u16);
    loop {
        let id = b.get(o..o + 4)?;
        let len = u32at(o + 4)? as usize;
        let body = o + 8;
        if id == b"fmt " {
            ch = u16at(body + 2)? as usize;
            sr = u32at(body + 4)?;
            bits = u16at(body + 14)?;
        } else if id == b"data" {
            if bits != 16 || ch == 0 || sr < 4000 {
                return None;
            }
            let end = body.saturating_add(len).min(b.len());
            let out = b[body..end]
                .chunks_exact(2 * ch)
                .map(|f| f.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0).sum::<f32>() / ch as f32)
                .collect();
            return Some((out, sr as f32));
        }
        o = body.checked_add(len)?.checked_add(len & 1)?;
    }
}

/// Offline windowed-sinc resampler (load time only).
pub fn resample(x: &[f32], from: f32, to: f32) -> Vec<f32> {
    if (from - to).abs() < 0.5 || x.is_empty() {
        return x.to_vec();
    }
    let ratio = to as f64 / from as f64;
    let cut = (ratio.min(1.0) * 0.95) as f32;
    let half = (12.0 / cut).ceil() as isize;
    (0..(x.len() as f64 * ratio) as usize)
        .map(|i| {
            let p = i as f64 / ratio;
            let c = p.floor() as isize;
            let mut acc = 0.0;
            for j in (c - half + 1).max(0)..=(c + half).min(x.len() as isize - 1) {
                let d = (p - j as f64) as f32;
                let s = if d.abs() < 1e-6 { cut } else { (PI * d * cut).sin() / (PI * d) };
                let w = 0.5 + 0.5 * (PI * d / (half as f32 + 1.0)).cos();
                acc += x[j as usize] * s * w;
            }
            acc
        })
        .collect()
}
