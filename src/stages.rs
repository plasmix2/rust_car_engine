//! The stages you can pick on the main menu. Each is generated from a seed, with its own time of
//! day, weather and tarmac stretches.

pub struct StageDef {
    /// used for the best-lap save file
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
    pub seed: u32,
    /// 0 morning, 1 midday, 2 sunset, 3 night
    pub tod: usize,
    pub rain: bool,
    /// tarmac stretches as fractions of the lap
    pub asphalt: &'static [(f32, f32)],
    /// stretches with mud holes
    pub mud: &'static [(f32, f32)],
    /// the whole stage is under snow
    pub snow: bool,
    pub shape: Shape,
    pub land: Land,
    /// rivers crossing the stage; the road bridges each one twice
    pub rivers: u8,
    /// tunnels through hills
    pub tunnels: u8,
    /// how each bridge is built, in the order the stage generates them
    pub bridges: &'static [BridgeKind],
    /// the open world: one big island to roam, rather than a loop of road
    pub open: bool,
    /// point to point: one road from a start to a finish along the coast, with the sea on one
    /// side and gravel side roads down to the beaches, rather than a loop
    pub point: bool,
}

use crate::world::{BridgeKind, Land, Shape};
#[cfg(test)]
use BridgeKind::*;

const ROUND: Shape = Shape { stretch: 1.0, lobe: 0.0, switchbacks: 0.0, twist: 1.0, bend: 0.0, snake: 0.0 };
const ROLLING: Land = Land { hills: 1.0, ridged: 0.0, sea: 0.0, rough: 0.0, lakes: 0 };

/// The one stage: a bare test plate (the island is kept for the open world). The old loop and coast stages are gone from the menu; their
/// generators stay for now and are exercised by tests through [`OLD`].
pub const STAGES: [StageDef; 1] = [
    StageDef { id: "openworld", name: "BASEPLATE", blurb: "A bare grey plate under the sky,\nfor tuning graphics and feel.", seed: 211, tod: 1, rain: false, asphalt: &[(0.0, 1.0)], mud: &[], snow: false, shape: ROUND, land: Land { hills: 1.0, ridged: 0.3, sea: 1.0, rough: 0.0, lakes: 0 }, rivers: 0, tunnels: 0, bridges: &[], open: true, point: false },
];

