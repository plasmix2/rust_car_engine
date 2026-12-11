#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod car_def;
mod common;
mod deform;
mod png;
mod render;
mod sim;
mod stage;
mod update;
mod world;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use glam::{Quat, Vec2, Vec3};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use car_def::CarDef;
use common::{Env, Input, Sfx, VehicleState};
use render::{Camera, Renderer};
use stage::{Event, Stage};
use world::World;

const PHYSICS_DT: f32 = 1.0 / 1000.0;
const CAMERAS: [&str; 4] = ["CHASE", "FAR CHASE", "BONNET", "COCKPIT"];
const CONTROLS: [(&str, &str); 13] = [
    ("W  /  S", "Accelerate / brake, then reverse"),
    ("A  /  D", "Steer"),
    ("Space", "Handbrake"),
    ("Hold mouse", "Look around (springs back)"),
    ("C", "Change camera"),
    ("R", "Back onto the road"),
    ("Enter", "Restart the stage"),
    ("T", "Time of day"),
    ("P", "Rain on / off"),
    ("L  /  H", "Headlights / horn"),
    ("E  /  Q", "Shift up / down"),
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
    look: Vec2,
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
    Select,
}

const MENU: [&str; 9] = ["Resume", "Restart stage", "Camera", "Time of day", "Weather", "Sound", "Full screen", "Controls", "Quit"];

/// `--demo`: the car drives itself and a screenshot is saved. Used for testing.
#[derive(Clone)]
struct Demo {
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
}

struct Game {
    def: CarDef,
    world: World,
    vehicle: sim::Vehicle,
    stage: Stage,
    audio: Option<audio::AudioEngine>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    pads: Option<gilrs::Gilrs>,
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
    /// looking around: (yaw, pitch) offset
    look: Vec2,
    dragging: bool,
    since_drag: f32,
    shake: f32,
    // scene
    tod: usize,
    rain_on: bool,
    rain: f32,
    wet: f32,
    lights: Option<bool>,
    flash: f32,
    next_bolt: f32,
    thunder: Vec<f32>,
    rng: u32,
    last_wheels: Option<[Vec3; 4]>,
    muted: bool,
    paused: bool,
    menu_sel: usize,
    debug: bool,
    demo: Option<Demo>,
    quit: bool,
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

/// Folder the game lives in (next to the exe).
fn home() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

impl Game {
    fn new(def: CarDef, demo: Option<Demo>) -> Self {
        let world = World::generate(7);
        let (spawn_pos, spawn_rot) = world.spawn();
        let mut vehicle = sim::Vehicle::new(&def, spawn_pos);
        vehicle.place(spawn_pos, spawn_rot);
        let slug: String = def.name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).take(24).collect();
        let save = if demo.is_some() { None } else { home().map(|d| d.join("saves").join(format!("stage1_{slug}.lap"))) };
        let stage = Stage::new(&world, save);
        let audio = if demo.is_some() { None } else { audio::AudioEngine::new(&def) };
        let mut g = Game {
            def,
            world,
            vehicle,
            stage,
            audio,
            window: None,
            renderer: None,
            pads: gilrs::Gilrs::new().ok(),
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
            look: Vec2::ZERO,
            dragging: false,
            since_drag: 10.0,
            shake: 0.0,
            tod: 0,
            rain_on: false,
            rain: 0.0,
            wet: 0.0,
            lights: None,
            flash: 0.0,
            next_bolt: 6.0,
            thunder: Vec::new(),
            rng: 0x9E37_79B9,
            last_wheels: None,
            muted: false,
            paused: false,
            menu_sel: 0,
            debug: false,
            demo,
            quit: false,
        };
        if let Some(d) = g.demo.clone() {
            g.camera = d.camera;
            g.tod = d.tod;
            g.rain_on = d.rain;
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
        if let Some(a) = self.audio.as_mut() {
            a.set_paused(on);
        }
    }

    fn release_cursor(&self) {
        if let Some(w) = &self.window {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
        }
    }

