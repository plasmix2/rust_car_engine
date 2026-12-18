//! Rally stage logic: countdown, lap timing, best lap, ghost car and co-driver pace notes.
use std::path::PathBuf;

use glam::{Quat, Vec3};

use crate::world::{GATE_INDEX, World};

const COUNTDOWN: f32 = 3.6;
const GHOST_STEP: f32 = 0.05;

/// One co-driver call.
#[derive(Clone)]
pub struct Note {
    /// centreline index where the thing starts
    pub at: usize,
    /// -1 left, +1 right, 0 = jump
    pub side: f32,
    /// 1 tight .. 6 flat-out
    pub sev: u8,
    pub text: String,
    pub words: Vec<&'static str>,
}

/// Things that happened this frame, for sound and the HUD.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Count(u32),
    Go,
    LapStart,
    Split(f32),
    Finish { time: f32, record: bool },
    Call(Vec<&'static str>),
}

#[derive(Clone, Default)]
struct Lap {
    time: f32,
    /// lap time on reaching each centreline step after the gate
    at: Vec<f32>,
    ghost: Vec<(Vec3, Quat)>,
}

pub struct Stage {
    n: usize,
    /// centreline steps from the start gate to the finish: round the lap, or along a
    /// point-to-point road to its finish line
    goal: i32,
    /// a loop (false: point to point, the stage ends at the finish)
    closed: bool,
    length: f32,
    pub notes: Vec<Note>,
    next_note: usize,
    called: bool,
    /// nearest centreline index
    pub idx: usize,
    /// centreline steps travelled past the gate (negative before it)
    done: i32,
    far: i32,
    pub countdown: f32,
    pub time: f32,
    running: bool,
    pub lap: u32,
    cur: Lap,
    best: Option<Lap>,
    save: Option<PathBuf>,
}

impl Stage {
    /// The clock is running (after the start, before the finish).
    pub fn running(&self) -> bool {
        self.running
    }

    /// Add a time penalty, e.g. for being put back on the road.
    pub fn penalty(&mut self, secs: f32) {
        if self.running {
            self.time += secs;
        }
    }

    pub fn new(w: &World, save: Option<PathBuf>) -> Self {
        let n = w.centerline.len();
        let goal = if w.closed { n as i32 } else { (w.finish_index() - GATE_INDEX) as i32 };
        let best = save.as_ref().and_then(|p| load(p, goal as usize));
        let mut s = Stage { n, goal, closed: w.closed, length: w.length, notes: pace_notes(w), next_note: 0, called: false, idx: 0, done: 0, far: 0, countdown: COUNTDOWN, time: 0.0, running: false, lap: 1, cur: Lap::default(), best, save };
        s.restart();
        s
    }

    pub fn restart(&mut self) {
        self.idx = 0;
        self.done = -(GATE_INDEX as i32);
        self.far = self.done;
        self.countdown = COUNTDOWN;
        self.time = 0.0;
        self.running = false;
        self.lap = 1;
        self.cur = Lap::default();
        self.seek_note();
    }

    /// The car was moved to centreline index `i` (free roam fast travel).
    pub fn warp(&mut self, i: usize) {
        let i = i % self.n.max(1);
        self.idx = i;
        self.done = i as i32 - GATE_INDEX as i32;
        self.far = self.done;
        self.seek_note();
    }

    /// Car is held on the line until the countdown ends.
    pub fn held(&self) -> bool {
        self.countdown > 0.0
    }
    pub fn best_time(&self) -> Option<f32> {
        self.best.as_ref().map(|b| b.time)
    }
    pub fn progress(&self) -> f32 {
        (self.far.max(0) as f32 / self.goal as f32).min(1.0)
    }
    /// A loop, run lap after lap (false: a point-to-point stage, run once to the finish).
    pub fn closed(&self) -> bool {
        self.closed
    }
    /// Seconds ahead (-) or behind (+) the best lap here.
    pub fn delta(&self) -> Option<f32> {
        if !self.running || self.cur.at.len() < 10 {
            return None;
        }
        let b = self.best.as_ref()?;
        Some(self.cur.at.last()? - b.at.get(self.cur.at.len() - 1)?)
    }
    pub fn ghost(&self) -> Option<(Vec3, Quat)> {
        let b = self.best.as_ref()?;
        if !self.running {
            return None;
        }
        let u = self.time / GHOST_STEP;
        let i = u as usize;
        let (a, c) = (b.ghost.get(i)?, b.ghost.get(i + 1)?);
        Some((a.0.lerp(c.0, u.fract()), a.1.slerp(c.1, u.fract())))
    }
    /// Upcoming note and how far away it is (m).
    pub fn upcoming(&self) -> Option<(&Note, f32)> {
        let note = self.notes.get(self.next_note)?;
        if !self.closed && note.at < self.idx {
            return None;
        }
        let d = (note.at + self.n - self.idx) % self.n;
        let d = if d > self.n / 2 { 0 } else { d };
        Some((note, d as f32 * self.length / self.n as f32))
    }

