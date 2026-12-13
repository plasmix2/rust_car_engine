//! Recorded sound effects. Files in `<sample_dir>/sfx/` named `<kind>_<n>.wav` (16-bit PCM, any
//! rate, mono or stereo; n = 1..9) are loaded at start-up. When a kind has recordings they play
//! instead of the synthesised version of that sound; with none, the synth carries on as before.
use super::dsp::*;

/// Kinds of recording, by file-name prefix.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// a light knock or bump against the body
    HitLight = 0,
    /// a hard crash: metal and plastic
    HitHeavy,
    /// glass breaking
    Glass,
    /// landing a jump
    Land,
    /// suspension hitting its bump stop / the floor hitting the ground
    Bottom,
    /// loop: metal dragging on the ground
    Scrape,
    /// loop: tyres rolling over gravel
    Gravel,
}
pub const KINDS: [(Kind, &str); 7] = [
    (Kind::HitLight, "hit_light"),
    (Kind::HitHeavy, "hit_heavy"),
    (Kind::Glass, "glass"),
    (Kind::Land, "land"),
    (Kind::Bottom, "bottom"),
    (Kind::Scrape, "scrape"),
    (Kind::Gravel, "gravel"),
];

#[derive(Default, Clone)]
pub struct Bank {
    sets: Vec<Vec<Vec<f32>>>,
}
impl Bank {
    /// Load every recording found under `dir/sfx`, resampled to `sr`.
    pub fn load(dir: &str, sr: f32) -> Self {
        let sets = KINDS
            .iter()
            .map(|(_, name)| {
                (1..=9)
                    .filter_map(|n| super::voice::find(&format!("{dir}/sfx/{name}_{n}.wav")))
                    .filter_map(|p| std::fs::read(p).ok())
                    .filter_map(|b| decode_wav(&b))
                    .map(|(x, from)| resample(&x, from, sr))
                    .filter(|x| !x.is_empty())
                    .collect()
            })
            .collect();
        Bank { sets }
    }
    pub fn has(&self, k: Kind) -> bool {
        self.sets.get(k as usize).is_some_and(|s| !s.is_empty())
    }
    fn get(&self, k: Kind, pick: u32) -> Option<&[f32]> {
        let s = self.sets.get(k as usize)?;
        (!s.is_empty()).then(|| s[pick as usize % s.len()].as_slice())
    }
}

#[derive(Clone, Copy, Default)]
struct Shot {
    kind: usize,
    clip: u32,
    pos: f32,
    rate: f32,
    delay: u32,
    gain: f32,
    pan: f32,
    on: bool,
}

/// A looping recording whose level (and a little pitch) follows the game.
#[derive(Clone, Copy, Default)]
struct Loop {
    pos: f32,
    gain: f32,
    target: f32,
    rate: f32,
}

pub struct Player {
    bank: Bank,
    shots: [Shot; 16],
    loops: [Loop; 2],
    rng: Rng,
    a_loop: f32,
}

const LOOP_KINDS: [Kind; 2] = [Kind::Scrape, Kind::Gravel];

impl Player {
    pub fn new(bank: Bank, sr: f32) -> Self {
        Player { bank, shots: [Shot::default(); 16], loops: [Loop { rate: 1.0, ..Default::default() }; 2], rng: Rng::new(0x5a3c), a_loop: alpha(0.05, 1.0 / sr) }
    }
    pub fn has(&self, k: Kind) -> bool {
        self.bank.has(k)
    }
    /// Play a recording of `k` (a random take, slightly varied in pitch). `gain` linear, `pan` -1..1.
    /// Returns false if there is none, so the caller can fall back to the synth.
    pub fn play(&mut self, k: Kind, gain: f32, pan: f32, delay_s: f32, sr: f32) -> bool {
        if !self.bank.has(k) {
            return false;
        }
        let clip = self.rng.next_u32();
        let rate = 1.0 + 0.06 * self.rng.white();
        // free voice, else the oldest
        let i = self.shots.iter().position(|s| !s.on).unwrap_or_else(|| {
            self.shots.iter().enumerate().max_by(|a, b| a.1.pos.total_cmp(&b.1.pos)).map(|x| x.0).unwrap_or(0)
        });
        self.shots[i] = Shot { kind: k as usize, clip, pos: 0.0, rate, delay: (delay_s * sr) as u32, gain, pan: pan.clamp(-1.0, 1.0), on: true };
        true
    }
    /// Set a loop's level 0..1 and pitch (1 = as recorded).
    pub fn set_loop(&mut self, k: Kind, level: f32, rate: f32) {
        if let Some(i) = LOOP_KINDS.iter().position(|x| *x == k) {
            self.loops[i].target = level.clamp(0.0, 2.0);
            self.loops[i].rate = rate.clamp(0.5, 2.0);
        }
    }
    pub fn clear(&mut self) {
        self.shots.iter_mut().for_each(|s| s.on = false);
        self.loops.iter_mut().for_each(|l| l.gain = 0.0);
    }

    /// One frame: (body sounds, tyre sounds).
    #[inline]
    pub fn tick(&mut self) -> ([f32; 2], [f32; 2]) {
        let mut o = [0.0; 2];
        let mut t = [0.0; 2];
        for s in self.shots.iter_mut() {
            if !s.on {
                continue;
            }
            if s.delay > 0 {
                s.delay -= 1;
                continue;
            }
            let Some(x) = self.bank.get(KINDS[s.kind].0, s.clip) else {
                s.on = false;
                continue;
            };
            let i = s.pos as usize;
            if i + 1 >= x.len() {
                s.on = false;
                continue;
            }
            let f = s.pos - i as f32;
            let y = (x[i] + (x[i + 1] - x[i]) * f) * s.gain;
            o[0] += y * (0.5 * (1.0 - s.pan)).sqrt() * 1.41;
            o[1] += y * (0.5 * (1.0 + s.pan)).sqrt() * 1.41;
            s.pos += s.rate;
        }
        for (l, k) in self.loops.iter_mut().zip(LOOP_KINDS) {
            l.gain += self.a_loop * (l.target - l.gain);
            if l.gain < 1e-4 {
                continue;
            }
            let Some(x) = self.bank.get(k, 0) else { continue };
            let n = x.len() as f32;
            if n < 4.0 {
                continue;
            }
            // crossfade the loop point over 50 ms so it never clicks
            let fade = (n * 0.25).min(2400.0);
            let i = l.pos as usize;
            let mut y = x[i];
            if l.pos > n - fade {
                let w = (l.pos - (n - fade)) / fade;
                let j = ((l.pos - (n - fade)) as usize).min(x.len() - 1);
                y = y * (1.0 - w) + x[j] * w;
            }
            let y = y * l.gain;
            let out = if k == Kind::Gravel { &mut t } else { &mut o };
            out[0] += y;
            out[1] += y;
            l.pos += l.rate;
            if l.pos >= n - 1.0 {
                l.pos -= n - fade;
            }
        }
        (o, t)
    }
}
