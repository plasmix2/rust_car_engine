//! Data-driven car definition, loaded from `assets/cars/*.toml`.
//! Adding a new car = adding a TOML file. Add new fields only with `#[serde(default)]`.
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
pub struct CarDef {
    pub name: String,
    /// What it costs in the garage; 0 = free from the start.
    #[serde(default)] pub price: u32,
    /// Hidden from the garage until it is unlocked (console: `doomsday`).
    #[serde(default)] pub secret: bool,
    pub body: Body,
    pub engine: Engine,
    pub drivetrain: Drivetrain,
    pub brakes: Brakes,
    pub suspension: Suspension,
    pub tires: Tires,
    pub aero: Aero,
    pub steering: Steering,
    #[serde(default)] pub audio: AudioDef,
    #[serde(default)] pub assists: Assists,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Body {
    pub mass: f32,                 // kg, total incl. wheels
    pub inertia: [f32; 3],         // kg*m^2 about body X (pitch), Y (yaw), Z (roll)
    pub cg_height: f32,            // m above ground at rest
    pub cg_to_front_axle: f32,     // m
    pub wheelbase: f32,            // m
    pub track_front: f32,          // m
    pub track_rear: f32,           // m
    pub size: [f32; 3],            // render box: width, height, length (m)
    pub color: [f32; 3],           // linear RGB
    /// Which body is drawn: "rally" hatch (default), "street" hatch, "pickup" truck, "raid" truck, "super" car, "van" or "nuke" (the Doomsday).
    #[serde(default)] pub style: BodyStyle,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum BodyStyle {
    /// Stage hatchback: wing, roof scoop, roll cage, bonnet lamp pod, mud flaps.
    #[default]
    Rally,
    /// The same hatchback as a road car: no wing or cage, plain paint, proper seats.
    Street,
    /// Off-road pickup: tall fenders, open bed with a roll bar and spare wheel.
    Pickup,
    /// Desert raid truck: the pickup with a hardtop over the bed.
    Raid,
    /// Mid-engined supercar: low wedge, canopy cockpit, rear wing.
    Super,
    /// The Doomsday: the pickup in army drab with a warhead strapped in the bed.
    Nuke,
    /// A speedboat: floats, planes on water, launched into lakes and the sea.
    Boat,
    /// Family minivan with a sliding door and three rows of seats (the Theoyota Silencina).
    Van,
}
impl BodyStyle {
    pub fn is_truck(self) -> bool { matches!(self, BodyStyle::Pickup | BodyStyle::Raid | BodyStyle::Nuke) }
}

#[derive(Deserialize, Clone, Debug)]
pub struct Engine {
    pub idle_rpm: f32,
    pub redline_rpm: f32,
    pub limiter_rpm: f32,
    pub inertia: f32,              // kg*m^2 (crank + flywheel)
    pub torque_curve: Vec<[f32; 2]>, // [rpm, wide-open-throttle Nm], ascending rpm
    pub friction_torque: f32,      // Nm at idle (engine braking), grows with rpm
    pub friction_per_krpm: f32,    // extra Nm of friction per 1000 rpm
    pub cylinders: u32,            // for audio firing frequency
    #[serde(default = "d_stroke")] pub four_stroke: bool,
    /// Extra torque at full boost as a fraction (0 = no turbo). `torque_curve` is the off-boost curve.
    #[serde(default)] pub turbo: f32,
    /// Seconds for the turbo to spool at high rpm.
    #[serde(default = "d_spool")] pub turbo_lag: f32,
}
fn d_spool() -> f32 { 0.55 }
fn d_stroke() -> bool { true }

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub enum DriveLayout { RWD, FWD, AWD }

#[derive(Deserialize, Clone, Debug)]
pub struct Drivetrain {
    pub layout: DriveLayout,
    pub gear_ratios: Vec<f32>,     // forward gears 1..N
    pub reverse_ratio: f32,
    pub final_drive: f32,
    pub efficiency: f32,           // 0..1
    pub shift_time: f32,           // s, torque cut during shifts
    pub clutch_max_torque: f32,    // Nm the clutch can transmit before slipping
    pub diff_preload: f32,         // Nm, locking torque of the LSD
    pub diff_lock_ratio: f32,      // extra lock proportional to torque (0 = open)
    #[serde(default = "d_front_bias")] pub awd_front_bias: f32, // fraction of torque to front on AWD
    #[serde(default = "d_true")] pub automatic: bool,
}
fn d_front_bias() -> f32 { 0.4 }
fn d_true() -> bool { true }

#[derive(Deserialize, Clone, Debug)]
pub struct Brakes {
    pub max_torque_front: f32,     // Nm per wheel
    pub max_torque_rear: f32,
    pub handbrake_torque: f32,     // Nm per rear wheel
}

