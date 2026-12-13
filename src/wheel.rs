//! Steering wheels (Logitech G920 and its family).
//!
//! A wheel is not a gamepad: the rim is a linear axis over its whole rotation, the pedals are
//! separate axes that rest at one end of their range, and the motor can push back. gilrs only
//! knows controller layouts, so wheels get their own reader here:
//!
//! * Windows: `Windows.Gaming.Input.RacingWheel` (the G920 is an Xbox wheel), which gives
//!   wheel / throttle / brake / clutch already scaled, the paddles as gear buttons, and the
//!   wheel motor for force feedback.
//! * Linux: the raw evdev axes and buttons through gilrs (hid-logitech-hidpp layout), and
//!   force feedback through the event device's FF_CONSTANT effect.
//!
//! Tweaks live under `[wheel]` in settings.toml. Set `APEX_WHEEL_DEBUG=1` to print what the
//! wheel reports once a second (handy for finding codes and checking calibration).

use std::time::Instant;

use crate::common::VehicleState;
use glam::Vec3;

const LOGITECH: u16 = 0x046d;
/// G920 (Xbox mode, and the PC mode it starts in), G29, G923 (Xbox and PS).
const WHEELS: [u16; 5] = [0xc262, 0xc261, 0xc24f, 0xc26e, 0xc266];

pub fn is_wheel(vendor: Option<u16>, product: Option<u16>) -> bool {
    vendor == Some(LOGITECH) && product.is_some_and(|p| WHEELS.contains(&p))
}

/// `[wheel]` in settings.toml.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WheelCfg {
    /// turn the steering the other way
    pub invert_steer: bool,
    /// part of the rim's rotation that gives full lock: 1.0 = all of it (900° on a G920 by
    /// default), 0.5 = full lock at half of it
    pub steer_range: f32,
    /// steering dead zone around centre, 0..1
    pub deadzone: f32,
    /// pedals read backwards (most are found out by themselves at start-up)
    pub invert_pedals: bool,
    /// one combined pedal axis (throttle one way, brake the other), as some Windows drivers do
    pub combined_pedals: bool,
    /// force feedback strength, 0 = off
    pub ffb: f32,
    /// force feedback pushes the wrong way
    pub invert_ffb: bool,
    /// Linux evdev codes; the defaults are the G920 under hid-logitech-hidpp
    pub steer_axis: u16,
    pub throttle_axis: u16,
    pub brake_axis: u16,
    pub clutch_axis: u16,
    pub shift_up_button: u16,
    pub shift_down_button: u16,
}

impl Default for WheelCfg {
    fn default() -> Self {
        Self {
            invert_steer: false,
            steer_range: 1.0,
            deadzone: 0.0,
            invert_pedals: false,
            combined_pedals: false,
            ffb: 0.7,
            invert_ffb: false,
            steer_axis: 0x00,       // ABS_X
            throttle_axis: 0x01,    // ABS_Y
            brake_axis: 0x02,       // ABS_Z
            clutch_axis: 0x05,      // ABS_RZ
            shift_up_button: 0x124, // right paddle
            shift_down_button: 0x125,
        }
    }
}

/// Wheel buttons, named after the G920's face.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum WBtn {
    A,
    B,
    X,
    Y,
    Menu,
    View,
    Up,
    Down,
    Left,
    Right,
    Rsb,
    Lsb,
    ShiftUp,
    ShiftDown,
}
const ALL: [WBtn; 14] = [
    WBtn::A, WBtn::B, WBtn::X, WBtn::Y, WBtn::Menu, WBtn::View, WBtn::Up, WBtn::Down, WBtn::Left, WBtn::Right, WBtn::Rsb, WBtn::Lsb,
    WBtn::ShiftUp, WBtn::ShiftDown,
];
fn bit(b: WBtn) -> u32 {
    1 << ALL.iter().position(|&x| x == b).unwrap()
}

/// What the wheel says this frame.
#[derive(Default)]
pub struct WheelFrame {
    pub steer: f32,
    pub throttle: f32,
    pub brake: f32,
    pub clutch: f32,
    /// buttons held now
    held: u32,
    /// buttons that went down since the last poll
    pub pressed: Vec<WBtn>,
}

impl WheelFrame {
    pub fn held(&self, b: WBtn) -> bool {
        self.held & bit(b) != 0
    }
}