    fn seek_note(&mut self) {
        // first note ahead of the car, wrapping round the lap
        let (idx, n) = (self.idx, self.n);
        self.next_note = if self.closed {
            (0..self.notes.len()).min_by_key(|&i| (self.notes[i].at + n - idx) % n).unwrap_or(0)
        } else {
            self.notes.iter().position(|m| m.at >= idx).unwrap_or(self.notes.len().saturating_sub(1))
        };
        self.called = false;
    }

    pub fn update(&mut self, w: &World, pos: Vec3, rot: Quat, speed: f32, dt: f32) -> Vec<Event> {
        let mut ev = Vec::new();
        if self.countdown > 0.0 {
            let before = self.countdown.ceil() as u32;
            self.countdown -= dt;
            let now = self.countdown.ceil().max(0.0) as u32;
            if self.countdown <= 0.0 {
                self.countdown = 0.0;
                ev.push(Event::Go);
            } else if now != before && now <= 3 {
                ev.push(Event::Count(now));
            }
            return ev;
        }
        // where on the stage are we (only looks nearby, so you cannot skip sections)
        let n = self.n as i32;
        let d2 = |i: i32| {
            let c = w.centerline[i.rem_euclid(n) as usize];
            (c.x - pos.x).powi(2) + (c.z - pos.z).powi(2)
        };
        let me = self.idx as i32;
        // (a point-to-point road does not join up: look only along it)
        let span = if self.closed { -25..=25 } else { (-25).max(-me)..=25.min(n - 1 - me) };
        let best = span.min_by(|a, b| d2(me + a).total_cmp(&d2(me + b))).unwrap_or(0);
        if d2(me + best) < 60.0f32.powi(2) {
            self.idx = (me + best).rem_euclid(n) as usize;
            self.done += best;
        } else if w.open() {
            // roaming the open world, the car can join the highway anywhere: follow it there, but
            // a lap only counts the highway driven (no short cuts across the island)
            if let Some(i) = (0..n).filter(|&i| d2(i) < 40.0f32.powi(2)).min_by(|a, b| d2(*a).total_cmp(&d2(*b))) {
                self.idx = i as usize;
                self.seek_note();
            }
        }

        if self.running {
            self.time += dt;
            while self.cur.ghost.len() as f32 * GHOST_STEP <= self.time {
                self.cur.ghost.push((pos, rot));
            }
        }
        let goal = self.goal;
        if self.done > self.far {
            let third = |d: i32| d.max(0) * 3 / goal;
            let split = third(self.done) != third(self.far) && self.done < goal && self.far > 0;
            self.far = self.done;
            // (past the finish of a point-to-point stage the clock stays stopped)
            if !self.running && self.far >= 0 && (self.closed || self.far < goal) {
                self.running = true;
                self.time = 0.0;
                self.cur = Lap::default();
                ev.push(Event::LapStart);
            }
            while self.running && (self.cur.at.len() as i32) <= self.far.min(goal - 1) {
                self.cur.at.push(self.time);
            }
            if split {
                ev.push(Event::Split(self.time));
            }
            if self.far >= goal && self.running {
                let mut lap = std::mem::take(&mut self.cur);
                lap.time = self.time;
                let record = self.best.as_ref().is_none_or(|b| lap.time < b.time);
                ev.push(Event::Finish { time: lap.time, record });
                if record {
                    if let Some(p) = &self.save {
                        store(p, &lap);
                    }
                    self.best = Some(lap);
                }
                if self.closed {
                    self.lap += 1;
                    self.done -= n;
                    self.far = self.done;
                    self.time = 0.0;
                    ev.push(Event::LapStart);
                } else {
                    // the stage is over: the clock stops on the finish time
                    self.running = false;
                }
            }
        }

        // co-driver: read the note about three and a half seconds ahead
        if !self.notes.is_empty() {
            let note = &self.notes[self.next_note];
            let ahead = if self.closed { (note.at as i32 - self.idx as i32).rem_euclid(n) } else { note.at as i32 - self.idx as i32 };
            if !self.closed && ahead < 0 {
                // behind the car; on a point-to-point stage the notes do not come round again
                if self.next_note + 1 < self.notes.len() {
                    self.next_note += 1;
                    self.called = false;
                }
            } else if ahead > n / 2 {
                self.next_note = (self.next_note + 1) % self.notes.len();
                self.called = false;
            } else if !self.called && (ahead as f32 * self.length / self.n as f32) < (speed * 3.4).max(38.0) && speed > 2.0 {
                self.called = true;
                ev.push(Event::Call(note.words.clone()));
            }
        }
        ev
    }
}

