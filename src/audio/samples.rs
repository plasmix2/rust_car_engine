//! Recorded sound effects. Files in `<sample_dir>/sfx/` named `<kind>_<n>.wav` (16-bit PCM, any
//! rate, mono or stereo; n = 1..24) are loaded at start-up. When a kind has recordings they play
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
    /// the body striking a boulder: stone on metal
    HitRock,
    /// bits of the car clattering down after a big crash
    Debris,
    /// a short screech of metal grinding along something (a guardrail, the road)
    Grind,
    /// thunder close by: a crack, then the rumble
    Thunder,
    /// thunder far away: a low roll
    ThunderFar,
    /// loop: rain falling all around, heard outside
    Rain,
    /// loop: rain drumming on the roof, heard in the cabin
    RainRoof,
    /// one tyre's worth of snow packing down: a crunch, played over and over as the wheels turn
    Snow,
    /// loop: the hiss and creak of tyres rolling on snow, under the crunches
    SnowBed,
    /// a splash: a wheel or the nose of the car hitting water
    Splash,
    /// loop: tyres ploughing through water, the rush and churn
    WaterBed,
    /// loop: surf breaking on a beach, heard near the sea
    Surf,
}
pub const KINDS: [(Kind, &str); 19] = [
    (Kind::HitLight, "hit_light"),
    (Kind::HitHeavy, "hit_heavy"),
    (Kind::Glass, "glass"),
    (Kind::Land, "land"),
    (Kind::Bottom, "bottom"),
    (Kind::Scrape, "scrape"),
    (Kind::Gravel, "gravel"),
    (Kind::HitRock, "hit_rock"),
    (Kind::Debris, "debris"),
    (Kind::Grind, "grind"),
    (Kind::Thunder, "thunder"),
    (Kind::ThunderFar, "thunder_far"),
    (Kind::Rain, "rain"),
    (Kind::RainRoof, "rain_roof"),
    (Kind::Snow, "snow"),
    (Kind::SnowBed, "snow_bed"),
    (Kind::Splash, "splash"),
    (Kind::WaterBed, "water_bed"),
    (Kind::Surf, "surf"),
];
/// Most takes of one kind that are looked for.
pub const MAX_TAKES: u32 = 24;

/// Where a kind's sound goes in the mix.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bus {
    Body,
    Tire,
    Amb,
    Rain,
    Roof,
}
fn bus(k: Kind) -> Bus {
    match k {
        Kind::Gravel | Kind::Snow | Kind::SnowBed | Kind::WaterBed => Bus::Tire,
        Kind::Thunder | Kind::ThunderFar | Kind::Surf => Bus::Amb,
        Kind::Rain => Bus::Rain,
        Kind::RainRoof => Bus::Roof,
        _ => Bus::Body,
    }
}

/// One frame of recordings, by where they go in the mix.
#[derive(Clone, Copy, Default)]
pub struct Out {
    /// knocks, crashes, scraping: outside the car
    pub body: [f32; 2],
    /// tyre sounds (gravel bed, snow)
    pub tire: [f32; 2],
    /// thunder
    pub amb: [f32; 2],
    /// rain all around, heard outside
    pub rain: [f32; 2],
    /// rain on the roof, heard only in the cabin
    pub roof: [f32; 2],
}
impl Out {
    fn bus(&mut self, b: Bus) -> &mut [f32; 2] {
        match b {
            Bus::Body => &mut self.body,
            Bus::Tire => &mut self.tire,
            Bus::Amb => &mut self.amb,
            Bus::Rain => &mut self.rain,
            Bus::Roof => &mut self.roof,
        }
    }
}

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
                (1..=MAX_TAKES)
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
    /// How many takes of `k` were found.
    pub fn takes(&self, k: Kind) -> usize {
        self.sets.get(k as usize).map_or(0, |s| s.len())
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
    /// which take is playing; a fresh one is picked each time the loop starts from silence
    clip: u32,
    pos: f32,
    gain: f32,
    target: f32,
    rate: f32,
}

pub struct Player {
    bank: Bank,
    shots: [Shot; SHOTS],
    loops: [Loop; LOOPS],
    rng: Rng,
    a_loop: f32,
}

const SHOTS: usize = 40;
const LOOPS: usize = 7;
const LOOP_KINDS: [Kind; LOOPS] = [Kind::Scrape, Kind::Gravel, Kind::Rain, Kind::RainRoof, Kind::SnowBed, Kind::WaterBed, Kind::Surf];

