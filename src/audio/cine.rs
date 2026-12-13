//! Cutscene audio: the Doomsday's soundtrack and its big recorded effects, played on top of (and
//! ducking) everything else. Files are `<sample_dir>/nuke/<name>.ogg` (see `assets/audio/CREDITS.md`).
//! They are decoded on a worker thread when the game starts, then handed to the audio thread.
use super::dsp::*;

/// Every clip, by file name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clip {
    /// the orchestral cue: its big hit lands on the rocket's impact
    Music = 0,
    /// a rising swell that ends in a blast, timed to the impact
    Riser,
    /// one arming beep
    Beep,
    /// a sub-bass drop
    Flash,
    /// ears ringing after the flash
    Ringing,
    /// a long low roll, far off
    Rumble,
    /// the big explosion
    Boom,
    /// air rushing past
    Whoosh,
    /// rubble coming down
    Debris,
    /// the targeting laser charging
    Charge,
    /// the laser firing into the sky
    Beam,
    /// the rift tearing open
    Portal,
    /// the core's hum
    Hum,
    /// the rocket screaming down
    Rocket,
    /// electricity
    Zap,
    /// a crackle of lightning
    Crackle,
    /// the storm sucked into a point
    Implode,
    /// the black hole born
    Birth,
    /// the black hole's drone
    Void,
    /// pulled through the horizon
    Warp,
    /// the closing chord as the world comes back
    Outro,
    /// the space run's soundtrack
    Space,
}
pub const CLIPS: [(Clip, &str); 22] = [
    (Clip::Music, "music"),
    (Clip::Riser, "riser"),
    (Clip::Beep, "beep"),
    (Clip::Flash, "flash"),
    (Clip::Ringing, "ringing"),
    (Clip::Rumble, "rumble"),
    (Clip::Boom, "boom"),
    (Clip::Whoosh, "whoosh"),
    (Clip::Debris, "debris"),
    (Clip::Charge, "charge"),
    (Clip::Beam, "beam"),
    (Clip::Portal, "portal"),
    (Clip::Hum, "hum"),
    (Clip::Rocket, "rocket"),
    (Clip::Zap, "zap"),
    (Clip::Crackle, "crackle"),
    (Clip::Implode, "implode"),
    (Clip::Birth, "birth"),
    (Clip::Void, "void"),
    (Clip::Warp, "warp"),
    (Clip::Outro, "outro"),
    (Clip::Space, "space"),
];
impl Clip {
    pub fn from_u8(i: u8) -> Option<Clip> {
        CLIPS.get(i as usize).map(|c| c.0)
    }
}

/// Decoded clips, interleaved stereo at the output rate.
#[derive(Default)]
pub struct Bank {
    clips: Vec<Vec<f32>>,
}
impl Bank {
    pub fn load(dir: &str, sr: f32) -> Self {
        let clips = CLIPS
            .iter()
            .map(|(_, name)| super::voice::find(&format!("{dir}/nuke/{name}.ogg")).and_then(|p| std::fs::read(p).ok()).and_then(|b| decode_ogg(&b, sr)).unwrap_or_default())
            .collect();
        Bank { clips }
    }
    pub fn has(&self, c: Clip) -> bool {
        self.clips.get(c as usize).is_some_and(|x| x.len() >= 4)
    }
}

/// Ogg Vorbis to interleaved stereo at `sr`. Mono files are copied to both sides.
pub fn decode_ogg(bytes: &[u8], sr: f32) -> Option<Vec<f32>> {
    let mut r = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(bytes)).ok()?;
    let ch = r.ident_hdr.audio_channels.max(1) as usize;
    let from = r.ident_hdr.audio_sample_rate as f32;
    let mut sides = [Vec::new(), Vec::new()];
    while let Ok(Some(pk)) = r.read_dec_packet_itl() {
        for f in pk.chunks_exact(ch) {
            let l = f[0] as f32 / 32768.0;
            let rr = if ch > 1 { f[1] as f32 / 32768.0 } else { l };
            sides[0].push(l);
            sides[1].push(rr);
        }
    }
    if sides[0].is_empty() {
        return None;
    }
    let [l, rr] = sides.map(|s| if (from - sr).abs() < 1.0 { s } else { resample(&s, from, sr) });
    let n = l.len().min(rr.len());
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        out.push(l[i]);
        out.push(rr[i]);
    }
    Some(out)
}

#[derive(Clone, Copy, Default)]
struct Voice {
    clip: usize,
    pos: usize,
    gain: f32,
    on: bool,
}

pub struct Player {
    bank: Bank,
    voices: [Voice; 12],
    /// everything this player makes is multiplied by this; it falls to 0 to fade the scene out
    level: f32,
    fade_rate: f32,
    /// how far the rest of the game's sound is pushed down, and where it is heading
    pub duck: f32,
    duck_target: f32,
    a_duck: f32,
}

impl Player {
    pub fn new(sr: f32) -> Self {
        Player { bank: Bank::default(), voices: [Voice::default(); 12], level: 1.0, fade_rate: 0.0, duck: 0.0, duck_target: 0.0, a_duck: alpha(0.35, 1.0 / sr) }
    }
    pub fn set_bank(&mut self, b: Bank) {
        self.voices.iter_mut().for_each(|v| v.on = false);
        self.bank = b;
    }
    pub fn play(&mut self, c: Clip, gain: f32) {
        if !self.bank.has(c) {
            return;
        }
        // a new scene starts at full level
        if c == Clip::Music || c == Clip::Riser || c == Clip::Outro || c == Clip::Space || self.level <= 0.0 {
            self.level = 1.0;
            self.fade_rate = 0.0;
        }
        let i = self.voices.iter().position(|v| !v.on).unwrap_or_else(|| self.voices.iter().enumerate().max_by_key(|v| v.1.pos).map_or(0, |v| v.0));
        self.voices[i] = Voice { clip: c as usize, pos: 0, gain: gain.clamp(0.0, 4.0), on: true };
    }
    /// 0 = the game as normal .. 1 = the game all but silent under the cutscene.
    pub fn set_duck(&mut self, d: f32) {
        self.duck_target = d.clamp(0.0, 1.0);
    }
    /// Fade every clip out over `secs` and let the game's sound back in.
    pub fn stop(&mut self, secs: f32, sr: f32) {
        self.fade_rate = 1.0 / (secs.max(0.01) * sr);
        self.duck_target = 0.0;
    }
    pub fn clear(&mut self) {
        self.voices.iter_mut().for_each(|v| v.on = false);
        self.duck = 0.0;
        self.duck_target = 0.0;
    }
    #[inline]
    pub fn tick(&mut self) -> [f32; 2] {
        self.duck += self.a_duck * (self.duck_target - self.duck);
        let mut o = [0.0; 2];
        if self.fade_rate > 0.0 {
            self.level -= self.fade_rate;
            if self.level <= 0.0 {
                self.level = 0.0;
                self.fade_rate = 0.0;
                self.voices.iter_mut().for_each(|v| v.on = false);
            }
        }
        for v in self.voices.iter_mut().filter(|v| v.on) {
            let Some(x) = self.bank.clips.get(v.clip) else {
                v.on = false;
                continue;
            };
            if v.pos + 1 >= x.len() {
                v.on = false;
                continue;
            }
            o[0] += x[v.pos] * v.gain;
            o[1] += x[v.pos + 1] * v.gain;
            v.pos += 2;
        }
        [o[0] * self.level, o[1] * self.level]
    }
}