/// Work out pace notes from the shape of the road.
fn pace_notes(w: &World) -> Vec<Note> {
    let n = w.centerline.len();
    let step = w.length / n as f32;
    let p = |i: usize| {
        let c = w.centerline[i % n];
        glam::Vec2::new(c.x, c.z)
    };
    // three points back and on (a point-to-point road's ends do not join: stay on it)
    let (back, on) = (|i: usize| if w.closed { i + n - 3 } else { i.saturating_sub(3) }, |i: usize| if w.closed { i + 3 } else { (i + 3).min(n - 1) });
    // signed curvature (1/m, + = right), averaged over about 12 m
    let k: Vec<f32> = (0..n)
        .map(|i| {
            let (a, b, c) = (p(back(i)), p(i), p(on(i)));
            let (u, v) = ((b - a).normalize_or_zero(), (c - b).normalize_or_zero());
            u.perp_dot(v).clamp(-1.0, 1.0).asin() / (3.0 * step)
        })
        .collect();
    let mut notes = Vec::new();
    let mut i = 0;
    while i < n {
        if k[i].abs() < 1.0 / 170.0 {
            i += 1;
            continue;
        }
        let side = k[i].signum();
        let s = i;
        while i < n && k[i] * side > 1.0 / 190.0 {
            i += 1;
        }
        let seg = &k[s..i.max(s + 1)];
        i = i.max(s + 1);
        let turn: f32 = seg.iter().map(|v| v.abs() * step).sum();
        if turn < 0.14 {
            continue;
        }
        let (tight, peak) = seg.iter().enumerate().map(|(j, v)| (j, v.abs())).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let r = 1.0 / peak;
        let sev = if r < 30.0 { 1 } else if r < 45.0 { 2 } else if r < 55.0 { 3 } else if r < 72.0 { 4 } else if r < 100.0 { 5 } else { 6 };
        let num = ["one", "two", "three", "four", "five", "six"][sev as usize - 1];
        let mut words = vec![if side > 0.0 { "right" } else { "left" }, num];
        let mut text = format!("{} {}", if side > 0.0 { "RIGHT" } else { "LEFT" }, sev);
        let early = seg[..seg.len() / 3 + 1].iter().map(|v| v.abs()).sum::<f32>() / (seg.len() / 3 + 1) as f32;
        if seg.len() as f32 * step > 85.0 {
            words.push("long");
            text += " LONG";
        } else if tight * 3 > seg.len() * 2 && peak > early * 1.9 {
            words.push("tightens");
            text += " TIGHTENS";
        }
        notes.push(Note { at: s, side, sev, text, words });
    }
    for &j in &w.jumps {
        notes.push(Note { at: j, side: 0.0, sev: 4, text: "JUMP".into(), words: vec!["caution", "jump"] });
    }
    // nothing to call past the finish of a point-to-point stage
    let finish = w.finish_index();
    notes.retain(|m| w.closed || m.at < finish);
    notes.sort_by_key(|m| m.at);
    // link quick successions, and say the distance before long straights
    for a in 0..notes.len() {
        let next = if w.closed { notes[(a + 1) % notes.len()].at } else { notes.get(a + 1).map_or(finish, |m| m.at) };
        let gap = ((next + n - notes[a].at) % n) as f32 * step;
        let extra = if gap < 45.0 { "into" } else if gap > 175.0 { "two_hundred" } else if gap > 125.0 { "one_fifty" } else if gap > 95.0 { "one_hundred" } else { continue };
        notes[a].words.push(extra);
    }
    notes
}

