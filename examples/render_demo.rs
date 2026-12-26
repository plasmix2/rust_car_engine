//! Render demo: a fake car drifts in circles. Usage:
//!   cargo run --example render_demo -- [--stage ID] [--tod 0-3] [--secs N] [--screenshot out.png] [--t SECONDS] [--debug] [--no-controls] [--view chase|side|front|top|far] [--size WxH] [--preset NAME] [--bench FRAMES] [--spin]
#![allow(dead_code)]
#[path = "../src/car_def.rs"]
mod car_def;
#[path = "../src/common.rs"]
mod common;
#[path = "../src/deform.rs"]
mod deform;
#[path = "../src/world.rs"]
mod world;
#[path = "../src/quality.rs"]
mod quality;
#[path = "../src/stages.rs"]
mod stages;
#[path = "../src/map.rs"]
#[allow(dead_code)]
mod map;
#[path = "../src/render.rs"]
mod render;

use std::sync::Arc;
use std::time::Instant;

use glam::{Quat, Vec3};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use common::{VehicleState, WheelState};
use render::{Camera, Renderer};

struct Args {
    secs: Option<f32>,
    shot: Option<String>,
    t: f32,
    debug: bool,
    controls: bool,
    view: String,
    size: (u32, u32),
    preset: Option<String>,
    bench: u32,
    /// all four wheels spinning, for the thickest dust cloud
    spin: bool,
    /// pretend the wheels are in water (spray)
    splash: bool,
    car: String,
    /// draw the driving HUD
    hud: bool,
    /// the stage's own rain
    rain: bool,
    /// wet paint (0..1) and caked mud (0..1) for the screenshot
    wet: f32,
    mud: f32,
    stage: Option<String>,
    tod: Option<usize>,
    /// crashes before the screenshot: (speed lost in m/s, where on the car: front|left|right|roof|rear)
    crash: Vec<(f32, String)>,
    /// a camera placed by hand: eye x,y,z then target x,y,z (overrides --view)
    eye: Option<[f32; 6]>,
    /// the same, but in the car's own frame: right, up, back from its middle
    around: bool,
    /// frames drawn before the screenshot, for effects that build up over time
    warm: u32,
}

impl Args {
    /// The camera of `--eye` or `--around`.
    fn placed(&self, s: &VehicleState) -> Option<Camera> {
        let e = self.eye?;
        let at = |p: Vec3| if self.around { s.pos + s.rot * p } else { p };
        Some(Camera { eye: at(Vec3::new(e[0], e[1], e[2])), target: at(Vec3::new(e[3], e[4], e[5])), fov_y_deg: 55.0 })
    }
}

/// `--road K`: on the open world, drive road K (1 = the first of `World::roads`) instead of the
/// highway round the island.
static ROAD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn fake_state(def: &car_def::CarDef, world: &world::World, t: f32) -> VehicleState {
    use common::Ground;
    let speed = 22.0f32;
    let road = ROAD.load(std::sync::atomic::Ordering::Relaxed);
    let line: &[Vec3] = if road == 0 { &world.centerline } else { &world.roads[road - 1].pts };
    let n = line.len();
    let length = if road == 0 { world.length } else { n as f32 * 2.0 };
    let u = t * speed / length * n as f32;
    // (a point-to-point road ends: stop short of its end)
    let u = if road == 0 && world.closed { u } else { u.min(n as f32 - 4.0) };
    let at = |u: f32| line[u as usize % n].lerp(line[(u as usize + 1) % n], u.fract());
    let (a, b) = (at(u), at(u + 2.0));
    let vel_dir = (b - a).normalize();
    let yaw = (-vel_dir.x).atan2(-vel_dir.z) + 0.12;
    let up = world.normal(a.x, a.z);
    let rot = Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(yaw);
    let pos = Vec3::new(a.x, world::World::height(world, a.x, a.z), a.z) + up * def.body.cg_height;
    let vel = vel_dir * speed;
    let mut s = VehicleState::default();
    s.pos = pos;
    s.rot = rot;
    s.vel = vel;
    s.speed_kmh = speed * 3.6;
    s.rpm = 4200.0 + 3300.0 * (0.5 + 0.5 * (t * 0.8).sin());
    s.gear = 3;
    s.throttle = 0.8;
    let zf = -def.body.cg_to_front_axle;
    let zr = zf + def.body.wheelbase;
    let r = def.tires.radius;
    let local = [
        Vec3::new(-def.body.track_front * 0.5, -def.body.cg_height + r, zf),
        Vec3::new(def.body.track_front * 0.5, -def.body.cg_height + r, zf),
        Vec3::new(-def.body.track_rear * 0.5, -def.body.cg_height + r, zr),
        Vec3::new(def.body.track_rear * 0.5, -def.body.cg_height + r, zr),
    ];
    for i in 0..4 {
        let front = i < 2;
        s.wheels[i] = WheelState {
            pos: pos + rot * local[i],
            steer_angle: if front { -0.35 } else { 0.0 },
            spin_angle: speed / r * t,
            compression: 0.03,
            load: if i % 2 == 1 { 5200.0 } else { 2600.0 },
            slip_ratio: if front { 0.04 } else { 0.18 },
            slip_angle: if front { 0.10 } else { 0.22 },
            on_ground: true,
            ..Default::default()
        };
    }
    s
}