/// Raw readings before calibration. Pedals here are in their device range (see `pedal`).
#[derive(Default)]
struct Raw {
    steer: f32,
    /// -1..1 from gilrs (Linux), already 0..1 pressed on Windows
    pedals: [Option<f32>; 3],
    held: u32,
}

pub struct Wheel {
    pub cfg: WheelCfg,
    imp: imp::Dev,
    prev: u32,
    /// value each pedal axis sat at when first seen: that is "released"
    rest: [Option<f32>; 3],
    debug: Option<Instant>,
}

impl Wheel {
    pub fn new(cfg: WheelCfg) -> Self {
        let debug = std::env::var_os("APEX_WHEEL_DEBUG").map(|_| Instant::now());
        Self { cfg, imp: imp::Dev::default(), prev: 0, rest: [None; 3], debug }
    }

    /// Read the wheel. None when no wheel is plugged in.
    pub fn poll(&mut self, pads: Option<&gilrs::Gilrs>) -> Option<WheelFrame> {
        let raw = self.imp.read(pads, &self.cfg)?;
        let c = &self.cfg;
        let mut s = raw.steer / c.steer_range.max(0.05);
        s = if s.abs() < c.deadzone { 0.0 } else { (s.abs() - c.deadzone) / (1.0 - c.deadzone).max(0.01) * s.signum() };
        if c.invert_steer {
            s = -s;
        }
        let mut f = WheelFrame { steer: s.clamp(-1.0, 1.0), held: raw.held, ..Default::default() };
        if imp::PEDALS_SCALED {
            let p = |i: usize| raw.pedals[i].unwrap_or(0.0).clamp(0.0, 1.0);
            let inv = |v: f32| if c.invert_pedals { 1.0 - v } else { v };
            (f.throttle, f.brake, f.clutch) = (inv(p(0)), inv(p(1)), inv(p(2)));
        } else if c.combined_pedals {
            let v = raw.pedals[0].unwrap_or(0.0) * if c.invert_pedals { -1.0 } else { 1.0 };
            (f.throttle, f.brake) = ((-v).max(0.0), v.max(0.0));
        } else {
            let mut out = [0.0; 3];
            for (i, o) in out.iter_mut().enumerate() {
                let Some(v) = raw.pedals[i] else { continue };
                // released sits at one end; whichever end it started at is "up"
                let rest = *self.rest[i].get_or_insert(if v < 0.0 { -1.0 } else { 1.0 });
                let up = if c.invert_pedals { -rest } else { rest };
                *o = ((up - v) * up * 0.5).clamp(0.0, 1.0);
            }
            (f.throttle, f.brake, f.clutch) = (out[0], out[1], out[2]);
        }
        // a pedal that never quite returns to the stop shouldn't hold the throttle open
        let dz = |v: f32| ((v - 0.03) / 0.97).max(0.0);
        (f.throttle, f.brake, f.clutch) = (dz(f.throttle), dz(f.brake), dz(f.clutch));
        f.pressed = ALL.iter().copied().filter(|&b| raw.held & bit(b) != 0 && self.prev & bit(b) == 0).collect();
        self.prev = raw.held;
        if let Some(t) = self.debug.as_mut() {
            if t.elapsed().as_secs_f32() > 1.0 {
                *t = Instant::now();
                eprintln!(
                    "wheel: raw steer {:.3} pedals {:?} -> steer {:.2} throttle {:.2} brake {:.2} clutch {:.2} held {:#x}",
                    raw.steer, raw.pedals, f.steer, f.throttle, f.brake, f.clutch, raw.held
                );
                if let Some(g) = pads {
                    imp::dump_codes(g);
                }
            }
        }
        Some(f)
    }

    /// Push the rim: -1 (left) .. 1 (right), scaled by the strength setting.
    pub fn set_force(&mut self, f: f32) {
        let f = (f * self.cfg.ffb * if self.cfg.invert_ffb { -1.0 } else { 1.0 }).clamp(-1.0, 1.0);
        self.imp.force(f);
    }
}

