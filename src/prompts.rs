//! Proximity prompts: things in the world that offer one action when you stand near them, like the
//! van's driver door and trunk. Only the nearest one is offered. Parcels and delivery spots can be
//! added as more `Spot`s.
use glam::Vec3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Door,
    Trunk,
}

pub struct Spot {
    pub action: Action,
    /// where the thing is: distance is measured to this, and the prompt floats by it
    pub anchor: Vec3,
    /// how close you have to be, over the ground (m)
    pub reach: f32,
    pub label: &'static str,
}

/// The nearest spot within its reach of `from`.
pub fn nearest(from: Vec3, spots: &[Spot]) -> Option<&Spot> {
    let away = |s: &Spot| (s.anchor.x - from.x).hypot(s.anchor.z - from.z);
    spots.iter().filter(|s| away(s) <= s.reach).min_by(|a, b| away(a).total_cmp(&away(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_nearest_thing_in_reach_is_offered() {
        let spot = |action, x| Spot { action, anchor: Vec3::new(x, 1.0, 0.0), reach: 2.0, label: "" };
        let spots = [spot(Action::Door, 0.0), spot(Action::Trunk, 3.0)];
        let at = |x| nearest(Vec3::new(x, 0.0, 0.0), &spots).map(|s| s.action);
        assert_eq!(at(1.0), Some(Action::Door));
        assert_eq!(at(1.9), Some(Action::Trunk));
        assert_eq!(at(8.0), None);
    }
}