#[derive(Deserialize, Clone, Debug)]
pub struct Suspension {
    pub spring_front: f32,         // N/m per wheel
    pub spring_rear: f32,
    pub damper_bump_front: f32,    // Ns/m
    pub damper_rebound_front: f32,
    pub damper_bump_rear: f32,
    pub damper_rebound_rear: f32,
    pub rest_length: f32,          // m, hub to top mount at full droop
    pub travel: f32,               // m total travel
    pub anti_roll_front: f32,      // N*m/rad
    pub anti_roll_rear: f32,
    /// m the body sits above its usual height on the wheels (the garage's ride height setting)
    #[serde(default)]
    pub ride_height: f32,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Tires {
    pub radius: f32,               // m
    pub width: f32,                // m (render)
    pub wheel_inertia: f32,        // kg*m^2 per wheel+tire+brake
    pub rolling_resistance: f32,   // coefficient (~0.012)
    // Pacejka magic formula coefficients (lateral / longitudinal)
    pub lat_b: f32, pub lat_c: f32, pub lat_d: f32, pub lat_e: f32,
    pub long_b: f32, pub long_c: f32, pub long_d: f32, pub long_e: f32,
    pub load_sensitivity: f32,     // mu falls as load rises; ~0.05-0.15 per kN above nominal
    pub nominal_load: f32,         // N, load at which lat_d/long_d apply
    pub relaxation_length: f32,    // m, transient slip lag (~0.3-0.8)
}

#[derive(Deserialize, Clone, Debug)]
pub struct Aero {
    pub drag_cd: f32,
    pub frontal_area: f32,         // m^2
    pub lift_cl: f32,              // negative = downforce, coefficient
    pub air_density: f32,          // kg/m^3 (1.225)
}

#[derive(Deserialize, Clone, Debug)]
pub struct Steering {
    pub max_angle_deg: f32,        // at low speed
    pub speed_reduction: f32,      // 0..1, how much the max angle shrinks at high speed
    pub reduction_speed_kmh: f32,  // speed at which full reduction is applied
    pub ackermann: f32,            // 0..1
    pub rate: f32,                 // rad/s steering-wheel slew limit
}

impl CarDef {
    pub fn load(path: &str) -> Result<CarDef, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        toml::from_str(&text).map_err(|e| format!("{path}: {e}"))
    }
}

/// Optional audio tuning; everything has a default. The mix itself is the table in `audio.rs`.
#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AudioDef {
    /// Directory holding sound files (relative to the working dir, the exe or the crate root).
    pub sample_dir: String,
    /// Engine loudness, 1 = normal.
    pub engine_gain: f32,
    /// Competition exhaust: nearly straight-through, bright and loud. false = road silencer.
    pub open_exhaust: bool,
    /// Straight-cut gearbox whine, 0 = helical road gearbox, 1 = rally dog box.
    pub gear_whine: f32,
    /// Overrun pops and bangs, 0 = none, 1 = rally car.
    pub pops: f32,
    /// Tired, wheezy intake and uneven firing: 0 = healthy engine, 1 = a worn-out minivan V6.
    #[serde(default)] pub wheeze: f32,
}
impl Default for AudioDef {
    fn default() -> Self {
        AudioDef { sample_dir: "assets/audio".into(), engine_gain: 1.0, open_exhaust: false, gear_whine: 0.2, pops: 0.3, wheeze: 0.0 }
    }
}

/// Driver aids. Defaults are friendly (keyboard-playable); set gains to 0 for a pure-sim feel.
#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Assists {
    /// Limit steering lock by speed so the front tyres stay near their grip peak (0 = off, 1 = full).
    pub steer_limit: f32,
    /// Extra slip angle (rad) beyond the peak grip angle that the limiter still allows.
    pub steer_margin: f32,
    /// Auto counter-steer into slides: degrees of wheel angle per degree of body slip (0 = off).
    pub counter_steer: f32,
    /// Body slip (deg) tolerated before counter-steer starts (lets the car rotate for drifts).
    pub counter_deadzone_deg: f32,
    /// Traction control strength 0..1.
    pub traction_control: f32,
    /// Stability control (cuts throttle when sliding badly) 0..1.
    pub stability: f32,
    /// ABS on the foot brake.
    pub abs: bool,
}
impl Default for Assists {
    fn default() -> Self {
        Assists { steer_limit: 1.0, steer_margin: 0.09, counter_steer: 1.0, counter_deadzone_deg: 4.0,
                  traction_control: 0.9, stability: 0.9, abs: true }
    }
}
