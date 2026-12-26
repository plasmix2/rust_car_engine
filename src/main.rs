#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod career;
mod delivery;
mod startlog;
mod car_def;
mod common;
mod deform;
mod map;
mod tuning;
mod net;
mod ws;
mod png;
mod quality;
mod stages;
mod render;
mod sim;
mod stage;
mod update;
mod world;
mod float;
mod wheel;
mod rumble;
mod media;
mod decals;
mod showroom;
mod void;
mod walker;
mod doors;
mod prompts;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use glam::{Quat, Vec2, Vec3};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use car_def::CarDef;
use common::{Env, Input, Sfx, VehicleState};
use quality::Preset;
use render::hud::{CarCard, Front, Hit, HudMode, LobbyPlayer, MenuHud, MenuRow, OnlineHud, Paint, StageCard, Tile, TuneHud, TuneRow, UpdateNote, UpdatePanel};
use render::{Camera, Renderer};
use stage::{Event, Stage};
use world::World;

const PHYSICS_DT: f32 = 1.0 / 250.0;
const CAMERAS: [&str; 4] = ["CHASE", "FAR CHASE", "BONNET", "COCKPIT"];
const CONTROLS: [(&str, &str); 20] = [
    ("W  /  S", "Accelerate / brake, then reverse"),
    ("A  /  D", "Steer"),
    ("Space", "Handbrake"),
    ("In the air", "W / S tip the nose, A / D turn, Space + A / D roll"),
    ("Hold mouse", "Look around (springs back)"),
    ("G", "Get out / back in; behind the van: trunk (pad: right stick click)"),
    ("On foot", "W A S D walk, Shift run, Space jump, mouse looks"),
    ("C", "Change camera"),
    ("R", "Back onto the road"),
    ("Enter", "Restart the stage"),
    ("T", "Time of day"),
    ("P", "Rain on / off"),
    ("L  /  H", "Headlights / horn"),
    ("M", "Stage map (drag, scroll, click a waypoint)"),
    ("N", "Sound on / off"),
    ("E  /  Q", "Shift up / down"),
    ("F2  /  F4", "HUD style / graphics preset"),
    ("U", "Install an update, when one is offered"),
    ("F11", "Full screen"),
    ("Esc", "Pause menu"),
];

#[derive(Default)]
struct Keys {
    throttle: bool,
    brake: bool,
    left: bool,
    right: bool,
    handbrake: bool,
    shift_up: bool,
    shift_down: bool,
    horn: bool,
}

/// What the gamepad is doing right now.
#[derive(Default, Clone, Copy)]
struct Pad {
    throttle: f32,
    brake: f32,
    steer: f32,
    handbrake: bool,
    horn: bool,
    /// on foot: left stick clicked or right trigger held
    run: bool,
    look: Vec2,
    /// left stick, both axes (for panning the map)
    pan: Vec2,
    /// right trigger minus left trigger
    zoom: f32,
}

/// One-press commands, from keyboard, gamepad or menu.
#[derive(Clone, Copy, PartialEq)]
enum Cmd {
    ShiftUp,
    ShiftDown,
    Recover,
    Restart,
    Camera,
    TimeOfDay,
    Rain,
    Lights,
    Mute,
    Fullscreen,
    Controls,
    Debug,
    Pause,
    Up,
    Down,
    Left,
    Right,
    Select,
    HudCycle,
    GraphicsCycle,
    Update,
    Map,
    Walk,
}

/// Rows of the pause and settings menus.
#[derive(Clone, Copy, PartialEq)]
enum Item {
    Resume,
    Restart,
    Mode,
    Graphics,
    Hud,
    Camera,
    TimeOfDay,
    Weather,
    Sound,
    Music,
    Rumble,
    Fullscreen,
    Controls,
    Updates,
    MainMenu,
    Quit,
    Back,
}

const PAUSE_ITEMS: [Item; 15] = [Item::Resume, Item::Restart, Item::Mode, Item::Graphics, Item::Hud, Item::Camera, Item::TimeOfDay, Item::Weather, Item::Sound, Item::Music, Item::Rumble, Item::Fullscreen, Item::Controls, Item::MainMenu, Item::Quit];
const SETTINGS_ITEMS: [Item; 12] = [Item::Graphics, Item::Hud, Item::Camera, Item::TimeOfDay, Item::Weather, Item::Sound, Item::Music, Item::Rumble, Item::Fullscreen, Item::Controls, Item::Updates, Item::Back];

/// Buttons on the multiplayer screen, by their hit id (`Hit::Net`).
mod net_btn {
    pub const CREATE: u8 = 0;
    pub const JOIN: u8 = 1;
    pub const NAME: u8 = 2;
    pub const PASTE: u8 = 3;
    pub const DRIVE: u8 = 4;
    pub const MODE: u8 = 5;
    pub const LEAVE: u8 = 6;
    pub const COPY: u8 = 7;
}

/// Another player's car to crash into, for one frame of physics.
struct Rival {
    id: net::PlayerId,
    /// seconds until we bounce off it again
    cool: f32,
    /// middle of the body (not the centre of gravity)
    pos: Vec3,
    rot: Quat,
    vel: Vec3,
    half: (f32, f32),
    mass: f32,
}

/// After bouncing off another player's car, keep clear of it without bouncing again for this
/// long: their car only reacts once we hear about it.
const BUMP_COOLDOWN: f32 = 0.3;

/// Longest player name.
const NAME_LEN: usize = 16;
/// Room codes are this many letters and digits.
const CODE_LEN: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GameMode {
    /// timed laps, pace notes, ghost
    TimeAttack,
    /// just drive
    FreeRoam,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Title,
    Home,
    Stages,
    Garage,
    /// settings opened from the main menu
    Settings,
    /// create or join a multiplayer room
    Online,
    Playing,
}

/// Main menu screens in tab order.
const TAB_SCREENS: [Screen; 4] = [Screen::Home, Screen::Stages, Screen::Garage, Screen::Settings];

/// Main menu cards, in order.
const HOME_TILES: [(&str, &str, [f32; 4], u8); 7] = [
    ("TIME ATTACK", "Race the clock and your ghost", [0.95, 0.42, 0.10, 1.0], 0),
    ("FREE ROAM", "No timer, just drive", [0.10, 0.55, 0.95, 1.0], 1),
    ("STAGES", "Pick where to drive", [0.05, 0.62, 0.58, 1.0], 6),
    ("GARAGE", "Cars and paint", [0.88, 0.20, 0.45, 1.0], 5),
    ("SETTINGS", "Graphics, HUD, sound", [0.55, 0.20, 0.85, 1.0], 2),
    ("MULTIPLAYER", "Create or join a room", [0.12, 0.70, 0.45, 1.0], 7),
    ("QUIT", "Back to the desktop", [0.42, 0.45, 0.52, 1.0], 4),
];

/// Paint choices in the garage (linear RGB); None keeps the car's own colour.
const PAINTS: [(&str, Option<[f32; 3]>); 9] = [
    ("Factory", None),
    ("Rally Yellow", Some([0.95, 0.55, 0.01])),
    ("Racing Red", Some([0.62, 0.02, 0.02])),
    ("Ocean Blue", Some([0.02, 0.10, 0.55])),
    ("Lime", Some([0.20, 0.55, 0.02])),
    ("Sunset Orange", Some([0.90, 0.22, 0.01])),
    ("Royal Purple", Some([0.22, 0.03, 0.45])),
    ("Arctic White", Some([0.82, 0.83, 0.86])),
    ("Midnight Black", Some([0.012, 0.012, 0.016])),
];

/// Saved choices, kept in settings.toml next to the game.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Settings {
    graphics: Option<String>,
    hud: Option<String>,
    camera: Option<usize>,
    /// car file name without .toml
    car: Option<String>,
    paint: Option<usize>,
    /// stage id
    stage: Option<String>,
    /// car setups: car file name -> one step per tuning knob
    #[serde(default)]
    tunes: std::collections::BTreeMap<String, Vec<i8>>,
    /// name shown to other players
    name: Option<String>,
    /// multiplayer server address, if not the one the game was built with
    server: Option<String>,
    /// steering wheel calibration
    wheel: Option<wheel::WheelCfg>,
    /// show what Spotify / the music app is playing
    music: Option<bool>,
    /// controller rumble: 0 off .. 3 strong
    rumble: Option<u8>,
    /// prize money in the bank
    money: Option<u32>,
    /// cars bought in the garage (file names without .toml); free cars are always owned
    #[serde(default)]
    owned: Vec<String>,
    /// best medal per stage id (1 bronze, 2 silver, 3 gold)
    #[serde(default)]
    medals: std::collections::BTreeMap<String, u8>,
    /// kilometres driven and timed runs finished
    km: Option<f32>,
    runs: Option<u32>,
}

fn settings_path() -> Option<PathBuf> {
    home().map(|h| h.join("settings.toml"))
}

/// `--demo`: the car drives itself and a screenshot is saved. Used for testing.
#[derive(Clone)]
struct Demo {
    /// settings: open on Updates
    updates: bool,
    /// open the tuning screen on this setting
    tune: Option<usize>,
    /// value to set the picked knob to (--setting)
    setting: Option<i8>,
    /// a picture to stick on the car's side (--decal)
    decal: Option<String>,
    /// open the stage details on this stage
    detail: Option<usize>,
    secs: f32,
    shot: String,
    tod: usize,
    rain: bool,
    camera: usize,
    speed: f32,
    weave: f32,
    look: Vec2,
    menu: bool,
    wander: f32,
    quality: Option<Preset>,
    hud: Option<HudMode>,
    free: bool,
    /// start on foot and walk (screenshots of the character)
    walk: bool,
    /// open the liftgate (screenshots)
    trunk: bool,
    /// swing the driver door (screenshots: it is wide open 0.35 s in)
    door: bool,
    screen: Option<Screen>,
    stage: Option<usize>,
    car: Option<usize>,
    paint: Option<usize>,
    /// pretend the mouse is here (pixels)
    mouse: Option<Vec2>,
    /// start this far round the lap (0..1)
    at: Option<f32>,
    /// crash damage to show: amount, angle of the hit
    damage: Option<Vec2>,
    /// go online: Some(None) creates a room, Some(Some(code)) joins one
    net: Option<Option<String>>,
    server: Option<String>,
    /// open the stage map at this zoom (pixels per metre; 0 = whole stage)
    map: Option<f32>,
    /// put a waypoint this far round the lap (0..1)
    waypoint: Option<f32>,
    /// pretend a song is playing (to screenshot the music card)
    music: bool,
    /// prize money to show
    money: u32,
    /// open the console and run this command
    console: Option<String>,
    /// drive the Doomsday, set it off, and take the screenshot this many seconds into the cutscene
    nuke: Option<f32>,
    /// go through to the void and take the screenshot this many seconds later; start the drive
    /// at this point of its road instead of coming through the white hole; or fall home
    void: Option<f32>,
    void_at: Option<usize>,
    void_leave: bool,
    /// also save frames of the cutscene into this folder, this many a second
    clip: Option<String>,
    clip_fps: f32,
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Seconds added for being put back on the road in Time Attack.
const RECOVER_PENALTY: f32 = 5.0;

/// Steering offset a wrecked car's bent front end adds (at full damage). Kept small: at speed even
/// 1% of lock curves the car several metres off line in a few seconds.
const PULL_STEER: f32 = 0.012;

/// Which way a hit bends the steering: only a blow to a front corner does (-1 left .. 1 right).
/// Landings, scrapes along the floor, head-on and rear hits leave the steering true.
fn steering_pull(at: Vec3, width: f32) -> f32 {
    if at.z < 0.0 && at.x.abs() > 0.3 * width { at.x.signum() } else { 0.0 }
}

/// What crashes have done to the car.
#[derive(Default, Clone, Copy)]
struct Damage {
    /// 0 = like new, 1 = barely holding together
    amount: f32,
    /// where the worst hit landed, as an angle round the car (0 = front, + = right)
    angle: f32,
    worst: f32,
    /// bent steering arms pull the car this way (-1 left .. 1 right)
    pull: f32,
    /// seconds the car has been on its roof or side, stuck
    stuck: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoidPhase {
    /// coming through the white hole (a cutscene)
    Arrive,
    /// driving the road through space
    Drive,
    /// into the core, and falling out of the sky back onto the map (a cutscene)
    Leave,
}

/// Out in the void: the road, where we are on it, and the way home.
struct VoidRun {
    course: void::Course,
    phase: VoidPhase,
    /// seconds since we came through (the debris runs on this), and since this phase began
    t: f32,
    pt: f32,
    /// the furthest point of the road we have reached (we are put back there after a fall)
    best: usize,
    /// where on the map we land when we come back, and where the core caught us
    home: (Vec3, Quat),
    from: (Vec3, Quat),
    /// sound cues played this phase, and distance banners shown
    cues: u32,
    milestone: u32,
}

/// What the void wants from this frame.
struct VoidView {
    cam: Option<(Vec3, Vec3, f32)>,
    /// how fast the car's own physics runs (0: held still for a shot)
    scale: f32,
    /// the player has no say (a cutscene)
    lock: bool,
    fade: f32,
    whiteout: f32,
    bars: f32,
    caption: String,
    /// the car drawn here instead of where the physics has it, or not at all
    pose: Option<(Vec3, Quat)>,
    hide: bool,
    /// the warp, fades and shake while we leave
    fx: Option<void::LeaveFx>,
}

/// The Doomsday's strike, ours or another player's: the cutscene's clock and where it happens.
struct NukeScene {
    /// seconds since it was called in, real time
    t: f32,
    /// where the core rises, the way the truck was heading, how big it is all drawn
    site: render::blast::Site,
    /// our own truck called it in
    ours: bool,
    /// the other player who called it in
    by: Option<net::PlayerId>,
    /// title card's line underneath
    sub: String,
    /// sound cues already played, and things already done (bits)
    cues: u64,
}

/// F pressed this many times in quick succession sets the Doomsday's warhead off.
const NUKE_TAPS: usize = 3;
/// ... within this many seconds.
const NUKE_TAP_WINDOW: f32 = 1.6;
/// The cue that drops everything into silence; the ones before it are skippable.
const NUKE_CUE_STOP: u32 = 30;
/// Arming beeps before the laser fires (seconds into the cutscene): closer and closer together.
const NUKE_BEEPS: [f32; 11] = [0.0, 0.42, 0.78, 1.07, 1.31, 1.5, 1.66, 1.79, 1.9, 1.99, 2.07];

struct Game {
    def: CarDef,
    /// car setups by car file name
    tunes: std::collections::BTreeMap<String, Vec<i8>>,
    /// the garage's tuning page is open, and which knob is picked
    tuning: bool,
    tune_sel: usize,
    damage: Damage,
    /// multiplayer room (offline until one is created or joined)
    net: net::Session,
    /// when the network last ticked: it runs on real time, paused or not
    net_last: Instant,
    /// multiplayer screen: highlighted row, the name and code being typed, the last problem
    net_focus: u8,
    /// typing a new name
    name_edit: bool,
    /// shift / ctrl held, for Ctrl+V and Ctrl+C
    mods: winit::keyboard::ModifiersState,
    /// kept open: on Linux a copied code only stays copied while its owner lives
    clipboard: Option<arboard::Clipboard>,
    /// clock time the room code was last copied
    copied_at: f32,
    player_name: String,
    code_input: String,
    net_note: String,
    /// server address from settings.toml
    server: Option<String>,
    /// other players' cars that can be hit, and where each was last frame
    rival_solid: std::collections::HashSet<net::PlayerId>,
    rival_last: std::collections::HashMap<net::PlayerId, Vec3>,
    /// seconds until we bounce off that car again
    rival_cool: std::collections::HashMap<net::PlayerId, f32>,
    world: World,
    vehicle: sim::Vehicle,
    float: float::Float,
    sea: render::ocean::SeaCpu,
    /// the car standing in the garage, and the garage camera
    showroom: showroom::Showroom,
    /// the setup knob the garage camera was last framed for (None: free view)
    show_knob: Option<usize>,
    /// a press in the garage away from the menus, which turns the view if dragged: (start, last)
    garage_drag: Option<(Vec2, Vec2)>,
    /// when to draw the car pictures again (after the paint or a setup changed)
    thumbs_due: Option<f32>,
    /// imported pictures and where they sit on each car
    decals: decals::Decals,
    /// a decal on the move: a new one from the tray, or one already on the car
    decal_drag: Option<DecalDrag>,
    /// where the dragged decal would land on the car right now
    decal_preview: Option<decals::Placed>,
    /// the file picker, open on its own thread
    decal_pick: Option<std::sync::mpsc::Receiver<Option<PathBuf>>>,
    /// the garage's car and camera last frame, for pointing at the car with the mouse
    garage_view: Option<(VehicleState, Camera)>,
    stage: Stage,
    audio: Option<audio::AudioEngine>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    pads: Option<gilrs::Gilrs>,
    wheel: wheel::Wheel,
    pad: Pad,
    keys: Keys,
    // smoothed driver input
    throttle: f32,
    brake: f32,
    steer: f32,
    acc: f32,
    last: Instant,
    clock: f32,
    // camera
    camera: usize,
    cam_yaw: f32,
    cam_y: f32,
    cam_init: bool,
    /// the driver's weight against the car's pushes (car frame, m), and last frame's speed
    view_sway: Vec3,
    view_vel: Vec3,
    /// the steering, smoothed, for views that look into the corner (radians, positive = right)
    view_turn: f32,
    /// looking around: (yaw, pitch) offset
    look: Vec2,
    dragging: bool,
    since_drag: f32,
    shake: f32,
    /// the person on foot (None while driving)
    walker: Option<walker::Walker>,
    doors: doors::Doors,
    /// the gamepad was the last thing touched, and what kind it is: for the button on a prompt
    pad_cap: Option<render::hud::prompt::Cap>,
    /// the mouse is captured for walking around
    walk_grab: bool,
    // scene
    tod: usize,
    rain_on: bool,
    rain: f32,
    wet: f32,
    lights: Option<bool>,
    flash: f32,
    next_bolt: f32,
    /// seconds to the next far-off roll of thunder with no bolt in sight
    next_rumble: f32,
    /// thunder on its way: (seconds until it arrives, close or far)
    thunder: Vec<(f32, Sfx)>,
    rng: u32,
    last_wheels: Option<[Vec3; 4]>,
    muted: bool,
    /// now playing: Spotify or another music app
    media: media::Media,
    music_on: bool,
    rumble: rumble::Rumble,
    /// seconds left of the buzz that shows off a new rumble strength
    rumble_taste: f32,
    /// last track seen (title, artist), seconds left on the driving toast, and how far it is shown
    music_last: Option<(String, String)>,
    music_toast: f32,
    music_show: f32,
    music_clock: Instant,
    paused: bool,
    menu_sel: usize,
    debug: bool,
    demo: Option<Demo>,
    quit: bool,
    screen: Screen,
    mode: GameMode,
    hud_mode: HudMode,
    preset: Preset,
    perf_logged: Instant,
    /// false until the player has a saved graphics choice; then the first renderer picks one for the GPU
    preset_saved: bool,
    home_sel: usize,
    // stages
    stage_idx: usize,
    stage_sel: usize,
    /// the stage details view, open on this picture
    stage_detail: Option<usize>,
    /// painted maps of each stage for the details view, drawn in the background on first look
    stage_maps: Vec<Option<Arc<map::MapData>>>,
    map_jobs: (std::sync::mpsc::Sender<(usize, map::MapData)>, std::sync::mpsc::Receiver<(usize, map::MapData)>),
    map_pending: Vec<bool>,
    /// per stage: road outline for the menu card and lap length
    previews: Vec<(Vec<([f32; 2], f32, f32)>, f32)>,
    bests: Vec<Option<f32>>,
    // garage
    cars: Vec<(String, CarDef)>,
    car_idx: usize,
    paint: usize,
    garage_row: u8,
    // mouse
    mouse: Option<Vec2>,
    hovered: Option<Hit>,
    cursor_visible: bool,
    cursor_pointer: bool,
    // stage map
    map: map::MapView,
    /// built the first time the map opens on a stage
    map_data: Option<Arc<map::MapData>>,
    /// where the car has been on this stage (x, z), for the map
    trail: Vec<[f32; 2]>,
    /// prize money, and the cars bought with it (file stems)
    money: u32,
    owned: std::collections::BTreeSet<String>,
    career: career::Career,
    /// the loading window shown until the game can draw
    splash: Option<startlog::Splash>,
    /// the delivery run in free roam
    deliveries: Option<delivery::Route>,
    /// the parcel is out of the van and in Theo's arms
    in_hands: bool,
    /// the last car driven that we own: the garage falls back to it after looking at one for sale
    last_owned: usize,
    /// metres driven in free roam towards the next payout
    roam_m: f32,
    /// the command console (backquote key): what is being typed while open, and recent replies
    console: Option<String>,
    console_log: Vec<String>,
    /// a nuclear cutscene playing, and recent presses of F arming ours
    nuke: Option<NukeScene>,
    nuke_taps: Vec<f32>,
    /// scratch for the blast's puffs
    nuke_puffs: Vec<render::blast::Puff>,
    /// out in the void after the black hole, if we are
    void: Option<VoidRun>,
    void_debris: Vec<void::DebrisNow>,
}

/// Name and details from a car's name, e.g. "Apex Coupe (RWD, 1350 kg)" -> ("Apex Coupe", "RWD, 1350 kg").
fn split_car_name(n: &str) -> (String, String) {
    match n.split_once(" (") {
        Some((a, b)) => (a.to_string(), b.trim_end_matches(')').to_string()),
        None => (n.to_string(), String::new()),
    }
}

/// Every car in the cars folder (next to `first`), with `first` among them. Returns them and the index of `first`.
fn load_cars(first: &str, def: &CarDef) -> (Vec<(String, CarDef)>, usize) {
    let mut out: Vec<(String, CarDef)> = Vec::new();
    if let Some(dir) = std::path::Path::new(first).parent() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect()).unwrap_or_default();
        files.sort();
        for f in files {
            if let Ok(d) = CarDef::load(&f.to_string_lossy()) {
                out.push((f.to_string_lossy().into_owned(), d));
            }
        }
    }
    let stem = |p: &str| std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned());
    let idx = match out.iter().position(|(p, _)| stem(p) == stem(first)) {
        Some(i) => i,
        None => {
            out.insert(0, (first.to_string(), def.clone()));
            0
        }
    };
    (out, idx)
}

/// Free cars, and the ones bought, can be driven.
fn owns(cars: &[(String, CarDef)], owned: &std::collections::BTreeSet<String>, i: usize) -> bool {
    cars.get(i).is_some_and(|(p, d)| (d.price == 0 && !d.secret) || std::path::Path::new(p).file_stem().is_some_and(|s| owned.contains(&*s.to_string_lossy())))
}

use career::{stage_prize, ROAM_PER_KM};

/// Just outside the front door of a house, shop or barn (x, z), and the street in front of it.
fn front_door(b: &world::Building) -> (Vec2, Vec2) {
    let out = Vec2::new(b.yaw.sin(), b.yaw.cos());
    let door = Vec2::new(b.pos.x, b.pos.z) + out * (b.size.z + 0.9);
    (door, door + out * 7.0)
}

/// Performance figures for the garage.
fn car_card(def: &CarDef) -> CarCard {
    let (name, sub) = split_car_name(&def.name);
    let boost = 1.0 + def.engine.turbo.max(0.0);
    let hp = def.engine.torque_curve.iter().map(|p| p[0] * p[1] * boost).fold(0.0f32, f32::max) / 7121.0;
    let kg = def.body.mass;
    let per_t = hp / kg * 1000.0;
    let (layout, grip) = match def.drivetrain.layout {
        car_def::DriveLayout::AWD => ("All-wheel drive", 1.0),
        car_def::DriveLayout::RWD => ("Rear-wheel drive", 0.55),
        car_def::DriveLayout::FWD => ("Front-wheel drive", 0.45),
    };
    CarCard {
        price: None,
        name: name.to_uppercase(),
        sub,
        stats: vec![
            ("POWER".into(), hp / 450.0, format!("{hp:.0} hp")),
            ("WEIGHT".into(), kg / 2000.0, format!("{kg:.0} kg")),
            ("POWER TO WEIGHT".into(), per_t / 350.0, format!("{per_t:.0} hp/t")),
            ("TRACTION".into(), grip, layout.into()),
        ],
    }
}

/// Linear colour to the sRGB values the HUD expects.
fn to_srgb(c: [f32; 3]) -> [f32; 4] {
    let f = |v: f32| v.clamp(0.0, 1.0).powf(1.0 / 2.2);
    [f(c[0]), f(c[1]), f(c[2]), 1.0]
}

fn approach(v: f32, target: f32, rate_up: f32, rate_down: f32, dt: f32) -> f32 {
    let r = if target.abs() > v.abs() || target.signum() != v.signum() { rate_up } else { rate_down };
    let d = target - v;
    v + d.clamp(-r * dt, r * dt)
}

/// Yaw (radians about +Y) of a car orientation; 0 = facing -Z.
fn heading(rot: Quat) -> f32 {
    let f = rot * Vec3::NEG_Z;
    (-f.x).atan2(-f.z)
}

