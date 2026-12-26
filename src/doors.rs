//! When the van's driver door and liftgate move. Pure timing: the renderer draws the swing.
use glam::{Quat, Vec2, Vec3};

/// Seconds for the driver door to open (the hand is on the handle for the first of them), to stay
/// wide while he climbs, and to shut.
pub const DOOR_OPEN: f32 = 0.7;
pub const CLIMB: f32 = 1.1;
pub const DOOR_SHUT: f32 = 0.6;
const DOOR_REACH: f32 = 0.2;
/// Seconds for the liftgate to go all the way up or down.
pub const GATE_SWING: f32 = 0.9;
/// How far behind the van you can stand and still reach the liftgate (m).
pub const GATE_REACH: f32 = 1.7;

#[derive(Default)]
pub struct Doors {
    /// seconds into a driver door swing (open, then shut)
    side: Option<f32>,
    /// the swing is for getting in (else out)
    entering: bool,
    /// held wide open, for screenshots
    held: bool,
    gate_wanted: bool,
    /// liftgate, 0 shut .. 1 up
    gate: f32,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Doors {
    /// Start the driver door swinging, for someone getting in or out. False if it already is.
    pub fn swing(&mut self, entering: bool) -> bool {
        let idle = self.side.is_none();
        if idle {
            self.side = Some(0.0);
            self.entering = entering;
        }
        idle
    }

    /// Advance. True once per swing: the moment the player changes between driving and on foot.
    /// Getting in that is once he has sat down; getting out, as he starts to climb.
    pub fn step(&mut self, dt: f32) -> bool {
        let speed = dt / GATE_SWING;
        self.gate = (self.gate + if self.gate_wanted { speed } else { -speed }).clamp(0.0, 1.0);
        if self.held { return false; }
        let Some(t) = self.side else { return false };
        let now = t + dt;
        self.side = (now < DOOR_OPEN + CLIMB + DOOR_SHUT).then_some(now);
        let swap = if self.entering { DOOR_OPEN + CLIMB } else { DOOR_OPEN };
        t < swap && now >= swap
    }

    pub fn hold_open(&mut self) {
        self.side = Some(DOOR_OPEN);
        self.held = true;
    }

    /// Where the climb is: how far into the seat (0 standing .. 1 sat), how near the spot beside
    /// the door (0 where he was, or is going, .. 1 at it), and how much the hand is on the door.
    pub fn climb(&self) -> Option<(f32, f32, f32)> {
        let t = self.side?;
        let through = ((t - DOOR_OPEN) / CLIMB).clamp(0.0, 1.0);
        let shutting = t - DOOR_OPEN - CLIMB;
        let sat = if self.entering { through } else { 1.0 - through };
        let near = if self.entering { ease(t / 0.5) } else { 1.0 - ease(shutting / DOOR_SHUT) };
        let hand = if shutting > 0.0 {
            ease(shutting / 0.15) * (1.0 - ease((shutting - 0.4) / 0.2))
        } else {
            ease(t / DOOR_REACH) * (1.0 - ease((t - 0.55) / 0.3))
        };
        Some((sat, near, hand))
    }

    /// The driver door is on the move.
    pub fn swinging(&self) -> bool { self.side.is_some() }

    pub fn set_gate(&mut self, open: bool) { self.gate_wanted = open; }
    pub fn gate_wanted(&self) -> bool { self.gate_wanted }

    /// How open the driver door is, 0..1.
    pub fn door_open(&self) -> f32 {
        self.side.map_or(0.0, |t| {
            let shutting = t - DOOR_OPEN - CLIMB;
            if shutting > 0.0 { 1.0 - ease((shutting - 0.1) / (DOOR_SHUT - 0.1)) } else { ease((t - DOOR_REACH) / (DOOR_OPEN - DOOR_REACH)) }
        })
    }

    /// How far up the liftgate is, 0..1.
    pub fn gate_open(&self) -> f32 { ease(self.gate) }
}

/// Whether someone at `p` is standing behind a van at `pos`, `half` = (half width, half length).
pub fn behind(pos: Vec3, rot: Quat, half: Vec2, p: Vec3) -> bool {
    let l = rot.inverse() * (p - pos);
    l.x.abs() < half.x + 0.15 && l.z > half.y - 0.2 && l.z < half.y + GATE_REACH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_door_opens_hands_over_once_and_shuts() {
        let mut d = Doors::default();
        assert!(d.swing(true) && !d.swing(true));
        let (mut handed, mut widest) = (0, 0.0f32);
        for _ in 0..180 {
            handed += d.step(1.0 / 60.0) as u32;
            widest = widest.max(d.door_open());
        }
        assert_eq!(handed, 1);
        assert!(widest > 0.95 && d.door_open() == 0.0 && !d.swinging());
    }

    #[test]
    fn he_sits_down_getting_in_and_stands_up_getting_out() {
        for entering in [true, false] {
            let mut d = Doors::default();
            d.swing(entering);
            let start = d.climb().unwrap().0;
            let mut last = start;
            while let Some((sat, _, _)) = d.climb() {
                last = sat;
                d.step(1.0 / 60.0);
            }
            assert_eq!((start, last), if entering { (0.0, 1.0) } else { (1.0, 0.0) });
        }
    }

    #[test]
    fn the_liftgate_stays_where_it_is_put() {
        let mut d = Doors::default();
        d.set_gate(true);
        for _ in 0..120 { d.step(1.0 / 60.0); }
        assert_eq!(d.gate_open(), 1.0);
        d.set_gate(false);
        for _ in 0..120 { d.step(1.0 / 60.0); }
        assert_eq!(d.gate_open(), 0.0);
    }

    #[test]
    fn only_from_behind_reaches_the_liftgate() {
        let half = Vec2::new(1.0, 2.5);
        let at = |x, z| behind(Vec3::ZERO, Quat::IDENTITY, half, Vec3::new(x, 0.0, z));
        assert!(at(0.0, 3.3) && !at(0.0, -3.3) && !at(-1.8, 0.0) && !at(0.0, 6.0));
    }
}
