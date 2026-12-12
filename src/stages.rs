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
}

use crate::world::{Land, Shape};

const ROUND: Shape = Shape { stretch: 1.0, lobe: 0.0, switchbacks: 0.0, twist: 1.0 };
const ROLLING: Land = Land { hills: 1.0, ridged: 0.0 };

pub const STAGES: [StageDef; 6] = [
    StageDef { id: "stage1", name: "PINE FOREST", blurb: "Fast gravel through the pines,\ntwo tarmac stretches, a river.", seed: 7, tod: 0, rain: false, asphalt: &[(0.18, 0.36), (0.62, 0.78)], mud: &[(0.46, 0.56)], snow: false, shape: ROUND, land: ROLLING, rivers: 1, tunnels: 0 },
    StageDef { id: "ridge", name: "RIDGE SPRINT", blurb: "Long and thin on sharp ridges,\nbig drops and a tunnel.", seed: 19, tod: 1, rain: false, asphalt: &[(0.40, 0.68)], mud: &[], snow: false, shape: Shape { stretch: 1.45, lobe: 0.0, switchbacks: 0.0, twist: 0.8 }, land: Land { hills: 1.9, ridged: 1.0 }, rivers: 0, tunnels: 1 },
    StageDef { id: "sunset", name: "SUNSET TARMAC", blurb: "Flat, fast and mostly tarmac,\nover two bridges. Brake late.", seed: 31, tod: 2, rain: false, asphalt: &[(0.06, 0.46), (0.54, 0.94)], mud: &[], snow: false, shape: Shape { stretch: 1.15, lobe: 0.10, switchbacks: 0.0, twist: 0.6 }, land: Land { hills: 0.45, ridged: 0.0 }, rivers: 1, tunnels: 0 },
    StageDef { id: "midnight", name: "MIDNIGHT WOODS", blurb: "Twisty gravel in the dark, a run\nof hairpins, bogs and a tunnel.", seed: 53, tod: 3, rain: false, asphalt: &[], mud: &[(0.28, 0.40), (0.70, 0.80)], snow: false, shape: Shape { stretch: 1.0, lobe: 0.0, switchbacks: 0.065, twist: 1.5 }, land: Land { hills: 1.3, ridged: 0.3 }, rivers: 0, tunnels: 1 },
    StageDef { id: "storm", name: "STORM RUN", blurb: "Heavy rain, deep mud holes,\nswollen rivers and four bridges.", seed: 77, tod: 1, rain: true, asphalt: &[(0.25, 0.45)], mud: &[(0.52, 0.90)], snow: false, shape: Shape { stretch: 1.0, lobe: 0.14, switchbacks: 0.0, twist: 1.1 }, land: ROLLING, rivers: 2, tunnels: 0 },
    StageDef { id: "frozen", name: "FROZEN PASS", blurb: "Snow over a mountain pass, with\nhairpins and a tunnel. Go gently.", seed: 91, tod: 0, rain: false, asphalt: &[], mud: &[], snow: true, shape: Shape { stretch: 1.2, lobe: 0.0, switchbacks: 0.06, twist: 1.0 }, land: Land { hills: 1.7, ridged: 0.8 }, rivers: 1, tunnels: 1 },
];

pub const TOD_NAMES: [&str; 4] = ["Morning", "Midday", "Sunset", "Night"];

impl StageDef {
    /// How much of the lap is tarmac, 0..1.
    pub fn tarmac_share(&self) -> f32 {
        self.asphalt.iter().map(|(a, b)| b - a).sum()
    }

    /// How much of the lap has mud holes, 0..1.
    pub fn mud_share(&self) -> f32 {
        self.mud.iter().map(|(a, b)| b - a).sum()
    }

    pub fn layout(&self) -> crate::world::Layout<'static> {
        crate::world::Layout { asphalt: self.asphalt, mud: self.mud, snow: self.snow, shape: self.shape, land: self.land, rivers: self.rivers, tunnels: self.tunnels }
    }
}