impl Player {
    pub fn new(bank: Bank, sr: f32) -> Self {
        Player { bank, shots: [Shot::default(); SHOTS], loops: [Loop { rate: 1.0, ..Default::default() }; LOOPS], rng: Rng::new(0x5a3c), a_loop: alpha(0.05, 1.0 / sr) }
    }
    pub fn has(&self, k: Kind) -> bool {
        self.bank.has(k)
    }
    /// Play a recording of `k` (a random take, slightly varied in pitch). `gain` linear, `pan` -1..1.
    /// Returns false if there is none, so the caller can fall back to the synth.
    pub fn play(&mut self, k: Kind, gain: f32, pan: f32, delay_s: f32, sr: f32) -> bool {
        let rate = 1.0 + 0.06 * self.rng.white();
        self.play_at(k, gain, pan, delay_s, rate, sr)
    }
    /// As `play`, at a given playback rate (1 = as recorded, 2 = an octave up and twice as short).
    pub fn play_at(&mut self, k: Kind, gain: f32, pan: f32, delay_s: f32, rate: f32, sr: f32) -> bool {
        if !self.bank.has(k) {
            return false;
        }
        let clip = self.rng.next_u32();
        // a free voice, else the oldest snow crunch (there are plenty more coming), else the oldest
        let i = self.shots.iter().position(|s| !s.on).unwrap_or_else(|| {
            let oldest = |snow: bool| {
                self.shots
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !snow || s.kind == Kind::Snow as usize)
                    .max_by(|a, b| a.1.pos.total_cmp(&b.1.pos))
                    .map(|x| x.0)
            };
            oldest(true).or_else(|| oldest(false)).unwrap_or(0)
        });
        self.shots[i] = Shot { kind: k as usize, clip, pos: 0.0, rate: rate.clamp(0.25, 4.0), delay: (delay_s * sr) as u32, gain, pan: pan.clamp(-1.0, 1.0), on: true };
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

    /// One frame of everything recorded that is playing.
    #[inline]
    pub fn tick(&mut self) -> Out {
        let mut o = Out::default();
        for s in self.shots.iter_mut() {
            if !s.on {
                continue;
            }
            if s.delay > 0 {
                s.delay -= 1;
                continue;
            }
            let k = KINDS[s.kind].0;
            let Some(x) = self.bank.get(k, s.clip) else {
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
            let out = o.bus(bus(k));
            out[0] += y * (0.5 * (1.0 - s.pan)).sqrt() * 1.41;
            out[1] += y * (0.5 * (1.0 + s.pan)).sqrt() * 1.41;
            s.pos += s.rate;
        }
        for (l, k) in self.loops.iter_mut().zip(LOOP_KINDS) {
            if l.gain < 1e-4 && l.target > 0.0 {
                // starting from silence: a fresh take, from somewhere in the middle
                l.clip = self.rng.next_u32();
                if let Some(x) = self.bank.get(k, l.clip) {
                    l.pos = self.rng.uniform() * 0.5 * x.len() as f32;
                }
            }
            l.gain += self.a_loop * (l.target - l.gain);
            if l.gain < 1e-4 {
                continue;
            }
            let Some(x) = self.bank.get(k, l.clip) else { continue };
            let n = x.len() as f32;
            if n < 4.0 {
                continue;
            }
            // crossfade the loop point over 50 ms so it never clicks
            let fade = (n * 0.25).min(2400.0);
            if l.pos >= n - 1.0 {
                l.pos = 0.0;
            }
            let at = |p: f32| {
                let i = (p as usize).min(x.len() - 1);
                let mut y = x[i];
                if p > n - fade {
                    let w = (p - (n - fade)) / fade;
                    let j = ((p - (n - fade)) as usize).min(x.len() - 1);
                    y = y * (1.0 - w) + x[j] * w;
                }
                y
            };
            let y = at(l.pos) * l.gain;
            // weather all around: the right ear hears another stretch of the same recording
            let y_r = if matches!(k, Kind::Rain | Kind::RainRoof) {
                let mut p = l.pos + 0.5 * (n - fade);
                if p >= n - 1.0 {
                    p -= n - fade;
                }
                at(p) * l.gain
            } else {
                y
            };
            let out = o.bus(bus(k));
            out[0] += y;
            out[1] += y_r;
            l.pos += l.rate;
            if l.pos >= n - 1.0 {
                l.pos -= n - fade;
            }
        }
        o
    }
}