    fn command(&mut self, c: Cmd) {
        if self.paused {
            match c {
                Cmd::Up => self.menu_sel = (self.menu_sel + MENU.len() - 1) % MENU.len(),
                Cmd::Down => self.menu_sel = (self.menu_sel + 1) % MENU.len(),
                Cmd::Select | Cmd::Restart => return self.menu_pick(),
                Cmd::Pause => return self.set_paused(false),
                Cmd::Fullscreen | Cmd::Mute => {}
                _ => return,
            }
        }
        match c {
            Cmd::ShiftUp => self.keys.shift_up = true,
            Cmd::ShiftDown => self.keys.shift_down = true,
            Cmd::Recover => {
                let (p, r) = self.world.pose_at(self.stage.idx);
                self.place(p, r);
            }
            Cmd::Restart => {
                let (p, r) = self.world.spawn();
                self.place(p, r);
                self.stage.restart();
                if let Some(a) = self.audio.as_mut() {
                    a.say(&["ready"]);
                }
            }
            Cmd::Camera => {
                self.camera = (self.camera + 1) % CAMERAS.len();
                self.cam_init = true;
                self.note(CAMERAS[self.camera]);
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
            Cmd::Fullscreen => {
                if let Some(w) = &self.window {
                    w.set_fullscreen(if w.fullscreen().is_some() { None } else { Some(Fullscreen::Borderless(None)) });
                }
            }
            Cmd::Controls => {
                if let Some(r) = self.renderer.as_mut() {
                    let v = r.controls_visible();
                    r.set_controls_visible(!v);
                }
            }
            Cmd::Debug => self.debug = !self.debug,
            Cmd::Pause => self.set_paused(true),
            Cmd::Up | Cmd::Down | Cmd::Select => {}
        }
    }

    fn menu_pick(&mut self) {
        self.sfx(Sfx::UiTick);
        let sel = self.menu_sel;
        let then = match sel {
            0 => return self.set_paused(false),
            1 => {
                self.set_paused(false);
                Cmd::Restart
            }
            2 => Cmd::Camera,
            3 => Cmd::TimeOfDay,
            4 => Cmd::Rain,
            5 => Cmd::Mute,
            6 => Cmd::Fullscreen,
            7 => {
                self.set_paused(false);
                Cmd::Controls
            }
            _ => {
                self.quit = true;
                return;
            }
        };
        let p = std::mem::replace(&mut self.paused, false);
        self.command(then);
        self.paused = p;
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
        let Some(g) = self.pads.as_mut() else { return };
        let mut cmds = Vec::new();
        while let Some(e) = g.next_event() {
            if let EventType::ButtonPressed(b, _) = e.event {
                let c = match b {
                    Button::Start => Cmd::Pause,
                    Button::East if self.paused => Cmd::Pause,
                    Button::South if self.paused => Cmd::Select,
                    Button::DPadUp if self.paused => Cmd::Up,
                    Button::DPadDown if self.paused => Cmd::Down,
                    Button::West => Cmd::ShiftDown,
                    Button::East => Cmd::ShiftUp,
                    Button::North => Cmd::Camera,
                    Button::Select => Cmd::Recover,
                    Button::DPadUp => Cmd::Lights,
                    Button::DPadLeft => Cmd::TimeOfDay,
                    Button::DPadRight => Cmd::Rain,
                    _ => continue,
                };
                cmds.push(c);
            }
        }
        let mut p = Pad::default();
        for (_, gp) in g.gamepads() {
            let dz = |v: f32| if v.abs() < 0.12 { 0.0 } else { (v.abs() - 0.12) / 0.88 * v.signum() };
            let trig = |b| gp.button_data(b).map_or(0.0, |d| d.value());
            p.throttle = p.throttle.max(trig(Button::RightTrigger2));
            p.brake = p.brake.max(trig(Button::LeftTrigger2));
            let s = dz(gp.value(Axis::LeftStickX));
            p.steer += s.abs().powf(1.5) * s.signum();
            p.handbrake |= gp.is_pressed(Button::South);
            p.horn |= gp.is_pressed(Button::LeftThumb);
            p.look += Vec2::new(dz(gp.value(Axis::RightStickX)), dz(gp.value(Axis::RightStickY)));
        }
        p.steer = p.steer.clamp(-1.0, 1.0);
        self.pad = p;
        for c in cmds {
            self.command(c);
        }
    }

    /// Simple driver for demo mode.
    fn autopilot(&self, s: &VehicleState, d: &Demo) -> Input {
        let n = self.world.centerline.len();
        let v = s.vel.length();
        // slow for the tightest corner coming up
        let mut target = d.speed;
        for k in (2..34).step_by(2) {
            let p = |o: usize| self.world.centerline[(self.stage.idx + k + o) % n];
            let (a, b) = ((p(4) - p(0)).normalize(), (p(8) - p(4)).normalize());
            let curv = a.cross(b).length() / 8.0;
            target = target.min((5.2 / curv.max(1e-4)).sqrt() + k as f32 * 0.25);
        }
        let look = 4 + (v * 0.4) as usize;
        let c = self.world.centerline[(self.stage.idx + look) % n];
        let local = s.rot.inverse() * (c - s.pos);
        let steer = ((local.x + (self.clock * 1.3).sin() * d.wander).atan2(-local.z) * 3.0 + (self.clock * 2.2).sin() * d.weave).clamp(-1.0, 1.0);
        let e = target - v;
        Input { throttle: (e * 0.4).clamp(0.0, 1.0), brake: (-e * 0.25).clamp(0.0, 1.0), steer, ..Default::default() }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.05);
        self.last = now;
        self.poll_pad();
        let (state, cam) = self.update(if self.paused { 0.0 } else { dt });
        if let Some(r) = self.renderer.as_mut() {
            r.render(&state, &cam);
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Advance everything by `dt` and set up the renderer for this frame.
    fn update(&mut self, dt: f32) -> (VehicleState, Camera) {
        self.clock += dt;

        // ---- driver input: smooth the keyboard into something like a pedal; a pad is already smooth
        let k = &self.keys;
        self.throttle = approach(self.throttle, k.throttle as u8 as f32, 5.0, 8.0, dt);
        self.brake = approach(self.brake, k.brake as u8 as f32, 6.0, 10.0, dt);
        let steer_target = k.right as i32 as f32 - k.left as i32 as f32;
        self.steer = approach(self.steer, steer_target, 3.5, 6.0, dt);
        let mut input = Input {
            throttle: self.throttle.max(self.pad.throttle),
            brake: self.brake.max(self.pad.brake),
            steer: if self.pad.steer != 0.0 { self.pad.steer } else { self.steer },
            handbrake: (k.handbrake || self.pad.handbrake) as u8 as f32,
            shift_up: k.shift_up,
            shift_down: k.shift_down,
        };
        let horn = k.horn || self.pad.horn;
        self.keys.shift_up = false;
        self.keys.shift_down = false;
        if let Some(d) = &self.demo {
            input = self.autopilot(&self.vehicle.state(), d);
        }
        if self.stage.held() {
            input = Input { handbrake: 1.0, ..Default::default() };
        }

        // ---- physics at 1 kHz
        let solids: Vec<(f32, f32, f32)> = {
            let p = self.vehicle.state().pos;
            self.world.solids_near(p.x, p.z).copied().collect()
        };
        self.acc += dt;
        let mut steps = 0;
        while self.acc >= PHYSICS_DT && steps < 100 {
            self.vehicle.step(PHYSICS_DT, &input, &self.world);
            self.vehicle.collide(solids.iter());
            input.shift_up = false;
            input.shift_down = false;
            self.acc -= PHYSICS_DT;
            steps += 1;
        }
        if steps == 100 {
            self.acc = 0.0;
        }
        let state = self.vehicle.state();
        self.vehicle.clear_events();

        // ---- tyres mark the ground
        let pos = state.wheels.map(|w| w.pos);
        if let (Some(last), true) = (self.last_wheels, dt > 0.0) {
            let f = state.rot * Vec3::NEG_Z;
            for (i, w) in state.wheels.iter().enumerate() {
                if w.on_ground {
                    let h = Vec2::from_angle(w.steer_angle).rotate(Vec2::new(f.x, f.z));
                    self.world.deform.stamp(&deform::Stamp { from: last[i], to: w.pos, heading: h, half_width: self.def.tires.width * 0.5, load: w.load, slip_speed: w.slip_speed, surface: w.surface, wet: self.wet, dt });
                }
            }
        }
        self.last_wheels = Some(pos);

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
                self.flash = 0.5 + 0.6 * self.rnd();
                let delay = 0.8 + 2.5 * self.rnd();
                self.thunder.push(delay);
            }
        }
        let mut due = 0;
        self.thunder.retain_mut(|t| {
            *t -= dt;
            if *t <= 0.0 { due += 1; }
            *t > 0.0
        });
        for _ in 0..due {
            self.sfx(Sfx::Thunder);
        }

        // ---- stage
        let speed = state.vel.length();
        for e in self.stage.update(&self.world, state.pos, state.rot, speed, dt) {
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
                    self.banner(&format!("{}{}:{:05.2}", if record { "NEW BEST  " } else { "FINISH  " }, (time / 60.0) as u32, time % 60.0), 4.0, if record { green } else { white });
                    self.sfx(if record { Sfx::NewRecord } else { Sfx::Finish });
                    if let Some(a) = self.audio.as_mut() { a.say(if record { &["finish", "well_done"] } else { &["finish"] }); }
                }
                Event::Call(words) => {
                    if let Some(a) = self.audio.as_mut() { a.say(&words); }
                }
            }
        }

