//! The check engine light: it comes on now and then because the van is a wreck. It is only for
//! laughs and never changes how the van drives.

/// What it says when it comes on.
const REMARKS: [&str; 5] = ["Probably fine.", "Have you tried ignoring it?", "It does that.", "That's the good rattle.", "Tape over it."];

pub struct CheckEngine {
    /// seconds of driving until it next comes on
    wait: f32,
    /// seconds it has been on, and how long this time
    on: Option<(f32, f32)>,
    seed: u32,
    times: usize,
}

impl CheckEngine {
    pub fn new(seed: u32) -> Self {
        let mut c = CheckEngine { wait: 0.0, on: None, seed: seed | 1, times: 0 };
        // soon the first time, so that it is noticed
        c.wait = c.between(20.0, 40.0);
        c
    }

    fn between(&mut self, lo: f32, hi: f32) -> f32 {
        // xorshift
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        lo + (hi - lo) * (self.seed % 10_000) as f32 / 10_000.0
    }

    /// Advance. `driving` is true while the van is moving with Theo in it; `knock` is how hard it was
    /// just hit (m/s). Returns a remark at the moment the light comes on.
    pub fn step(&mut self, dt: f32, driving: bool, knock: f32) -> Option<&'static str> {
        if let Some((t, long)) = self.on {
            let t = t + dt;
            self.on = (t < long).then_some((t, long));
            if self.on.is_none() {
                self.wait = self.between(40.0, 110.0);
            }
            return None;
        }
        if driving {
            self.wait -= dt;
            // a good knock often shakes something loose
            if knock > 4.0 && self.between(0.0, 1.0) < 0.5 {
                self.wait = 0.0;
            }
        }
        if driving && self.wait <= 0.0 {
            return Some(self.light());
        }
        None
    }

    /// Turn it on now.
    pub fn light(&mut self) -> &'static str {
        let long = self.between(6.0, 14.0);
        self.on = Some((0.0, long));
        self.times += 1;
        REMARKS[(self.times - 1) % REMARKS.len()]
    }

    /// How bright the lamp is, 0..1: it stutters on, holds, and stutters out.
    pub fn glow(&self) -> f32 {
        let Some((t, long)) = self.on else { return 0.0 };
        let loose = t < 1.2 || long - t < 1.0;
        if loose && ((t * 13.0).sin() + (t * 31.0).sin()) < 0.0 { 0.0 } else { 1.0 }
    }

    pub fn is_on(&self) -> bool { self.on.is_some() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_and_goes_only_while_driving() {
        let mut c = CheckEngine::new(7);
        for _ in 0..3000 {
            assert!(c.step(0.1, false, 0.0).is_none(), "parked, it stays off");
        }
        let (mut times, mut lit) = (0, 0);
        for _ in 0..6000 {
            times += c.step(0.1, true, 0.0).is_some() as u32;
            lit += c.is_on() as u32;
        }
        assert!((4..=15).contains(&times), "{times} times in ten minutes");
        assert!(lit < 2000, "off most of the time");
    }
}