/// Force on the rim from the car: the front tyres' self-aligning pull (grows with slip and load,
/// fades once the tyre lets go), a light speed-dependent centring spring, and kicks from bumps.
pub fn feedback(s: &VehicleState, steer: f32) -> f32 {
    let mut align = 0.0;
    let mut bump = 0.0;
    for w in &s.wheels[..2] {
        if !w.on_ground {
            continue;
        }
        let load = (w.load / 4000.0).min(2.0);
        let a = w.slip_angle;
        // rises to a peak around 6 degrees and falls off past it (pneumatic trail collapsing)
        align += a.signum() * (a.abs() / 0.1).min(1.0) * (1.0 - ((a.abs() - 0.1) / 0.3).clamp(0.0, 0.6)) * load * 0.5;
        // which side of the car the wheel is on (in the car's frame: comparing world x flips with
        // the road's direction and, driving east or west, put both front wheels on the same side)
        let side = (w.pos - s.pos).dot(s.rot * Vec3::X);
        bump += (w.susp_vel * 0.08).clamp(-0.3, 0.3) * if side > 0.0 { 1.0 } else { -1.0 };
    }
    let v = s.vel.length();
    let spring = -steer * 0.25 * (v / 15.0).min(1.0);
    (align + spring + bump * (v / 10.0).min(1.0)).clamp(-1.0, 1.0)
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{Raw, WBtn, WheelCfg, bit, is_wheel};
    use std::fs::File;
    use std::io::Write;
    use std::os::fd::AsRawFd;

    pub const PEDALS_SCALED: bool = false;
    const EV_KEY: u32 = 1;
    const EV_ABS: u32 = 3;
    const EV_FF: u16 = 0x15;
    const FF_CONSTANT: u16 = 0x52;
    const FF_GAIN: u16 = 0x60;
    const FF_AUTOCENTER: u16 = 0x61;
    /// _IOW('E', 0x80, struct ff_effect)
    const EVIOCSFF: libc::c_ulong = 0x4030_4580;

    #[repr(C)]
    struct FfEffect {
        kind: u16,
        id: i16,
        direction: u16,
        trigger: [u16; 2],
        replay: [u16; 2],
        _pad: u16,
        level: i16,
        envelope: [u16; 4],
        _rest: [u8; 22],
    }

    #[repr(C)]
    struct InputEvent {
        time: [libc::c_long; 2],
        kind: u16,
        code: u16,
        value: i32,
    }

    #[derive(Default)]
    pub struct Dev {
        ff: Option<(File, i16)>,
        tried_ff: bool,
        level: i16,
    }

    fn find<'a>(g: &'a gilrs::Gilrs) -> Option<gilrs::Gamepad<'a>> {
        g.gamepads().map(|(_, gp)| gp).find(|gp| is_wheel(gp.vendor_id(), gp.product_id()))
    }

    pub fn dump_codes(g: &gilrs::Gilrs) {
        if let Some(gp) = find(g) {
            let axes: Vec<_> = gp.state().axes().filter(|(c, _)| c.into_u32() >> 16 == EV_ABS).map(|(c, d)| (format!("{:#x}", c.into_u32() & 0xffff), d.value())).collect();
            let btns: Vec<_> = gp.state().buttons().filter(|(_, d)| d.is_pressed()).map(|(c, _)| format!("{:#x}", c.into_u32() & 0xffff)).collect();
            eprintln!("wheel: axes {axes:?} buttons down {btns:?}");
        }
    }

    impl Dev {
        pub fn read(&mut self, g: Option<&gilrs::Gilrs>, c: &WheelCfg) -> Option<Raw> {
            let gp = find(g?)?;
            let st = gp.state();
            let axis = |code: u16| st.axes().find(|(k, _)| k.into_u32() == (EV_ABS << 16) | code as u32).map(|(_, d)| d.value());
            let btn = |code: u16| st.buttons().any(|(k, d)| k.into_u32() == (EV_KEY << 16) | code as u32 && d.is_pressed());
            let mut raw = Raw { steer: axis(c.steer_axis).unwrap_or(0.0), pedals: [axis(c.throttle_axis), axis(c.brake_axis), axis(c.clutch_axis)], held: 0 };
            // G920 face buttons come as BTN_TRIGGER.. in this order; the d-pad is the hat
            use gilrs::Button as B;
            let face = [(0x120, WBtn::A), (0x121, WBtn::B), (0x122, WBtn::X), (0x123, WBtn::Y), (0x126, WBtn::Menu), (0x127, WBtn::View), (0x128, WBtn::Rsb), (0x129, WBtn::Lsb)];
            for (code, b) in face {
                if btn(code) {
                    raw.held |= bit(b);
                }
            }
            for (code, b) in [(c.shift_up_button, WBtn::ShiftUp), (c.shift_down_button, WBtn::ShiftDown)] {
                if btn(code) {
                    raw.held |= bit(b);
                }
            }
            let (hx, hy) = (axis(0x10).unwrap_or(0.0), axis(0x11).unwrap_or(0.0));
            for (on, b, pb) in [(hy < -0.5, WBtn::Up, B::DPadUp), (hy > 0.5, WBtn::Down, B::DPadDown), (hx < -0.5, WBtn::Left, B::DPadLeft), (hx > 0.5, WBtn::Right, B::DPadRight)] {
                if on || gp.is_pressed(pb) {
                    raw.held |= bit(b);
                }
            }
            if !self.tried_ff {
                self.tried_ff = true;
                self.ff = open_ff();
            }
            Some(raw)
        }

        pub fn force(&mut self, f: f32) {
            let level = (f * 32767.0) as i16;
            let Some((file, id)) = self.ff.as_mut() else { return };
            if (level as i32 - self.level as i32).abs() < 160 {
                return;
            }
            self.level = level;
            let mut e = effect(*id, level);
            unsafe { libc::ioctl(file.as_raw_fd(), EVIOCSFF, &mut e as *mut FfEffect) };
        }
    }

    fn effect(id: i16, level: i16) -> FfEffect {
        // direction 0x4000 is along the wheel's axis; the level's sign picks the side
        FfEffect { kind: FF_CONSTANT, id, direction: 0x4000, trigger: [0; 2], replay: [0; 2], _pad: 0, level, envelope: [0; 4], _rest: [0; 22] }
    }

    fn send(f: &mut File, code: u16, value: i32) -> std::io::Result<()> {
        let e = InputEvent { time: [0; 2], kind: EV_FF, code, value };
        let bytes = unsafe { std::slice::from_raw_parts(&e as *const InputEvent as *const u8, std::mem::size_of::<InputEvent>()) };
        f.write_all(bytes)
    }

    /// Find the wheel's /dev/input/event node and start a constant-force effect on it.
    fn open_ff() -> Option<(File, i16)> {
        for entry in std::fs::read_dir("/sys/class/input").ok()?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("event") {
                continue;
            }
            let id = |f: &str| std::fs::read_to_string(entry.path().join("device/id").join(f)).ok().and_then(|s| u16::from_str_radix(s.trim(), 16).ok());
            if !is_wheel(id("vendor"), id("product")) {
                continue;
            }
            let Ok(mut file) = std::fs::OpenOptions::new().read(true).write(true).open(format!("/dev/input/{name}")) else {
                eprintln!("wheel: can't open /dev/input/{name} for force feedback (permissions?)");
                continue;
            };
            let _ = send(&mut file, FF_AUTOCENTER, 0);
            let _ = send(&mut file, FF_GAIN, 0xffff);
            let mut e = effect(-1, 0);
            if unsafe { libc::ioctl(file.as_raw_fd(), EVIOCSFF, &mut e as *mut FfEffect) } < 0 {
                continue;
            }
            send(&mut file, e.id as u16, 1).ok()?;
            return Some((file, e.id));
        }
        None
    }
}