fn store(path: &PathBuf, lap: &Lap) {
    let mut s = format!("apex-lap 1\n{}\n", lap.time);
    for t in &lap.at {
        s += &format!("a {t:.3}\n");
    }
    for (p, q) in &lap.ghost {
        s += &format!("g {:.3} {:.3} {:.3} {:.4} {:.4} {:.4} {:.4}\n", p.x, p.y, p.z, q.x, q.y, q.z, q.w);
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Err(e) = std::fs::write(path, s) {
        eprintln!("could not save best lap: {e}");
    }
}

/// Best lap time in a save file, without checking it against a stage.
pub fn saved_time(path: &std::path::Path) -> Option<f32> {
    let s = std::fs::read_to_string(path).ok()?;
    let mut lines = s.lines();
    (lines.next()? == "apex-lap 1").then_some(())?;
    lines.next()?.parse().ok().filter(|t: &f32| t.is_finite())
}

fn load(path: &PathBuf, n: usize) -> Option<Lap> {
    let s = std::fs::read_to_string(path).ok()?;
    let mut lines = s.lines();
    if lines.next()? != "apex-lap 1" {
        return None;
    }
    let mut lap = Lap { time: lines.next()?.parse().ok()?, ..Default::default() };
    for l in lines {
        let v: Vec<f32> = l.get(1..)?.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        match (l.as_bytes().first(), v.len()) {
            (Some(b'a'), 1) => lap.at.push(v[0]),
            (Some(b'g'), 7) => lap.ghost.push((Vec3::new(v[0], v[1], v[2]), Quat::from_xyzw(v[3], v[4], v[5], v[6]).normalize())),
            _ => {}
        }
    }
    // a save from a different stage layout is useless
    (lap.at.len() == n && lap.time.is_finite()).then_some(lap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lap_is_timed_and_the_ghost_saved() {
        let w = World::generate(7);
        let path = std::env::temp_dir().join("apex_stage_test.lap");
        let _ = std::fs::remove_file(&path);
        let mut s = Stage::new(&w, Some(path.clone()));
        for m in &s.notes {
            println!("{:5}: {:18} {:?}", m.at, m.text, m.words);
        }
        assert!(s.notes.len() > 10 && s.notes.len() < 80);
        let n = w.centerline.len();
        let (mut finishes, mut calls, mut gos) = (Vec::new(), 0, 0);
        let mut u = 0.0f32;
        for _ in 0..60 * 400 {
            if !s.held() {
                u += 20.0 / 60.0 * n as f32 / w.length;
            }
            let p = w.centerline[u as usize % n];
            for e in s.update(&w, p, Quat::IDENTITY, 20.0, 1.0 / 60.0) {
                match e {
                    Event::Finish { time, record } => finishes.push((time, record)),
                    Event::Call(_) => calls += 1,
                    Event::Go => gos += 1,
                    _ => {}
                }
            }
            if finishes.len() == 2 { break; }
        }
        println!("{finishes:?}, {calls} calls");
        assert_eq!(gos, 1);
        assert!(finishes[0].1 && (finishes[0].0 - w.length / 20.0).abs() < 2.0);
        assert!(calls >= s.notes.len());
        // reloads from disk, and driving backwards never finishes a lap
        let mut s2 = Stage::new(&w, Some(path.clone()));
        assert!(s2.best_time().is_some());
        let mut u = n as f32;
        for _ in 0..60 * 200 {
            u -= 0.2;
            let p = w.centerline[u.rem_euclid(n as f32) as usize % n];
            for e in s2.update(&w, p, Quat::IDENTITY, 20.0, 1.0 / 60.0) {
                assert!(!matches!(e, Event::Finish { .. }));
            }
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_point_to_point_stage_finishes_once() {
        let st = crate::stages::STAGES.iter().find(|s| s.point).unwrap();
        let w = st.world();
        let path = std::env::temp_dir().join("apex_stage_p2p_test.lap");
        let _ = std::fs::remove_file(&path);
        let mut s = Stage::new(&w, Some(path.clone()));
        let n = w.centerline.len();
        let finish = w.finish_index();
        assert!(s.notes.len() > 10 && s.notes.iter().all(|m| m.at < finish));
        let (mut finishes, mut starts, mut calls) = (Vec::new(), 0, 0);
        let mut u = 0.0f32;
        // drive the whole road to its very end, and sit there a while
        for _ in 0..60 * 400 {
            if !s.held() {
                u = (u + 20.0 / 60.0 * n as f32 / w.length).min(n as f32 - 1.0);
            }
            let p = w.centerline[u as usize];
            for e in s.update(&w, p, Quat::IDENTITY, 20.0, 1.0 / 60.0) {
                match e {
                    Event::Finish { time, record } => finishes.push((time, record, s.idx)),
                    Event::LapStart => starts += 1,
                    Event::Call(_) => calls += 1,
                    _ => {}
                }
            }
        }
        let expect = (finish - GATE_INDEX) as f32 * w.length / n as f32 / 20.0;
        println!("{finishes:?}, {starts} starts, {calls} calls, expected {expect:.1} s");
        assert_eq!(finishes.len(), 1);
        assert_eq!(starts, 1);
        assert!(finishes[0].1 && (finishes[0].0 - expect).abs() < 2.0);
        assert!(calls >= s.notes.len() - 1 && calls <= s.notes.len());
        assert!(!s.running() && (s.time - finishes[0].0).abs() < 1e-3 && s.progress() == 1.0);
        // the best run is saved and loads again for the same stage
        let s2 = Stage::new(&w, Some(path.clone()));
        assert!(s2.best_time().is_some());
        let _ = std::fs::remove_file(&path);
    }
}
