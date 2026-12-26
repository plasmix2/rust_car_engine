//! The test map: a flat grey plate under the open sky, with nothing on it, so the lighting, the
//! sky, the van and Theo can be judged on their own. The island (`island.rs`) is kept for the
//! open world later.
use std::f32::consts::TAU;

use glam::{Vec2, Vec3};

use super::*;

/// Half the width of the plate (m) and the grid spacing. (n - 1) must be a multiple of the
/// renderer's terrain chunk (100 cells).
const HALF: f32 = 800.0;
const CELL_M: f32 = 2.0;
const GRID_N: usize = (2.0 * HALF / CELL_M) as usize + 1;
/// Height of the plate: well clear of sea level.
const Y: f32 = 10.0;
/// Radius of the unmarked loop that stands in for the road (spawn, minimap).
const LOOP_R: f32 = 120.0;

/// The loop seen from above, `n` points, and its length.
pub fn outline(n: usize) -> (Vec<Vec2>, f32) {
    let pts = (0..n).map(|i| Vec2::from_angle(i as f32 / n as f32 * TAU) * LOOP_R).collect();
    (pts, TAU * LOOP_R)
}

impl World {
    pub fn generate_baseplate() -> World {
        let cells = GRID_N * GRID_N;
        let (ring, length) = outline((TAU * LOOP_R / 2.0).round() as usize);
        World {
            plain: true,
            heights: vec![Y; cells],
            surf: vec![SURF_ASPHALT; cells],
            asphalt: vec![1.0; cells],
            mud: vec![0.0; cells],
            snow: false,
            grip: vec![SURF_GRIP[SURF_ASPHALT as usize]; cells],
            road_dist: vec![0.0; cells],
            road_phase: vec![0.0; cells],
            centerline: ring.iter().map(|p| Vec3::new(p.x, Y, p.y)).collect(),
            closed: true,
            trees: Vec::new(),
            rocks: Vec::new(),
            solid: Default::default(),
            stones: Default::default(),
            deform: crate::deform::Deform::new(),
            rivers: Vec::new(),
            bridges: Vec::new(),
            tunnels: Vec::new(),
            guardrails: Vec::new(),
            rail_solid: Default::default(),
            water: Vec::new(),
            lakes: Vec::new(),
            jumps: Vec::new(),
            wet: 0.0,
            length,
            coast: None,
            n: GRID_N,
            half: HALF,
            cell: CELL_M,
            roads: Vec::new(),
            towns: Vec::new(),
            buildings: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseplate_is_flat_and_empty() {
        let w = World::generate_baseplate();
        assert!(w.open() && w.towns.is_empty() && w.buildings.is_empty() && w.trees.is_empty());
        let (p, _) = w.spawn();
        assert!((w.ground_y(p.x, p.z) - Y).abs() < 1e-3);
        for (x, z) in [(0.0, 0.0), (300.0, -450.0), (-799.0, 799.0)] {
            assert!((w.ground_y(x, z) - Y).abs() < 1e-3);
        }
        assert!(!w.has_water());
    }
}
