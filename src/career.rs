//! Career: what the player has achieved, apart from the driving itself.
//!
//! Prize money, stage medals, distance and runs live here as plain data with no
//! window, audio or renderer, so the rules can be tested and changed on their own.

use std::collections::BTreeMap;

/// Free roam pays this much per kilometre driven.
pub const ROAM_PER_KM: u32 = 40;

/// A medal for a timed run, by average speed over the stage.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Medal {
    Bronze = 1,
    Silver = 2,
    Gold = 3,
}

impl Medal {
    pub fn name(self) -> &'static str {
        match self {
            Medal::Bronze => "BRONZE",
            Medal::Silver => "SILVER",
            Medal::Gold => "GOLD",
        }
    }
    fn from_u8(v: u8) -> Option<Medal> {
        match v {
            1 => Some(Medal::Bronze),
            2 => Some(Medal::Silver),
            3 => Some(Medal::Gold),
            _ => None,
        }
    }
    /// Cash for reaching this medal for the first time on a stage.
    pub fn bonus(self) -> u32 {
        match self {
            Medal::Bronze => 100,
            Medal::Silver => 250,
            Medal::Gold => 500,
        }
    }
    /// Average speed (m/s) over the stage that earns this medal.
    fn speed(self) -> f32 {
        match self {
            Medal::Bronze => 16.0,
            Medal::Silver => 21.0,
            Medal::Gold => 26.0,
        }
    }
    /// Colour for banners.
    pub fn colour(self) -> [f32; 4] {
        match self {
            Medal::Bronze => [0.80, 0.50, 0.20, 1.0],
            Medal::Silver => [0.80, 0.82, 0.86, 1.0],
            Medal::Gold => [1.0, 0.80, 0.15, 1.0],
        }
    }
}

/// The medal a finish time earns on a stage this long, if any.
pub fn medal_for(len_m: f32, time: f32) -> Option<Medal> {
    if time <= 0.0 || len_m <= 0.0 {
        return None;
    }
    let avg = len_m / time;
    [Medal::Gold, Medal::Silver, Medal::Bronze].into_iter().find(|m| avg >= m.speed())
}

/// The time to beat for a medal on a stage this long.
pub fn medal_time(len_m: f32, m: Medal) -> f32 {
    len_m / m.speed()
}

/// Prize for finishing a timed run: by the stage's length, half as much again for a new best.
pub fn stage_prize(len_m: f32, record: bool) -> u32 {
    let base = (len_m / 1000.0 * 250.0).max(200.0);
    let p = if record { base * 1.5 } else { base };
    ((p / 10.0).round() * 10.0) as u32
}

/// Lasting progress, saved in settings.toml.
#[derive(Default, Clone, Debug)]
pub struct Career {
    /// best medal per stage id
    pub medals: BTreeMap<String, Medal>,
    /// kilometres driven in all
    pub km: f32,
    /// timed runs finished
    pub runs: u32,
}

/// What a finished run changed.
pub struct RunResult {
    pub medal: Option<Medal>,
    /// a better medal than before on this stage
    pub improved: bool,
    /// cash for the medal steps just reached (on top of the prize)
    pub bonus: u32,
}

impl Career {
    pub fn from_saved(medals: &BTreeMap<String, u8>, km: Option<f32>, runs: Option<u32>) -> Career {
        Career {
            medals: medals.iter().filter_map(|(k, v)| Medal::from_u8(*v).map(|m| (k.clone(), m))).collect(),
            km: km.unwrap_or(0.0).max(0.0),
            runs: runs.unwrap_or(0),
        }
    }

    pub fn to_saved(&self) -> BTreeMap<String, u8> {
        self.medals.iter().map(|(k, v)| (k.clone(), *v as u8)).collect()
    }

    /// Note a finished timed run. Reaching Gold at once pays every step up to it, once.
    pub fn finish(&mut self, stage: &str, len_m: f32, time: f32) -> RunResult {
        self.runs += 1;
        let medal = medal_for(len_m, time);
        let had = self.medals.get(stage).copied();
        let mut bonus = 0;
        let mut improved = false;
        if let Some(m) = medal {
            if had.is_none_or(|h| m > h) {
                improved = true;
                for step in [Medal::Bronze, Medal::Silver, Medal::Gold] {
                    if step <= m && had.is_none_or(|h| step > h) {
                        bonus += step.bonus();
                    }
                }
                self.medals.insert(stage.to_string(), m);
            }
        }
        RunResult { medal, improved, bonus }
    }

    pub fn count(&self, at_least: Medal) -> usize {
        self.medals.values().filter(|m| **m >= at_least).count()
    }

    /// The next thing to go for, and how far along it is (0..1).
    pub fn goal(&self, stages: usize) -> (String, f32) {
        let stages = stages.max(1);
        for (m, label) in [(Medal::Bronze, "a bronze"), (Medal::Silver, "a silver"), (Medal::Gold, "a gold")] {
            let n = self.count(m);
            if n < stages {
                return (format!("Win {label} or better on every stage ({n}/{stages})"), n as f32 / stages as f32);
            }
        }
        ("Every stage is gold. Beat your own bests".into(), 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prizes_scale_with_length_and_records() {
        let p = stage_prize(2600.0, false);
        assert_eq!(p, 650);
        assert!(stage_prize(2600.0, true) > p);
        assert_eq!(stage_prize(100.0, false), 200);
    }

    #[test]
    fn medals_follow_average_speed() {
        assert_eq!(medal_for(2600.0, 2600.0 / 27.0), Some(Medal::Gold));
        assert_eq!(medal_for(2600.0, 2600.0 / 22.0), Some(Medal::Silver));
        assert_eq!(medal_for(2600.0, 2600.0 / 17.0), Some(Medal::Bronze));
        assert_eq!(medal_for(2600.0, 2600.0 / 10.0), None);
        assert_eq!(medal_for(2600.0, 0.0), None);
        assert!(medal_time(2600.0, Medal::Gold) < medal_time(2600.0, Medal::Bronze));
    }

    #[test]
    fn medal_cash_is_paid_once_per_step() {
        let mut c = Career::default();
        let r = c.finish("a", 2600.0, 2600.0 / 22.0);
        assert!(r.improved);
        assert_eq!(r.bonus, 100 + 250);
        let r = c.finish("a", 2600.0, 2600.0 / 22.0);
        assert!(!r.improved);
        assert_eq!(r.bonus, 0);
        let r = c.finish("a", 2600.0, 2600.0 / 30.0);
        assert_eq!(r.bonus, 500);
        assert_eq!(c.runs, 3);
        assert_eq!(c.medals["a"], Medal::Gold);
    }

    #[test]
    fn career_survives_a_save() {
        let mut c = Career::default();
        c.finish("a", 1000.0, 10.0);
        c.km = 12.5;
        let back = Career::from_saved(&c.to_saved(), Some(c.km), Some(c.runs));
        assert_eq!(back.medals, c.medals);
        assert_eq!(back.km, 12.5);
        assert_eq!(Career::from_saved(&BTreeMap::new(), None, None).runs, 0);
    }

    #[test]
    fn goal_moves_on_as_medals_come_in() {
        let mut c = Career::default();
        assert!(c.goal(2).0.contains("bronze"));
        c.finish("a", 1000.0, 1000.0 / 17.0);
        c.finish("b", 1000.0, 1000.0 / 17.0);
        assert!(c.goal(2).0.contains("silver"));
        assert!(c.goal(2).1 == 0.0);
    }
}