/// Where the best lap for a stage and car is kept.
fn save_file(stage: usize, def: &CarDef) -> Option<PathBuf> {
    let slug: String = def.name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).take(24).collect();
    home().map(|d| d.join("saves").join(format!("{}_{slug}.lap", stages::STAGES[stage].id)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DecalDrag {
    /// a picture from the tray (its size and turn so far)
    New(decals::Placed),
    /// decal `.0` on the car, as it was before the drag (put back if the drag is dropped)
    Move(usize, decals::Placed),
}

/// Decals as the renderer takes them: (centre, normal, right, width, picture).
fn decal_list(list: &[decals::Placed]) -> Vec<(Vec3, Vec3, Vec3, f32, usize)> {
    list.iter().map(|p| (Vec3::from(p.pos), Vec3::from(p.normal).normalize_or_zero(), p.tangent(), p.size, p.image)).collect()
}

/// Folder the game lives in (next to the exe).
fn home() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

impl Game {
    /// `car_path` is where `def` came from; `chosen` if it was named on the command line.
    fn new(def: CarDef, car_path: &str, chosen: bool, demo: Option<Demo>) -> Self {
        let saved = if demo.is_some() { None } else { settings_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| toml::from_str::<Settings>(&t).ok()) };
        let (mut cars, mut car_idx) = load_cars(car_path, &def);
        let stem = |p: &str| std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned());
        // secret cars stay out of the garage until unlocked (or named on the command line)
        {
            let unlocked: std::collections::BTreeSet<String> = saved.as_ref().map(|s| s.owned.iter().cloned().collect()).unwrap_or_default();
            let first = stem(car_path);
            let was = cars.get(car_idx).map(|(p, _)| p.clone());
            cars.retain(|(p, d)| !d.secret || stem(p).is_some_and(|k| unlocked.contains(&k)) || (chosen && stem(p) == first));
            car_idx = cars.iter().position(|(p, _)| Some(p) == was.as_ref()).unwrap_or(0);
        }
        if let (false, Some(want)) = (chosen, saved.as_ref().and_then(|s| s.car.clone())) {
            if let Some(i) = cars.iter().position(|(p, _)| stem(p).as_deref() == Some(want.as_str())) {
                car_idx = i;
            }
        }
        let owned: std::collections::BTreeSet<String> = saved.as_ref().map(|s| s.owned.iter().cloned().collect()).unwrap_or_default();
        if !owns(&cars, &owned, car_idx) {
            car_idx = (0..cars.len()).find(|&i| owns(&cars, &owned, i)).unwrap_or(0);
        }
        if let Some(i) = demo.as_ref().and_then(|d| d.car) {
            car_idx = i % cars.len();
        }
        let tunes = saved.as_ref().map(|s| s.tunes.clone()).unwrap_or_default();
        let def = tuning::apply(&cars[car_idx].1, stem(&cars[car_idx].0).and_then(|k| tunes.get(&k)).map(|v| v.as_slice()).unwrap_or(&[]));
        let mut stage_idx = saved.as_ref().and_then(|s| s.stage.as_deref()).and_then(|id| stages::STAGES.iter().position(|st| st.id == id)).unwrap_or(0);
        if let Some(i) = demo.as_ref().and_then(|d| d.stage) {
            stage_idx = i % stages::STAGES.len();
        }
        let sd = &stages::STAGES[stage_idx];
        let world = sd.world();
        let (spawn_pos, spawn_rot) = world.spawn();
        let mut vehicle = sim::Vehicle::new(&def, spawn_pos);
        vehicle.place(spawn_pos, spawn_rot);
        let save = if demo.is_some() { None } else { save_file(stage_idx, &def) };
        let stage = Stage::new(&world, save);
        let audio = if demo.is_some() { None } else { audio::AudioEngine::new(&def) };
        let previews = stages::STAGES
            .iter()
            .map(|st| {
                let (pts, len) = st.outline(160);
                let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
                for p in &pts {
                    lo = lo.min(*p);
                    hi = hi.max(*p);
                }
                let span = (hi - lo).max_element().max(1.0);
                let off = (Vec2::splat(span) - (hi - lo)) * 0.5;
                let n = pts.len() as f32;
                let outline = pts.iter().enumerate().map(|(i, p)| {
                    let q = (*p - lo + off) / span;
                    // the menu draws north up: flip so it matches the minimap's sense of left and right
                    let f = i as f32 / n;
                    ([q.x, 1.0 - q.y], world::asphalt_in(st.asphalt, f), world::asphalt_in(st.mud, f))
                }).collect();
                (outline, len)
            })
            .collect();
        let bests = (0..stages::STAGES.len()).map(|i| save_file(i, &def).and_then(|p| stage::saved_time(&p))).collect();
        let showroom = showroom::Showroom::new(&def);
        let mut g = Game {
            showroom,
            tunes,
            tuning: false,
            tune_sel: 0,
            damage: Damage::default(),
            net: net::Session::offline(),
            net_last: Instant::now(),
            net_focus: net_btn::CREATE,
            name_edit: false,
            mods: Default::default(),
            clipboard: None,
            copied_at: -10.0,
            player_name: default_name(),
            code_input: String::new(),
            net_note: String::new(),
            server: None,
            rival_solid: Default::default(),
            rival_last: Default::default(),
            rival_cool: Default::default(),
            def,
            world,
            show_knob: None,
            thumbs_due: None,
            decals: decals::Decals::load(if demo.is_some() { None } else { home().map(|h| h.join("decals")) }),
            decal_drag: None,
            decal_preview: None,
            decal_pick: None,
            garage_view: None,
            garage_drag: None,
            vehicle,
            float: float::Float::default(),
            sea: render::ocean::SeaCpu::new(),
            stage,
            audio,
            window: None,
            renderer: None,
            pads: gilrs::Gilrs::new().ok(),
            wheel: wheel::Wheel::new(saved.as_ref().and_then(|s| s.wheel.clone()).unwrap_or_default()),
            pad: Pad::default(),
            keys: Keys::default(),
            throttle: 0.0,
            brake: 0.0,
            steer: 0.0,
            acc: 0.0,
            last: Instant::now(),
            clock: 0.0,
            camera: 0,
            cam_yaw: heading(spawn_rot),
            cam_y: 0.0,
            cam_init: true,
            view_sway: Vec3::ZERO,
            view_vel: Vec3::ZERO,
            view_turn: 0.0,
            look: Vec2::ZERO,
            dragging: false,
            since_drag: 10.0,
            shake: 0.0,
            walker: None,
            doors: Default::default(),
            pad_cap: None,
            walk_grab: false,
            tod: 0,
            rain_on: false,
            rain: 0.0,
            wet: 0.0,
            lights: None,
            flash: 0.0,
            next_bolt: 6.0,
            next_rumble: 12.0,
            thunder: Vec::new(),
            rng: 0x9E37_79B9,
            last_wheels: None,
            muted: false,
            media: media::Media::start(),
            music_on: saved.as_ref().and_then(|s| s.music).unwrap_or(true),
            rumble_taste: 0.0,
            rumble: rumble::Rumble::new(saved.as_ref().and_then(|s| s.rumble).unwrap_or(2)),
            music_last: None,
            music_toast: 0.0,
            music_show: 0.0,
            music_clock: Instant::now(),
            paused: false,
            menu_sel: 0,
            debug: false,
            demo,
            quit: false,
            screen: Screen::Title,
            mode: if sd.open { GameMode::FreeRoam } else { GameMode::TimeAttack },
            hud_mode: HudMode::Minimal,
            preset: Preset::default_for_build(),
            perf_logged: Instant::now(),
            preset_saved: false,
            home_sel: 0,
            stage_idx,
            stage_sel: stage_idx,
            stage_detail: None,
            stage_maps: vec![None; stages::STAGES.len()],
            map_jobs: std::sync::mpsc::channel(),
            map_pending: vec![false; stages::STAGES.len()],
            previews,
            bests,
            cars,
            car_idx,
            paint: 0,
            garage_row: 0,
            mouse: None,
            hovered: None,
            cursor_visible: true,
            cursor_pointer: false,
            map: map::MapView::default(),
            map_data: None,
            trail: Vec::new(),
            money: 0,
            owned: Default::default(),
            last_owned: car_idx,
            roam_m: 0.0,
            career: career::Career::default(),
            splash: None,
            deliveries: None,
            in_hands: false,
            console: None,
            console_log: Vec::new(),
            nuke: None,
            nuke_taps: Vec::new(),
            nuke_puffs: Vec::new(),
            void: None,
            void_debris: Vec::new(),
        };
        g.tod = sd.tod;
        g.rain_on = sd.rain;
        if sd.rain {
            g.rain = 1.0;
            g.wet = 1.0;
        }
        g.owned = owned;
        if let Some(st) = saved.as_ref() {
            g.career = career::Career::from_saved(&st.medals, st.km, st.runs);
        }
        g.money = saved.as_ref().and_then(|s| s.money).unwrap_or(0);
        if let Some(st) = saved {
            if let Some(n) = st.name.as_deref().map(clean_name).filter(|n| !n.is_empty()) {
                g.player_name = n;
            }
            g.server = st.server.clone();
            if let Some(p) = st.paint {
                g.paint = p % PAINTS.len();
            }
            if let Some(p) = st.graphics.as_deref().and_then(Preset::from_name) {
                g.preset = p;
                g.preset_saved = true;
            }
            if let Some(m) = st.hud.as_deref().and_then(|v| [HudMode::Full, HudMode::Minimal, HudMode::Off].into_iter().find(|m| m.name() == v)) {
                g.hud_mode = m;
            }
            if let Some(c) = st.camera {
                g.camera = c % CAMERAS.len();
            }
        }
        if let Some(d) = g.demo.clone() {
            g.screen = d.screen.unwrap_or(Screen::Playing);
            if d.updates {
                g.menu_sel = SETTINGS_ITEMS.iter().position(|x| *x == Item::Updates).unwrap_or(0);
            }
            if let Some(k) = d.detail {
                g.stage_sel = k % stages::STAGES.len();
                g.stage_detail = Some(0);
                g.request_stage_map(g.stage_sel);
            }
            if let Some(k) = d.tune {
                g.tuning = true;
                g.tune_sel = k % tuning::KNOBS.len();
                if let Some(v) = d.setting {
                    g.set_tune(g.tune_sel, v);
                    g.showroom.set_car(&g.def);
                }
            }
            if d.free {
                g.mode = GameMode::FreeRoam;
            }
            if let Some(q) = d.quality {
                g.preset = q;
            }
            if let Some(h) = d.hud {
                g.hud_mode = h;
            }
            if let Some(p) = d.paint {
                g.paint = p % PAINTS.len();
            }
            g.mouse = d.mouse;
            g.money = d.money;
            if let Some(c) = &d.console {
                let reply = g.run_command(c);
                g.console_log = vec![format!("> {c}"), reply];
                g.console = Some(String::new());
            }
            g.server = d.server.clone();
            g.camera = d.camera;
            if d.stage.is_none() {
                g.tod = d.tod;
                g.rain_on = d.rain;
            }
            if d.rain {
                g.rain = 1.0;
                g.wet = 1.0;
            }
        }
        g
    }

    fn rnd(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    fn sfx(&mut self, s: Sfx) {
        if let Some(a) = self.audio.as_mut() {
            a.sfx(s);
        }
    }

    fn place(&mut self, pos: Vec3, rot: Quat) {
        self.vehicle.place(pos, rot);
        // we may land on someone: ghost through everyone until clear
        self.rival_solid.clear();
        self.cam_yaw = heading(rot);
        self.cam_init = true;
        self.last_wheels = None;
        self.sfx(Sfx::Reset);
    }

    fn banner(&mut self, text: &str, secs: f32, col: [f32; 4]) {
        if let Some(r) = self.renderer.as_mut() {
            let s = r.stage_hud();
            s.banner = text.to_string();
            s.banner_t = secs;
            s.banner_col = col;
        }
    }

    fn set_paused(&mut self, on: bool) {
        self.paused = on;
        self.menu_sel = 0;
        self.keys = Keys::default();
        self.dragging = false;
        self.release_cursor();
        self.walk_grab = false;
        if let Some(a) = self.audio.as_mut() {
            a.set_paused(on);
        }
    }

    /// G: step out of the car or back into it (the driver door swings first), or, on foot behind
    /// the van, open and close the liftgate.
    fn toggle_walk(&mut self) {
        if self.doors.swinging() {
            return;
        }
        let s = self.vehicle.state();
        if self.walker.is_some() {
            match self.focus().map(|p| p.action) {
                Some(prompts::Action::Trunk) => {
                    let open = !self.doors.gate_wanted();
                    self.set_trunk(open);
                    // turn to the lid
                    if let Some(w) = self.walker.as_mut() {
                        w.yaw = heading(s.rot);
                    }
                }
                Some(prompts::Action::Door) => {
                    self.doors.swing(true);
                }
                None => self.banner("WALK UP TO THE DRIVER DOOR OR THE TRUNK", 1.4, [1.0, 0.45, 0.3, 1.0]),
            }
            return;
        }
        if self.def.body.style == car_def::BodyStyle::Boat || self.void.is_some() || self.nuke.is_some() {
            return;
        }
        if s.vel.length() > walker::EXIT_SPEED {
            self.banner("STOP THE CAR FIRST", 1.4, [1.0, 0.45, 0.3, 1.0]);
            return;
        }
        self.doors.swing(false);
    }

    /// The things near the van that can be used on foot.
    fn spots(&self) -> Vec<prompts::Spot> {
        let s = self.vehicle.state();
        let [w, _, l] = self.def.body.size;
        let seat = render::driver_eye(&self.def);
        let at = |v: Vec3| s.pos + s.rot * v;
        let mut spots = vec![prompts::Spot {
            action: prompts::Action::Door,
            anchor: at(Vec3::new(-(w * 0.5 + 0.1), seat.y - 0.15, seat.z + 0.1)),
            reach: 2.0,
            label: "Get in",
        }];
        if self.walker.as_ref().is_some_and(|p| self.at_trunk(p.pos)) {
            spots.push(prompts::Spot {
                action: prompts::Action::Trunk,
                anchor: at(Vec3::new(0.0, seat.y - 0.35, l * 0.5 + 0.15)),
                reach: doors::GATE_REACH + 1.0,
                label: if self.doors.gate_wanted() { "Close trunk" } else { "Open trunk" },
            });
        }
        spots
    }

    /// The nearest of them in reach of the walker: what the prompt shows and G does.
    fn focus(&self) -> Option<prompts::Spot> {
        let from = self.walker.as_ref()?.pos;
        let spots = self.spots();
        let found = prompts::nearest(from, &spots)?.action;
        spots.into_iter().find(|p| p.action == found)
    }

    /// Open or close the van's liftgate.
    fn set_trunk(&mut self, open: bool) {
        self.doors.set_gate(open);
    }

    /// Whether someone standing at `p` can reach the liftgate.
    fn at_trunk(&self, p: Vec3) -> bool {
        let s = self.vehicle.state();
        let half = Vec2::new(self.def.body.size[0], self.def.body.size[2]) * 0.5;
        doors::behind(s.pos, s.rot, half, p)
    }

    /// The door is open: out of the seat, or back into it.
    fn change_seat(&mut self) {
        if self.walker.take().is_some() {
            self.set_trunk(false);
            self.cam_init = true;
            self.keys = Keys::default();
            self.banner("BACK IN THE CAR", 1.2, [0.9, 0.8, 0.5, 1.0]);
            return;
        }
        let s = self.vehicle.state();
        let half = self.def.body.size[0] * 0.5;
        let seat = render::driver_eye(&self.def);
        let spot = walker::door_spot(s.pos, s.rot, half, seat.z);
        let y = self.world.ground_y(spot.x, spot.z);
        let face = heading(s.rot);
        self.walker = Some(walker::Walker::new(Vec3::new(spot.x, y, spot.z), face - 0.55));
        if let Some(w) = self.walker.as_mut() {
            w.cam_yaw = face;
        }
        self.keys = Keys::default();
        self.banner("ON FOOT", 2.6, [0.9, 0.8, 0.5, 1.0]);
    }

    /// Capture the mouse while walking, let it go in menus.
    fn sync_walk_cursor(&mut self) {
        let want = self.walker.is_some() && !self.paused && !self.map.open && self.screen == Screen::Playing && self.console.is_none() && self.demo.is_none();
        if want != self.walk_grab {
            self.walk_grab = want;
            if let Some(w) = &self.window {
                if want {
                    if w.set_cursor_grab(CursorGrabMode::Confined).is_ok() {
                        w.set_cursor_visible(false);
                    }
                } else {
                    let _ = w.set_cursor_grab(CursorGrabMode::None);
                    w.set_cursor_visible(true);
                }
            }
        }
    }

    fn release_cursor(&self) {
        if let Some(w) = &self.window {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
        }
    }

    fn save_settings(&self) {
        if self.demo.is_some() {
            return;
        }
        let car = std::path::Path::new(&self.cars[self.car_idx].0).file_stem().map(|s| s.to_string_lossy().into_owned());
        let st = Settings { graphics: Some(self.preset.name().into()), hud: Some(self.hud_mode.name().into()), camera: Some(self.camera), car, paint: Some(self.paint), stage: Some(stages::STAGES[self.stage_idx].id.into()), tunes: self.tunes.clone(), name: Some(self.player_name.clone()), server: self.server.clone(), wheel: Some(self.wheel.cfg.clone()), music: Some(self.music_on), rumble: Some(self.rumble.level), money: Some(self.money), owned: self.owned.iter().cloned().collect(), medals: self.career.to_saved(), km: Some(self.career.km), runs: Some(self.career.runs) };
        if let (Some(p), Ok(t)) = (settings_path(), toml::to_string(&st)) {
            let _ = std::fs::write(p, t);
        }
    }

    fn items(&self) -> &'static [Item] {
        if self.screen == Screen::Settings { &SETTINGS_ITEMS } else { &PAUSE_ITEMS }
    }

    fn item_text(&self, i: Item) -> (&'static str, String, bool, &'static str) {
        let on = |b: bool| if b { "On" } else { "Off" }.to_string();
        match i {
            Item::Resume => ("Resume", String::new(), false, "Back to the stage."),
            Item::Restart => ("Restart stage", String::new(), false, "Back to the start line\nand run the countdown again."),
            Item::Mode => ("Mode", if self.mode == GameMode::TimeAttack { "Time Attack" } else { "Free Roam" }.into(), true, "Time Attack: timed laps, pace notes\nand your best-lap ghost.\nFree Roam: no timer, just drive.\nChanging it restarts the stage."),
            Item::Graphics => ("Graphics", self.preset.name().into(), true, match self.preset {
                Preset::Potato => "For very old PCs: no shadows, short\nview distance and a low render\nresolution that adjusts itself.\nLooks rough, runs anywhere.",
                Preset::Performance => "Low detail and a lower render\nresolution that adjusts itself to\nkeep the frame rate smooth.\nBest for laptops.",
                Preset::Balanced => "Good looks with resolution that\ndrops automatically when the frame\nrate falls below about 40.",
                Preset::Quality => "Sharper shadows, anti-aliasing and\nlight shafts. Resolution still\nadjusts if the frame rate drops.",
                Preset::Ultra => "Supersampled at 150%, 4K soft\nshadows, twice the grass and a\nmuch longer view of the forest.\nNeeds a strong GPU.",
            }),
            Item::Hud => ("HUD", self.hud_mode.name().into(), true, "Minimal: speed, revs, map and timer.\nFull: adds tyres, G-force and pedals.\nOff: a clean screen for photos.\nF2 cycles it while driving."),
            Item::Camera => ("Camera", ["Chase", "Far chase", "Bonnet", "Cockpit"][self.camera].into(), true, "Where you watch from. C while driving."),
            Item::TimeOfDay => ("Time of day", ["Morning", "Midday", "Sunset", "Night"][self.tod].into(), true, "T while driving."),
            Item::Weather => ("Weather", if self.rain_on { "Rain" } else { "Clear" }.into(), true, "Rain makes the gravel slippery\nand the tarmac shiny. P while driving."),
            Item::Sound => ("Sound", on(!self.muted), true, "N while driving."),
            Item::Music => ("Now playing", on(self.music_on), true, "Shows what Spotify (or another\nmusic app) is playing, with play,\npause and skip in the menus.\nNo sign-in: just have the app open."),
            Item::Rumble => ("Rumble", self.rumble.name().into(), true, "Controller vibration: gravel, mud,\nbumps, landings, crashes and\nscraping. PS4 / PS5 pads on USB,\nXbox pads, and Steam / DS4Windows."),
            Item::Fullscreen => ("Full screen", on(self.window.as_ref().is_some_and(|w| w.fullscreen().is_some())), true, "F11 at any time."),
            Item::Controls => ("Controls", String::new(), false, "Show every key. F1 while driving."),
            Item::Updates => ("Updates", match update::status() {
                update::Status::Checking => "Checking...".into(),
                update::Status::UpToDate => "Up to date".into(),
                update::Status::Available(n) => format!("Build {n} is out"),
                update::Status::Downloading(_) => "Downloading...".into(),
                update::Status::Ready(_) => "Ready to install".into(),
                update::Status::Failed(_) => "Check failed".into(),
                update::Status::Local => "Local build".into(),
                update::Status::Idle => update::BUILD.map(|b| format!("Build {b}")).unwrap_or_else(|| "Local build".into()),
            }, false, ""),
            Item::MainMenu => ("Main menu", String::new(), false, "Leave the stage and go back\nto the main menu."),
            Item::Quit => ("Quit", String::new(), false, "Close the game."),
            Item::Back => ("Back", String::new(), false, "Back to the main menu."),
        }
    }

    /// Left / right on a menu row.
    fn adjust(&mut self, i: Item, dir: i32) {
        self.sfx(Sfx::UiTick);
        match i {
            Item::Mode => {
                self.mode = if self.mode == GameMode::TimeAttack { GameMode::FreeRoam } else { GameMode::TimeAttack };
                self.start_stage();
                self.set_paused(true);
                self.menu_sel = PAUSE_ITEMS.iter().position(|x| *x == Item::Mode).unwrap_or(0);
            }
            Item::Graphics => {
                let n = quality::PRESETS.len() as i32;
                let k = quality::PRESETS.iter().position(|p| *p == self.preset).unwrap_or(0) as i32;
                self.preset = quality::PRESETS[(k + dir).rem_euclid(n) as usize];
                if let Some(r) = self.renderer.as_mut() {
                    r.set_preset(self.preset);
                }
                self.save_settings();
            }
            Item::Hud => {
                self.hud_mode = if dir > 0 { self.hud_mode.next() } else { self.hud_mode.prev() };
                self.save_settings();
            }
            Item::Camera => {
                self.camera = (self.camera as i32 + dir).rem_euclid(CAMERAS.len() as i32) as usize;
                self.cam_init = true;
                self.save_settings();
            }
            Item::TimeOfDay => {
                self.tod = (self.tod as i32 + dir).rem_euclid(4) as usize;
                if let Some(r) = self.renderer.as_mut() {
                    r.set_tod(self.tod);
                }
            }
            Item::Weather => self.rain_on = !self.rain_on,
            Item::Sound => {
                self.muted = !self.muted;
                let v = if self.muted { 0.0 } else { 1.0 };
                if let Some(a) = self.audio.as_mut() {
                    a.set_master(v);
                }
            }
            Item::Music => {
                self.music_on = !self.music_on;
                self.save_settings();
            }
            Item::Rumble => {
                self.rumble.level = (self.rumble.level as i32 + dir).rem_euclid(rumble::LEVELS.len() as i32) as u8;
                self.save_settings();
                // a short taste of the new strength
                if self.screen == Screen::Settings || self.paused {
                    self.rumble_taste = 0.25;
                }
            }
            Item::Fullscreen => self.toggle_fullscreen(),
            _ => {}
        }
    }

    /// Enter on a menu row.
    fn activate(&mut self, i: Item) {
        match i {
            Item::Resume => self.set_paused(false),
            Item::Restart => {
                self.set_paused(false);
                self.start_stage();
            }
            Item::Controls => {
                if self.screen == Screen::Playing {
                    self.set_paused(false);
                }
                if let Some(r) = self.renderer.as_mut() {
                    r.set_controls_visible(true);
                }
            }
            Item::MainMenu => {
                self.set_paused(false);
                self.screen = Screen::Home;
            }
            Item::Back => {
                self.screen = Screen::Home;
                self.menu_sel = 0;
            }
            Item::Quit => self.quit = true,
            Item::Updates => return self.update_action(),
            other => self.adjust(other, 1),
        }
        self.sfx(Sfx::UiTick);
    }

    /// U, or the button in Settings > Updates: the next step of updating.
    fn update_action(&mut self) {
        match update::status() {
            update::Status::Available(_) => update::download(),
            update::Status::Ready(_) => {
                if update::restart_into_update() {
                    self.quit = true;
                }
            }
            update::Status::Idle | update::Status::UpToDate | update::Status::Failed(_) | update::Status::Local => update::check_now(),
            update::Status::Checking | update::Status::Downloading(_) => {}
        }
        self.sfx(Sfx::UiTick);
    }

    /// Settings > Updates: what you have, the last check and the newest build's notes.
    fn update_panel(&self) -> UpdatePanel {
        let latest = update::latest();
        let version = update::BUILD.map(|b| format!("BUILD {b}")).unwrap_or_else(|| "LOCAL BUILD".into());
        let (status, tone, action, busy) = match update::status() {
            update::Status::Idle if update::BUILD.is_none() => ("Built on this PC".to_string(), 0, "Check now", false),
            update::Status::Idle => ("Not checked yet".into(), 0, "Check now", false),
            update::Status::Checking => ("Checking for updates...".into(), 0, "", true),
            update::Status::UpToDate => ("Up to date".into(), 1, "Check again", false),
            update::Status::Available(n) => (format!("Build {n} is out"), 2, "Download update", false),
            update::Status::Downloading(n) => (format!("Downloading build {n}..."), 2, "", true),
            update::Status::Ready(n) => (format!("Build {n} is downloaded"), 2, "Restart and install", false),
            update::Status::Failed(e) => (format!("Check failed: {e}"), 3, "Try again", false),
            update::Status::Local => ("Local build: no updates".into(), 0, "Check again", false),
        };
        let when = match (update::status(), latest.checked) {
            (update::Status::Local, _) => "Updates are for downloaded builds.".into(),
            (_, Some(at)) => match at.elapsed().as_secs() {
                s if s < 60 => "Checked just now".into(),
                s if s < 3600 => format!("Checked {} min ago", s / 60),
                s => format!("Checked {} h ago", s / 3600),
            },
            _ => String::new(),
        };
        let (notes_title, notes) = match latest.build {
            Some(n) if !latest.notes.is_empty() => (if n > update::current() { format!("NEW IN BUILD {n}") } else { format!("WHAT'S NEW IN BUILD {n}") }, latest.notes),
            Some(n) if n > update::current() => (format!("NEW IN BUILD {n}"), vec!["No notes for this build.".into()]),
            _ => (String::new(), Vec::new()),
        };
        UpdatePanel { version, status, tone, when, notes_title, notes, action: action.into(), busy }
    }

    fn toggle_fullscreen(&self) {
        if let Some(w) = &self.window {
            w.set_fullscreen(if w.fullscreen().is_some() { None } else { Some(Fullscreen::Borderless(None)) });
        }
    }

    /// Put the car on the line and start the chosen mode.
    /// Put the car back on the road where it left it, for a time penalty.
    /// A ring on the water where the car is going through (at most one every 80 ms).
    fn renderer_wake(&mut self, x: f32, z: f32, strength: f32, dt: f32) {
        if let Some(r) = self.renderer.as_mut() {
            r.add_wake(x, z, strength, dt);
        }
    }

    /// The pose at stage waypoint `i`; a boat starts on the water instead.
    fn pose_for(&self, i: usize) -> (Vec3, Quat) {
        let (p, r) = self.world.pose_at(i);
        if self.def.body.style == crate::car_def::BodyStyle::Boat {
            if let Some(b) = self.world.boat_pose(p, r) {
                return b;
            }
        }
        (p, r)
    }

    fn recover(&mut self) {
        self.float.reset();
        if self.void.as_ref().is_some_and(|v| v.phase == VoidPhase::Drive) {
            self.void_respawn();
            return;
        }
        // roaming the open world: back onto whichever road is nearest, not the highway's lap
        let (p, r) = if self.world.open() && self.mode == GameMode::FreeRoam {
            let st = self.vehicle.state();
            self.world.nearest_road_pose(st.pos, st.rot * -Vec3::Z)
        } else {
            self.pose_for(self.stage.idx)
        };
        self.place(p, r);
        self.damage.stuck = 0.0;
        if self.mode == GameMode::TimeAttack && self.stage.running() {
            self.stage.penalty(RECOVER_PENALTY);
            self.banner(&format!("RECOVERED  +{RECOVER_PENALTY:.0}s"), 2.0, [1.0, 0.55, 0.2, 1.0]);
        }
    }

    fn start_stage(&mut self) {
        self.trail.clear();
        let (p, r) = self.world.spawn();
        self.damage = Damage::default();
        self.place(p, r);
        self.stage.restart();
        self.screen = Screen::Playing;
        if self.mode == GameMode::TimeAttack {
            if let Some(a) = self.audio.as_mut() {
                a.say(&["ready"]);
            }
        }
    }

    /// The music card: in the main menu and the pause menu it stays up with its buttons; while
    /// driving it pops up for a few seconds when the song changes.
    fn music_hud(&mut self) -> Option<render::hud::MusicHud> {
        // its own clock: the game's stops while paused, and the card should still fade in
        let now = Instant::now();
        let dt = if self.demo.is_some() { 1.0 / 60.0 } else { (now - self.music_clock).as_secs_f32().min(0.1) };
        self.music_clock = now;
        let track = if self.demo.as_ref().is_some_and(|d| d.music) {
            Some(media::Track { title: "Gravel Nights (Extended Mix)".into(), artist: "The Hairpins".into(), playing: true, spotify: true, pos: 83.0, len: 214.0 })
        } else {
            self.media.now()
        };
        let Some(t) = track.filter(|_| self.music_on) else {
            self.music_show = 0.0;
            return None;
        };
        let key = (t.title.clone(), t.artist.clone());
        if self.music_last.as_ref() != Some(&key) {
            self.music_last = Some(key);
            self.music_toast = 6.0;
        }
        self.music_toast = (self.music_toast - dt).max(0.0);
        let full = matches!(self.screen, Screen::Home) || (self.screen == Screen::Playing && self.paused && !self.map.open);
        let driving = self.screen == Screen::Playing && !self.paused && !self.map.open && self.hud_mode != HudMode::Off;
        let want = if full || (driving && self.music_toast > 0.0) { 1.0 } else { 0.0 };
        self.music_show += (want - self.music_show) * (1.0 - (-dt * 8.0).exp());
        Some(render::hud::MusicHud { title: t.title, artist: t.artist, playing: t.playing, spotify: t.spotify, pos: t.pos, len: t.len, show: self.music_show, full })
    }

    fn in_menus(&self) -> bool {
        self.screen != Screen::Playing || self.paused || self.controls_open() || self.map.open
    }

    fn window_size(&self) -> (f32, f32) {
        self.window.as_ref().map_or((1600.0, 900.0), |w| {
            let s = w.inner_size();
            (s.width.max(1) as f32, s.height.max(1) as f32)
        })
    }

    fn map_data(&mut self) -> Arc<map::MapData> {
        if self.map_data.is_none() {
            let name = stages::STAGES[self.stage_idx].name;
            self.map_data = Some(Arc::new(map::MapData::build(&self.world, &self.stage.notes.iter().map(|n| (n.at, n.side, n.sev)).collect::<Vec<_>>(), name)));
        }
        self.map_data.clone().unwrap()
    }

    /// Open or close the stage map. Driving stops while it is open.
    fn toggle_map(&mut self) {
        if self.map.open {
            self.map.close();
            self.sfx(Sfx::UiTick);
            if let Some(a) = self.audio.as_mut() {
                a.set_paused(false);
            }
            return;
        }
        if self.screen != Screen::Playing || self.paused {
            return;
        }
        let _ = self.map_data();
        let p = self.vehicle.state().pos;
        let (w, h) = self.window_size();
        self.map.open_at(Vec2::new(p.x, p.z), w, h);
        self.keys = Keys::default();
        self.dragging = false;
        self.release_cursor();
        self.sfx(Sfx::UiTick);
        if let Some(a) = self.audio.as_mut() {
            a.set_paused(true);
        }
    }

    /// Free roam deliveries: advance the current job and point the map at it. Returns the HUD line.
    fn delivery_step(&mut self, pos: Vec3, dt: f32) -> String {
        let d = self.map_data();
        if self.deliveries.is_none() {
            // one stop per town: the front door nearest its middle, and the street outside
            let mut stops: Vec<(delivery::Spot, Option<[f32; 2]>)> = Vec::new();
            for t in self.world.towns.iter().filter(|t| t.radius > 0.0) {
                let homes = self.world.buildings.iter().filter(|b| matches!(b.kind, 0 | 1 | 4)).map(front_door).filter(|(door, _)| door.distance(t.pos) < t.radius);
                if let Some((door, street)) = homes.min_by(|a, b| a.0.distance(t.pos).total_cmp(&b.0.distance(t.pos))) {
                    stops.push((delivery::Spot { name: t.name.into(), at: street.into() }, Some(door.into())));
                }
            }
            if stops.is_empty() {
                let (p, r) = self.world.spawn();
                let (ahead, right) = (r * -Vec3::Z, r * Vec3::X);
                let at = |a: f32, b: f32| -> [f32; 2] {
                    let q = p + ahead * a + right * b;
                    [q.x, q.z]
                };
                for (name, a, b) in [("THE DEPOT", 40.0, 0.0), ("THE BLUE MARK", 160.0, 40.0), ("THE FAR CORNER", 60.0, 130.0), ("THE YARD", -80.0, 50.0)] {
                    // the drop-off is a few steps from where the van parks
                    stops.push((delivery::Spot { name: name.into(), at: at(a, b) }, Some(at(a, b + 9.0))));
                }
            }
            // start with the pickup closest to the car
            let here = Vec2::new(pos.x, pos.z);
            let from_here = |s: &delivery::Spot| here.distance(Vec2::from(s.at));
            if let Some(i) = (0..stops.len()).min_by(|&a, &b| from_here(&stops[a].0).total_cmp(&from_here(&stops[b].0))) {
                stops.rotate_left(i);
            }
            let spots: Vec<_> = stops.iter().map(|s| s.0.clone()).collect();
            let mut route = delivery::Route::placeholder(&spots);
            for (j, stop) in route.jobs.iter_mut().zip(stops.iter().skip(1)) {
                j.door = stop.1;
            }
            for j in &mut route.jobs {
                // time for the trip, at an easy average speed
                j.limit = (Vec2::from(j.from.at).distance(Vec2::from(j.to.at)) * 1.8 / 14.0 + 30.0).max(60.0) + 30.0;
            }
            self.deliveries = Some(route);
        }
        // on foot with a parcel to drop: go round the back, and it comes out once the liftgate is up
        let on_foot = self.walker.is_some();
        let loaded = self.deliveries.as_ref().is_some_and(|r| matches!(r.phase, delivery::Phase::Carrying { .. }));
        if !on_foot || !loaded {
            self.in_hands = false;
        } else if !self.in_hands && self.walker.as_ref().is_some_and(|w| self.at_trunk(w.pos)) {
            self.set_trunk(true);
            if self.doors.gate_open() >= 0.99 {
                self.in_hands = true;
                self.set_trunk(false);
                self.sfx(Sfx::UiTick);
            }
        }
        let in_hands = self.in_hands;
        let Some(route) = self.deliveries.as_mut() else { return String::new() };
        // collecting takes the van; handing over takes the parcel in his arms
        let event = route.update([pos.x, pos.z], if loaded { in_hands } else { on_foot }, dt);
        match event {
            Some(delivery::Event::PickedUp) => {
                self.banner("PARCEL ON BOARD", 2.0, [0.25, 0.70, 1.0, 1.0]);
                self.sfx(Sfx::Checkpoint);
            }
            Some(delivery::Event::Delivered { pay, late, beat }) => {
                if self.demo.is_none() {
                    self.earn(pay);
                }
                let head = if late { "LATE DELIVERY" } else { "DELIVERED" };
                self.banner(&format!("{head}  +{}  -  {beat}", render::hud::fmt_money(pay)), 4.0, [0.25, 0.95, 0.45, 1.0]);
                self.sfx(Sfx::Finish);
            }
            Some(delivery::Event::Failed) => {
                self.banner("TOO LATE - GO BACK FOR THE PARCEL", 3.0, [1.0, 0.3, 0.25, 1.0]);
            }
            Some(delivery::Event::AllDone) | None => {}
        }
        let Some(route) = self.deliveries.as_ref() else { return String::new() };
        let (Some(job), Some(target)) = (route.current(), route.target()) else {
            return "ALL DELIVERIES DONE".into();
        };
        match route.phase {
            delivery::Phase::Idle if on_foot => "GET BACK IN THE VAN".to_string(),
            delivery::Phase::Idle => format!("{}: PICK UP AT {}", job.title.to_uppercase(), target.name),
            delivery::Phase::Carrying { left } => {
                let clock = if left >= 0.0 { format!("{}:{:02}", left as u32 / 60, left as u32 % 60) } else { "LATE".into() };
                let arrived = Vec2::new(pos.x, pos.z).distance(Vec2::from(job.door.unwrap_or(target.at))) < 45.0;
                let what = match (job.door.is_some(), on_foot, arrived) {
                    (true, true, _) if in_hands => "CARRY THE PARCEL TO THE DOOR".to_string(),
                    (true, true, _) => "TAKE THE PARCEL FROM THE BACK OF THE VAN".to_string(),
                    (true, false, true) => "PARK, THEN PRESS G TO GET OUT".to_string(),
                    _ => format!("DELIVER TO {}", target.name),
                };
                format!("{what}   {clock}")
            }
        }
    }

    /// Free roam: jump straight to the waypoint.
    fn fast_travel(&mut self) {
        let Some(wp) = self.map.waypoint else { return };
        if self.mode != GameMode::FreeRoam {
            self.banner("FAST TRAVEL IS FOR FREE ROAM", 1.6, [1.0, 0.55, 0.2, 1.0]);
            return;
        }
        let (p, r) = self.pose_for(wp);
        self.place(p, r);
        self.stage.warp(wp);
        self.map.waypoint = None;
        self.trail.clear();
        if self.map.open {
            self.toggle_map();
        }
        self.note("FAST TRAVEL");
    }

    /// Something pressed on the map's own buttons.
    fn map_button(&mut self, id: u8) {
        let (w, h) = self.window_size();
        match id {
            map::BTN_ZOOM_IN => self.map.zoom_by(1.6, None, w, h),
            map::BTN_ZOOM_OUT => self.map.zoom_by(1.0 / 1.6, None, w, h),
            map::BTN_FIT => {
                let d = self.map_data();
                self.map.fit(&d, w, h);
            }
            map::BTN_CENTRE => self.map.centre_on_car(),
            map::BTN_TRAVEL => self.fast_travel(),
            map::BTN_CLEAR => self.map.waypoint = None,
            _ => self.toggle_map(),
        }
        self.sfx(Sfx::UiTick);
    }

    /// Keys while the map is open. Returns true when the key was the map's.
    fn map_key(&mut self, code: KeyCode, down: bool, repeat: bool) -> bool {
        let held = match code {
            KeyCode::KeyA | KeyCode::ArrowLeft => Some(0),
            KeyCode::KeyD | KeyCode::ArrowRight => Some(1),
            KeyCode::KeyW | KeyCode::ArrowUp => Some(2),
            KeyCode::KeyS | KeyCode::ArrowDown => Some(3),
            KeyCode::KeyE | KeyCode::Equal | KeyCode::NumpadAdd | KeyCode::PageUp => Some(4),
            KeyCode::KeyQ | KeyCode::Minus | KeyCode::NumpadSubtract | KeyCode::PageDown => Some(5),
            _ => None,
        };
        if let Some(k) = held {
            self.map.keys[k] = down;
            return true;
        }
        if !down || repeat {
            return !matches!(code, KeyCode::F11);
        }
        match code {
            KeyCode::KeyM | KeyCode::Escape | KeyCode::Tab => self.toggle_map(),
            KeyCode::KeyC | KeyCode::Space => self.map_button(map::BTN_CENTRE),
            KeyCode::KeyF | KeyCode::Home => self.map_button(map::BTN_FIT),
            KeyCode::Enter | KeyCode::NumpadEnter => self.fast_travel(),
            KeyCode::Backspace | KeyCode::Delete | KeyCode::KeyX => self.map.waypoint = None,
            KeyCode::KeyN => self.command(Cmd::Mute),
            KeyCode::F11 => return false,
            _ => {}
        }
        true
    }

    /// The topmost thing under the mouse, from what the HUD drew last frame.
    fn hit_at(&self, p: Vec2) -> Option<Hit> {
        let r = self.renderer.as_ref()?;
        r.hud().hits.iter().rev().find(|(b, _)| p.x >= b[0] && p.y >= b[1] && p.x < b[0] + b[2] && p.y < b[1] + b[3]).map(|(_, h)| *h)
    }

    /// Hovering moves the selection, like pointing with a gamepad.
    fn mouse_hover(&mut self) {
        let hit = match self.mouse {
            Some(p) if self.in_menus() => self.hit_at(p),
            _ => None,
        };
        if hit != self.hovered {
            self.hovered = hit;
            let moved = match hit {
                Some(Hit::Tile(i)) if self.screen == Screen::Home => std::mem::replace(&mut self.home_sel, i as usize) != i as usize,
                Some(Hit::Card(i)) if self.screen == Screen::Stages => std::mem::replace(&mut self.stage_sel, i as usize) != i as usize,
                Some(Hit::Net(b)) if self.net_buttons().contains(&b) => std::mem::replace(&mut self.net_focus, b) != b,
                Some(Hit::Row(i) | Hit::Arrow(i, _)) if (i as usize) < self.items().len() => std::mem::replace(&mut self.menu_sel, i as usize) != i as usize,
                Some(Hit::Tune(i) | Hit::TuneArrow(i, _)) => std::mem::replace(&mut self.tune_sel, i as usize) != i as usize,
                Some(Hit::Tab(_) | Hit::Car(_) | Hit::Paint(_) | Hit::TuneOpen) => true,
                _ => false,
            };
            if moved {
                self.sfx(Sfx::UiTick);
            }
        }
        if let Some(r) = self.renderer.as_mut() {
            r.hud_mut().hover = self.hovered;
        }
    }

    fn mouse_click(&mut self) {
        let Some(hit) = self.mouse.and_then(|p| self.hit_at(p)) else { return };
        match hit {
            Hit::Start | Hit::Confirm => self.command(Cmd::Select),
            Hit::Back => self.command(Cmd::Pause),
            Hit::Update => self.command(Cmd::Update),
            Hit::Tab(i) => self.go_tab(i as usize),
            Hit::Tile(i) => {
                self.home_sel = i as usize;
                self.command(Cmd::Select);
            }
            Hit::Card(i) => {
                self.stage_sel = i as usize;
                self.command(Cmd::Select);
            }
            Hit::Net(b) => {
                self.net_press(b);
                self.sfx(Sfx::UiTick);
            }
            Hit::Pic(k) => {
                self.stage_detail = Some(k as usize);
                self.sfx(Sfx::UiTick);
            }
            Hit::Row(i) => {
                if let Some(&item) = self.items().get(i as usize) {
                    self.menu_sel = i as usize;
                    self.activate(item);
                }
            }
            Hit::Arrow(i, right) => {
                if let Some(&item) = self.items().get(i as usize) {
                    self.menu_sel = i as usize;
                    self.adjust(item, if right { 1 } else { -1 });
                }
            }
            Hit::Car(i) => {
                self.garage_row = 0;
                self.set_car(i as usize);
            }
            Hit::Paint(i) => {
                self.garage_row = 1;
                self.set_paint(i as usize);
            }
            Hit::TuneOpen => {
                self.garage_row = 2;
                if !self.owns(self.car_idx) {
                    self.buy_car();
                } else {
                    self.tuning = true;
                    self.sfx(Sfx::UiTick);
                }
            }
            Hit::Map(id) => self.map_button(id),
            // picked up by `garage_mouse` (a tray picture is dragged, not clicked)
            Hit::Decal(_) => {}
            Hit::DecalImport => self.pick_decal(),
            Hit::Media(k) => {
                self.media.send([media::Cmd::Prev, media::Cmd::Toggle, media::Cmd::Next][k.min(2) as usize]);
                self.sfx(Sfx::UiTick);
            }
            Hit::Tune(i) => self.tune_sel = i as usize,
            Hit::TuneArrow(i, right) => {
                self.tune_sel = i as usize;
                let v = self.tune()[self.tune_sel] + if right { 1 } else { -1 };
                self.set_tune(self.tune_sel, v);
            }
        }
    }

    /// Show the pointer in menus, hide it while driving; a hand over things you can click.
    fn update_cursor(&mut self) {
        let Some(w) = &self.window else { return };
        let visible = self.in_menus() && !self.dragging;
        if visible != self.cursor_visible {
            self.cursor_visible = visible;
            w.set_cursor_visible(visible);
        }
        let pointer = visible && self.hovered.is_some() && self.screen != Screen::Title;
        if pointer != self.cursor_pointer {
            self.cursor_pointer = pointer;
            w.set_cursor(if pointer { winit::window::CursorIcon::Pointer } else { winit::window::CursorIcon::Default });
        }
    }

    /// Which main-menu tab the current screen is, if any.
    fn tab(&self) -> Option<usize> {
        TAB_SCREENS.iter().position(|s| *s == self.screen)
    }

    fn go_tab(&mut self, i: usize) {
        let i = i % TAB_SCREENS.len();
        if self.tab() == Some(i) {
            return;
        }
        self.sfx(Sfx::UiTick);
        self.screen = TAB_SCREENS[i];
        match self.screen {
            Screen::Stages => {
                self.stage_sel = self.stage_idx;
                self.stage_detail = None;
                self.bests = (0..stages::STAGES.len()).map(|k| save_file(k, &self.def).and_then(|p| stage::saved_time(&p))).collect();
            }
            Screen::Settings => self.menu_sel = 0,
            Screen::Garage => self.garage_row = 0,
            _ => {}
        }
    }

    /// Switch to another stage: a new world, renderer and best lap.
    fn load_stage(&mut self, i: usize) {
        if i == self.stage_idx || self.demo.is_some() {
            return;
        }
        let sd = &stages::STAGES[i];
        if let Some(r) = self.renderer.as_mut() {
            r.show_loading(&format!("GENERATING {}", sd.name), 0.02);
        }
        self.stage_idx = i;
        self.world = sd.world();
        // the open world is for roaming; a lap of its highway is still there in Time Attack
        if sd.open {
            self.mode = GameMode::FreeRoam;
        }
        let (p, r) = self.world.spawn();
        self.vehicle.place(p, r);
        self.damage = Damage::default();
        self.cam_init = true;
        self.last_wheels = None;
        self.stage = Stage::new(&self.world, save_file(i, &self.def));
        self.map_data = None;
        self.map = map::MapView::default();
        self.trail.clear();
        self.tod = sd.tod;
        self.rain_on = sd.rain;
        self.rain = sd.rain as u8 as f32;
        self.wet = self.rain;
        // the old renderer goes first: a window can only have one surface
        self.renderer = None;
        self.build_renderer();
        self.save_settings();
    }

    /// Start painting stage `i`'s map in the background, unless it is done or under way.
    fn request_stage_map(&mut self, i: usize) {
        if self.stage_maps[i].is_some() || self.map_pending[i] {
            return;
        }
        if i == self.stage_idx {
            self.stage_maps[i] = Some(self.map_data());
            return;
        }
        self.map_pending[i] = true;
        let tx = self.map_jobs.0.clone();
        std::thread::spawn(move || {
            let sd = &stages::STAGES[i];
            let w = sd.world();
            let _ = tx.send((i, map::MapData::build(&w, &[], sd.name)));
        });
    }

    /// Make the renderer for the window and current stage.
    fn build_renderer(&mut self) {
        let Some(window) = self.window.clone() else { return };
        let painted = self.map_data();
        let mut r = Renderer::new(window, &self.def, &self.world);
        r.hud_mut().mini = Some(painted);
        r.set_controls(&CONTROLS);
        if !self.preset_saved && self.demo.is_none() {
            self.preset = render::suggested_preset();
            self.preset_saved = true;
        }
        r.set_preset(self.preset);
        r.set_controls_visible(false);
        r.set_tod(self.tod);
        r.set_paint(PAINTS[self.paint].1);
        // every road, each broken off from the next by a gap (NaN) so they are not joined up
        let mut track: Vec<[f32; 2]> = self.world.centerline.iter().step_by(2).map(|p| [p.x, p.z]).collect();
        for road in &self.world.roads {
            track.push([f32::NAN; 2]);
            track.extend(road.pts.iter().step_by(2).map(|p| [p.x, p.z]));
            if road.closed {
                track.push([road.pts[0].x, road.pts[0].z]);
            }
        }
        r.hud_mut().track = track;
        self.renderer = Some(r);
        self.upload_decals();
        self.draw_thumbs();
        self.last = Instant::now();
    }

    /// Draw the picture of every car for the garage list, in the paint picked, decals and all.
    fn draw_thumbs(&mut self) {
        let Some(r) = self.renderer.as_mut() else { return };
        let damage = r.damage;
        r.damage = [0.0; 2];
        for (i, (path, base)) in self.cars.iter().enumerate().take(render::pics::THUMB_SLOTS) {
            let key = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let def = tuning::apply(base, &self.tunes.get(&key).cloned().unwrap_or_default());
            let s = showroom::Showroom::new(&def).state();
            r.set_car(&def);
            r.set_paint(PAINTS[self.paint].1);
            r.set_decals(&decal_list(self.decals.on(&key)));
            r.draw_thumb(i, &s, &showroom::thumb_camera(&def, &s));
        }
        r.set_car(&self.def);
        r.set_paint(PAINTS[self.paint].1);
        r.damage = damage;
    }

    /// Hand every library picture to the renderer: as a decal texture and a menu icon.
    fn upload_decals(&mut self) {
        let Some(r) = self.renderer.as_mut() else { return };
        for (i, px) in self.decals.pixels.iter().enumerate() {
            r.set_decal_image(i, px);
            r.set_icon(i, &decals::icon(px, render::pics::ICON));
        }
    }

    /// Open the file picker (on its own thread, so the game keeps running behind it).
    fn pick_decal(&mut self) {
        if self.decal_pick.is_some() {
            return;
        }
        if self.decals.images.len() >= decals::MAX_IMAGES {
            self.banner("DECAL LIBRARY FULL", 2.0, [1.0, 0.3, 0.25, 1.0]);
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new().name("file picker".into()).spawn(move || {
            let f = rfd::FileDialog::new().set_title("Pick a picture for a decal").add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file();
            let _ = tx.send(f);
        });
        self.decal_pick = Some(rx);
        self.sfx(Sfx::UiTick);
    }

    /// Add a picture file to the decal library.
    fn import_decal(&mut self, path: &std::path::Path) {
        match decals::import(path) {
            Ok(px) => match self.decals.add(px) {
                Some(_) => {
                    self.upload_decals();
                    self.banner("DECAL ADDED", 1.6, [0.25, 0.95, 0.45, 1.0]);
                    self.sfx(Sfx::UiTick);
                }
                None => self.banner("DECAL LIBRARY FULL", 2.0, [1.0, 0.3, 0.25, 1.0]),
            },
            Err(e) => {
                eprintln!("decal {}: {e}", path.display());
                self.banner("PNG OR JPEG PICTURES ONLY", 2.0, [1.0, 0.3, 0.25, 1.0]);
            }
        }
    }

    /// Where the mouse points on the garage car's paint: (point, normal), body space.
    fn car_under_mouse(&self) -> Option<(Vec3, Vec3)> {
        let (m, (s, cam), r) = (self.mouse?, self.garage_view?, self.renderer.as_ref()?);
        let (w, h) = self.window_size();
        let (x, y) = (m.x / w * 2.0 - 1.0, 1.0 - m.y / h * 2.0);
        let f = (cam.target - cam.eye).normalize_or_zero();
        let right = f.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(f);
        let k = (cam.fov_y_deg.to_radians() * 0.5).tan();
        let d = (f + right * (x * k * w / h) + up * (y * k)).normalize();
        let inv = s.rot.inverse();
        r.pick_body(inv * (cam.eye - s.pos), inv * d)
    }

    /// The decal on the car under the mouse, if any (the one on top first).
    fn decal_under_mouse(&self) -> Option<usize> {
        let (p, _) = self.car_under_mouse()?;
        let list = self.decals.on(&self.car_key());
        (0..list.len()).rev().find(|&i| {
            let d = &list[i];
            let off = p - Vec3::from(d.pos);
            let n = Vec3::from(d.normal);
            (off - n * off.dot(n)).length() < d.size * 0.5 && off.dot(n).abs() < 0.3
        })
    }

    /// Follow the mouse with the decal being dragged.
    fn drag_decal(&mut self) {
        let Some(drag) = self.decal_drag else { return };
        let (DecalDrag::New(t) | DecalDrag::Move(_, t)) = drag;
        let (image, size, angle) = (t.image, t.size, t.angle);
        self.decal_preview = self.car_under_mouse().map(|(p, n)| decals::Placed { image, pos: p.to_array(), normal: n.to_array(), angle, size });
    }

    /// Mouse let go: the decal sticks where it is, or comes off if it was dropped off the car.
    fn drop_decal(&mut self) {
        let Some(drag) = self.decal_drag.take() else { return };
        let preview = self.decal_preview.take();
        let key = self.car_key();
        let list = self.decals.on_mut(&key);
        match (drag, preview) {
            (DecalDrag::New(_), Some(p)) if list.len() < decals::MAX_ON_CAR => list.push(p),
            (DecalDrag::New(_), Some(_)) => {
                self.banner("8 DECALS PER CAR", 2.0, [1.0, 0.3, 0.25, 1.0]);
                return;
            }
            (DecalDrag::Move(i, _), Some(p)) if i < list.len() => list[i] = p,
            (DecalDrag::Move(i, _), None) if i < list.len() => {
                list.remove(i);
            }
            _ => return,
        }
        self.sfx(Sfx::UiTick);
        self.decals.save();
        self.thumbs_due = Some(self.clock + 0.4);
    }

    /// Mouse buttons in the garage: the menus, decals, and dragging the view round the car.
    fn garage_mouse(&mut self, button: MouseButton, state: ElementState) {
        let hit = self.mouse.and_then(|p| self.hit_at(p));
        let pressed = state == ElementState::Pressed;
        match (button, pressed) {
            (MouseButton::Left, true) => match hit {
                Some(Hit::Decal(i)) if !self.tuning => {
                    let t = decals::Placed { image: i as usize, pos: [0.0; 3], normal: [0.0, 1.0, 0.0], angle: 0.0, size: 0.55 };
                    self.decal_drag = Some(DecalDrag::New(t));
                    self.sfx(Sfx::UiTick);
                }
                Some(Hit::DecalImport) => self.pick_decal(),
                Some(_) => self.mouse_click(),
                None => {
                    match self.decal_under_mouse().filter(|_| !self.tuning) {
                        Some(i) => {
                            let p = self.decals.on(&self.car_key())[i];
                            self.decal_drag = Some(DecalDrag::Move(i, p));
                            self.decal_preview = Some(p);
                        }
                        None => self.garage_drag = self.mouse.map(|m| (m, m)),
                    }
                }
            },
            (MouseButton::Left, false) => {
                self.garage_drag = None;
                self.drop_decal();
            }
            (MouseButton::Right, true) if hit.is_none() && !self.tuning => {
                if let Some(i) = self.decal_under_mouse() {
                    let key = self.car_key();
                    self.decals.on_mut(&key).remove(i);
                    self.decals.save();
                    self.thumbs_due = Some(self.clock + 0.4);
                    self.sfx(Sfx::UiTick);
                } else {
                    self.garage_drag = self.mouse.map(|m| (m, m));
                }
            }
            (MouseButton::Right, false) => self.garage_drag = None,
            _ => {}
        }
    }

    /// Mouse wheel over a decal: bigger or smaller, or turned with Shift held.
    fn wheel_decal(&mut self, dy: f32) -> bool {
        let key = self.car_key();
        let shift = self.mods.shift_key();
        let adjust = |p: &mut decals::Placed| {
            if shift {
                p.angle += dy * 0.13;
            } else {
                p.size = (p.size * 1.12f32.powf(dy)).clamp(0.08, 2.5);
            }
        };
        if let Some(DecalDrag::New(t) | DecalDrag::Move(_, t)) = self.decal_drag.as_mut() {
            adjust(t);
            if let Some(p) = self.decal_preview.as_mut() {
                adjust(p);
            }
            return true;
        }
        if let Some(i) = self.decal_under_mouse() {
            adjust(&mut self.decals.on_mut(&key)[i]);
            self.decals.save();
            self.thumbs_due = Some(self.clock + 0.6);
            return true;
        }
        false
    }

    /// Key for the current car's setup.

    /// Key for the current car's setup.
    fn car_key(&self) -> String {
        std::path::Path::new(&self.cars[self.car_idx].0).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn tune(&self) -> Vec<i8> {
        let mut t = self.tunes.get(&self.car_key()).cloned().unwrap_or_default();
        t.resize(tuning::KNOBS.len(), 0);
        t
    }

    /// Change one knob of the current car's setup and rebuild the car's physics with it.
    fn set_tune(&mut self, knob: usize, value: i8) {
        let mut t = self.tune();
        let value = value.clamp(-tuning::STEPS, tuning::STEPS);
        if t[knob] == value {
            return;
        }
        t[knob] = value;
        let key = self.car_key();
        self.tunes.insert(key, t.clone());
        self.def = tuning::apply(&self.cars[self.car_idx].1, &t);
        let st = self.vehicle.state();
        self.vehicle = sim::Vehicle::new(&self.def, st.pos);
        self.vehicle.place(st.pos, st.rot);
        self.last_wheels = None;
        self.showroom.retune(&self.def);
        self.thumbs_due = Some(self.clock + 0.4);
        self.sfx(Sfx::UiTick);
        self.save_settings();
    }

    fn owns(&self, i: usize) -> bool {
        owns(&self.cars, &self.owned, i)
    }

    /// Buy the car on show in the garage, if there is the money for it.
    fn buy_car(&mut self) {
        let i = self.car_idx;
        if self.owns(i) {
            return;
        }
        let price = self.cars[i].1.price;
        if self.money < price {
            self.sfx(Sfx::UiTick);
            return;
        }
        self.money -= price;
        if let Some(st) = std::path::Path::new(&self.cars[i].0).file_stem() {
            self.owned.insert(st.to_string_lossy().into_owned());
        }
        self.last_owned = i;
        self.sfx(Sfx::NewRecord);
        self.save_settings();
    }

    /// Keys for the command console: backquote (or F8) opens and closes it. Returns true if used up.
    fn console_key(&mut self, code: KeyCode, text: Option<&str>) -> bool {
        if matches!(code, KeyCode::Backquote | KeyCode::F8) {
            self.console = if self.console.is_some() { None } else { Some(String::new()) };
            self.keys = Keys::default();
            self.sfx(Sfx::UiTick);
            return true;
        }
        let Some(line) = self.console.as_mut() else { return false };
        match code {
            KeyCode::Escape => self.console = None,
            KeyCode::Backspace => {
                line.pop();
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let cmd = std::mem::take(line);
                if !cmd.trim().is_empty() {
                    let reply = self.run_command(&cmd);
                    self.console_log.push(format!("> {cmd}"));
                    self.console_log.push(reply);
                    let n = self.console_log.len();
                    if n > 8 {
                        self.console_log.drain(..n - 8);
                    }
                }
            }
            _ => {
                for ch in text.unwrap_or("").chars().filter(|c| !c.is_control() && *c != '`') {
                    if line.chars().count() < 60 {
                        line.push(ch);
                    }
                }
            }
        }
        true
    }

    /// Run one console command; returns what to print.
    fn run_command(&mut self, cmd: &str) -> String {
        let words: Vec<&str> = cmd.split_whitespace().collect();
        let num = |s: &str| s.replace([',', '$', '_'], "").parse::<i64>().ok();
        let fm = render::hud::fmt_money;
        match words.as_slice() {
            ["money"] => format!("You have {}", fm(self.money)),
            ["career"] => {
                let (goal, _) = self.career.goal(stages::STAGES.len());
                format!("{} runs, {:.1} km roamed, {} gold. Next: {}", self.career.runs, self.career.km, self.career.count(career::Medal::Gold), goal)
            }
            ["money", "set", n] | ["setmoney", n] => match num(n) {
                Some(v) => {
                    self.money = v.clamp(0, u32::MAX as i64) as u32;
                    self.save_settings();
                    format!("Money set to {}", fm(self.money))
                }
                None => "Usage: money set 50000".into(),
            },
            ["money", n] | ["give", n] | ["give", "money", n] => match num(n) {
                Some(v) => {
                    self.money = (self.money as i64 + v).clamp(0, u32::MAX as i64) as u32;
                    self.save_settings();
                    format!("{} {}. You have {}", if v < 0 { "Took" } else { "Added" }, fm(v.unsigned_abs().min(u32::MAX as u64) as u32), fm(self.money))
                }
                None => "Usage: money 50000".into(),
            },
            ["unlock"] | ["unlock", "all"] => {
                for (p, _) in &self.cars {
                    if let Some(st) = std::path::Path::new(p).file_stem() {
                        self.owned.insert(st.to_string_lossy().into_owned());
                    }
                }
                self.save_settings();
                "Every car is yours".into()
            }
            ["doomsday"] | ["nuke"] => self.unlock_doomsday(),
            ["help"] | ["?"] => "Commands: money, money 50000, money set 50000, unlock, clear".into(),
            ["clear"] => {
                self.console_log.clear();
                String::new()
            }
            _ => format!("Unknown command '{}'. Type help", words.first().unwrap_or(&"")),
        }
    }

    /// The secret car: into the garage, owned, and straight behind the wheel.
    fn unlock_doomsday(&mut self) -> String {
        const STEM: &str = "doomsday";
        let stem_of = |p: &str| std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned());
        let i = match self.cars.iter().position(|(p, _)| stem_of(p).as_deref() == Some(STEM)) {
            Some(i) => i,
            None => {
                let dir = std::path::Path::new(&self.cars[self.car_idx].0).parent().map(|d| d.to_path_buf()).unwrap_or_default();
                let path = dir.join(format!("{STEM}.toml")).to_string_lossy().into_owned();
                let Ok(def) = CarDef::load(&path) else { return "The Doomsday is missing from the cars folder".into() };
                self.cars.push((path, def));
                self.cars.len() - 1
            }
        };
        self.owned.insert(STEM.into());
        self.set_car(i);
        self.thumbs_due = Some(self.clock + 0.2);
        self.save_settings();
        self.banner("DOOMSDAY UNLOCKED", 2.5, [1.0, 0.45, 0.08, 1.0]);
        "The Doomsday is yours. Crash it into someone, or tap F three times".into()
    }

    /// Pay out prize money and say so.
    fn earn(&mut self, amount: u32) {
        self.money = self.money.saturating_add(amount);
        self.save_settings();
    }

    fn set_car(&mut self, i: usize) {
        let i = i % self.cars.len();
        if i == self.car_idx {
            return;
        }
        self.car_idx = i;
        if self.owns(i) {
            self.last_owned = i;
        }
        self.def = tuning::apply(&self.cars[i].1, &self.tune());
        let st = self.vehicle.state();
        self.vehicle = sim::Vehicle::new(&self.def, st.pos);
        self.damage = Damage::default();
        self.vehicle.place(st.pos, st.rot);
        self.last_wheels = None;
        self.showroom.set_car(&self.def);
        self.stage = Stage::new(&self.world, if self.demo.is_some() { None } else { save_file(self.stage_idx, &self.def) });
        // a new engine to listen to. The audio device stays open: closing it and opening a new
        // one here (as this used to) stalled the game on Windows every time a car was picked.
        if let Some(a) = self.audio.as_mut() {
            a.set_car(&self.def);
        }
        if let Some(r) = self.renderer.as_mut() {
            r.set_car(&self.def);
            r.set_paint(PAINTS[self.paint].1);
        }
        self.sfx(Sfx::UiTick);
        self.save_settings();
    }

    fn set_paint(&mut self, i: usize) {
        self.paint = i % PAINTS.len();
        if let Some(r) = self.renderer.as_mut() {
            r.set_paint(PAINTS[self.paint].1);
        }
        self.thumbs_due = Some(self.clock + 0.4);
        self.sfx(Sfx::UiTick);
        self.save_settings();
    }

    fn controls_open(&self) -> bool {
        self.renderer.as_ref().is_some_and(|r| r.controls_visible())
    }

    /// Commands on the title screen, main menu and menus. Returns true if handled.
    fn menu_command(&mut self, c: Cmd) -> bool {
        if c == Cmd::Update {
            self.update_action();
            return true;
        }
        if matches!(c, Cmd::Fullscreen) {
            self.toggle_fullscreen();
            return true;
        }
        // the controls sheet closes on any confirm / back
        if self.controls_open() && matches!(c, Cmd::Pause | Cmd::Select | Cmd::Restart | Cmd::Controls) {
            if let Some(r) = self.renderer.as_mut() {
                r.set_controls_visible(false);
            }
            return true;
        }
        // Q / E (or the shoulder buttons) move between the main menu tabs
        if let (Some(t), true) = (self.tab(), matches!(c, Cmd::ShiftUp | Cmd::ShiftDown)) {
            self.go_tab(if c == Cmd::ShiftUp { t + 1 } else { t + TAB_SCREENS.len() - 1 });
            return true;
        }
        match self.screen {
            Screen::Title => {
                if matches!(c, Cmd::Select | Cmd::Restart | Cmd::Pause) {
                    self.sfx(Sfx::UiTick);
                    self.screen = Screen::Home;
                }
                true
            }
            Screen::Home => {
                // one list, top to bottom
                let (i, n) = (self.home_sel, HOME_TILES.len());
                match c {
                    Cmd::Left | Cmd::Up => self.home_sel = (i + n - 1) % n,
                    Cmd::Right | Cmd::Down => self.home_sel = (i + 1) % n,
                    Cmd::Pause => self.screen = Screen::Title,
                    Cmd::Select | Cmd::Restart => match self.home_sel {
                        0 => {
                            self.mode = GameMode::TimeAttack;
                            self.start_stage();
                        }
                        1 => {
                            self.mode = GameMode::FreeRoam;
                            self.start_stage();
                        }
                        2 => self.go_tab(1),
                        3 => self.go_tab(2),
                        4 => self.go_tab(3),
                        5 => {
                            self.screen = Screen::Online;
                            self.name_edit = false;
                            self.net_focus = self.net_buttons()[0];
                        }
                        _ => self.quit = true,
                    },
                    _ => return true,
                }
                self.sfx(Sfx::UiTick);
                true
            }
            Screen::Stages if self.stage_detail.is_some() => {
                let n = stages::STAGES.len();
                let pic = self.stage_detail.unwrap_or(0);
                let np = render::pics::PER_STAGE;
                match c {
                    Cmd::Left => self.stage_detail = Some((pic + np - 1) % np),
                    Cmd::Right => self.stage_detail = Some((pic + 1) % np),
                    Cmd::Up | Cmd::Down => {
                        self.stage_sel = (self.stage_sel + if c == Cmd::Up { n - 1 } else { 1 }) % n;
                        self.stage_detail = Some(0);
                        self.request_stage_map(self.stage_sel);
                    }
                    Cmd::Pause => self.stage_detail = None,
                    Cmd::Select | Cmd::Restart => {
                        self.stage_detail = None;
                        self.load_stage(self.stage_sel);
                        // everyone in the room follows
                        self.net.pick_stage(stages::STAGES[self.stage_idx].id);
                        self.screen = Screen::Home;
                        self.home_sel = 0;
                    }
                    _ => return true,
                }
                self.sfx(Sfx::UiTick);
                true
            }
            Screen::Stages => {
                let n = stages::STAGES.len();
                match c {
                    Cmd::Left => self.stage_sel = (self.stage_sel + n - 1) % n,
                    Cmd::Right => self.stage_sel = (self.stage_sel + 1) % n,
                    // the cards sit in two rows once there are more than six
                    Cmd::Up | Cmd::Down if n > 6 => {
                        let cols = n.div_ceil(2);
                        let other = if self.stage_sel < cols { self.stage_sel + cols } else { self.stage_sel - cols };
                        self.stage_sel = other.min(n - 1);
                    }
                    Cmd::Up => self.stage_sel = (self.stage_sel + n - 1) % n,
                    Cmd::Down => self.stage_sel = (self.stage_sel + 1) % n,
                    Cmd::Pause => self.screen = Screen::Home,
                    Cmd::Select | Cmd::Restart => {
                        // a closer look first: pictures, the map and a button to drive it
                        self.stage_detail = Some(0);
                        self.request_stage_map(self.stage_sel);
                    }
                    _ => return true,
                }
                self.sfx(Sfx::UiTick);
                true
            }
            Screen::Garage if self.tuning => {
                let n = tuning::KNOBS.len();
                match c {
                    Cmd::Up | Cmd::Down => {
                        self.tune_sel = (self.tune_sel + if c == Cmd::Up { n - 1 } else { 1 }) % n;
                        self.sfx(Sfx::UiTick);
                    }
                    Cmd::Left | Cmd::Right => {
                        let v = self.tune()[self.tune_sel] + if c == Cmd::Left { -1 } else { 1 };
                        self.set_tune(self.tune_sel, v);
                    }
                    Cmd::Recover => self.set_tune(self.tune_sel, 0),
                    Cmd::Pause | Cmd::Select | Cmd::Restart => {
                        self.tuning = false;
                        self.sfx(Sfx::UiTick);
                    }
                    _ => {}
                }
                true
            }
            Screen::Garage => {
                match c {
                    Cmd::Up | Cmd::Down => {
                        self.garage_row = (self.garage_row + if c == Cmd::Up { 2 } else { 1 }) % 3;
                        self.sfx(Sfx::UiTick);
                    }
                    Cmd::Select if (self.garage_row == 0 || self.garage_row == 2) && !self.owns(self.car_idx) => self.buy_car(),
                    Cmd::Select if self.garage_row == 2 => {
                        self.tuning = true;
                        self.sfx(Sfx::UiTick);
                    }
                    Cmd::Left | Cmd::Right => {
                        let d = if c == Cmd::Left { -1 } else { 1 };
                        if self.garage_row == 0 {
                            let n = self.cars.len() as i32;
                            self.set_car((self.car_idx as i32 + d).rem_euclid(n) as usize);
                        } else if self.garage_row == 2 {
                        } else {
                            self.set_paint((self.paint as i32 + d).rem_euclid(PAINTS.len() as i32) as usize);
                        }
                    }
                    Cmd::Pause | Cmd::Select | Cmd::Restart => {
                        self.screen = Screen::Home;
                        self.sfx(Sfx::UiTick);
                    }
                    _ => {}
                }
                true
            }
            Screen::Online => {
                let btns = self.net_buttons();
                let n = btns.len();
                let i = btns.iter().position(|b| *b == self.net_focus).unwrap_or(0);
                match c {
                    _ if self.name_edit && matches!(c, Cmd::Select | Cmd::Restart | Cmd::Pause) => self.finish_name(),
                    Cmd::Left | Cmd::Up => self.net_focus = btns[(i + n - 1) % n],
                    Cmd::Right | Cmd::Down => self.net_focus = btns[(i + 1) % n],
                    Cmd::Select | Cmd::Restart => self.net_press(btns[i]),
                    Cmd::Pause => self.screen = Screen::Home,
                    _ => return true,
                }
                self.sfx(Sfx::UiTick);
                true
            }
            Screen::Settings | Screen::Playing => {
                if self.screen == Screen::Playing && !self.paused {
                    return false;
                }
                let items = self.items();
                let n = items.len();
                match c {
                    Cmd::Up => self.menu_sel = (self.menu_sel + n - 1) % n,
                    Cmd::Down => self.menu_sel = (self.menu_sel + 1) % n,
                    Cmd::Left => self.adjust(items[self.menu_sel], -1),
                    Cmd::Right => self.adjust(items[self.menu_sel], 1),
                    Cmd::Select | Cmd::Restart => self.activate(items[self.menu_sel]),
                    Cmd::Pause => {
                        if self.screen == Screen::Settings {
                            self.screen = Screen::Home;
                        } else {
                            self.set_paused(false);
                        }
                    }
                    Cmd::Mute => self.adjust(Item::Sound, 1),
                    _ => {}
                }
                true
            }
        }
    }

    fn command(&mut self, c: Cmd) {
        // coming through to the void, or falling home: Enter, Space or Esc skip the first
        if self.void.as_ref().is_some_and(|v| v.phase != VoidPhase::Drive) && self.screen == Screen::Playing {
            match c {
                Cmd::Pause | Cmd::Select | Cmd::Restart => {
                    self.skip_void();
                    return;
                }
                Cmd::Mute | Cmd::Fullscreen => {}
                _ => return,
            }
        }
        // a cutscene takes every key but mute and full screen: Enter, Space or Esc skip it
        if self.nuke.is_some() && self.screen == Screen::Playing {
            match c {
                Cmd::Pause | Cmd::Select | Cmd::Restart => {
                    self.skip_nuke();
                    return;
                }
                Cmd::Mute | Cmd::Fullscreen => {}
                _ => return,
            }
        }
        if self.menu_command(c) {
            return;
        }
        match c {
            Cmd::ShiftUp => self.keys.shift_up = true,
            Cmd::ShiftDown => self.keys.shift_down = true,
            Cmd::Recover => self.recover(),
            Cmd::Restart => self.start_stage(),
            Cmd::Camera => {
                self.camera = (self.camera + 1) % CAMERAS.len();
                self.cam_init = true;
                self.note(CAMERAS[self.camera]);
                self.save_settings();
            }
            Cmd::TimeOfDay => {
                self.tod = (self.tod + 1) % 4;
                if let Some(r) = self.renderer.as_mut() {
                    let n = r.set_tod(self.tod);
                    self.note(n);
                }
            }
            Cmd::Rain => {
                self.rain_on = !self.rain_on;
                self.note(if self.rain_on { "RAIN" } else { "CLEARING UP" });
            }
            Cmd::Lights => self.lights = Some(!self.lights_on()),
            Cmd::Mute => {
                self.muted = !self.muted;
                let v = if self.muted { 0.0 } else { 1.0 };
                if let Some(a) = self.audio.as_mut() {
                    a.set_master(v);
                }
            }
            Cmd::Fullscreen => self.toggle_fullscreen(),
            Cmd::Controls => {
                if let Some(r) = self.renderer.as_mut() {
                    let v = r.controls_visible();
                    r.set_controls_visible(!v);
                }
            }
            Cmd::Debug => self.debug = !self.debug,
            Cmd::Map => self.toggle_map(),
            Cmd::Pause => self.set_paused(true),
            Cmd::Walk => self.toggle_walk(),
            Cmd::HudCycle => {
                self.hud_mode = self.hud_mode.next();
                self.note(&format!("HUD {}", self.hud_mode.name().to_uppercase()));
                self.save_settings();
            }
            Cmd::GraphicsCycle => {
                self.adjust(Item::Graphics, 1);
                self.note(&format!("GRAPHICS {}", self.preset.name().to_uppercase()));
            }
            Cmd::Up | Cmd::Down | Cmd::Left | Cmd::Right | Cmd::Select | Cmd::Update => {}
        }
    }

    // ------------------------------------------------------------------ the Doomsday

    fn driving_doomsday(&self) -> bool {
        self.def.body.style == car_def::BodyStyle::Nuke
    }

    /// F: three quick presses in the Doomsday set its warhead off.
    fn tap_nuke(&mut self) {
        if !self.driving_doomsday() || self.nuke.is_some() {
            return;
        }
        let now = self.clock;
        self.nuke_taps.retain(|t| now - t < NUKE_TAP_WINDOW);
        self.nuke_taps.push(now);
        let n = self.nuke_taps.len();
        if n >= NUKE_TAPS {
            self.arm_nuke(None);
        } else {
            self.banner(&format!("ARMING  {n} / {NUKE_TAPS}"), 0.9, [1.0, 0.2, 0.12, 1.0]);
            if let Some(a) = self.audio.as_mut() {
                a.cine(audio::cine::Clip::Beep, 0.35);
            }
        }
    }

    /// The strike is called in: the cutscene starts, and the room hears about it.
    fn arm_nuke(&mut self, victim: Option<net::PlayerId>) {
        if self.nuke.is_some() {
            return;
        }
        let st = self.vehicle.state();
        let fwd = st.rot * Vec3::NEG_Z;
        // the core rises in the middle of the map, or no more than 900 m from us on a big one
        let here = Vec2::new(st.pos.x, st.pos.z);
        let at = if here.length() > 900.0 { here * (1.0 - 900.0 / here.length()) } else { Vec2::ZERO };
        let origin = Vec3::new(at.x, self.world.height(at.x, at.y), at.y);
        let who = victim.and_then(|v| self.net.bodies().into_iter().find(|b| b.0 == v).map(|b| b.1.name.to_uppercase()));
        let sub = match who {
            Some(n) => format!("{n} NEVER SAW IT COMING"),
            None => "THE SKY FELL IN  \u{00b7}  THE GROUND FELL OUT".into(),
        };
        let site = render::blast::Site::new(origin, fwd, self.world.half());
        self.nuke = Some(NukeScene { t: 0.0, site, ours: true, by: None, sub, cues: 0 });
        self.nuke_taps.clear();
        self.net.nuke(origin, fwd);
        self.cutscene_starts();
    }

    /// Someone else called a strike in where we can see it.
    fn watch_nuke(&mut self, by: net::PlayerId, name: &str, pos: Vec3, fwd: Vec3) {
        if self.nuke.is_some() || self.screen != Screen::Playing || pos.distance(self.vehicle.state().pos) > render::blast::SEEN_RADIUS {
            return;
        }
        let site = render::blast::Site::new(pos, fwd, self.world.half());
        self.nuke = Some(NukeScene { t: 0.0, site, ours: false, by: Some(by), sub: format!("{} OPENED A BLACK HOLE", name.to_uppercase()), cues: 0 });
        self.cutscene_starts();
    }

    fn cutscene_starts(&mut self) {
        self.keys = Keys::default();
        self.console = None;
        if self.map.open {
            self.toggle_map();
        }
        if self.paused {
            self.set_paused(false);
        }
    }

    /// Enter / Space / Esc: straight to the dark (once the strike is on its way).
    fn skip_nuke(&mut self) {
        use render::blast::{BLACK, CALL};
        let Some(n) = self.nuke.as_mut() else { return };
        if n.t > CALL + 0.4 && n.t < BLACK - 0.6 {
            n.t = BLACK - 0.6;
            // the cues in between are skipped; the fall into silence and the way back are not
            n.cues |= (1u64 << NUKE_CUE_STOP) - 1;
        }
    }

    /// Advance the cutscene by `dt` real seconds: play its sounds, pull us in, and put us back on
    /// the road once it is dark. Returns this moment of it, if one is playing.
    fn nuke_step(&mut self, dt: f32) -> Option<render::blast::Frame> {
        use audio::cine::Clip;
        use render::blast::*;
        let st = self.vehicle.state();
        let n = self.nuke.as_mut()?;
        n.t += dt;
        let t = n.t;
        // the truck: ours, or theirs as the room last showed it
        let (bomb, bomb_rot) = if n.ours {
            (st.pos, st.rot)
        } else {
            match n.by.and_then(|id| self.net.bodies().into_iter().find(|b| b.0 == id)) {
                Some((_, _, snap)) => snap.pose(),
                None => (n.site.o + Vec3::Y * 0.8, Quat::from_rotation_arc(Vec3::NEG_Z, n.site.fwd)),
            }
        };
        let world = &self.world;
        let site = n.site;
        let f = frame(t, &site, bomb, bomb_rot, st.pos, st.rot, world.half(), &|x, z| world.height(x, z));
        // sound: one bit per cue, so each plays once
        let mut cues: Vec<(f32, u32)> = vec![
            (0.0, 0),
            (1.1, 1),
            (BEAM, 2),
            (PORTAL - 0.3, 3),
            (3.6, 4),
            (RISE - 0.5, 5),
            (IMPACT - 2.6, 6),
            (IMPACT, 7),
            (IMPACT + 1.2, 8),
            (19.5, 9),
            (21.8, 10),
            (24.0, 11),
            (26.0, 12),
            (27.2, 13),
            (COLLAPSE - 1.55, 14),
            (HOLE, 15),
            (HOLE + 0.3, 16),
            (PULL, 17),
            (41.0, 18),
            (BLACK - 1.2, 19),
            (BLACK - 0.25, NUKE_CUE_STOP),
        ];
        cues.extend(NUKE_BEEPS.iter().enumerate().map(|(i, b)| (*b, 40 + i as u32)));
        for (at, bit) in cues {
            if t < at || n.cues & (1 << bit) != 0 {
                continue;
            }
            n.cues |= 1 << bit;
            let Some(a) = self.audio.as_mut() else { continue };
            match bit {
                0 => {
                    a.cine_duck(0.8);
                    a.cine(Clip::Music, 1.0);
                }
                1 => a.cine(Clip::Charge, 0.9),
                2 => {
                    a.cine(Clip::Beam, 1.1);
                    a.cine(Clip::Flash, 0.5);
                }
                3 => a.cine(Clip::Portal, 1.2),
                4 => a.cine(Clip::Rocket, 1.0),
                5 => {
                    a.cine(Clip::Hum, 0.9);
                    a.cine(Clip::Rumble, 0.5);
                    a.cine_duck(1.0);
                }
                6 => a.cine(Clip::Riser, 0.6),
                7 => {
                    a.cine(Clip::Boom, 1.5);
                    a.cine(Clip::Flash, 1.3);
                    a.cine(Clip::Ringing, 0.3);
                    a.cine(Clip::Zap, 0.8);
                }
                8 => a.cine(Clip::Whoosh, 0.8),
                9 | 11 => a.cine(Clip::Crackle, 0.8),
                10 | 13 => a.cine(Clip::Zap, 0.6),
                12 => a.cine(Clip::Debris, 0.6),
                14 => a.cine(Clip::Implode, 1.2),
                15 => {
                    a.cine(Clip::Birth, 1.2);
                    a.cine(Clip::Flash, 1.0);
                }
                16 => a.cine(Clip::Void, 1.0),
                17 => {
                    a.cine(Clip::Whoosh, 0.6);
                    a.cine(Clip::Debris, 0.5);
                }
                18 => a.cine(Clip::Rumble, 0.6),
                19 => a.cine(Clip::Warp, 1.2),
                NUKE_CUE_STOP => {
                    // swallowed: everything goes, the game's own sound too
                    a.cine_stop(0.25);
                    a.cine_duck(1.0);
                }
                _ => a.cine(Clip::Beep, 0.45),
            }
        }
        // swallowed: out the other side, into the void
        if t >= LENGTH {
            self.nuke = None;
            self.enter_void();
            return None;
        }
        Some(f)
    }

    /// The cutscene camera, shaken.
    fn nuke_camera(&self, f: &render::blast::Frame) -> Camera {
        let t = self.clock * 1.0 + f.t * 3.0;
        let k = f.shake;
        let j = Vec3::new((t * 23.0).sin() + 0.6 * (t * 41.0).sin(), (t * 29.0).sin() + 0.5 * (t * 53.0).sin(), (t * 19.0).cos()) * k;
        let dist = f.eye.distance(f.target);
        Camera { eye: f.eye + j * 0.4, target: f.target + j * dist * 0.012, fov_y_deg: f.fov }
    }

    // ------------------------------------------------------------------ the void

    /// Where we land back on the map: the road we were on.
    fn home_pose(&self) -> (Vec3, Quat) {
        if self.world.open() && self.mode == GameMode::FreeRoam {
            let st = self.vehicle.state();
            self.world.nearest_road_pose(st.pos, st.rot * -Vec3::Z)
        } else {
            self.pose_for(self.stage.idx)
        }
    }

    /// Spat out of the black hole into the void: the road through space, and the white hole.
    fn enter_void(&mut self) {
        let home = self.home_pose();
        let course = void::Course::new();
        let (m, dir) = course.mouth();
        self.damage = Damage::default();
        if let Some(r) = self.renderer.as_mut() {
            r.set_car(&self.def);
            r.set_paint(PAINTS[self.paint].1);
            r.set_void(Some((&course.pts, &course.dirs, void::HALF_W)));
        }
        self.place(m, Quat::from_rotation_arc(Vec3::NEG_Z, dir));
        self.void = Some(VoidRun { course, phase: VoidPhase::Arrive, t: 0.0, pt: 0.0, best: 0, home, from: home, cues: 0, milestone: 0 });
        self.cutscene_starts();
    }

    /// Put the car back on the road through the void, a little behind the furthest we got.
    fn void_respawn(&mut self) {
        let Some(v) = self.void.as_ref() else { return };
        let i = v.best.saturating_sub(12);
        let (p, r) = v.course.pose_at(i);
        self.place(p + Vec3::Y * 0.4, r);
        self.vehicle.launch(r * Vec3::NEG_Z * 10.0);
        self.banner("LOST IN SPACE", 1.6, [0.7, 0.45, 1.0, 1.0]);
    }

    /// Enter / Space / Esc while we come through: straight onto the road.
    fn skip_void(&mut self) {
        let Some(v) = self.void.as_mut() else { return };
        if v.phase == VoidPhase::Arrive && v.pt > 1.0 {
            v.phase = VoidPhase::Drive;
            v.pt = 0.0;
            v.cues = 0;
            let (p, r) = v.course.pose_at(4);
            self.place(p, r);
            self.vehicle.launch(r * Vec3::NEG_Z * 15.0);
            if let Some(a) = self.audio.as_mut() {
                a.cine_duck(0.25);
                a.cine(audio::cine::Clip::Space, 0.8);
            }
            self.banner("DRIVE INTO THE CORE", 3.0, [0.55, 0.85, 1.0, 1.0]);
        }
    }

    /// Advance the void by `dt`: the white hole, the drive, the fall home.
    fn void_step(&mut self, dt: f32) -> Option<VoidView> {
        use audio::cine::Clip;
        use void::{ARRIVE, LEAVE, SPAT};
        let st = self.vehicle.state();
        let v = self.void.as_mut()?;
        // debris knocks you about, but never wrecks the car out here
        self.damage.amount = self.damage.amount.min(0.35);
        v.t += dt;
        v.pt += dt;
        v.course.debris_at(v.t, &mut self.void_debris);
        let mut view = VoidView { cam: None, scale: 1.0, lock: false, fade: 0.0, whiteout: 0.0, bars: 0.0, caption: String::new(), pose: None, hide: false, fx: None };
        let mut cue = |v: &mut VoidRun, at: f32, bit: u32| {
            let due = v.pt >= at && v.cues & (1 << bit) == 0;
            if due {
                v.cues |= 1 << bit;
            }
            due
        };
        let mut sounds: Vec<(Clip, f32)> = Vec::new();
        let mut duck = None;
        let mut stop = None;
        let mut banner = None;
        let mut respawn = false;
        let mut done = false;
        match v.phase {
            VoidPhase::Arrive => {
                let t = v.pt;
                view.lock = true;
                view.bars = 1.0 - smoothstep(ARRIVE - 0.6, ARRIVE, t);
                view.fade = 1.0 - smoothstep(0.2, 1.2, t);
                view.cam = Some(v.course.arrive_camera(t, st.pos));
                view.caption = "THE OTHER SIDE".into();
                if t < SPAT {
                    view.scale = 0.0;
                    view.hide = true;
                }
                if cue(v, 0.0, 0) {
                    duck = Some(0.7);
                }
                if cue(v, 0.8, 1) {
                    sounds.push((Clip::Portal, 1.0));
                }
                if cue(v, 1.0, 2) {
                    sounds.push((Clip::Space, 0.8));
                }
                if cue(v, 1.3, 3) {
                    sounds.push((Clip::Debris, 0.8));
                    sounds.push((Clip::Whoosh, 0.7));
                }
                if cue(v, SPAT, 4) {
                    // and out we come
                    let (m, dir) = v.course.mouth();
                    self.vehicle.place(m, Quat::from_rotation_arc(Vec3::NEG_Z, dir));
                    self.vehicle.launch(dir * 32.0 + Vec3::Y * 2.0);
                    sounds.push((Clip::Whoosh, 1.0));
                }
                if t >= ARRIVE {
                    v.phase = VoidPhase::Drive;
                    v.pt = 0.0;
                    v.cues = 0;
                    duck = Some(0.25);
                    banner = Some("DRIVE INTO THE CORE");
                }
            }
            VoidPhase::Drive => {
                if let Some((k, side)) = v.course.nearest(st.pos.x, st.pos.z) {
                    if side.abs() < void::HALF_W && (st.pos.y - v.course.pts[k].y).abs() < 4.0 {
                        v.best = v.best.max(k);
                    }
                }
                let floor = v.course.pts[v.best].y;
                if st.pos.y < floor - void::FALL {
                    respawn = true;
                }
                let left = st.pos.distance(v.course.core());
                let mark = (left / 500.0) as u32;
                if mark < v.milestone || v.milestone == 0 {
                    if v.milestone != 0 {
                        banner = Some(match mark {
                            0 => "CORE  < 500 M",
                            1 => "CORE  1000 M",
                            2 => "CORE  1500 M",
                            _ => "CORE  AHEAD",
                        });
                    }
                    v.milestone = mark.max(1);
                }
                // the core pulls at the picture as you close on it
                let close = smoothstep(320.0, 20.0, left);
                if close > 0.0 {
                    view.fx = Some(void::LeaveFx { at: v.course.core(), swirl: 0.7 * close, pull_blur: 0.2 * close, fringe: 0.6 * close, ..Default::default() });
                }
                if left < void::CORE_REACH {
                    v.phase = VoidPhase::Leave;
                    v.pt = 0.0;
                    v.cues = 0;
                    v.from = (st.pos, st.rot);
                    stop = Some(0.4);
                    duck = Some(0.9);
                }
            }
            VoidPhase::Leave => {
                use void::{DROP, LAND, SUCK, TEAR};
                let t = v.pt;
                view.lock = true;
                view.scale = 0.0;
                view.bars = smoothstep(0.0, 0.4, t) * (1.0 - smoothstep(LEAVE - 0.5, LEAVE, t));
                let core = v.course.core();
                let pose = void::leave_pose(v.home, v.from, core, t);
                let fx = void::leave_fx(v.home, core, t);
                view.pose = Some(pose);
                view.hide = (SUCK..DROP).contains(&t);
                view.fade = fx.fade;
                view.whiteout = fx.whiteout;
                let (eye, target, fov) = void::leave_camera(v.home, v.from, core, t, pose.0);
                let w = v.t * 31.0;
                let j = Vec3::new(w.sin() + 0.5 * (w * 1.7).sin(), (w * 1.3).cos() + 0.5 * (w * 2.3).sin(), (w * 0.9).sin()) * fx.shake;
                view.cam = Some((eye + j * 0.3, target + j * eye.distance(target) * 0.01, fov));
                view.fx = Some(fx);
                view.caption = if t < SUCK { "CAUGHT BY THE CORE".into() } else { "RETURNING TO THE MAP".into() };
                if cue(v, 0.45, 0) {
                    sounds.push((Clip::Implode, 1.0));
                    sounds.push((Clip::Warp, 1.2));
                }
                if cue(v, SUCK, 1) {
                    sounds.push((Clip::Flash, 0.9));
                }
                if cue(v, TEAR, 3) {
                    sounds.push((Clip::Portal, 1.1));
                    sounds.push((Clip::Crackle, 0.8));
                }
                if cue(v, TEAR + 1.2, 4) {
                    sounds.push((Clip::Zap, 0.6));
                }
                if cue(v, DROP - 0.1, 5) {
                    sounds.push((Clip::Whoosh, 1.0));
                    sounds.push((Clip::Rocket, 0.6));
                }
                if cue(v, LAND, 6) {
                    sounds.push((Clip::Boom, 0.7));
                    sounds.push((Clip::Debris, 0.5));
                }
                if cue(v, LAND + 0.2, 2) {
                    sounds.push((Clip::Outro, 1.0));
                }
                if t >= LEAVE {
                    done = true;
                }
            }
        }
        let phase = v.phase;
        let (leave_t, home) = (v.pt, v.home);
        // the world comes back as we fall through
        if phase == VoidPhase::Leave && leave_t >= void::SUCK {
            if let Some(r) = self.renderer.as_mut().filter(|r| r.in_void()) {
                r.set_void(None);
            }
        }
        if let Some(a) = self.audio.as_mut() {
            if let Some(s) = stop {
                a.cine_stop(s);
            }
            if let Some(d) = duck {
                a.cine_duck(d);
            }
            for (c, g) in sounds {
                a.cine(c, g);
            }
        }
        if let Some(b) = banner {
            self.banner(b, 3.0, [0.55, 0.85, 1.0, 1.0]);
        }
        if respawn {
            self.void_respawn();
        }
        if done {
            self.void = None;
            self.damage = Damage::default();
            self.place(home.0, home.1);
            self.vehicle.launch(home.1 * Vec3::NEG_Z * 14.0);
            if let Some(a) = self.audio.as_mut() {
                a.cine_duck(0.0);
            }
            self.banner("WELCOME BACK", 2.5, [0.55, 0.85, 1.0, 1.0]);
            return None;
        }
        Some(view)
    }

    /// The demo's driver out in the void: down the middle of the road at a steady lick.
    fn void_autopilot(&self, s: &VehicleState) -> Option<Input> {
        let v = self.void.as_ref().filter(|v| v.phase == VoidPhase::Drive)?;
        let (k, _) = v.course.nearest(s.pos.x, s.pos.z)?;
        let c = v.course.pts[(k + 6 + (s.vel.length() * 0.3) as usize).min(v.course.pts.len() - 1)];
        let f = s.rot * Vec3::NEG_Z;
        let to = (c - s.pos).normalize_or_zero();
        let steer = (f.cross(to).y * -2.5).clamp(-1.0, 1.0);
        let fast = s.vel.length() > 26.0;
        Some(Input { throttle: if fast { 0.0 } else { 0.8 }, brake: 0.0, steer, ..Default::default() })
    }

    // ------------------------------------------------------------------ multiplayer

    /// 0 not in a room, 1 connecting, 2 in a room
    fn net_phase(&self) -> u8 {
        if self.net.in_room() {
            2
        } else if self.net.active() {
            1
        } else {
            0
        }
    }

    /// The buttons on the multiplayer screen right now, in the order the arrow keys move.
    fn net_buttons(&self) -> &'static [u8] {
        use net_btn::*;
        match self.net_phase() {
            2 => &[DRIVE, MODE, COPY, LEAVE],
            1 => &[LEAVE],
            _ => &[CREATE, JOIN, NAME],
        }
    }

    fn net_status(&self) -> String {
        match self.net_phase() {
            2 => {
                let n = self.net.remotes.len() + 1;
                format!("In room {}  \u{00b7}  {n} {}", self.net.room.as_deref().unwrap_or(""), if n == 1 { "driver" } else { "drivers" })
            }
            1 => "Connecting...".into(),
            _ if ws::server_url(self.server.as_deref()).is_none() => "No multiplayer server set up yet".into(),
            _ => "Drive together online".into(),
        }
    }

    fn toggle_mode(&mut self) {
        self.mode = if self.mode == GameMode::TimeAttack { GameMode::FreeRoam } else { GameMode::TimeAttack };
    }

    fn finish_name(&mut self) {
        self.name_edit = false;
        self.player_name = clean_name(&self.player_name);
        if self.player_name.is_empty() {
            self.player_name = default_name();
        }
        self.save_settings();
    }

    /// A button on the multiplayer screen pressed (Enter, click or pad).
    fn net_press(&mut self, b: u8) {
        if self.name_edit && b != net_btn::NAME {
            self.finish_name();
        }
        self.net_focus = b;
        match b {
            net_btn::CREATE => self.go_online(None),
            net_btn::JOIN if self.code_input.len() == CODE_LEN => self.go_online(Some(self.code_input.clone())),
            net_btn::JOIN => {}
            net_btn::NAME => {
                if self.name_edit {
                    self.finish_name();
                } else {
                    self.name_edit = true;
                }
            }
            net_btn::PASTE => {
                self.net_focus = net_btn::JOIN;
                self.paste_code();
            }
            net_btn::DRIVE => self.start_stage(),
            net_btn::MODE => self.toggle_mode(),
            net_btn::COPY => self.copy_code(),
            net_btn::LEAVE => {
                // dropping the old session closes its socket
                let was_in = self.net.in_room();
                self.net = net::Session::offline();
                self.net_note = if was_in { "You left the room".into() } else { String::new() };
                self.net_focus = net_btn::CREATE;
            }
            _ => {}
        }
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }

    fn copy_code(&mut self) {
        let Some(code) = self.net.room.clone().filter(|_| self.net.in_room()) else { return };
        if self.clipboard().is_some_and(|c| c.set_text(code).is_ok()) {
            self.copied_at = self.clock;
        }
    }

    /// Ctrl+V: a room code from the clipboard, even from inside a sentence ("join me in K7QXM!").
    fn paste_code(&mut self) {
        let Some(text) = self.clipboard().and_then(|c| c.get_text().ok()) else { return };
        if let Some(code) = find_code(&text) {
            self.code_input = code;
            self.net_focus = net_btn::JOIN;
            self.net_press(net_btn::JOIN);
        } else {
            self.net_note = "There is no room code on the clipboard".into();
        }
    }

    /// Keys on the multiplayer screen. Letters and digits type the room code (or the name while
    /// it is being changed), so there is nothing to select first. Returns true if used up.
    fn net_key(&mut self, code: KeyCode, text: Option<&str>) -> bool {
        if self.screen != Screen::Online || self.controls_open() {
            return false;
        }
        let ctrl = self.mods.control_key() || self.mods.super_key();
        if ctrl {
            match code {
                KeyCode::KeyV if self.net_phase() == 0 => self.paste_code(),
                KeyCode::KeyC => self.copy_code(),
                _ => return false,
            }
            return true;
        }
        if self.name_edit {
            match code {
                KeyCode::Backspace => {
                    self.player_name.pop();
                }
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape | KeyCode::Tab => self.finish_name(),
                _ => {
                    for ch in text.unwrap_or("").chars().filter(|c| !c.is_control()) {
                        if self.player_name.chars().count() < NAME_LEN {
                            self.player_name.push(ch);
                        }
                    }
                }
            }
            return true;
        }
        if self.net_phase() != 0 {
            return false;
        }
        if code == KeyCode::Backspace {
            self.code_input.pop();
            self.net_focus = net_btn::JOIN;
            self.net_note.clear();
            return true;
        }
        let typed: Vec<char> = text.unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        if typed.is_empty() {
            return false;
        }
        for ch in typed {
            if self.code_input.len() < CODE_LEN {
                self.code_input.push(ch.to_ascii_uppercase());
            }
        }
        self.net_focus = net_btn::JOIN;
        self.net_note.clear();
        self.sfx(Sfx::UiTick);
        // the fifth letter joins straight away
        if self.code_input.len() == CODE_LEN {
            self.net_press(net_btn::JOIN);
        }
        true
    }

    /// What the multiplayer screen shows.
    fn online_hud(&self) -> OnlineHud {
        let phase = self.net_phase();
        let mut players = vec![LobbyPlayer { name: self.player_name.clone(), car: split_car_name(&self.def.name).0, color: to_srgb(PAINTS[self.paint].1.unwrap_or(self.def.body.color)), best: None, you: true }];
        for (_, r, _) in self.net.players(self.vehicle.state().pos) {
            let car = self.cars.iter().find(|(p, _)| std::path::Path::new(p).file_stem().is_some_and(|s| s.to_string_lossy() == r.info.car)).map_or(r.info.car.clone(), |(_, d)| split_car_name(&d.name).0);
            players.push(LobbyPlayer { name: r.info.name.clone(), car, color: to_srgb(self.paint_of(&r.info)), best: r.best_lap.map(render::hud::fmt_time), you: false });
        }
        OnlineHud {
            sub: self.net_status(),
            error: if phase == 0 { self.net_note.clone() } else { String::new() },
            name: self.player_name.clone(),
            name_edit: self.name_edit,
            server: ws::server_url(self.server.as_deref()).is_some(),
            stage: stages::STAGES[self.stage_idx].name.to_string(),
            phase,
            code: if phase == 2 { self.net.room.clone().unwrap_or_default() } else { self.code_input.clone() },
            players,
            mode: if self.mode == GameMode::TimeAttack { "TIME ATTACK" } else { "FREE ROAM" }.into(),
            focus: self.net_focus,
            copied: self.clock - self.copied_at,
        }
    }

    fn player_info(&self) -> net::PlayerInfo {
        net::PlayerInfo { name: self.player_name.clone(), car: self.car_key(), paint: self.paint as u8 }
    }

    /// Create a room (`code` None) or join one.
    fn go_online(&mut self, code: Option<String>) {
        let Some(server) = ws::server_url(self.server.as_deref()) else {
            self.net_note = "No multiplayer server set up yet (see docs/multiplayer.md)".into();
            return;
        };
        let mut s = net::Session::new(Box::new(ws::WsTransport::connect(ws::room_url(&server, code.as_deref()))));
        s.join(code.as_deref().unwrap_or(""), stages::STAGES[self.stage_idx].id, self.player_info());
        self.net = s;
        self.net_note.clear();
        self.name_edit = false;
        self.net_focus = net_btn::LEAVE;
        self.save_settings();
    }

    /// Joins, leaves, lap times and stage changes from the room.
    fn net_events(&mut self) {
        let white = [0.95, 0.97, 1.0, 1.0];
        let stage_of = |id: &str| stages::STAGES.iter().position(|s| s.id == id);
        for e in self.net.take_events() {
            match e {
                net::NetEvent::Entered { room, stage } => {
                    if self.demo.is_some() {
                        println!("room {room}");
                    }
                    if let Some(i) = stage_of(&stage) {
                        self.load_stage(i);
                    }
                    self.net_focus = net_btn::DRIVE;
                    self.note(&format!("ROOM {room}"));
                }
                net::NetEvent::Joined(n) => self.note(&format!("{} JOINED", n.to_uppercase())),
                net::NetEvent::Left(n) => self.note(&format!("{} LEFT", n.to_uppercase())),
                net::NetEvent::Lap(n, t) => self.banner(&format!("{}  {}", n.to_uppercase(), render::hud::fmt_time(t)), 2.5, white),
                net::NetEvent::Stage { by, stage } => {
                    if let Some(i) = stage_of(&stage).filter(|&i| i != self.stage_idx) {
                        let driving = self.screen == Screen::Playing;
                        self.load_stage(i);
                        if driving {
                            self.start_stage();
                        }
                        self.note(&format!("{} PICKED {}", by.to_uppercase(), stages::STAGES[i].name));
                    }
                }
                net::NetEvent::Nuke { by, name, pos, fwd } => self.watch_nuke(by, &name, pos, fwd),
                // from the host's control panel on their phone
                net::NetEvent::Gift(amount) => {
                    self.earn(amount);
                    if self.demo.is_some() {
                        println!("gift {amount}, bank {}", self.money);
                    }
                    self.banner(&format!("+{}  FROM THE HOST", render::hud::fmt_money(amount)), 3.5, [0.25, 0.95, 0.45, 1.0]);
                }
                net::NetEvent::Notice(text) => {
                    if self.demo.is_some() {
                        println!("notice {text}");
                    }
                    self.banner(&text.to_uppercase(), 5.0, [1.0, 0.80, 0.25, 1.0]);
                }
                net::NetEvent::Bumped(from, dv) => {
                    // they saw the crash first; don't bounce off them again for it
                    if self.demo.is_some() && self.rival_cool.get(&from).is_some_and(|c| *c > 0.0) {
                        println!("ignored a bump from {from}: already bounced");
                    }
                    if self.screen == Screen::Playing && self.rival_cool.get(&from).is_none_or(|c| *c <= 0.0) {
                        self.vehicle.nudge(dv);
                        if self.demo.is_some() {
                            println!("bumped by {from}: {:.1} m/s", dv.length());
                        }
                        self.rival_cool.insert(from, BUMP_COOLDOWN);
                    }
                }
                net::NetEvent::Closed(why) => {
                    if self.demo.is_some() {
                        println!("closed: {why}");
                    }
                    self.net_note = why;
                    // a wrong code stays typed in, ready to fix
                    self.net_focus = if self.code_input.is_empty() { net_btn::CREATE } else { net_btn::JOIN };
                    self.banner("OFFLINE", 2.0, [1.0, 0.55, 0.2, 1.0]);
                }
            }
        }
    }

    /// Other players' cars we can hit, where they are right now. A car only turns solid once it
    /// has been clear of ours, so cars that start on the same line, or are put back on the road
    /// on top of each other, drive apart instead of exploding.
    fn solid_rivals(&mut self) -> Vec<Rival> {
        let me = self.vehicle.state().pos;
        let mut out = Vec::new();
        let mut seen = std::collections::HashMap::new();
        for (id, info, snap) in self.net.bodies() {
            let (pos, rot) = snap.pose();
            let flat = Vec2::new(pos.x - me.x, pos.z - me.z).length();
            // jumped a long way since last frame: put back on the road, ghost again
            let teleported = self.rival_last.get(&id).is_some_and(|p: &Vec3| p.distance(pos) > 15.0);
            if teleported {
                self.rival_solid.remove(&id);
            }
            if flat > 7.0 {
                self.rival_solid.insert(id);
            }
            seen.insert(id, pos);
            if !self.rival_solid.contains(&id) || flat > 12.0 {
                continue;
            }
            let def = self.cars.iter().find(|(p, _)| std::path::Path::new(p).file_stem().is_some_and(|s| s.to_string_lossy() == info.car)).map_or(&self.def, |(_, d)| d);
            let b = &def.body;
            let zc = -b.cg_to_front_axle + b.wheelbase * 0.5;
            out.push(Rival { id, cool: self.rival_cool.get(&id).copied().unwrap_or(0.0), pos: pos + rot * Vec3::new(0.0, 0.0, zc), rot, vel: Vec3::from_array(snap.vel), half: (b.size[0] * 0.5, b.size[2] * 0.5), mass: b.mass });
        }
        self.rival_solid.retain(|id| seen.contains_key(id));
        self.rival_cool.retain(|id, _| seen.contains_key(id));
        self.rival_last = seen;
        out
    }

    /// The colour another player's car is painted.
    fn paint_of(&self, p: &net::PlayerInfo) -> [f32; 3] {
        let own = || self.cars.iter().find(|(path, _)| std::path::Path::new(path).file_stem().is_some_and(|s| s.to_string_lossy() == p.car)).map_or(self.def.body.color, |(_, d)| d.body.color);
        PAINTS.get(p.paint as usize).and_then(|c| c.1).unwrap_or_else(own)
    }

    /// Small message in the middle of the screen.
    fn note(&mut self, text: &str) {
        self.banner(text, 1.1, [0.95, 0.97, 1.0, 1.0]);
    }

    fn lights_on(&self) -> bool {
        // unless you chose, they come on by themselves in the dark and the wet
        self.lights.unwrap_or(self.tod >= 2 || self.rain > 0.3)
    }

    fn poll_pad(&mut self) {
        use gilrs::{Axis, Button, EventType};
        let wf = self.wheel.poll(self.pads.as_ref());
        let Some(g) = self.pads.as_mut() else { return };
        // a wheel is read by `wheel`; gilrs's idea of its axes and buttons is ignored
        let is_wheel = |g: &gilrs::Gilrs, id| { let gp = g.gamepad(id); wheel::is_wheel(gp.vendor_id(), gp.product_id()) };
        let mut presses = Vec::new();
        let mut cmds = Vec::new();
        while let Some(e) = g.next_event() {
            if let EventType::ButtonPressed(b, _) = e.event {
                if !is_wheel(g, e.id) {
                    presses.push(b);
                }
            }
        }
        if let Some(w) = &wf {
            use wheel::WBtn as W;
            for &b in &w.pressed {
                presses.push(match b {
                    W::A => Button::South,
                    W::B => Button::East,
                    W::X => Button::West,
                    W::Y => Button::North,
                    W::Menu => Button::Start,
                    W::View => Button::Select,
                    W::Up => Button::DPadUp,
                    W::Down => Button::DPadDown,
                    W::Left => Button::DPadLeft,
                    W::Right => Button::DPadRight,
                    W::Rsb => Button::RightThumb,
                    W::Lsb => Button::LeftThumb,
                    W::ShiftUp => Button::RightTrigger,
                    W::ShiftDown => Button::LeftTrigger,
                });
            }
        }
        // which pad was last used, so a prompt can show its button
        for (id, gp) in g.gamepads() {
            let used = gp.is_pressed(Button::South) || gp.is_pressed(Button::North) || gp.is_pressed(Button::East) || gp.is_pressed(Button::West) || gp.value(Axis::LeftStickX).hypot(gp.value(Axis::LeftStickY)) > 0.4 || gp.value(Axis::RightStickX).hypot(gp.value(Axis::RightStickY)) > 0.4;
            if used && !is_wheel(g, id) {
                let sony = gp.vendor_id() == Some(0x054c);
                self.pad_cap = Some(if sony { render::hud::prompt::Cap::PadTriangle } else { render::hud::prompt::Cap::PadY });
            }
        }
        let mut map_buttons = Vec::new();
        for b in presses {
            let menus = self.paused || self.screen != Screen::Playing;
            if self.map.open {
                map_buttons.push(b);
                continue;
            }
            let c = match b {
                Button::Start if self.screen == Screen::Title => Cmd::Select,
                Button::Start => Cmd::Pause,
                Button::East if menus => Cmd::Pause,
                Button::South if menus => Cmd::Select,
                Button::DPadUp if menus => Cmd::Up,
                Button::DPadDown if menus => Cmd::Down,
                Button::DPadLeft if menus => Cmd::Left,
                Button::DPadRight if menus => Cmd::Right,
                Button::Select if menus => Cmd::Update,
                Button::RightThumb => Cmd::Walk,
                Button::North if self.walker.is_some() => Cmd::Walk,
                Button::LeftTrigger | Button::West => Cmd::ShiftDown,
                Button::RightTrigger | Button::East => Cmd::ShiftUp,
                Button::North => Cmd::Camera,
                Button::Select => Cmd::Recover,
                Button::DPadUp => Cmd::Lights,
                Button::DPadDown => Cmd::Map,
                Button::DPadLeft => Cmd::TimeOfDay,
                Button::DPadRight => Cmd::Rain,
                _ => continue,
            };
            cmds.push(c);
        }
        let mut p = Pad::default();
        for (id, gp) in g.gamepads() {
            if is_wheel(g, id) {
                continue;
            }
            let dz = |v: f32| if v.abs() < 0.12 { 0.0 } else { (v.abs() - 0.12) / 0.88 * v.signum() };
            // a little dead zone so a resting finger does not drag the brakes
            let trig = |b| gp.button_data(b).map_or(0.0, |d| ((d.value() - 0.04) / 0.96).max(0.0));
            p.throttle = p.throttle.max(trig(Button::RightTrigger2));
            p.brake = p.brake.max(trig(Button::LeftTrigger2));
            let s = dz(gp.value(Axis::LeftStickX));
            p.steer += s.abs().powf(1.5) * s.signum();
            p.handbrake |= gp.is_pressed(Button::South);
            p.horn |= gp.is_pressed(Button::LeftThumb);
            p.run |= gp.is_pressed(Button::LeftThumb) || trig(Button::RightTrigger2) > 0.5;
            p.look += Vec2::new(dz(gp.value(Axis::RightStickX)), dz(gp.value(Axis::RightStickY)));
            p.pan += Vec2::new(dz(gp.value(Axis::LeftStickX)), -dz(gp.value(Axis::LeftStickY)));
            p.zoom += trig(Button::RightTrigger2) - trig(Button::LeftTrigger2);
        }
        if let Some(w) = &wf {
            // the rim is linear over its whole turn: no stick curve, and it wins over sticks
            p.steer = w.steer;
            p.throttle = p.throttle.max(w.throttle);
            p.brake = p.brake.max(w.brake);
            p.handbrake |= w.held(wheel::WBtn::A);
            p.horn |= w.held(wheel::WBtn::Lsb);
            p.zoom += w.throttle - w.brake;
        }
        p.steer = p.steer.clamp(-1.0, 1.0);
        self.pad = p;
        for c in cmds {
            self.command(c);
        }
        for b in map_buttons {
            match b {
                Button::East | Button::DPadDown | Button::Start => self.toggle_map(),
                Button::South => {
                    if let Some(d) = self.map_data.clone() {
                        self.map.mark_centre(&d);
                        self.sfx(Sfx::UiTick);
                    }
                }
                Button::West => self.map.waypoint = None,
                Button::North => self.fast_travel(),
                Button::RightThumb | Button::LeftThumb => self.map_button(map::BTN_CENTRE),
                Button::Select => self.map_button(map::BTN_FIT),
                _ => {}
            }
        }
    }

    /// Simple driver for demo mode.
    fn autopilot(&self, s: &VehicleState, d: &Demo) -> Input {
        let n = self.world.centerline.len();
        // the point `o` on from here (a point-to-point road stops at its end)
        let at = |o: usize| self.world.centerline[if self.world.closed { (self.stage.idx + o) % n } else { (self.stage.idx + o).min(n - 1) }];
        let v = s.vel.length();
        // slow for the tightest corner coming up
        let mut target = d.speed;
        for k in (2..34).step_by(2) {
            let p = |o: usize| at(k + o);
            let (a, b) = ((p(4) - p(0)).normalize_or_zero(), (p(8) - p(4)).normalize_or_zero());
            let curv = a.cross(b).length() / 8.0;
            target = target.min((5.2 / curv.max(1e-4)).sqrt() + k as f32 * 0.25);
        }
        // and pull up at the end of a point-to-point road
        if !self.world.closed && self.stage.idx + 40 >= n {
            target = 0.0;
        }
        let look = 4 + (v * 0.4) as usize;
        let c = at(look);
        let local = s.rot.inverse() * (c - s.pos);
        let steer = ((local.x + (self.clock * 1.3).sin() * d.wander).atan2(-local.z) * 3.0 + (self.clock * 2.2).sin() * d.weave).clamp(-1.0, 1.0);
        let e = target - v;
        Input { throttle: (e * 0.4).clamp(0.0, 1.0), brake: (-e * 0.25).clamp(0.0, 1.0), steer, ..Default::default() }
    }

    fn frame(&mut self) {
        if self.thumbs_due.is_some_and(|t| self.clock > t) {
            self.thumbs_due = None;
            self.draw_thumbs();
        }
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.05);
        self.last = now;
        self.poll_pad();
        if self.map.open {
            let d = self.map_data();
            let p = self.vehicle.state().pos;
            let (w, h) = self.window_size();
            self.map.pad_pan = self.pad.pan;
            self.map.pad_zoom = self.pad.zoom;
            self.map.update(&d, Vec2::new(p.x, p.z), self.mouse, dt, w, h);
        }
        let worked = Instant::now();
        let (state, cam) = self.update(if self.paused || self.map.open { 0.0 } else { dt });
        let live = !self.paused && !self.map.open && self.screen == Screen::Playing && self.demo.is_none();
        self.wheel.set_force(if live { wheel::feedback(&state, self.pad.steer) } else { 0.0 });
        let (big, small) = if live { self.rumble.mix(&state, dt) } else { (0.0, 0.0) };
        self.rumble_taste = (self.rumble_taste - dt).max(0.0);
        let taste = if self.rumble_taste > 0.0 { 0.6 * rumble::LEVELS.len().min(self.rumble.level as usize + 1) as f32 / 4.0 } else { 0.0 };
        self.rumble.send(self.pads.as_mut(), big.max(taste), small.max(taste));
        if let Some(r) = self.renderer.as_mut() {
            r.game_ms = worked.elapsed().as_secs_f32() * 1000.0;
            r.render(&state, &cam);
            // the same numbers in apex_log.txt, so they can be sent without a screenshot
            if self.screen == Screen::Playing && self.demo.is_none() && self.perf_logged.elapsed().as_secs() >= 10 {
                self.perf_logged = Instant::now();
                startlog::line(&format!("{} {}%: {}", self.preset.name(), r.render_percent(), r.perf.lines().iter().map(|l| l.trim()).collect::<Vec<_>>().join(" | ")));
            }
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Advance everything by `dt` and set up the renderer for this frame.
    fn update(&mut self, dt: f32) -> (VehicleState, Camera) {
        // a nuclear cutscene runs on real time; the world crawls in slow motion while the warhead
        // arms, and stands still once it has gone off
        let cine = if self.screen == Screen::Playing { self.nuke_step(dt) } else { None };
        let vv = if self.screen == Screen::Playing && cine.is_none() { self.void_step(dt) } else { None };
        let dt = match &cine {
            Some(f) => dt * f.time_scale,
            None => dt,
        };
        let dt = dt * vv.as_ref().map_or(1.0, |v| v.scale);
        self.clock += dt;

        // ---- driver input: smooth the keyboard into something like a pedal; a pad is already smooth
        let k = &self.keys;
        self.throttle = approach(self.throttle, k.throttle as u8 as f32, 5.0, 8.0, dt);
        self.brake = approach(self.brake, k.brake as u8 as f32, 6.0, 10.0, dt);
        let steer_target = k.right as i32 as f32 - k.left as i32 as f32;
        self.steer = approach(self.steer, steer_target, 4.5, 7.0, dt);
        let mut input = Input {
            throttle: self.throttle.max(self.pad.throttle),
            brake: self.brake.max(self.pad.brake),
            // whichever is being turned further wins, so a wheel resting a hair off centre (or a
            // pad's stick) cannot lock the keyboard out, nor the keyboard the pad
            steer: if self.steer.abs() > self.pad.steer.abs() { self.steer } else { self.pad.steer },
            handbrake: (k.handbrake || self.pad.handbrake) as u8 as f32,
            shift_up: k.shift_up,
            shift_down: k.shift_down,
        };
        let horn = k.horn || self.pad.horn;
        self.keys.shift_up = false;
        self.keys.shift_down = false;
        if let Some(d) = &self.demo {
            input = self.void_autopilot(&self.vehicle.state()).unwrap_or_else(|| self.autopilot(&self.vehicle.state(), d));
        }
        // a battered car has less power and pulls to one side
        let d = self.damage;
        input.throttle *= 1.0 - 0.4 * smoothstep(0.15, 1.0, d.amount);
        input.steer = (input.steer + d.pull * PULL_STEER * smoothstep(0.2, 1.0, d.amount)).clamp(-1.0, 1.0);
        let in_menu = self.screen != Screen::Playing;
        if (self.stage.held() && self.mode == GameMode::TimeAttack && self.void.is_none()) || in_menu {
            input = Input { handbrake: 1.0, ..Default::default() };
        }
        if cine.is_some() || vv.as_ref().is_some_and(|v| v.lock) {
            input = Input::default();
        }
        // on foot the car stands with its handbrake on
        // and it stays put while the door is swinging
        if self.walker.is_some() || self.doors.swinging() {
            input = Input { handbrake: 1.0, ..Default::default() };
        }
        self.sync_walk_cursor();
        let horn = horn && !in_menu && self.walker.is_none();

        // ---- physics at 1 kHz
        let solids: Vec<(f32, f32, f32, f32)> = {
            let p = self.vehicle.state().pos;
            match &self.void {
                Some(v) => v.course.solids_near(&self.void_debris, p),
                None => self.world.solids_near(p.x, p.z).copied().collect(),
            }
        };
        let mut rivals = if in_menu { Vec::new() } else { self.solid_rivals() };
        let mut bumps = Vec::new();
        self.acc += dt;
        let mut steps = 0;
        // water level under (x, z) including the waves the GPU is drawing right now
        let wave_t = self.renderer.as_ref().and_then(|r| r.wave_clock());
        let wind = 1.6 + 0.9 * self.rain;
        let (world_ref, sea_ref) = (&self.world, &self.sea);
        let surface = move |x: f32, z: f32| {
            world_ref.still_water(x, z).map(|(l, d)| {
                let h = match wave_t {
                    Some(t) => {
                        let open = if l == crate::world::SEA_LEVEL && world_ref.coast.is_some() { 1.0 } else { 0.0 };
                        let a = render::ocean::ocean_amp(open, d);
                        sea_ref.height(Vec2::new(x, z), t, a) * wind
                    }
                    None => 0.0,
                };
                (l + h, d)
            })
        };
        while self.acc >= PHYSICS_DT && steps < 100 {
            match &self.void {
                Some(v) => self.vehicle.step(PHYSICS_DT, &input, &v.course),
                None => {
                    self.vehicle.step(PHYSICS_DT, &input, &self.world);
                    if !in_menu {
                        let sz = self.def.body.size;
                        self.float.step(&mut self.vehicle, &surface, PHYSICS_DT, sz, 0.45, false);
                    }
                }
            }
            self.vehicle.collide(solids.iter());
            for r in rivals.iter_mut() {
                r.pos += r.vel * PHYSICS_DT;
                r.cool -= PHYSICS_DT;
                if let Some(dv) = self.vehicle.collide_car(r.pos, r.rot, r.vel, r.half, r.mass, r.cool <= 0.0) {
                    // we saw it first: their share goes to their game, and one crash is one bounce
                    r.cool = BUMP_COOLDOWN;
                    bumps.push((r.id, dv));
                }
            }
            input.shift_up = false;
            input.shift_down = false;
            self.acc -= PHYSICS_DT;
            steps += 1;
        }
        if steps == 100 {
            self.acc = 0.0;
        }
        for r in &rivals {
            self.rival_cool.insert(r.id, r.cool);
        }
        let mut struck = None;
        for (id, dv) in bumps {
            if self.demo.is_some() {
                println!("crashed into {id} at {:.1} m/s, sent them {:.1} m/s", self.vehicle.state().vel.length(), dv.length());
            }
            // the Doomsday hitting anyone properly sets it off, and they go flying
            if self.driving_doomsday() && self.nuke.is_none() && dv.length() > 1.5 {
                struck = Some(id);
                self.net.bump(id, (dv.normalize_or_zero() + Vec3::Y * 0.8).normalize_or_zero() * 38.0);
            } else {
                self.net.bump(id, dv);
            }
        }
        if let Some(id) = struck {
            self.arm_nuke(Some(id));
        }
        let state = self.vehicle.state();
        self.vehicle.clear_events();
        if self.doors.step(dt) {
            self.change_seat();
        }
        // driving off slams the liftgate
        if self.walker.is_none() && state.vel.length() > 1.0 {
            self.set_trunk(false);
        }
        if let Some(w) = self.walker.as_mut() {
            let k = &self.keys;
            // the pad only drives him while the game itself has the screen
            let pad = if self.paused || self.map.open || self.screen != Screen::Playing { Pad::default() } else { self.pad };
            // the right stick swings the camera; `pan.y` is positive with the left stick pulled back
            w.look(pad.look.x * 2.8 * dt, -pad.look.y * 1.8 * dt);
            let fwd = (k.throttle as i32 as f32 - k.brake as i32 as f32 - pad.pan.y).clamp(-1.0, 1.0);
            let side = (k.right as i32 as f32 - k.left as i32 as f32 + pad.pan.x).clamp(-1.0, 1.0);
            let mv = walker::Move { fwd, side, run: self.mods.shift_key() || pad.run, jump: k.handbrake || pad.handbrake };
            let mv = if self.doors.swinging() { walker::Move::default() } else { mv };
            let hull = walker::Hull { pos: state.pos, rot: state.rot, half: Vec2::new(self.def.body.size[0], self.def.body.size[2]) * 0.5 };
            if dt > 0.0 {
                w.step(dt, mv, &self.world, Some(&hull));
            }
        }

        // ---- tyres mark the ground
        let pos = state.wheels.map(|w| w.pos);
        if let (Some(last), true, true) = (self.last_wheels, dt > 0.0, self.void.is_none()) {
            let f = state.rot * Vec3::NEG_Z;
            for (i, w) in state.wheels.iter().enumerate() {
                if w.on_ground {
                    let h = Vec2::from_angle(w.steer_angle).rotate(Vec2::new(f.x, f.z));
                    self.world.deform.stamp(&deform::Stamp { from: last[i], to: w.pos, heading: h, half_width: self.def.tires.width * 0.5, load: w.load, slip_speed: w.slip_speed, surface: w.surface, wet: self.wet, dt });
                }
            }
        }
        self.last_wheels = Some(pos);

        // ---- crash damage; a car stuck on its roof or side is put back on the road
        if state.impact > 3.0 && !in_menu {
            let before = self.damage.amount;
            let hit = ((state.impact - 3.0) / 32.0).min(0.6);
            self.damage.amount = (self.damage.amount + hit).min(1.0);
            if state.impact > self.damage.worst {
                self.damage.worst = state.impact;
                self.damage.angle = state.impact_at.x.atan2(-state.impact_at.z);
                self.damage.pull = steering_pull(state.impact_at, self.def.body.size[0]);
            }
            if before < 0.5 && self.damage.amount >= 0.5 {
                self.banner("HEAVY DAMAGE", 2.0, [1.0, 0.3, 0.25, 1.0]);
            }
        }
        let upright = (state.rot * Vec3::Y).y;
        // driven into the sea: the car is fished out and put back on the road
        let swamped = self.float.flood > 0.97 || state.pos.y < self.world.sea_level() - 3.0 && self.world.coast.is_some();
        // the car's wake and splash in the water
        if let Some(r) = self.renderer.as_mut() {
            let (wt, wd) = (r.wave_clock(), 1.6 + 0.9 * self.rain);
            let ww = state.wheels.map(|w| self.world.still_water(w.pos.x, w.pos.z).map_or(f32::NEG_INFINITY, |(l, d)| match wt {
                Some(t) => l + self.sea.height(Vec2::new(w.pos.x, w.pos.z), t, render::ocean::ocean_amp(if l == crate::world::SEA_LEVEL && self.world.coast.is_some() { 1.0 } else { 0.0 }, d)) * wd,
                None => l,
            }));
            r.wheel_water = ww;
        }
        if let Some((_, d)) = self.world.still_water(state.pos.x, state.pos.z) {
            if d > 0.08 && !in_menu {
                self.renderer_wake(state.pos.x, state.pos.z, (state.vel.length() / 9.0).clamp(0.0, 1.0), dt);
            }
        }
        if ((upright < 0.35 && state.vel.length() < 2.0) || swamped) && !in_menu && !self.paused {
            self.damage.stuck += dt;
            if self.damage.stuck > if swamped { 2.0 } else { 3.0 } {
                if swamped {
                    self.banner("SPLASHDOWN", 2.0, [0.4, 0.8, 1.0, 1.0]);
                }
                self.recover();
            }
        } else {
            self.damage.stuck = 0.0;
        }

        // ---- other players (on real time: the room carries on while we are paused)
        let lights = self.lights_on();
        let now = Instant::now();
        let net_dt = (now - self.net_last).as_secs_f32().min(0.25);
        self.net_last = now;
        self.net.tick(net_dt, &state, lights);
        self.net_events();

        // ---- weather
        self.rain = approach(self.rain, self.rain_on as u8 as f32, 0.25, 0.25, dt);
        let soak = if self.rain > self.wet { 0.07 } else { 0.02 };
        self.wet = approach(self.wet, self.rain, soak, soak, dt);
        self.world.wet = self.wet;
        self.flash *= (-7.0 * dt).exp();
        if self.rain > 0.7 {
            self.next_bolt -= dt;
            if self.next_bolt < 0.0 {
                self.next_bolt = 7.0 + 16.0 * self.rnd();
                // sound takes about 3 s a kilometre: a late clap is a distant one
                let delay = 0.8 + 3.5 * self.rnd();
                self.flash = (0.5 + 0.6 * self.rnd()) * if delay > 3.0 { 0.5 } else { 1.0 };
                self.thunder.push((delay, if delay > 3.0 { Sfx::ThunderFar } else { Sfx::Thunder }));
            }
        }
        // and further off still, behind the clouds, while it is raining at all
        if self.rain > 0.3 {
            self.next_rumble -= dt;
            if self.next_rumble < 0.0 {
                self.next_rumble = 14.0 + 26.0 * self.rnd();
                self.flash = self.flash.max(0.12 * self.rnd());
                let delay = 4.0 + 4.0 * self.rnd();
                self.thunder.push((delay, Sfx::ThunderFar));
            }
        }
        let mut due = Vec::new();
        self.thunder.retain_mut(|(t, s)| {
            *t -= dt;
            if *t <= 0.0 { due.push(*s); }
            *t > 0.0
        });
        for s in due {
            self.sfx(s);
        }

        // ---- stage
        let speed = state.vel.length();
        // free roam pays by the kilometre
        if self.mode == GameMode::FreeRoam && self.screen == Screen::Playing && !self.paused && self.demo.is_none() {
            self.career.km += speed.min(120.0) * dt / 1000.0;
            self.roam_m += speed.min(120.0) * dt;
            if self.roam_m >= 1000.0 {
                self.roam_m -= 1000.0;
                self.earn(ROAM_PER_KM);
                self.banner(&format!("+{}", render::hud::fmt_money(ROAM_PER_KM)), 1.5, [0.25, 0.95, 0.45, 1.0]);
            }
        }
        // a car only looked at in the garage goes back for one we own
        if self.screen != Screen::Garage && !self.owns(self.car_idx) && self.demo.is_none() {
            self.set_car(self.last_owned);
        }
        // out in the void the stage stands still
        let events = if self.void.is_some() { Vec::new() } else { self.stage.update(&self.world, state.pos, state.rot, speed, dt) };
        // free roam and the menus get no countdown, splits or calls
        let events = if self.mode == GameMode::FreeRoam || self.screen != Screen::Playing { Vec::new() } else { events };
        for e in events {
            let white = [0.95, 0.97, 1.0, 1.0];
            let green = [0.25, 0.95, 0.45, 1.0];
            match e {
                Event::Count(n) => {
                    self.banner(&n.to_string(), 0.8, [1.0, 0.66, 0.12, 1.0]);
                    self.sfx(Sfx::CountBeep);
                }
                Event::Go => {
                    self.banner("GO!", 1.2, green);
                    self.sfx(Sfx::CountGo);
                    if let Some(a) = self.audio.as_mut() { a.say(&["go"]); }
                }
                Event::LapStart => {}
                Event::Split(t) => {
                    let d = self.stage.delta();
                    let text = d.map_or(format!("SPLIT {:.1}", t), |d| format!("SPLIT {d:+.2}"));
                    self.banner(&text, 2.0, if d.is_some_and(|d| d > 0.0) { [1.0, 0.3, 0.25, 1.0] } else if d.is_some() { green } else { white });
                    self.sfx(Sfx::Checkpoint);
                }
                Event::Finish { time, record } => {
                    self.net.finished_lap(time);
                    let len = self.previews[self.stage_idx].1;
                    let run = self.career.finish(stages::STAGES[self.stage_idx].id, len, time);
                    let prize = stage_prize(len, record);
                    self.earn(prize + run.bonus);
                    self.banner(&format!("{}{}:{:05.2}   +{}", if record { "NEW BEST  " } else { "FINISH  " }, (time / 60.0) as u32, time % 60.0, render::hud::fmt_money(prize)), 4.0, if record { green } else { white });
                    if let (Some(m), true) = (run.medal, run.improved) {
                        self.banner(&format!("{} MEDAL   +{}", m.name(), render::hud::fmt_money(run.bonus)), 4.0, m.colour());
                    }
                    self.sfx(if record { Sfx::NewRecord } else { Sfx::Finish });
                    if let Some(a) = self.audio.as_mut() { a.say(if record { &["finish", "well_done"] } else { &["finish"] }); }
                }
                Event::Call(words) => {
                    if let Some(a) = self.audio.as_mut() { a.say(&words); }
                }
            }
        }

        // ---- the garage: its own car on its own floor, and a camera that walks round it
        let in_garage = self.screen == Screen::Garage;
        let mut show = None;
        if in_garage {
            let knob = self.tuning.then_some(self.tune_sel);
            let changed = knob != self.show_knob;
            self.show_knob = knob;
            show = Some(self.showroom.update(dt, knob, changed));
            self.cam_init = true;
        }

        self.garage_view = show;
        if show.is_some() {
            self.drag_decal();
        } else {
            self.decal_drag = None;
            self.decal_preview = None;
            self.garage_drag = None;
        }
        if let Some(rx) = &self.decal_pick {
            match rx.try_recv() {
                Ok(f) => {
                    self.decal_pick = None;
                    if let Some(f) = f {
                        self.import_decal(&f);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.decal_pick = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        // the decals on show: the car's own, less one being moved, plus where the dragged one would go
        let on_car: Vec<decals::Placed> = {
            let moving = match self.decal_drag {
                Some(DecalDrag::Move(i, _)) => Some(i),
                _ => None,
            };
            let list = self.decals.on(&self.car_key());
            list.iter().enumerate().filter(|(i, _)| Some(*i) != moving).map(|(_, p)| *p).chain(self.decal_preview).collect()
        };
        if let Some(r) = self.renderer.as_mut() {
            r.set_decals(&decal_list(&on_car));
        }

        // ---- camera: a slow orbit round the car behind the menus
        let cam = if let Some((_, c)) = show {
            c
        } else if self.screen != Screen::Playing {
            let a = self.clock * 0.12 + 2.2;
            let (r, side) = (6.8, 1.6);
            let focus = state.pos + Vec3::Y * 0.55;
            let mut eye = focus + Vec3::new(a.sin() * r, 1.5, a.cos() * r);
            eye.y = eye.y.max(self.world.height(eye.x, eye.z) + 0.5);
            self.cam_init = true;
            Camera { eye, target: focus + Vec3::new(a.cos(), 0.0, -a.sin()) * side, fov_y_deg: 46.0 }
        } else if let Some(f) = cine.as_ref().filter(|f| !f.game_cam) {
            self.cam_init = true;
            self.nuke_camera(f)
        } else if let Some((eye, target, fov)) = vv.as_ref().and_then(|v| v.cam) {
            self.cam_init = true;
            Camera { eye, target, fov_y_deg: fov }
        } else if let Some(w) = &self.walker {
            let (eye, target) = w.camera(&self.world);
            self.cam_init = true;
            Camera { eye, target, fov_y_deg: 62.0 }
        } else {
            self.camera(&state, dt)
        };
        let inside = self.camera == 3 && self.walker.is_none();
        let (night, lights) = (self.renderer.as_ref().map_or(0.0, |r| r.night()), self.lights_on());
        let (n, i) = (self.world.centerline.len(), self.stage.idx);
        let road = self.world.centerline.get(i).copied().unwrap_or(state.pos);
        let tunnel = self.world.tunnels.iter().any(|t| t.contains(i, n)) && (state.pos - road).length() < 8.0;
        let bridge = self.world.deck_height(state.pos.x, state.pos.z).is_some_and(|y| (state.pos.y - y).abs() < 2.0);
        let env = Env {
            rain: self.rain,
            wet: self.wet,
            night,
            inside: inside as u8 as f32,
            forest: self.world.forest(state.pos.x, state.pos.z),
            tunnel: tunnel as u8 as f32,
            bridge: bridge as u8 as f32,
            water: state.wheels.iter().filter(|w| self.world.still_water(w.pos.x, w.pos.z).is_some_and(|(l, _)| w.pos.y - 0.3 < l)).count() as f32 / 4.0,
            shore: if self.world.coast.is_some() { (1.0 - self.world.sea_dist(state.pos.x, state.pos.z) / 260.0).clamp(0.0, 1.0) } else { 0.0 },
        };
        if let Some(a) = self.audio.as_mut() {
            a.set_horn(horn);
            a.update(&state, &env);
        }

        // ---- hand everything to the renderer
        let menu = if (self.screen == Screen::Playing && self.paused) || self.screen == Screen::Settings {
            let rows = self
                .items()
                .iter()
                .map(|&i| {
                    let (label, value, adjust, desc) = self.item_text(i);
                    let panel = (i == Item::Updates).then(|| self.update_panel());
                    MenuRow { label: label.into(), value, adjust, desc: desc.into(), panel }
                })
                .collect();
            Some(MenuHud { title: if self.screen == Screen::Settings { "SETTINGS".into() } else { "PAUSED".into() }, sub: String::new(), rows, sel: self.menu_sel })
        } else {
            None
        };
        while let Ok((i, md)) = self.map_jobs.1.try_recv() {
            self.stage_maps[i] = Some(Arc::new(md));
            self.map_pending[i] = false;
        }
        let front = match self.screen {
            Screen::Title => Some(Front::Title),
            Screen::Home => Some(Front::Home {
                tiles: HOME_TILES.iter().map(|(t, s, c, i)| Tile { title: t.to_string(), sub: s.to_string(), color: *c, icon: *i }).collect(),
                sel: self.home_sel,
                sub: match self.net.room.as_deref().filter(|_| self.net.in_room()) {
                    Some(code) => format!("{}  \u{00b7}  {}  \u{00b7}  ROOM {code}", split_car_name(&self.def.name).0.to_uppercase(), stages::STAGES[self.stage_idx].name),
                    None => format!("{}  \u{00b7}  {}", split_car_name(&self.def.name).0.to_uppercase(), stages::STAGES[self.stage_idx].name),
                },
            }),
            Screen::Stages => Some(Front::Stages {
                detail: self.stage_detail,
                cards: stages::STAGES
                    .iter()
                    .zip(&self.previews)
                    .zip(&self.bests)
                    .enumerate()
                    .map(|(i, ((st, (outline, len)), best))| StageCard {
                        name: st.name.into(),
                        blurb: st.blurb.into(),
                        length: format!("{:.1} KM", len / 1000.0),
                        tod: st.tod,
                        rain: st.rain,
                        tarmac: st.tarmac_share(),
                        mud: st.mud_share(),
                        snow: st.snow,
                        sea: st.land.sea > 0.0,
                        open: st.open,
                        point: st.point,
                        best: best.map(render::hud::fmt_time),
                        outline: outline.clone(),
                        map: self.stage_maps[i].clone(),
                    })
                    .collect(),
                sel: self.stage_sel,
                current: self.stage_idx,
            }),
            Screen::Garage => Some(Front::Garage {
                cars: self.cars.iter().enumerate().map(|(i, (_, d))| CarCard { price: (!self.owns(i)).then_some(d.price), ..car_card(d) }).collect(),
                money: self.money,
                sel: self.car_idx,
                paints: PAINTS.iter().map(|(n, c)| Paint { color: to_srgb(c.unwrap_or(self.def.body.color)), name: n.to_uppercase() }).collect(),
                paint: self.paint,
                row: self.garage_row,
                decals: render::hud::DecalHud {
                    count: self.decals.images.len(),
                    max: decals::MAX_IMAGES,
                    drag: match (self.decal_drag, self.decal_preview, self.mouse) {
                        (Some(DecalDrag::New(t)), None, Some(m)) => Some((t.image, m.into())),
                        _ => None,
                    },
                    hint: if self.decal_drag.is_some() { 2 } else if !self.tuning && self.mouse.is_some_and(|m| self.hit_at(m).is_none()) && self.decal_under_mouse().is_some() { 1 } else { 0 },
                },
                tune: self.tuning.then(|| {
                    let vals = self.tune();
                    // wheels and springs come in pairs: point at the one on the side we can see
                    let st = show.map_or(state, |(s, _)| s);
                    let mut a = tuning::anchor(&self.def, self.tune_sel);
                    if a.x * (st.rot.inverse() * (cam.eye - st.pos)).x < 0.0 {
                        a.x = -a.x;
                    }
                    let part = st.pos + st.rot * a;
                    TuneHud {
                        car: split_car_name(&self.def.name).0.to_uppercase(),
                        rows: tuning::KNOBS
                            .iter()
                            .zip(&vals)
                            .map(|(k, &v)| TuneRow { name: k.name.to_uppercase(), low: k.low.into(), high: k.high.into(), help: k.help.into(), value: v })
                            .collect(),
                        steps: tuning::STEPS,
                        sel: self.tune_sel,
                        anchor: self.renderer.as_ref().and_then(|r| r.project(&cam, part)),
                    }
                }),
            }),
            Screen::Online => Some(Front::Online(self.online_hud())),
            Screen::Settings | Screen::Playing => None,
        };
        let tab = self.tab();
        // the update card stays out of the way while actually driving
        // and in Settings, where the Updates row says the same
        let driving = (self.screen == Screen::Playing && !self.paused) || self.screen == Screen::Settings;
        let have = update::current();
        let note = |headline: &str, detail: String, key: &str, action: &str, busy: bool| Some(UpdateNote { headline: headline.into(), detail, key: key.into(), action: action.into(), busy });
        let upd = match update::status() {
            _ if driving => None,
            update::Status::Available(n) => note("UPDATE NEEDED", format!("Build {n} is out. You have build {have}."), "U", "Download update", false),
            update::Status::Downloading(n) => note("DOWNLOADING UPDATE", format!("Build {n}. You can keep playing."), "", "", true),
            update::Status::Ready(n) => note("UPDATE READY", format!("Build {n} is downloaded."), "U", "Restart and install", false),
            update::Status::Failed(e) => note("UPDATE FAILED", e, "U", "Try again", false),
            _ => None,
        };
        let free = self.mode == GameMode::FreeRoam;
        // other players, solid in their own paint, with their names over them while driving
        let mut players = Vec::new();
        let mut names = Vec::new();
        for (_, rc, snap) in self.net.players(state.pos) {
            let Some(c) = snap else { continue };
            let (pos, rot) = c.pose();
            players.push(render::PlayerCar { pos, rot, color: self.paint_of(&rc.info), steer: c.steer, spin: c.spin, brake: c.flags & 1 != 0, reverse: c.gear < 0, headlights: c.flags & 2 != 0 });
            let d = pos.distance(cam.eye);
            if self.screen == Screen::Playing && d < 300.0 {
                names.push((pos + Vec3::Y * 1.6, rc.info.name.clone(), 1.0 - smoothstep(150.0, 300.0, d)));
            }
        }
        let fwd = {
            let f = state.rot * Vec3::NEG_Z;
            let l = (f.x * f.x + f.z * f.z).sqrt().max(1e-4);
            [f.x / l, f.z / l]
        };

        // ---- stage map: the trail, the way to the waypoint, and the map itself when open
        let car_xz = [state.pos.x, state.pos.z];
        if self.screen == Screen::Playing && dt > 0.0 && self.trail.last().is_none_or(|l| Vec2::from(*l).distance(Vec2::from(car_xz)) > 4.0) {
            if self.trail.len() >= 6000 {
                self.trail.drain(..1000);
            }
            self.trail.push(car_xz);
        }
        let mut objective = String::new();
        if free && self.screen == Screen::Playing && self.void.is_none() {
            let pos = self.walker.as_ref().map_or(state.pos, |w| w.pos);
            objective = self.delivery_step(pos, if self.paused || self.map.open { 0.0 } else { dt });
        }
        let (mut map_frame, mut route_pts, mut waypoint) = (None, Vec::new(), None);
        if let (Some(wp), Some(d)) = (self.map.waypoint, self.map_data.clone()) {
            let n = d.road.len().max(1);
            let car = Vec2::from(car_xz);
            let car_idx = if Vec2::from(d.road[self.stage.idx % n]).distance(car) < 40.0 { self.stage.idx % n } else { d.nearest(car).map_or(0, |(i, _)| i) };
            let (steps, dir) = d.route(car_idx, wp, free);
            let near = Vec2::from(d.road[wp % n]).distance(car) < 14.0;
            if near && !self.map.open && self.screen == Screen::Playing {
                self.map.waypoint = None;
                self.banner("WAYPOINT REACHED", 1.6, [0.25, 0.70, 1.0, 1.0]);
                self.sfx(Sfx::Checkpoint);
            } else {
                route_pts = (0..=steps).step_by(2).map(|s| d.road[(car_idx as i32 + dir * s as i32).rem_euclid(n as i32) as usize]).collect();
                waypoint = Some((d.road[wp % n], steps as f32 * d.step_len()));
            }
        }
        // with no waypoint of the player's own, the minimap points at the delivery
        if waypoint.is_none() && free && self.screen == Screen::Playing
            && let Some(t) = self.deliveries.as_ref().and_then(|d| d.target())
        {
            let here = self.walker.as_ref().map_or(state.pos, |w| w.pos);
            waypoint = Some((t.at, Vec2::new(here.x, here.z).distance(Vec2::from(t.at))));
        }
        if self.map.open {
            let d = self.map_data();
            let n = d.road.len().max(1);
            let car = Vec2::from(car_xz);
            let car_idx = if Vec2::from(d.road[self.stage.idx % n]).distance(car) < 40.0 { self.stage.idx % n } else { d.nearest(car).map_or(0, |(i, _)| i) };
            let ghost = self.stage.ghost().filter(|_| !free).map(|(p, _)| [p.x, p.z]);
            map_frame = Some(render::hud::MapFrame {
                route: self.map.waypoint.map(|wp| d.route(car_idx, wp, free)),
                data: d,
                center: self.map.center.into(),
                zoom: self.map.zoom,
                anim: self.map.anim,
                follow: self.map.follow,
                hover: self.map.hover,
                mouse: self.mouse.map(|m| m.into()),
                waypoint: self.map.waypoint,
                car: car_xz,
                fwd,
                car_idx,
                ghost,
                others: self.net.cars().iter().map(|c| { let p = c.pose().0; [p.x, p.z] }).collect(),
                trail: self.trail.clone(),
                free,
                // (0: a point-to-point stage, run once rather than in laps)
                lap: if self.stage.closed() { self.stage.lap } else { 0 },
                time: self.stage.time,
                best: self.stage.best_time(),
                progress: self.stage.progress(),
            });
        }
        let music = self.music_hud();
        // ---- the strike and its cutscene for the renderer
        let mut nuke_fx = render::NukeFx::default();
        let mut cine_hud = None;
        let mut pulled = None;
        self.nuke_puffs.clear();
        if let (Some(f), Some(n)) = (&cine, &self.nuke) {
            use render::blast::{self, BEAM, BLACK, CALL, HOLE, IMPACT, PULL, RESTORE};
            let t = f.t;
            let world = &self.world;
            let site = &n.site;
            let bomb = if n.ours { state.pos } else { n.by.and_then(|id| self.net.bodies().into_iter().find(|b| b.0 == id)).map_or(site.o, |b| b.2.pose().0) };
            blast::puffs(site, t, bomb, cam.eye, &|x, z| world.height(x, z), &mut self.nuke_puffs);
            let (fire, fire_r, light_1km) = site.light(t);
            let (tint, tint_k) = site.tint(t);
            // our car dragged in; gone once it is through
            let (pp, pr, gone) = blast::pull(t, site, state.pos, state.rot);
            let swallowed = (PULL..BLACK + 0.3).contains(&t) && gone;
            if (PULL..BLACK + 0.3).contains(&t) {
                pulled = Some((pp, pr));
            }
            nuke_fx = render::NukeFx {
                fire,
                fire_r,
                light_1km,
                light_here: light_1km * (1000.0 / fire.distance(cam.eye).max(300.0)).powi(2).min(3.0) * 0.12,
                whiteout: f.whiteout,
                fringe: f.fringe,
                grain: f.grain,
                fade: f.fade,
                armed: f.armed,
                haze_clear: if t > blast::RISE { 0.3 } else { 0.0 },
                hide_car: swallowed,
                hole_r: site.horizon(t),
                lens: f.lens,
                bubble_r: site.bubble(t),
                ripple: f.ripple,
                swirl: f.swirl,
                pull_blur: f.pull_blur,
                consume: f.consume,
                tint,
                tint_k,
            };
            let clock = |secs: f32| format!("{:02}:{:05.2}", (secs / 60.0) as u32, secs % 60.0);
            let alert = if t < CALL {
                "STRIKE AUTHORISED"
            } else if t < IMPACT {
                "ORBITAL STRIKE INBOUND"
            } else if t < HOLE {
                "CORE BREACH"
            } else {
                "GRAVITATIONAL ANOMALY"
            };
            let caption = if t < CALL {
                String::new()
            } else if t < IMPACT {
                format!("IMPACT IN  {}", clock(IMPACT - t))
            } else if t < HOLE {
                format!("CORE BREACH  +{}", clock(t - IMPACT))
            } else if t < PULL {
                format!("SINGULARITY  \u{00b7}  HORIZON {:.0} M", site.horizon(t))
            } else {
                format!("DISTANCE TO HORIZON  {:.0} M", (pp.distance(site.core(t)) - site.horizon(t)).max(0.0))
            };
            let words = f.title < 0.05 && t < BLACK - 0.4;
            cine_hud = Some(render::hud::CineHud {
                bars: f.bars,
                countdown: (BEAM - t).max(0.0),
                countdown_a: f.countdown,
                title: "EVENT HORIZON".into(),
                sub: n.sub.clone(),
                title_a: f.title,
                title_scale: f.title_scale,
                caption,
                caption_a: if words && t >= CALL { 1.0 } else { 0.0 },
                skip: t > CALL + 0.4 && t < BLACK - 0.6 && f.fade < 0.05,
                alert: alert.into(),
                alert_a: if words { 1.0 } else { 0.0 } * (1.0 - (t >= RESTORE) as u8 as f32),
                accent: [0.62, 0.35, 1.0],
            });
        }
        // ---- the void: debris, the white hole, the core, the guide down
        if let (Some(vv), Some(v)) = (&vv, &self.void) {
            v.course.puffs(v.t, &self.void_debris, cam.eye, &mut self.nuke_puffs);
            match v.phase {
                VoidPhase::Arrive => v.course.arrive_puffs(v.pt, &mut self.nuke_puffs),
                VoidPhase::Leave if v.pt < void::SUCK => void::suck_puffs(v.course.core(), cam.eye, v.pt, &mut self.nuke_puffs),
                VoidPhase::Leave => void::descent_puffs(v.home, v.pt, &mut self.nuke_puffs),
                VoidPhase::Drive => {}
            }
            nuke_fx.fade = vv.fade;
            nuke_fx.whiteout = vv.whiteout;
            nuke_fx.grain = 0.035;
            nuke_fx.hide_car = vv.hide;
            if let Some(f) = vv.fx {
                nuke_fx.fire = f.at;
                nuke_fx.swirl = f.swirl;
                nuke_fx.pull_blur = f.pull_blur;
                nuke_fx.consume = f.consume;
                nuke_fx.bubble_r = f.bubble_r;
                nuke_fx.ripple = f.ripple;
                nuke_fx.fringe = f.fringe;
                nuke_fx.grain = 0.04;
            }
            if let Some(p) = vv.pose {
                pulled = Some(p);
            }
            if vv.bars > 0.01 {
                cine_hud = Some(render::hud::CineHud {
                    bars: vv.bars,
                    countdown: 0.0,
                    countdown_a: 0.0,
                    title: String::new(),
                    sub: String::new(),
                    title_a: 0.0,
                    title_scale: 1.0,
                    caption: vv.caption.clone(),
                    caption_a: vv.bars,
                    skip: v.phase == VoidPhase::Arrive && v.pt > 1.0,
                    alert: String::new(),
                    alert_a: 0.0,
                    accent: [0.35, 0.75, 1.0],
                });
            }
        }
        // frost the game behind the menus, but not where the scene is the point: the title,
        // the main menu and the garage, where you look at the car
        let blur = match self.screen {
            Screen::Title | Screen::Garage | Screen::Home => 0.0,
            Screen::Playing => (self.paused || self.controls_open() || self.map.open) as u8 as f32,
            _ => 1.0,
        };
        let offer = self.focus().filter(|_| self.screen == Screen::Playing && !self.paused && !self.map.open && !self.doors.swinging());
        if let Some(r) = self.renderer.as_mut() {
            r.fx = render::SceneFx { rain: if self.void.is_some() { 0.0 } else { self.rain }, wet: self.wet, flash: self.flash, lights, inside: inside && cine.is_none(), cam_vel: if self.paused || self.screen != Screen::Playing || cine.is_some() || vv.as_ref().is_some_and(|v| v.lock) { Vec3::ZERO } else { state.vel }, nuke: nuke_fx };
            std::mem::swap(&mut r.blast, &mut self.nuke_puffs);
            r.hud_mut().cine = cine_hud.clone();
            // the ghost and other players go down the same path
            r.others.clear();
            r.set_doors(self.doors.door_open(), self.doors.gate_open());
            // getting in or out: where Theo is, in the van's own frame
            let (at, back) = (state.pos, state.rot.inverse());
            r.climb = self.doors.climb().map(|(sat, near, hand)| {
                let feet = self.walker.as_ref().map(|w| back * (w.pos - at));
                render::figure::Climb { sat, near, hand, from: feet, door: self.doors.door_open() }
            });
            let carrying = self.in_hands;
            let gate = self.doors.gate_open();
            let lid = self.walker.as_ref().filter(|w| gate > 0.0 && gate < 1.0 && doors::behind(state.pos, state.rot, Vec2::new(self.def.body.size[0], self.def.body.size[2]) * 0.5, w.pos)).map(|_| {
                // the middle of its lower edge, swinging about the top
                let eye = render::driver_eye(&self.def);
                let body = |h: f32, d: f32| Vec3::new(0.0, eye.y + h - 1.33, eye.z + d - 2.30);
                let hinge = body(1.66, 4.60);
                let edge = hinge + Quat::from_rotation_x(-1.45 * gate) * (body(0.78, 4.84) - hinge);
                (state.pos + state.rot * edge, (4.0 * gate * (1.0 - gate)).powf(0.3))
            });
            r.walker = self.walker.as_ref().filter(|_| !self.doors.swinging()).map(|w| render::figure::Pose { pos: w.pos, yaw: w.yaw, stride: w.stride, speed: w.speed, grounded: w.grounded, idle: w.idle, carrying, reach: lid });
            if let Some(g) = self.stage.ghost().filter(|_| !free) {
                r.others.push(g);
            }
            let mut tags: Vec<_> = names.into_iter().filter_map(|(p, n, a)| r.project(&cam, p).map(|sp| (sp, n, a))).collect();
            // a marker over the pickup, or the door the parcel is for, once it is near
            let marked = self.deliveries.as_ref().filter(|_| free && self.screen == Screen::Playing).and_then(|d| match d.phase {
                delivery::Phase::Carrying { .. } => d.current().and_then(|j| j.door).map(|at| (at, "DOOR")),
                delivery::Phase::Idle => d.current().map(|j| (j.from.at, "PICK UP")),
            });
            if let Some(([x, z], label)) = marked {
                let here = self.walker.as_ref().map_or(state.pos, |w| w.pos);
                let away = Vec2::new(here.x - x, here.z - z).length();
                if away < 150.0
                    && let Some(sp) = r.project(&cam, Vec3::new(x, self.world.ground_y(x, z) + 2.6, z))
                {
                    tags.push((sp, format!("{label}  {away:.0} M"), 1.0));
                }
            }
            r.hud_mut().tags = tags;
            // the prompt for whatever is in reach on foot, with that part of the van outlined
            let near = offer.and_then(|spot| {
                let panel = if spot.action == prompts::Action::Door { render::Panel::Door } else { render::Panel::Gate };
                let outline: Option<Vec<[f32; 2]>> = r.panel_outline(panel).into_iter().map(|v| r.project(&cam, state.pos + state.rot * v)).collect();
                let at = r.project(&cam, spot.anchor)?;
                let cap = self.pad_cap.unwrap_or(render::hud::prompt::Cap::Key);
                Some(render::hud::prompt::Prompt { at, cap, label: spot.label, outline: outline.unwrap_or_default(), time: self.clock })
            });
            r.hud_mut().prompt = near;
            r.players = players;
            r.damage = [self.damage.amount, self.damage.angle];
            r.sync_ground(&mut self.world.deform, state.pos);
            r.set_hud_input(input.throttle, input.brake, input.steer);
            r.set_debug(self.debug);
            r.set_ui_blur(blur);
            r.set_garage(in_garage);
            r.hud_mut().music = music;
            let hd = r.hud_mut();
            hd.mode = self.hud_mode;
            hd.free_roam = free;
            hd.on_foot = self.walker.is_some();
            hd.void = self.void.as_ref().map(|v| v.course.core().distance(state.pos) - void::CORE_R);
            hd.car_xz = [state.pos.x, state.pos.z];
            hd.fwd = fwd;
            hd.map = map_frame;
            hd.route = route_pts;
            hd.waypoint = waypoint;
            hd.objective = objective;
            let h = r.stage_hud();
            h.time = self.stage.time;
            h.best = self.stage.best_time();
            h.delta = self.stage.delta();
            h.lap = if self.stage.closed() { self.stage.lap } else { 0 };
            h.progress = self.stage.progress();
            h.note = self.stage.upcoming().filter(|(_, d)| *d < 190.0).map(|(n, d)| (n.side, n.sev, n.text.clone(), d));
            // a point-to-point stage is over at the finish: say how to run it again
            let done = !self.stage.closed() && !self.stage.running() && self.stage.progress() >= 1.0 && self.mode == GameMode::TimeAttack;
            h.status = if self.muted { "MUTED".into() } else if done { "STAGE COMPLETE  \u{00b7}  ENTER TO RUN IT AGAIN".into() } else { String::new() };
            h.menu = menu;
            h.front = front;
            h.tab = tab;
            h.money = tab.map(|_| render::hud::fmt_money(self.money));
            h.console = self.console.clone().map(|line| (line, self.console_log.clone()));
            h.update = upd;
        }
        self.mouse_hover();
        self.update_cursor();
        // in the garage the car to draw is the one standing in it
        // dragged towards the hole: the whole car, wheels and all, moved and tumbled as one
        let state = match pulled {
            Some((p, r)) => {
                let mut st = state;
                let m = r * state.rot.inverse();
                for w in st.wheels.iter_mut() {
                    w.pos = p + m * (w.pos - state.pos);
                }
                st.pos = p;
                st.rot = r;
                st
            }
            None => state,
        };
        (show.map_or(state, |(s, _)| s), cam)
    }

    fn camera(&mut self, s: &VehicleState, dt: f32) -> Camera {
        // looking around: follows the mouse while held, swings back once you let go
        self.since_drag += dt;
        if let Some(d) = &self.demo {
            self.look = d.look;
        } else if self.pad.look != Vec2::ZERO {
            let want = Vec2::new(self.pad.look.x * 2.8, self.pad.look.y * 0.7);
            self.look = self.look.lerp(want, 1.0 - (-9.0 * dt).exp());
        } else if !self.dragging && self.since_drag > 0.25 {
            // come home the short way round
            self.look.x = wrap(self.look.x);
            self.look *= (-4.5 * dt).exp();
        }

        let speed = s.vel.length();
        // knocks and rough ground shake the view
        let bumps: f32 = s.wheels.iter().map(|w| w.susp_vel.abs()).sum::<f32>() * 0.25;
        self.shake = (self.shake * (-5.0 * dt).exp()).max((s.impact * 0.06).min(0.5)).max((bumps * 0.012).min(0.03));
        let t = self.clock;
        let jolt = Vec3::new((t * 47.0).sin() + (t * 31.0).sin(), (t * 53.0).sin() + (t * 37.0).sin(), 0.0) * self.shake * 0.5;

        // pushed back by the throttle, forward by the brakes, outwards by a corner
        if self.cam_init {
            (self.view_sway, self.view_vel, self.view_turn) = (Vec3::ZERO, s.vel, 0.0);
        }
        let push = if dt > 0.0 { (s.rot.inverse() * (s.vel - self.view_vel) / dt).clamp(Vec3::splat(-12.0), Vec3::splat(12.0)) } else { Vec3::ZERO };
        self.view_vel = s.vel;
        self.view_sway += (-push * 0.006 - self.view_sway) * (1.0 - (-5.0 * dt).exp());
        let steer = (s.wheels[0].steer_angle + s.wheels[1].steer_angle) * 0.5;
        self.view_turn += (steer * (speed / 8.0).min(1.0) - self.view_turn) * (1.0 - (-4.0 * dt).exp());

        if self.camera >= 2 {
            let eye_b = if self.camera == 2 { render::hood_eye(&self.def) } else { render::driver_eye(&self.def) };
            let cockpit = self.camera == 3;
            // from the seat he turns his head into the corner and sways with the van
            let turn = self.view_turn * if cockpit { 0.55 } else { 0.2 };
            let sway = if cockpit { Vec3::new(self.view_sway.x, 0.0, self.view_sway.z).clamp_length_max(0.06) } else { Vec3::ZERO };
            let pitch = self.look.y - if cockpit { 0.07 } else { 0.03 } + if cockpit { sway.z * 0.4 } else { 0.0 };
            let dir = Quat::from_rotation_y(-self.look.x - turn) * Quat::from_rotation_x(pitch.clamp(-0.9, 0.9)) * Vec3::NEG_Z;
            self.cam_init = false;
            let eye = s.pos + s.rot * (eye_b + sway + jolt * 0.06);
            return Camera { eye, target: eye + s.rot * (dir + jolt * 0.02) * 10.0, fov_y_deg: 64.0 + (speed * 0.12).min(10.0) };
        }

        // chase: hangs behind the direction of travel, so you can see a slide happening
        let far = self.camera == 1;
        let mut want = heading(s.rot);
        let fwd_speed = s.vel.dot(s.rot * Vec3::NEG_Z);
        if fwd_speed > 4.0 {
            let travel = (-s.vel.x).atan2(-s.vel.z);
            want += wrap(travel - want).clamp(-0.9, 0.9) * 0.45;
        }
        if self.cam_init {
            self.cam_yaw = want;
        }
        self.cam_yaw += wrap(want - self.cam_yaw) * (1.0 - (-4.5 * dt).exp());
        let yaw = self.cam_yaw - self.look.x;
        let pitch = (if far { 0.24 } else { 0.22 } - self.look.y).clamp(-0.05, 1.3);
        let back = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
        // it falls back a little as the van pulls away and closes up under braking
        let dist = if far { 9.5 } else { 5.9 } + (speed * 0.03).min(1.6) + (self.view_sway.z * 9.0).clamp(-0.5, 0.6);
        // ride the terrain gently instead of copying every bounce
        if self.cam_init {
            self.cam_y = s.pos.y;
            self.cam_init = false;
        }
        self.cam_y += (s.pos.y - self.cam_y) * (1.0 - (-14.0 * dt).exp());
        let focus = Vec3::new(s.pos.x, self.cam_y, s.pos.z) + Vec3::Y * 0.75;
        // steer clear of trunks when the view is swung round
        let mut eye = focus + back * dist;
        for &(x, z, r, top) in self.world.solids_near(eye.x, eye.z) {
            if top < eye.y - 0.3 {
                continue;
            }
            let d = Vec2::new(eye.x - x, eye.z - z);
            let keep = r + 0.55;
            if d.length() < keep {
                let out = d.normalize_or_zero() * keep;
                eye.x = x + out.x;
                eye.z = z + out.y;
            }
        }
        eye.y = eye.y.max(self.world.height(eye.x, eye.z) + 0.6);
        let ahead = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
        // and looks a little way into the corner
        let into = Vec3::new(yaw.cos(), 0.0, -yaw.sin()) * self.view_turn * 2.2;
        Camera { eye: eye + jolt * 0.35, target: focus + into + ahead * 3.0 + Vec3::Y * 0.25 + jolt * 0.2, fov_y_deg: 58.0 + (speed * 0.22).min(16.0) }
    }

    /// Run the demo drive and save the picture.
    fn run_demo(&mut self, d: Demo) {
        if d.nuke.is_some() {
            let _ = self.unlock_doomsday();
        }
        if let Some(f) = &d.decal {
            // on the car's left door and bonnet, aimed at from outside
            self.import_decal(std::path::Path::new(f));
            let key = self.car_key();
            for (o, dir, size) in [(Vec3::new(-3.0, 0.05, 0.0), Vec3::X, 0.75), (Vec3::new(0.0, 3.0, -1.2), Vec3::NEG_Y, 0.5)] {
                if let Some((p, n)) = self.renderer.as_ref().and_then(|r| r.pick_body(o, dir)) {
                    self.decals.on_mut(&key).push(decals::Placed { image: 0, pos: p.to_array(), normal: n.to_array(), angle: 0.0, size });
                }
            }
            self.draw_thumbs();
        }
        if let Some(v) = d.damage {
            self.damage = Damage { amount: v.x, angle: v.y, worst: 99.0, pull: if v.y.abs() > 0.3 { v.y.signum() } else { 0.0 }, stuck: 0.0 };
        }
        if let Some(r) = self.renderer.as_mut() {
            r.set_controls_visible(false);
            r.set_tod(self.tod);
        }
        if let Some(at) = d.at {
            let i = (at.clamp(0.0, 0.999) * self.world.centerline.len() as f32) as usize;
            let (p, r) = self.pose_for(i);
            self.place(p, r);
            self.stage.idx = i;
        }
        if d.walk {
            self.change_seat();
            // --speed 0 stands still; --look swings the camera round; --wander sets its distance
            self.keys.throttle = d.speed > 0.0;
            if let Some(w) = self.walker.as_mut() {
                w.cam_yaw += d.look.x;
                w.cam_pitch -= d.look.y;
                if d.wander > 0.0 {
                    w.cam_dist = d.wander;
                }
            }
        }
        if d.trunk {
            self.set_trunk(true);
            // and stand behind it
            let st = self.vehicle.state();
            let back = st.pos + st.rot * Vec3::new(-0.3, 0.0, self.def.body.size[2] * 0.5 + 1.0);
            if let Some(w) = self.walker.as_mut() {
                w.pos = Vec3::new(back.x, self.world.ground_y(back.x, back.z), back.z);
            }
        }
        if d.door {
            self.doors.hold_open();
        }
        // online: get into the room and give the other cars a few seconds to show up
        let online = d.net.is_some();
        if let Some(code) = d.net.clone() {
            self.go_online(code);
            let t0 = Instant::now();
            while t0.elapsed().as_secs_f32() < 4.0 && self.net.active() {
                self.update(1.0 / 60.0);
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        }
        if let Some(f) = d.waypoint {
            let data = self.map_data();
            self.map.waypoint = Some((f.clamp(0.0, 0.999) * data.road.len() as f32) as usize);
        }
        let mut worst = (0.0f32, 0.0f32);
        let (mut hits, mut air) = (0, 0.0f32);
        let steps = (d.secs * 60.0) as i32;
        let mut view = None;
        for i in 0..steps {
            if online {
                // keep to real time so the other cars move at their real speed
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            let (s, cam) = self.update(1.0 / 60.0);
            if s.impact > 0.5 { hits += 1; }
            if s.wheels.iter().all(|w| !w.on_ground) { air += 1.0 / 60.0; }
            worst.0 = worst.0.max(s.speed_kmh);
            worst.1 = worst.1.max(1.0 - (s.rot * Vec3::Y).y);
            if let Some(r) = self.renderer.as_mut() {
                r.step_effects_dt(&s, 1.0 / 60.0);
                if i > steps - 30 {
                    let _ = r.capture(&s, &cam);
                }
            }
            view = Some((s, cam));
        }
        if let Some(nt) = d.nuke {
            self.arm_nuke(None);
            let n = (nt.min(render::blast::LENGTH - 0.05) * 60.0).round() as i32;
            let every = (60.0 / d.clip_fps).round().max(1.0) as i32;
            let mut k = 0;
            if let Some(dir) = &d.clip {
                let _ = std::fs::create_dir_all(dir);
            }
            for i in 0..n {
                let (s, cam) = self.update(1.0 / 60.0);
                if let (Some(dir), Some(r)) = (&d.clip, self.renderer.as_mut()) {
                    if i % every == 0 {
                        let (w, h, px) = r.capture(&s, &cam);
                        png::write(&format!("{dir}/f{k:04}.png"), w, h, &px);
                        k += 1;
                    }
                }
                view = Some((s, cam));
            }
            println!("cutscene at {nt:.2}s ({k} clip frames)");
        }
        if let Some(vt) = d.void {
            self.enter_void();
            if let Some(k) = d.void_at {
                let k = k.min(self.void.as_ref().map_or(0, |v| v.course.pts.len() - 2));
                if let Some(v) = self.void.as_mut() {
                    v.phase = VoidPhase::Drive;
                    v.pt = 0.0;
                    v.cues = 0;
                    v.t = 30.0;
                    v.best = k;
                }
                let (p, r) = self.void.as_ref().unwrap().course.pose_at(k);
                self.place(p + Vec3::Y * 0.3, r);
                self.vehicle.launch(r * Vec3::NEG_Z * 22.0);
            }
            if d.void_leave {
                let st = self.vehicle.state();
                if let Some(v) = self.void.as_mut() {
                    v.from = (st.pos, st.rot);
                    v.phase = VoidPhase::Leave;
                    v.pt = 0.0;
                    v.cues = 0;
                }
            }
            for _ in 0..(vt * 60.0).round() as i32 {
                let (s, cam) = self.update(1.0 / 60.0);
                if let Some(r) = self.renderer.as_mut() {
                    r.step_effects_dt(&s, 1.0 / 60.0);
                }
                view = Some((s, cam));
            }
            let p = self.vehicle.state().pos;
            println!("void {vt:.2}s: {:?} at {p:.0}, core {:.0} m away", self.void.as_ref().map(|v| v.phase), self.void.as_ref().map_or(0.0, |v| v.course.core().distance(p)));
        }
        if d.menu {
            self.paused = true;
            view = Some(self.update(0.0));
        }
        if let Some(z) = d.map {
            let data = self.map_data();
            self.toggle_map();
            let (w, h) = self.window_size();
            if z <= 0.0 {
                self.map.fit(&data, w, h);
            } else {
                self.map.zoom_by(z / self.map.zoom.max(1e-4), None, w, h);
            }
            for _ in 0..60 {
                let p = self.vehicle.state().pos;
                self.map.update(&data, Vec2::new(p.x, p.z), self.mouse, 1.0 / 60.0, w, h);
                view = Some(self.update(0.0));
            }
        }
        if self.screen != Screen::Playing || self.paused {
            // long enough for the menu's entrance to finish; the HUD only moves when it is drawn
            for _ in 0..90 {
                view = Some(self.update(1.0 / 60.0));
                if let (Some((s, cam)), Some(r)) = (view.as_ref(), self.renderer.as_mut()) {
                    r.capture(s, cam);
                }
            }
        }
        let Some((s, cam)) = view else { return };
        println!("drove {:.0}s: at {:.0}% of lap {}, time {:.1}, top {:.0} km/h, tilt {:.2}, hits {hits}, airborne {air:.2}s", d.secs, self.stage.progress() * 100.0, self.stage.lap, self.stage.time, worst.0, worst.1);
        if let Some(r) = self.renderer.as_mut() {
            let (w, h, px) = r.capture(&s, &cam);
            png::write(&d.shot, w, h, &px);
        }
    }
}

/// Wrap an angle to -PI..PI.
fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

impl ApplicationHandler for Game {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Apex Rally").with_inner_size(winit::dpi::LogicalSize::new(1600.0, 900.0)).with_window_icon(app_icon());
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            // the exe's own icon (build.rs), at whatever size the taskbar wants
            match winit::window::Icon::from_resource(1, None) {
                Ok(big) => attrs.with_taskbar_icon(Some(big)),
                Err(_) => attrs.with_taskbar_icon(app_icon()),
            }
        };
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        self.window = Some(window);
        startlog::line("window open, starting graphics");
        self.build_renderer();
        startlog::line("graphics ready");
        if let Some(mut s) = self.splash.take() {
            s.close();
        }
        if let Some(d) = self.demo.clone() {
            self.run_demo(d);
            el.exit();
            return;
        }
        self.last = Instant::now();
    }

    /// Keep frames coming even if a redraw request gets lost. On Windows a request made while a
    /// frame is still being handled can be swallowed when that frame blocks for a while (picking a
    /// car rebuilds its meshes and restarts the audio stream), and nothing asked for another one
    /// until a resize repainted the window: the game looked frozen.
    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let (DeviceEvent::MouseMotion { delta }, true) = (&event, self.walk_grab) {
            if let Some(w) = self.walker.as_mut() {
                w.look(delta.0 as f32 * 0.004, delta.1 as f32 * 0.003);
            }
            return;
        }
        if let (DeviceEvent::MouseMotion { delta }, true) = (event, self.dragging) {
            self.look.x += delta.0 as f32 * 0.005;
            self.look.y = (self.look.y + delta.1 as f32 * -0.004).clamp(-1.0, 0.35);
            self.since_drag = 0.0;
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(s.width, s.height);
                }
            }
            WindowEvent::Focused(false) => {
                // never leave a key stuck down after alt-tab
                self.keys = Keys::default();
                self.map.keys = [false; 6];
                self.map.press = None;
                self.dragging = false;
                self.release_cursor();
                self.walk_grab = false;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = Vec2::new(position.x as f32, position.y as f32);
                if let (Some((start, last)), true) = (self.garage_drag, self.screen == Screen::Garage) {
                    let d = p - last;
                    self.showroom.turn(d.x, d.y);
                    self.garage_drag = Some((start, p));
                }
                if let (true, Some(last), Some((start, dragged))) = (self.map.open, self.mouse, self.map.press) {
                    let moved = dragged || p.distance(start) > 5.0;
                    self.map.press = Some((start, moved));
                    if moved {
                        self.map.pan_px(p - last);
                    }
                }
                self.mouse = Some(p);
            }
            WindowEvent::MouseWheel { delta, .. } if self.map.open => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
                };
                let (w, h) = self.window_size();
                self.map.zoom_by(1.25f32.powf(dy.clamp(-4.0, 4.0)), self.mouse, w, h);
            }
            WindowEvent::MouseInput { state, button, .. } if self.map.open => match (button, state) {
                (MouseButton::Left, ElementState::Pressed) => self.map.press = self.mouse.map(|m| (m, false)),
                (MouseButton::Left, ElementState::Released) => {
                    let dragged = self.map.press.is_some_and(|(_, d)| d);
                    self.map.press = None;
                    if !dragged {
                        match self.mouse.and_then(|p| self.hit_at(p)) {
                            Some(Hit::Map(id)) => self.map_button(id),
                            _ => {
                                if let Some(d) = self.map_data.clone() {
                                    let before = self.map.waypoint;
                                    self.map.click(&d);
                                    if self.map.waypoint != before {
                                        self.sfx(Sfx::UiTick);
                                    }
                                }
                            }
                        }
                    }
                }
                (MouseButton::Right, ElementState::Pressed) => self.map.waypoint = None,
                (MouseButton::Middle, ElementState::Pressed) => self.map_button(map::BTN_CENTRE),
                _ => {}
            },
            WindowEvent::CursorLeft { .. } => self.mouse = None,
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::MouseWheel { delta, .. } if self.in_menus() => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                let over_car = self.screen == Screen::Garage && self.mouse.is_some_and(|m| self.hit_at(m).is_none() && m.x > self.window_size().0 * 0.42);
                if over_car {
                    // over the car: a decal grows, shrinks or turns, otherwise the view zooms
                    if !self.tuning && self.wheel_decal(dy) {
                    } else {
                        self.showroom.zoom(dy);
                    }
                } else if self.screen == Screen::Garage && !self.tuning {
                    // the car list scrolls freely; picking is a click (or A / D)
                    if let Some(r) = self.renderer.as_mut() {
                        r.hud_mut().wheel += dy;
                    }
                } else if dy.abs() >= 0.5 {
                    let sideways = matches!(self.screen, Screen::Stages);
                    let c = match (dy > 0.0, sideways) {
                        (true, false) => Cmd::Up,
                        (false, false) => Cmd::Down,
                        (true, true) => Cmd::Left,
                        (false, true) => Cmd::Right,
                    };
                    self.command(c);
                }
            }
            WindowEvent::MouseInput { state, button, .. } if self.screen == Screen::Garage => self.garage_mouse(button, state),
            WindowEvent::DroppedFile(path) => {
                // a picture dragged onto the window from the file manager joins the decals
                self.import_decal(&path);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } if self.in_menus() => self.mouse_click(),
            WindowEvent::MouseInput { .. } if self.in_menus() => {}
            WindowEvent::MouseInput { state, button: MouseButton::Left | MouseButton::Right, .. } => {
                self.dragging = state == ElementState::Pressed;
                self.since_drag = 0.0;
                if self.dragging {
                    if let Some(w) = &self.window {
                        if w.set_cursor_grab(CursorGrabMode::Confined).is_ok() {
                            w.set_cursor_visible(false);
                        }
                    }
                } else {
                    self.release_cursor();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state == ElementState::Pressed;
                let PhysicalKey::Code(code) = event.physical_key else { return };
                if down {
                    self.pad_cap = None;
                }
                // the console takes every key while it is open
                if down && self.console_key(code, event.text.as_deref()) {
                    return;
                }
                if self.console.is_some() {
                    return;
                }
                // multiplayer screen: letters type the room code (or the name), not driving keys
                if down && self.net_key(code, event.text.as_deref()) {
                    return;
                }
                if self.map.open && self.map_key(code, down, event.repeat) {
                    return;
                }
                match code {
                    KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::ArrowLeft | KeyCode::ArrowRight if self.paused || self.screen != Screen::Playing => {}
                    KeyCode::KeyW | KeyCode::ArrowUp => self.keys.throttle = down && !self.paused,
                    KeyCode::KeyS | KeyCode::ArrowDown => self.keys.brake = down && !self.paused,
                    KeyCode::KeyA | KeyCode::ArrowLeft => self.keys.left = down,
                    KeyCode::KeyD | KeyCode::ArrowRight => self.keys.right = down,
                    KeyCode::Space => self.keys.handbrake = down && !self.paused,
                    KeyCode::KeyH => self.keys.horn = down,
                    _ => {}
                }
                if down && !event.repeat && code == KeyCode::KeyF && self.screen == Screen::Playing && !self.paused {
                    self.tap_nuke();
                    return;
                }
                if down && !event.repeat && code == KeyCode::KeyG && self.screen == Screen::Playing && !self.paused && !self.map.open {
                    self.toggle_walk();
                    return;
                }
                if down && !event.repeat {
                    let c = match code {
                        KeyCode::KeyW | KeyCode::ArrowUp => Cmd::Up,
                        KeyCode::KeyS | KeyCode::ArrowDown => Cmd::Down,
                        KeyCode::KeyA | KeyCode::ArrowLeft => Cmd::Left,
                        KeyCode::KeyD | KeyCode::ArrowRight => Cmd::Right,
                        KeyCode::Space => Cmd::Select,
                        KeyCode::F2 => Cmd::HudCycle,
                        KeyCode::KeyU => Cmd::Update,
                        KeyCode::F4 => Cmd::GraphicsCycle,
                        KeyCode::KeyE => Cmd::ShiftUp,
                        KeyCode::KeyQ => Cmd::ShiftDown,
                        KeyCode::KeyR => Cmd::Recover,
                        KeyCode::Enter | KeyCode::NumpadEnter => Cmd::Restart,
                        KeyCode::KeyC => Cmd::Camera,
                        KeyCode::KeyT => Cmd::TimeOfDay,
                        KeyCode::KeyP => Cmd::Rain,
                        KeyCode::KeyL => Cmd::Lights,
                        KeyCode::KeyM => Cmd::Map,
                        KeyCode::KeyN => Cmd::Mute,
                        KeyCode::F1 => Cmd::Controls,
                        KeyCode::F3 => Cmd::Debug,
                        KeyCode::F11 => Cmd::Fullscreen,
                        KeyCode::Escape => Cmd::Pause,
                        _ => return,
                    };
                    self.command(c);
                }
            }
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
        if self.quit {
            el.exit();
        }
    }
}

/// The first 5-letter word in `text` (a room code), else its first 5 letters and digits.
fn find_code(text: &str) -> Option<String> {
    let word = text.split(|c: char| !c.is_ascii_alphanumeric()).find(|w| w.len() == CODE_LEN);
    let code: String = match word {
        Some(w) => w.to_string(),
        None => text.chars().filter(|c| c.is_ascii_alphanumeric()).take(CODE_LEN).collect(),
    };
    (code.len() == CODE_LEN).then(|| code.to_ascii_uppercase())
}

/// The emblem for the title bar (64 x 64 RGBA, made by packaging/icon/make_icon.py).
fn app_icon() -> Option<winit::window::Icon> {
    winit::window::Icon::from_rgba(include_bytes!("../assets/icon.rgba").to_vec(), 64, 64).ok()
}

/// A name to start with: the computer's user name.
fn default_name() -> String {
    let n = clean_name(&std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default());
    if n.is_empty() { "Driver".into() } else { n }
}

fn clean_name(n: &str) -> String {
    n.chars().filter(|c| !c.is_control()).take(NAME_LEN).collect::<String>().trim().to_string()
}

fn find_car_path(arg: Option<String>) -> String {
    if let Some(arg) = arg {
        return arg;
    }
    let rel = "assets/cars/silencina.toml";
    if std::path::Path::new(rel).exists() {
        return rel.to_string();
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().skip(1).take(4) {
            let p = anc.join(rel);
            if p.exists() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    rel.to_string()
}

fn main() {
    startlog::init();
    env_logger::init();
    if std::env::args().nth(1).as_deref() == Some("--update") {
        return update::update_now();
    }
    if update::apply_staged() {
        return;
    }
    update::check_in_background();
    let mut car = None;
    let mut demo: Option<Demo> = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if !a.starts_with("--") {
            car = Some(a);
            continue;
        }
        let d = demo.get_or_insert(Demo { updates: false, money: 0, console: None, nuke: None, void: None, void_at: None, void_leave: false, clip: None, clip_fps: 12.0, secs: 12.0, shot: "shot.png".into(), tod: 0, rain: false, camera: 0, speed: 24.0, weave: 0.0, look: Vec2::ZERO, menu: false, wander: 0.0, quality: None, hud: None, free: false, walk: false, trunk: false, door: false, screen: None, at: None, stage: None, car: None, paint: None, mouse: None, damage: None, tune: None, setting: None, decal: None, detail: None, map: None, waypoint: None, music: false, net: None, server: None });
        let mut num = || it.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        match a.as_str() {
            "--secs" => d.secs = num(),
            "--tod" => d.tod = num() as usize % 4,
            "--cam" => d.camera = num() as usize % CAMERAS.len(),
            "--speed" => d.speed = num(),
            "--weave" => d.weave = num(),
            "--wander" => d.wander = num(),
            "--look" => d.look = Vec2::new(num(), num()),
            "--rain" => d.rain = true,
            "--menu" => d.menu = true,
            "--shot" => d.shot = it.next().unwrap_or_default(),
            "--quality" => d.quality = it.next().and_then(|v| Preset::from_name(&v)),
            "--hud" => d.hud = it.next().and_then(|v| [HudMode::Full, HudMode::Minimal, HudMode::Off].into_iter().find(|m| m.name().eq_ignore_ascii_case(&v))),
            "--free" => d.free = true,
            "--walk" => d.walk = true,
            "--trunk" => d.trunk = true,
            "--door" => d.door = true,
            "--at" => d.at = Some(num()),
            "--title" => d.screen = Some(Screen::Title),
            "--home" => d.screen = Some(Screen::Home),
            "--settings" => d.screen = Some(Screen::Settings),
            "--updates" => {
                d.screen = Some(Screen::Settings);
                d.updates = true;
            }
            "--stages" => d.screen = Some(Screen::Stages),
            "--detail" => {
                d.screen = Some(Screen::Stages);
                d.detail = Some(num() as usize);
            }
            "--garage" => d.screen = Some(Screen::Garage),
            "--online" => d.screen = Some(Screen::Online),
            "--create" => d.net = Some(None),
            "--join" => d.net = Some(it.next()),
            "--server" => d.server = it.next(),
            "--tune" => {
                d.screen = Some(Screen::Garage);
                d.tune = Some(num() as usize);
            }
            "--setting" => d.setting = Some(num() as i8),
            "--decal" => d.decal = it.next(),
            "--stage" => d.stage = Some(num() as usize),
            "--car" => d.car = Some(num() as usize),
            "--paint" => d.paint = Some(num() as usize),
            "--mouse" => d.mouse = Some(Vec2::new(num(), num())),
            "--damage" => d.damage = Some(Vec2::new(num(), num())),
            "--map" => d.map = Some(num()),
            "--waypoint" => d.waypoint = Some(num()),
            "--music" => d.music = true,
            "--money" => d.money = num() as u32,
            "--console" => d.console = it.next(),
            "--nuke" => d.nuke = Some(num()),
            "--void" => d.void = Some(num()),
            "--void-at" => d.void_at = Some(num() as usize),
            "--void-leave" => d.void_leave = true,
            "--clip" => d.clip = it.next(),
            "--clip-fps" => d.clip_fps = num().max(1.0),
            _ => {}
        }
    }
    let chosen = car.is_some();
    let path = find_car_path(car);
    let def = CarDef::load(&path).unwrap_or_else(|e| {
        // no console in a released build, so leave a note where it can be found
        let msg = format!("Failed to load car {path}: {e}");
        eprintln!("{msg}");
        if let Some(h) = home() {
            let _ = std::fs::write(h.join("apex_error.txt"), msg);
        }
        startlog::show(&format!("Failed to load car {path}: {e}"));
        std::process::exit(1);
    });
    startlog::line("car loaded");
    let el = EventLoop::new().expect("event loop");
    el.set_control_flow(ControlFlow::Poll);
    let splash = demo.is_none().then(startlog::splash);
    startlog::line("building the world");
    let mut game = Game::new(def, &path, chosen, demo);
    game.splash = splash;
    startlog::line("world built, opening the window");
    el.run_app(&mut game).expect("run");
}

#[cfg(test)]
mod pull_tests {
    use super::*;

    #[test]
    fn only_front_corner_hits_bend_the_steering() {
        let w = 1.8;
        assert_eq!(steering_pull(Vec3::new(0.85, 0.0, -1.9), w), 1.0);
        assert_eq!(steering_pull(Vec3::new(-0.85, 0.2, -1.2), w), -1.0);
        // head-on, landing flat on the floor, rear corner: steering stays true
        assert_eq!(steering_pull(Vec3::new(0.0, 0.0, -2.2), w), 0.0);
        assert_eq!(steering_pull(Vec3::new(0.1, -0.4, 0.3), w), 0.0);
        assert_eq!(steering_pull(Vec3::new(0.85, 0.0, 1.9), w), 0.0);
    }
}

#[cfg(test)]
mod money_tests {
    use super::*;

    #[test]
    fn the_silencina_is_the_only_car_and_it_is_free() {
        let def = CarDef::load("assets/cars/silencina.toml").unwrap();
        let (cars, _) = load_cars("assets/cars/silencina.toml", &def);
        let none = Default::default();
        assert_eq!(cars.len(), 1, "one car in the game");
        assert!(owns(&cars, &none, 0), "players start with it");
    }

    #[test]
    fn prizes_and_money_text() {
        assert_eq!(render::hud::fmt_money(0), "$0");
        assert_eq!(render::hud::fmt_money(950), "$950");
        assert_eq!(render::hud::fmt_money(12000), "$12,000");
        assert_eq!(render::hud::fmt_money(1234567), "$1,234,567");
    }

    #[test]
    fn old_settings_files_still_load() {
        let st: Settings = toml::from_str("car = \"rally\"\npaint = 2\n").unwrap();
        assert_eq!(st.money, None);
        assert!(st.owned.is_empty());
    }
}