        // ---- camera
        let cam = self.camera(&state, dt);
        let inside = self.camera == 3;
        let (night, lights) = (self.renderer.as_ref().map_or(0.0, |r| r.night()), self.lights_on());
        let env = Env { rain: self.rain, wet: self.wet, night, inside: inside as u8 as f32, forest: self.world.forest(state.pos.x, state.pos.z) };
        if let Some(a) = self.audio.as_mut() {
            a.set_horn(horn);
            a.update(&state, &env);
        }

        // ---- hand everything to the renderer
        if let Some(r) = self.renderer.as_mut() {
            r.fx = render::SceneFx { rain: self.rain, wet: self.wet, flash: self.flash, lights, inside, cam_vel: if self.paused { Vec3::ZERO } else { state.vel }, ghost: self.stage.ghost() };
            r.sync_ground(&mut self.world.deform, state.pos);
            r.set_hud_input(input.throttle, input.brake, input.steer);
            r.set_debug(self.debug);
            let h = r.stage_hud();
            h.time = self.stage.time;
            h.best = self.stage.best_time();
            h.delta = self.stage.delta();
            h.lap = self.stage.lap;
            h.progress = self.stage.progress();
            h.note = self.stage.upcoming().filter(|(_, d)| *d < 190.0).map(|(n, d)| (n.side, n.sev, n.text.clone(), d));
            h.status = if self.muted { "MUTED".into() } else { String::new() };
            h.menu = if self.paused {
                let on = |b: bool| if b { "On" } else { "Off" };
                let tod = ["Morning", "Midday", "Sunset", "Night"][self.tod];
                let vals = ["", "", ["Chase", "Far chase", "Bonnet", "Cockpit"][self.camera], tod, if self.rain_on { "Rain" } else { "Clear" }, on(!self.muted), on(self.window.as_ref().is_some_and(|w| w.fullscreen().is_some())), "", ""];
                Some((MENU.iter().zip(vals).map(|(a, b)| (a.to_string(), b.to_string())).collect(), self.menu_sel))
            } else {
                None
            };
        }
        (state, cam)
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