#[cfg(test)]
pub const OLD: [StageDef; 11] = [
    StageDef { id: "stage1", name: "PINE FOREST", blurb: "Fast gravel through the pines,\ntwo tarmac stretches, a river.", seed: 7, tod: 0, rain: false, asphalt: &[(0.18, 0.36), (0.62, 0.78)], mud: &[(0.46, 0.56)], snow: false, shape: ROUND, land: ROLLING, rivers: 1, tunnels: 0, bridges: &[Girder, Truss], open: false, point: false },
    StageDef { id: "ridge", name: "RIDGE SPRINT", blurb: "Long and thin on sharp ridges,\nbig drops and a tunnel.", seed: 19, tod: 1, rain: false, asphalt: &[(0.40, 0.68)], mud: &[], snow: false, shape: Shape { stretch: 1.45, lobe: 0.0, switchbacks: 0.0, twist: 0.8, ..ROUND }, land: Land { hills: 1.9, ridged: 1.0, ..ROLLING }, rivers: 0, tunnels: 1, bridges: &[], open: false, point: false },
    StageDef { id: "sunset", name: "SUNSET TARMAC", blurb: "Flat, fast and mostly tarmac,\nover two bridges. Brake late.", seed: 31, tod: 2, rain: false, asphalt: &[(0.06, 0.46), (0.54, 0.94)], mud: &[], snow: false, shape: Shape { stretch: 1.15, lobe: 0.10, switchbacks: 0.0, twist: 0.6, ..ROUND }, land: Land { hills: 0.45, ridged: 0.0, ..ROLLING }, rivers: 1, tunnels: 0, bridges: &[Suspension, Bowstring], open: false, point: false },
    StageDef { id: "midnight", name: "MIDNIGHT WOODS", blurb: "Twisty gravel in the dark, a run\nof hairpins, bogs and a tunnel.", seed: 53, tod: 3, rain: false, asphalt: &[], mud: &[(0.28, 0.40), (0.70, 0.80)], snow: false, shape: Shape { stretch: 1.0, lobe: 0.0, switchbacks: 0.065, twist: 1.5, ..ROUND }, land: Land { hills: 1.3, ridged: 0.3, ..ROLLING }, rivers: 0, tunnels: 1, bridges: &[], open: false, point: false },
    StageDef { id: "storm", name: "STORM RUN", blurb: "Heavy rain, deep mud holes,\nswollen rivers and four bridges.", seed: 77, tod: 1, rain: true, asphalt: &[(0.25, 0.45)], mud: &[(0.52, 0.90)], snow: false, shape: Shape { stretch: 1.0, lobe: 0.14, switchbacks: 0.0, twist: 1.1, ..ROUND }, land: ROLLING, rivers: 2, tunnels: 0, bridges: &[StoneArch, Truss, Girder, Suspension], open: false, point: false },
    StageDef { id: "frozen", name: "FROZEN PASS", blurb: "Snow over a mountain pass, with\nhairpins and a tunnel. Go gently.", seed: 91, tod: 0, rain: false, asphalt: &[], mud: &[], snow: true, shape: Shape { stretch: 1.2, lobe: 0.0, switchbacks: 0.06, twist: 1.0, ..ROUND }, land: Land { hills: 1.7, ridged: 0.8, ..ROLLING }, rivers: 1, tunnels: 1, bridges: &[StoneArch, Truss], open: false, point: false },
    StageDef { id: "coast", name: "OCEAN ROAD", blurb: "Along the sea past beaches and\ncliffs, with a long tarmac run.", seed: 113, tod: 1, rain: false, asphalt: &[(0.30, 0.62)], mud: &[], snow: false, shape: Shape { stretch: 1.5, lobe: 0.06, twist: 1.1, ..ROUND }, land: Land { hills: 1.1, ridged: 0.2, sea: 0.5, rough: 0.0, lakes: 0 }, rivers: 1, tunnels: 0, bridges: &[Bowstring, StoneArch], open: false, point: false },
    StageDef { id: "cliffs", name: "CLIFFTOP SPRINT", blurb: "Start to finish high above the sea,\nfast tarmac with a gravel middle.", seed: 229, tod: 1, rain: false, asphalt: &[(-0.05, 0.40), (0.58, 1.05)], mud: &[], snow: false, shape: ROUND, land: Land { hills: 1.3, ridged: 0.35, sea: 0.5, rough: 0.0, lakes: 0 }, rivers: 0, tunnels: 0, bridges: &[], open: false, point: true },
    StageDef { id: "bay", name: "SUNSET BAY", blurb: "Round the bays to the far headland.\nTracks lead down to the beaches.", seed: 241, tod: 2, rain: false, asphalt: &[(-0.05, 0.30), (0.44, 0.74), (0.86, 1.05)], mud: &[], snow: false, shape: Shape { twist: 1.2, ..ROUND }, land: Land { hills: 0.9, ridged: 0.1, sea: 0.5, rough: 0.0, lakes: 2 }, rivers: 0, tunnels: 0, bridges: &[], open: false, point: true },
    StageDef { id: "headland", name: "HEADLAND RUN", blurb: "Early morning over the headlands,\nthrough a tunnel. Gravel at the end.", seed: 263, tod: 0, rain: false, asphalt: &[(-0.05, 0.70)], mud: &[], snow: false, shape: Shape { twist: 0.9, ..ROUND }, land: Land { hills: 1.5, ridged: 0.5, sea: 0.5, rough: 0.0, lakes: 2 }, rivers: 0, tunnels: 1, bridges: &[], open: false, point: true },
    StageDef { id: "rocks", name: "ROCK GARDEN", blurb: "Moguls, whoops, potholes and loose\nrocks the whole way. A suspension test.", seed: 197, tod: 2, rain: false, asphalt: &[], mud: &[], snow: false, shape: Shape { stretch: 1.25, twist: 0.9, ..ROUND }, land: Land { hills: 1.1, ridged: 0.3, rough: 1.0, ..ROLLING }, rivers: 0, tunnels: 0, bridges: &[], open: false, point: false },
];

pub const TOD_NAMES: [&str; 4] = ["Morning", "Midday", "Sunset", "Night"];

impl StageDef {
    /// How much of the lap is tarmac, 0..1.
    pub fn tarmac_share(&self) -> f32 {
        self.asphalt.iter().map(|(a, b)| b.min(1.0) - a.max(0.0)).sum()
    }

    /// How much of the lap has mud holes, 0..1.
    pub fn mud_share(&self) -> f32 {
        self.mud.iter().map(|(a, b)| b - a).sum()
    }

    /// Build this stage's world.
    pub fn world(&self) -> crate::world::World {
        if self.open {
            crate::world::World::generate_baseplate()
        } else {
            crate::world::World::generate_with(self.seed, self.layout())
        }
    }

    /// The main road from above, for menu pictures: `n` points round the loop (or start to
    /// finish) and its length.
    pub fn outline(&self, n: usize) -> (Vec<glam::Vec2>, f32) {
        if self.open {
            crate::world::baseplate::outline(n)
        } else if self.point {
            crate::world::coastal::outline(self.seed, self.shape, n)
        } else {
            crate::world::track_outline(self.seed, self.shape, n)
        }
    }

    pub fn layout(&self) -> crate::world::Layout<'static> {
        crate::world::Layout { asphalt: self.asphalt, mud: self.mud, snow: self.snow, shape: self.shape, land: self.land, rivers: self.rivers, tunnels: self.tunnels, bridge_kinds: self.bridges, point: self.point }
    }
}
