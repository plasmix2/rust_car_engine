//! Co-driver: clips loaded at start-up, played back to back.
use super::dsp::*;
use std::path::PathBuf;

pub const WORDS: [&str; 30] = [
    "left", "right", "one", "two", "three", "four", "five", "six", "hairpin", "tightens", "opens", "long", "short", "into",
    "and", "crest", "jump", "dont_cut", "caution", "thirty", "fifty", "seventy", "one_hundred", "one_fifty", "two_hundred",
    "go", "finish", "well_done", "three_count", "ready",
];
pub fn word_id(w: &str) -> Option<u8> {
    WORDS.iter().position(|x| *x == w).map(|i| i as u8)
}

/// Search the working dir, the folders around the exe, then the source tree.
pub fn find(rel: &str) -> Option<PathBuf> {
    let mut c = vec![PathBuf::from(rel)];
    if let Ok(exe) = std::env::current_exe() {
        c.extend(exe.ancestors().skip(1).take(5).map(|a| a.join(rel)));
    }
    if let Some(root) = option_env!("CARGO_MANIFEST_DIR") {
        c.push(PathBuf::from(root).join(rel));
    }
    c.into_iter().find(|p| p.exists())
}

/// Load all clips at the device rate. Missing or unreadable ones come back empty.
pub fn load_clips(dir: &str, sr: f32) -> Vec<Vec<f32>> {
    WORDS
        .iter()
        .map(|w| {
            find(&format!("{dir}/codriver/{w}.wav"))
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|b| decode_wav(&b))
                .map(|(x, from)| resample(&x, from, sr))
                .unwrap_or_default()
        })
        .collect()
}

const Q: usize = 24;
pub struct Voice {
    clips: Vec<Vec<f32>>,
    queue: [u8; Q],
    len: usize,
    cur: usize,
    pos: usize,
    playing: bool,
    gap: u32,
    gap_len: u32,
    sr: f32,
}
impl Voice {
    pub fn new(clips: Vec<Vec<f32>>, sr: f32) -> Self {
        Voice { clips, queue: [0; Q], len: 0, cur: 0, pos: 0, playing: false, gap: 0, gap_len: (0.03 * sr) as u32, sr }
    }
    pub fn push(&mut self, id: u8) {
        let ok = self.clips.get(id as usize).is_some_and(|c| !c.is_empty());
        if ok && self.len < Q {
            self.queue[self.len] = id;
            self.len += 1;
        }
    }
    /// Drop what has not started; the current word finishes.
    pub fn flush(&mut self) {
        self.len = 0;
    }
    pub fn active(&self) -> bool {
        self.playing || self.len > 0
    }
    /// Seconds still to be spoken.
    pub fn pending(&self) -> f32 {
        let l = |i: usize| self.clips.get(i).map_or(0, |c| c.len());
        let mut n = if self.playing { l(self.cur).saturating_sub(self.pos) } else { 0 };
        for &q in &self.queue[..self.len] {
            n += l(q as usize) + self.gap_len as usize;
        }
        n as f32 / self.sr
    }
    #[inline]
    pub fn tick(&mut self) -> f32 {
        if !self.playing {
            if self.gap > 0 {
                self.gap -= 1;
                return 0.0;
            }
            if self.len == 0 {
                return 0.0;
            }
            self.cur = self.queue[0] as usize;
            self.queue.copy_within(1..self.len, 0);
            self.len -= 1;
            self.pos = 0;
            self.playing = true;
        }
        match self.clips.get(self.cur).and_then(|c| c.get(self.pos)) {
            Some(&x) => {
                self.pos += 1;
                x
            }
            None => {
                self.playing = false;
                self.gap = self.gap_len;
                0.0
            }
        }
    }
}