#[cfg(windows)]
mod imp {
    use super::{Raw, WBtn, WheelCfg, bit};
    use std::time::{Duration, Instant};
    use windows::Foundation::TimeSpan;
    use windows::Gaming::Input::ForceFeedback::{ConstantForceEffect, ForceFeedbackLoadEffectResult};
    use windows::Gaming::Input::{IGameController, OptionalUINavigationButtons as Opt, RacingWheel, RacingWheelButtons as Rb, RequiredUINavigationButtons as Req, UINavigationController};
    use windows_core::Interface;

    pub const PEDALS_SCALED: bool = true;

    #[derive(Default)]
    pub struct Dev {
        wheel: Option<(RacingWheel, Option<UINavigationController>)>,
        effect: Option<ConstantForceEffect>,
        next_scan: Option<Instant>,
        level: f32,
    }

    pub fn dump_codes(_: &gilrs::Gilrs) {}

    impl Dev {
        fn scan(&mut self) {
            if self.next_scan.is_some_and(|t| Instant::now() < t) {
                return;
            }
            self.next_scan = Some(Instant::now() + Duration::from_secs(1));
            let Ok(list) = RacingWheel::RacingWheels() else { return };
            let Ok(w) = list.GetAt(0) else { return };
            let nav = w.cast::<IGameController>().ok().and_then(|g| UINavigationController::FromGameController(&g).ok());
            self.effect = (|| {
                let motor = w.WheelMotor().ok()?;
                let e = ConstantForceEffect::new().ok()?;
                (motor.LoadEffectAsync(&e).ok()?.join().ok()? == ForceFeedbackLoadEffectResult::Succeeded).then_some(e)
            })();
            self.level = f32::NAN;
            self.wheel = Some((w, nav));
        }

