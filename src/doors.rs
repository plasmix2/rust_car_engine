//! When the van's driver door and liftgate move. Pure timing: the renderer draws the swing.
use glam::{Quat, Vec2, Vec3};

/// Seconds for the driver door to open, and again to shut.
pub const DOOR_SWING: f32 = 0.35;
/// Seconds for the liftgate to go all the way up or down.
pub const GATE_SWING: f32 = 0.9;
/// How far behind the van you can stand and still reach the liftgate (m).
pub const GATE_REACH: f32 = 1.7;

#[derive(Default)]
pub struct Doors {
    /// seconds into a driver door swing (open, then shut)
    side: Option<f32>,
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
    pub fn swing(&mut self) -> bool {
        let idle = self.side.is_none();
        if idle { self.side = Some(0.0); }
        idle
    }

    /// Advance. True once per swing, when the door is fully open: the moment to get in or out.
    pub fn step(&mut self, dt: f32) -> bool {
        let speed = dt / GATE_SWING;
        self.gate = (self.gate + if self.gate_wanted { speed } else { -speed }).clamp(0.0, 1.0);
        if self.held { return false; }
        let Some(t) = self.side else { return false };
        let now = t + dt;
        self.side = (now < 2.0 * DOOR_SWING).then_some(now);
        t < DOOR_SWING && now >= DOOR_SWING
    }

    pub fn hold_open(&mut self) {
        self.side = Some(DOOR_SWING);
        self.held = true;
    }

    /// The driver door is on the move.
    pub fn swinging(&self) -> bool { self.side.is_some() }

    pub fn set_gate(&mut self, open: bool) { self.gate_wanted = open; }
    pub fn gate_wanted(&self) -> bool { self.gate_wanted }

    /// How open the driver door is, 0..1.
    pub fn door_open(&self) -> f32 {
        self.side.map_or(0.0, |t| ease(if t < DOOR_SWING { t / DOOR_SWING } else { 2.0 - t / DOOR_SWING }))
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
        assert!(d.swing() && !d.swing());
        let (mut handed, mut widest) = (0, 0.0f32);
        for _ in 0..60 {
            handed += d.step(1.0 / 60.0) as u32;
            widest = widest.max(d.door_open());
        }
        assert_eq!(handed, 1);
        assert!(widest > 0.95 && d.door_open() == 0.0 && !d.swinging());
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