fn camera(view: &str, s: &VehicleState, t: f32, def: &car_def::CarDef) -> Camera {
    let fwd = s.rot * -Vec3::Z;
    let right = s.rot * Vec3::X;
    let c = s.pos;
    let (eye, target) = match view {
        "side" => (c + right * 7.0 + Vec3::Y * 0.9, c),
        "front" => (c + fwd * 6.0 + right * 2.5 + Vec3::Y * 1.0, c),
        "top" => (c + Vec3::Y * 30.0 + Vec3::Z * 0.01, c),
        "aerial" => (c - fwd * 70.0 + right * 20.0 + Vec3::Y * 45.0, c + fwd * 60.0),
        "high" => (c - fwd * 260.0 + right * 90.0 + Vec3::Y * 190.0, c + fwd * 120.0),
        "sky" => (Vec3::new(c.x * 0.2 - fwd.x * 2200.0, 2100.0, c.z * 0.2 - fwd.z * 2200.0), Vec3::new(c.x * 0.2, 0.0, c.z * 0.2)),
        "close" => (c + right * 2.6 - fwd * 1.2 + Vec3::Y * 0.9, c - fwd * 0.4),
        // the front-right tyre's tread, from just behind it
        "tyre" => (c + fwd * 0.35 + right * 1.4 - Vec3::Y * 0.12, c + fwd * 1.5 + right * 0.84 - Vec3::Y * 0.22),
        "cockpit" => {
            let e = c + s.rot * render::driver_eye(def);
            (e, e + fwd * 10.0)
        }
        // a bridge side-on from down the bank, with the car 24 m short of it (use the printed --t)
        "bridge" => (c + fwd * 52.0 + right * 46.0 + Vec3::Y * 1.0, c + fwd * 54.0 - Vec3::Y * 3.0),
        "bridge2" => (c + fwd * 30.0 + right * 22.0 - Vec3::Y * 4.0, c + fwd * 50.0 + Vec3::Y * 1.0),
        "far" => (c + right * 26.0 - fwd * 6.0 + Vec3::Y * 2.0, c + fwd * 4.0 - Vec3::Y * 2.0),
        "rear" => (c - fwd * 7.0 + right * 2.2 + Vec3::Y * 1.4, c),
        _ => (c - fwd * 7.5 + Vec3::Y * 2.4 - right * 1.0, c + fwd * 3.0),
    };
    let _ = t;
    Camera { eye, target, fov_y_deg: 55.0 }
}