        if self.camera >= 2 {
            let eye_b = if self.camera == 2 { render::hood_eye(&self.def) } else { render::driver_eye(&self.def) };
            let dir = Quat::from_rotation_y(-self.look.x) * Quat::from_rotation_x((self.look.y - 0.03).clamp(-0.9, 0.9)) * Vec3::NEG_Z;
            let eye = s.pos + s.rot * (eye_b + jolt * 0.06);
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
        let dist = if far { 9.5 } else { 5.9 } + (speed * 0.03).min(1.6);
        // ride the terrain gently instead of copying every bounce
        if self.cam_init {
            self.cam_y = s.pos.y;
            self.cam_init = false;
        }
        self.cam_y += (s.pos.y - self.cam_y) * (1.0 - (-14.0 * dt).exp());
        let focus = Vec3::new(s.pos.x, self.cam_y, s.pos.z) + Vec3::Y * 0.75;
        // steer clear of trunks when the view is swung round
        let mut eye = focus + back * dist;
        for &(x, z, r) in self.world.solids_near(eye.x, eye.z) {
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
        Camera { eye: eye + jolt * 0.35, target: focus + ahead * 3.0 + Vec3::Y * 0.25 + jolt * 0.2, fov_y_deg: 58.0 + (speed * 0.22).min(16.0) }
    }

    /// Run the demo drive and save the picture.
    fn run_demo(&mut self, d: Demo) {
        if let Some(r) = self.renderer.as_mut() {
            r.set_controls_visible(false);
            r.set_tod(d.tod);
        }
        let mut worst = (0.0f32, 0.0f32);
        let (mut hits, mut air) = (0, 0.0f32);
        let steps = (d.secs * 60.0) as i32;
        let mut view = None;
        for i in 0..steps {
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
        if d.menu {
            self.paused = true;
            view = Some(self.update(0.0));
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
        let attrs = Window::default_attributes().with_title("Apex Rally").with_inner_size(winit::dpi::LogicalSize::new(1600.0, 900.0));
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        let mut r = Renderer::new(window.clone(), &self.def, &self.world);
        r.set_controls(&CONTROLS);
        self.renderer = Some(r);
        self.window = Some(window);
        if let Some(d) = self.demo.clone() {
            self.run_demo(d);
            el.exit();
            return;
        }
        self.last = Instant::now();
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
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
                self.dragging = false;
                self.release_cursor();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left | MouseButton::Right, .. } if !self.paused => {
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
                match code {
                    KeyCode::ArrowUp if self.paused => {}
                    KeyCode::ArrowDown if self.paused => {}
                    KeyCode::KeyW | KeyCode::ArrowUp => self.keys.throttle = down && !self.paused,
                    KeyCode::KeyS | KeyCode::ArrowDown => self.keys.brake = down && !self.paused,
                    KeyCode::KeyA | KeyCode::ArrowLeft => self.keys.left = down,
                    KeyCode::KeyD | KeyCode::ArrowRight => self.keys.right = down,
                    KeyCode::Space => self.keys.handbrake = down && !self.paused,
                    KeyCode::KeyH => self.keys.horn = down,
                    _ => {}
                }
                if down && !event.repeat {
                    let c = match code {
                        KeyCode::KeyW | KeyCode::ArrowUp => Cmd::Up,
                        KeyCode::KeyS | KeyCode::ArrowDown => Cmd::Down,
                        KeyCode::Space => Cmd::Select,
                        KeyCode::KeyE => Cmd::ShiftUp,
                        KeyCode::KeyQ => Cmd::ShiftDown,
                        KeyCode::KeyR => Cmd::Recover,
                        KeyCode::Enter | KeyCode::NumpadEnter => Cmd::Restart,
                        KeyCode::KeyC => Cmd::Camera,
                        KeyCode::KeyT => Cmd::TimeOfDay,
                        KeyCode::KeyP => Cmd::Rain,
                        KeyCode::KeyL => Cmd::Lights,
                        KeyCode::KeyM => Cmd::Mute,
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

fn find_car_path(arg: Option<String>) -> String {
    if let Some(arg) = arg {
        return arg;
    }
    let rel = "assets/cars/rally.toml";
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
    env_logger::init();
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
        let d = demo.get_or_insert(Demo { secs: 12.0, shot: "shot.png".into(), tod: 0, rain: false, camera: 0, speed: 24.0, weave: 0.0, look: Vec2::ZERO, menu: false, wander: 0.0 });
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
            _ => {}
        }
    }
    let path = find_car_path(car);
    let def = CarDef::load(&path).unwrap_or_else(|e| {
        // no console in a released build, so leave a note where it can be found
        let msg = format!("Failed to load car {path}: {e}");
        eprintln!("{msg}");
        if let Some(h) = home() {
            let _ = std::fs::write(h.join("apex_error.txt"), msg);
        }
        std::process::exit(1);
    });
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{info}");
        if let Some(h) = home() {
            let _ = std::fs::write(h.join("apex_error.txt"), format!("{info}\n{}", std::backtrace::Backtrace::force_capture()));
        }
    }));
    let el = EventLoop::new().expect("event loop");
    el.set_control_flow(ControlFlow::Poll);
    let mut game = Game::new(def, demo);
    el.run_app(&mut game).expect("run");
}