        pub fn read(&mut self, _: Option<&gilrs::Gilrs>, _: &WheelCfg) -> Option<Raw> {
            if self.wheel.is_none() {
                self.scan();
            }
            let Some((w, nav)) = self.wheel.as_ref() else { return None };
            let Ok(r) = w.GetCurrentReading() else {
                // unplugged
                self.wheel = None;
                self.effect = None;
                return None;
            };
            let mut raw = Raw { steer: r.Wheel as f32, pedals: [Some(r.Throttle as f32), Some(r.Brake as f32), Some(r.Clutch as f32)], held: 0 };
            let b = r.Buttons.0;
            let map = [
                (Rb::NextGear, WBtn::ShiftUp),
                (Rb::PreviousGear, WBtn::ShiftDown),
                (Rb::DPadUp, WBtn::Up),
                (Rb::DPadDown, WBtn::Down),
                (Rb::DPadLeft, WBtn::Left),
                (Rb::DPadRight, WBtn::Right),
                (Rb::Button1, WBtn::A),
                (Rb::Button2, WBtn::B),
                (Rb::Button3, WBtn::X),
                (Rb::Button4, WBtn::Y),
            ];
            for (m, wb) in map {
                if b & m.0 != 0 {
                    raw.held |= bit(wb);
                }
            }
            // Menu / View (and A/B, to be safe) are certain through the navigation view of the wheel
            if let Some(n) = nav.as_ref().and_then(|n| n.GetCurrentReading().ok()) {
                let (q, o) = (n.RequiredButtons.0, n.OptionalButtons.0);
                for (m, wb) in [(Req::Menu, WBtn::Menu), (Req::View, WBtn::View), (Req::Accept, WBtn::A), (Req::Cancel, WBtn::B)] {
                    if q & m.0 != 0 {
                        raw.held |= bit(wb);
                    }
                }
                for (m, wb) in [(Opt::Context1, WBtn::X), (Opt::Context2, WBtn::Y)] {
                    if o & m.0 != 0 {
                        raw.held |= bit(wb);
                    }
                }
            }
            Some(raw)
        }

        pub fn force(&mut self, f: f32) {
            let Some(e) = self.effect.as_ref() else { return };
            if (f - self.level).abs() < 0.005 {
                return;
            }
            let first = self.level.is_nan();
            self.level = f;
            // a long effect whose strength we keep changing
            let _ = e.SetParameters(windows_numerics::Vector3 { X: f, Y: 0.0, Z: 0.0 }, TimeSpan { Duration: 36_000_000_000 });
            if first {
                let _ = e.Start();
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::{Raw, WheelCfg};
    pub const PEDALS_SCALED: bool = false;
    #[derive(Default)]
    pub struct Dev;
    pub fn dump_codes(_: &gilrs::Gilrs) {}
    impl Dev {
        pub fn read(&mut self, _: Option<&gilrs::Gilrs>, _: &WheelCfg) -> Option<Raw> {
            None
        }
        pub fn force(&mut self, _: f32) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::WheelState;
    use glam::Quat;

    /// Both front wheels hitting the same bump must not kick the rim to one side, whichever way
    /// the car is pointing.
    #[test]
    fn even_bump_does_not_pull_the_rim() {
        for k in 0..16 {
            let rot = Quat::from_rotation_y(k as f32 * std::f32::consts::TAU / 16.0);
            let pos = Vec3::new(3.0, 1.0, -7.0);
            let mut s = VehicleState { pos, rot, vel: rot * Vec3::new(0.0, 0.0, -25.0), ..Default::default() };
            for (i, x) in [(0, -0.75f32), (1, 0.75)] {
                s.wheels[i] = WheelState { pos: pos + rot * Vec3::new(x, -0.3, -1.3), on_ground: true, load: 3500.0, susp_vel: 2.0, ..Default::default() };
            }
            let f = feedback(&s, 0.0);
            assert!(f.abs() < 1e-4, "heading {k}/16: rim pushed {f}");
            // a bump under one wheel kicks the same way for every heading
            s.wheels[1].susp_vel = 0.0;
            assert!(feedback(&s, 0.0) < -0.1, "heading {k}/16");
        }
    }
}