struct App {
    args: Args,
    def: car_def::CarDef,
    world: world::World,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    start: Instant,
    frames: u32,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("render_demo").with_inner_size(winit::dpi::PhysicalSize::new(self.args.size.0, self.args.size.1));
        let window = Arc::new(el.create_window(attrs).unwrap());
        let mut r = Renderer::new(window.clone(), &self.def, &self.world);
        if let Some(p) = self.args.preset.as_deref().and_then(quality::Preset::from_name) {
            r.set_preset(p);
        }
        r.set_debug(self.args.debug);
        if let Some(t) = self.args.tod {
            r.set_tod(t);
        }
        r.set_controls_visible(self.args.controls);
        if !self.args.hud {
            r.hud_mut().mode = render::hud::HudMode::Off;
        }
        if self.args.rain {
            r.fx.rain = 1.0;
            r.fx.wet = 1.0;
        }
        r.set_hud_input(0.8, 0.0, -0.4);
        if let Some(path) = self.args.shot.clone() {
            r.resize(self.args.size.0, self.args.size.1);
            // warm up skid marks / filters
            let steps = (self.args.t * 60.0) as i32;
            let mut s = fake_state(&self.def, &self.world, 0.0);
            for i in 0..=steps {
                s = fake_state(&self.def, &self.world, i as f32 / 60.0);
                if self.args.splash {
                    r.wheel_water = s.wheels.map(|w| w.pos.y);
                    r.step_effects_dt(&s, 1.0 / 60.0);
                    continue;
                }
                if self.args.spin {
                    for w in &mut s.wheels {
                        w.slip_ratio = 0.8;
                        w.slip_speed = 12.0;
                    }
                    // at game speed, so the dust cloud builds up as it would in play
                    r.step_effects_dt(&s, 1.0 / 60.0);
                    continue;
                }
                r.step_effects(&s);
            }
            r.fx.inside = self.args.view == "cockpit";
            r.car_wet = self.args.wet;
            r.car_mud = self.args.mud;
            if !self.args.crash.is_empty() {
                r.damage = [0.6, 0.0];
                let [w, h, l] = self.def.body.size;
                for (v, at) in &self.args.crash {
                    // the screenshot car stands still, so the glass should not fly off at its speed
                    let mut c = s;
                    c.vel = Vec3::ZERO;
                    c.impact = *v;
                    c.impact_at = match at.as_str() {
                        "left" => Vec3::new(-w * 0.5, 0.1, -0.2),
                        "right" => Vec3::new(w * 0.5, 0.1, -0.2),
                        "roof" => Vec3::new(0.0, h * 0.6, -0.4),
                        "rear" => Vec3::new(0.0, 0.0, l * 0.5),
                        _ => Vec3::new(0.15, 0.2, -l * 0.42),
                    };
                    r.step_effects_dt(&c, 1.0 / 60.0);
                }
                let still = VehicleState { vel: Vec3::ZERO, ..s };
                for _ in 0..6 {
                    r.step_effects_dt(&still, 1.0 / 60.0);
                }
            }
            let cam = camera(&self.args.view, &s, self.args.t, &self.def);
            let cam = self.args.placed(&s).unwrap_or(cam);
            for _ in 0..self.args.warm {
                let _ = r.capture(&s, &cam);
            }
            // --bench N: time N more frames of the same view (each waits for the GPU to finish)
            if self.args.bench > 0 {
                let t0 = Instant::now();
                for _ in 0..self.args.bench {
                    let _ = r.capture(&s, &cam);
                }
                println!("bench: {:.1} ms per frame over {} frames", t0.elapsed().as_secs_f64() * 1000.0 / self.args.bench as f64, self.args.bench);
            }
            let (w, h, px) = r.capture(&s, &cam);
            write_png(&path, w, h, &px);
            println!("wrote {path} ({w}x{h})");
            el.exit();
            return;
        }
        self.renderer = Some(r);
        self.window = Some(window);
        self.start = Instant::now();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(sz) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(sz.width, sz.height);
                }
            }
            WindowEvent::RedrawRequested => {
                let t = self.start.elapsed().as_secs_f32();
                if let Some(secs) = self.args.secs {
                    if t > secs {
                        println!("ran {} frames in {:.2}s", self.frames, t);
                        el.exit();
                        return;
                    }
                }
                let s = fake_state(&self.def, &self.world, t);
                let cam = camera(&self.args.view, &s, t, &self.def);
                let cam = self.args.placed(&s).unwrap_or(cam);
                if let Some(r) = &mut self.renderer {
                    r.render(&s, &cam);
                }
                self.frames += 1;
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let mut a = Args { secs: None, shot: None, t: 6.0, debug: false, controls: true, view: "chase".into(), size: (1600, 900), preset: None, bench: 0, spin: false, splash: false, car: "assets/cars/silencina.toml".into(), stage: None, tod: None, wet: 0.0, mud: 0.0, crash: Vec::new(), hud: true, rain: false, eye: None, around: false, warm: 40 };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--secs" => a.secs = it.next().and_then(|v| v.parse().ok()),
            "--screenshot" => a.shot = it.next(),
            "--t" => a.t = it.next().and_then(|v| v.parse().ok()).unwrap_or(6.0),
            "--debug" => a.debug = true,
            "--no-controls" => a.controls = false,
            "--no-hud" => a.hud = false,
            "--car" => a.car = it.next().unwrap_or_default(),
            "--wet" => a.wet = it.next().and_then(|v| v.parse().ok()).unwrap_or(1.0),
            "--crash" => {
                if let Some((v, at)) = it.next().as_deref().and_then(|x| x.split_once('@')) {
                    a.crash.push((v.parse().unwrap_or(20.0), at.to_string()));
                }
            }
            "--mud" => a.mud = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.6),
            "--stage" => a.stage = it.next(),
            "--road" => ROAD.store(it.next().and_then(|v| v.parse().ok()).unwrap_or(0), std::sync::atomic::Ordering::Relaxed),
            "--eye" | "--around" => {
                a.around = arg == "--around";
                let v: Vec<f32> = it.next().unwrap_or_default().split(',').filter_map(|x| x.parse().ok()).collect();
                a.eye = (v.len() == 6).then(|| [v[0], v[1], v[2], v[3], v[4], v[5]]);
            }
            "--warm" => a.warm = it.next().and_then(|v| v.parse().ok()).unwrap_or(40),
            "--tod" => a.tod = it.next().and_then(|v| v.parse().ok()),
            "--view" => a.view = it.next().unwrap_or_default(),
            "--preset" => a.preset = it.next(),
            "--spin" => a.spin = true,
            "--splash" => a.splash = true,
            "--bench" => a.bench = it.next().and_then(|v| v.parse().ok()).unwrap_or(20),
            "--size" => {
                if let Some(v) = it.next() {
                    if let Some((w, h)) = v.split_once('x') {
                        a.size = (w.parse().unwrap_or(1600), h.parse().unwrap_or(900));
                    }
                }
            }
            _ => {}
        }
    }
    let def = car_def::CarDef::load(&a.car).expect("load car");
    let world = match a.stage.clone() {
        Some(id) => {
            let st = stages::STAGES.iter().find(|s| s.id == id).expect("no such stage");
            let w = st.world();
            // the stage's own time of day and weather, unless --tod says otherwise
            a.tod = a.tod.or(Some(st.tod));
            a.rain = st.rain;
            println!("lap is --t {:.1}", w.length / 22.0);
            // --t for the car to be at each tunnel's entrance
            for b in &w.bridges {
                if let Some(i) = w.centerline.iter().position(|p| *p == b.deck[0]) {
                    println!("{:?} bridge at --t {:.1}", b.kind, (i as f32 - 12.0) * w.length / w.centerline.len() as f32 / 22.0);
                    // and a camera down the river, looking at it side-on, from both sides
                    let mid = b.deck[b.deck.len() / 2];
                    let s = world::deck_side(&b.deck, b.deck.len() / 2);
                    for sg in [1.0f32, -1.0] {
                        let e = mid + s * (sg * 42.0) + world::deck_side(&b.deck, 0).cross(Vec3::Y) * 10.0;
                        let y = (w.height(e.x, e.z) + 1.7).max(mid.y - 3.0);
                        println!("  --eye {:.1},{:.1},{:.1},{:.1},{:.1},{:.1}", e.x, y, e.z, mid.x, mid.y - 1.0, mid.z);
                    }
                }
            }
            // and where each tarmac section begins (where it breaks up into the gravel)
            for (a, _) in st.asphalt {
                println!("tarmac from --t {:.1}", a * w.length / 22.0);
            }
            for g in w.guardrails.iter().filter(|g| g.pts.len() > 25) {
                let i = w.centerline.iter().enumerate().min_by(|a, b| (*a.1 - g.pts[0]).length().total_cmp(&(*b.1 - g.pts[0]).length())).unwrap().0;
                println!("guardrail ({} m) at --t {:.1}", g.pts.len() * 2, (i as f32 - 6.0) * w.length / w.centerline.len() as f32 / 22.0);
            }
            for t in &w.tunnels {
                println!("tunnel at --t {:.1}", (t.start as f32 - 12.0) * w.length / w.centerline.len() as f32 / 22.0);
            }
            // the open world's roads and towns
            for (k, r) in w.roads.iter().enumerate() {
                println!("--road {} is {:?}, {:.1} km, --t up to {:.0}", k + 1, r.kind, r.pts.len() as f32 * 2.0 / 1000.0, r.pts.len() as f32 * 2.0 / 22.0);
            }
            for t in &w.towns {
                let n = w.centerline.len();
                let (i, d) = w.centerline.iter().enumerate().map(|(i, p)| (i, glam::Vec2::new(p.x, p.z).distance(t.pos))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                println!("{} is {:.0} m from the highway at --t {:.1}", t.name, d, (i as f32 - 12.0) * w.length / n as f32 / 22.0);
            }
            // and where the road runs closest to the sea
            if w.coast.is_some() {
                let n = w.centerline.len();
                let wet = |i: usize| {
                    let (a, b) = (w.centerline[i], w.centerline[(i + 1) % n]);
                    let d = (b - a).normalize();
                    [-1.0f32, 1.0].iter().map(|s| w.sea_depth(a.x - d.z * 30.0 * s, a.z + d.x * 30.0 * s)).fold(0.0, f32::max)
                };
                if let Some(i) = (0..n).max_by(|a, b| wet(*a).total_cmp(&wet(*b))) {
                    println!("sea beside the road at --t {:.1}", (i as f32 - 12.0) * w.length / n as f32 / 22.0);
                    let (a, b) = (w.centerline[i], w.centerline[(i + 1) % n]);
                    let d = (b - a).normalize();
                    for sgn in [-1.0f32, 1.0] {
                        let (x, z) = (a.x - d.z * 70.0 * sgn, a.z + d.x * 70.0 * sgn);
                        if w.sea_depth(x, z) > 1.0 {
                            println!("sea view: --eye {:.0},{:.1},{:.0},{:.0},{:.1},{:.0}", x, w.sea_level() + 2.2, z, x - d.z * 200.0 * sgn, w.sea_level() + 3.0, z + d.x * 200.0 * sgn);
                        }
                    }
                }
            }
            for l in &w.lakes {
                println!("lake at ({:.0}, {:.0}) r {:.0} m, level {:.1} m: --eye {:.0},{:.0},{:.0},{:.0},{:.1},{:.0}", l.c.x, l.c.y, l.r, l.level, l.c.x - l.r * 0.9, l.level + 38.0, l.c.y - l.r * 1.5, l.c.x, l.level, l.c.y);
            }
            w
        }
        None => world::World::generate(7),
    };
    let el = EventLoop::new().unwrap();
    el.set_control_flow(ControlFlow::Poll);
    let mut app = App { args: a, def, world, window: None, renderer: None, start: Instant::now(), frames: 0 };
    el.run_app(&mut app).unwrap();
}

// ---- tiny PNG writer (stored deflate blocks)
fn crc32(data: &[u8], mut c: u32) -> u32 {
    static mut TABLE: [u32; 256] = [0; 256];
    #[allow(static_mut_refs)]
    unsafe {
        if TABLE[1] == 0 {
            for n in 0..256u32 {
                let mut v = n;
                for _ in 0..8 {
                    v = if v & 1 != 0 { 0xEDB88320 ^ (v >> 1) } else { v >> 1 };
                }
                TABLE[n as usize] = v;
            }
        }
        for &b in data {
            c = TABLE[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
        }
    }
    c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let c = crc32(data, crc32(kind, 0xFFFF_FFFF)) ^ 0xFFFF_FFFF;
    out.extend_from_slice(&c.to_be_bytes());
}

fn write_png(path: &str, w: u32, h: u32, rgba: &[u8]) {
    let mut raw = Vec::with_capacity((w * h * 3 + h) as usize);
    for y in 0..h as usize {
        raw.push(0);
        for x in 0..w as usize {
            let i = (y * w as usize + x) * 4;
            raw.extend_from_slice(&rgba[i..i + 3]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(if chunks.peek().is_none() { 1 } else { 0 });
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + v as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, out).unwrap();
}
