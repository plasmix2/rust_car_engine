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
}

pub const STAGES: [StageDef; 6] = [
    StageDef { id: "stage1", name: "PINE FOREST", blurb: "Fast gravel through the pines,\nwith two tarmac stretches.", seed: 7, tod: 0, rain: false, asphalt: &[(0.18, 0.36), (0.62, 0.78)], mud: &[(0.46, 0.56)], snow: false },
    StageDef { id: "ridge", name: "RIDGE SPRINT", blurb: "Open and flowing. One long\ntarmac run in the middle.", seed: 19, tod: 1, rain: false, asphalt: &[(0.40, 0.68)], mud: &[], snow: false },
    StageDef { id: "sunset", name: "SUNSET TARMAC", blurb: "Mostly tarmac, low sun.\nBrake late and carry speed.", seed: 31, tod: 2, rain: false, asphalt: &[(0.06, 0.46), (0.54, 0.94)], mud: &[], snow: false },
    StageDef { id: "midnight", name: "MIDNIGHT WOODS", blurb: "Gravel in the dark, with boggy\nhollows. Trust your lights.", seed: 53, tod: 3, rain: false, asphalt: &[], mud: &[(0.28, 0.40), (0.70, 0.80)], snow: false },
    StageDef { id: "storm", name: "STORM RUN", blurb: "Heavy rain, deep mud holes\nand a shiny tarmac section.", seed: 77, tod: 1, rain: true, asphalt: &[(0.25, 0.45)], mud: &[(0.52, 0.90)], snow: false },
    StageDef { id: "frozen", name: "FROZEN PASS", blurb: "Packed snow on the road, deep\nsnow either side. Go gently.", seed: 91, tod: 0, rain: false, asphalt: &[], mud: &[], snow: true },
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
        crate::world::Layout { asphalt: self.asphalt, mud: self.mud, snow: self.snow }
    }
}
