//! Controller rumble: the two motors in a gamepad (PS4 / PS5 / Xbox) buzz with the road.
//!
//! * `Rumble::mix` turns the car's state into two motor levels, 0..1: the big (left, heavy)
//!   motor for thumps (bumps, landings, crashes) and the small (right, light) motor for
//!   texture (gravel chatter, scraping the floor, wheelspin, ABS).
//! * `Rumble::send` hands them to every pad that can rumble: through gilrs (Linux, where the
//!   kernel drives the DualShock, and Xbox pads / DS4Windows / Steam on Windows), and on
//!   Windows straight to a PlayStation pad on USB, which Windows itself can't rumble.
//!
//! Strength is the "Rumble" row in Settings (`rumble` in settings.toml: 0 off .. 3 strong).

use crate::common::VehicleState;
use crate::world::{SURF_ASPHALT, SURF_GRASS, SURF_GRAVEL, SURF_MUD, SURF_ROAD_EDGE, SURF_SNOW};

pub const LEVELS: [&str; 4] = ["Off", "Light", "Normal", "Strong"];
const GAIN: [f32; 4] = [0.0, 0.5, 1.0, 1.45];

/// How much each surface chatters under the tyres (small motor), at speed.
fn texture(surface: u8) -> f32 {
    match surface {
        SURF_GRAVEL => 0.22,
        SURF_ROAD_EDGE => 0.32,
        SURF_GRASS => 0.26,
        SURF_ASPHALT => 0.03,
        SURF_MUD => 0.30,
        SURF_SNOW => 0.12,
        _ => 0.2,
    }
}

pub struct Rumble {
    /// 0 = off .. 3 = strong
    pub level: u8,
    hit: f32,
    thump: f32,
    bumps: f32,
    air: f32,
    clock: f32,
    out: Out,
}

impl Rumble {
    pub fn new(level: u8) -> Self {
        Rumble { level: level.min(3), hit: 0.0, thump: 0.0, bumps: 0.0, air: 0.0, clock: 0.0, out: Out::default() }
    }

    pub fn name(&self) -> &'static str {
        LEVELS[self.level as usize]
    }

    /// Motor levels (big, small), each 0..1, for this frame of driving.
    pub fn mix(&mut self, s: &VehicleState, dt: f32) -> (f32, f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.clock += dt;
        let v = s.vel.length();
        let pace = (v / 20.0).min(1.0);
        let grounded: Vec<_> = s.wheels.iter().filter(|w| w.on_ground).collect();

        // landings: the longer the car flew, the harder it hits
        let peak = s.wheels.iter().map(|w| w.susp_vel).fold(0.0f32, f32::max);
        if grounded.is_empty() {
            self.air += dt;
        } else {
            if self.air > 0.25 {
                self.thump = self.thump.max((self.air * 0.6 + peak * 0.2).clamp(0.3, 1.0));
            }
            self.air = 0.0;
        }
        // crashes: speed lost into a tree, rock, rail or another car
        if s.impact.is_finite() && s.impact > 0.3 {
            self.hit = self.hit.max((s.impact / 6.0).min(1.0));
        }
        self.hit *= (-dt / 0.2).exp();
        self.thump *= (-dt / 0.16).exp();

        // bumps, potholes, rocks and kerbs: the springs being punched
        let punch: f32 = grounded
            .iter()
            .map(|w| (w.susp_vel.abs() - 0.18).max(0.0).powf(1.25))
            .sum::<f32>()
            * 0.34;
        let k = if punch > self.bumps { 1.0 - (-dt / 0.02).exp() } else { 1.0 - (-dt / 0.09).exp() };
        self.bumps += (punch.min(1.0) - self.bumps) * k;

        // the ground's grain, with a little wobble so it feels like texture, not a hum
        let n = grounded.len().max(1) as f32;
        let grain = grounded.iter().map(|w| texture(w.surface)).sum::<f32>() / n * (grounded.len() as f32 / 4.0);
        // Irregular grain avoids a smooth electric hum while keeping a steady contact bed.
        let wobble = 0.82
            + 0.11 * (self.clock * 31.0).sin() * (self.clock * 7.7).sin()
            + 0.07 * (self.clock * 53.0 + 0.7).sin();
        let mud = grounded.iter().filter(|w| w.surface == SURF_MUD).count() as f32 / 4.0;
        let slide = grounded.iter().map(|w| w.slip_speed.max(0.0)).fold(0.0f32, f32::max);
        let lateral = grounded
            .iter()
            .map(|w| (w.slip_angle.abs() / 0.32).clamp(0.0, 1.0) * (v / 12.0).clamp(0.0, 1.0))
            .fold(0.0f32, f32::max);
        let scrape = (s.scrape.max(0.0) / 36000.0).sqrt().min(1.0);
        // ABS chatters in short pulses rather than switching the motor fully off every other frame.
        let abs_pulse = (0.58 + 0.42 * (self.clock * 75.4).sin()).max(0.0);
        let abs = s.abs.clamp(0.0, 1.0) * abs_pulse;

        let big = self.hit + self.thump + self.bumps + mud * pace * 0.15 + scrape * 0.2;
        let small = grain * pace * wobble
            + (slide / 7.0).min(1.0) * 0.22
            + lateral * 0.20
            + scrape * 0.6
            + abs * 0.36
            + self.hit * 0.7
            + self.thump * 0.4
            + self.bumps * 0.5;
        let g = GAIN[self.level.min(3) as usize];
        let clean = |x: f32| if x.is_finite() { (x * g).clamp(0.0, 1.0) } else { 0.0 };
        (clean(big), clean(small))
    }

    /// Motors to (big, small); pass (0, 0) when not driving. Pads that are steering wheels
    /// are left alone (they have their own force feedback).
    pub fn send(&mut self, pads: Option<&mut gilrs::Gilrs>, big: f32, small: f32) {
        let (big, small) = if self.level == 0 { (0.0, 0.0) } else { (big, small) };
        if let Some(g) = pads {
            self.out.gilrs(g, big, small);
        }
        #[cfg(windows)]
        self.out.playstation(big, small);
    }
}

#[derive(Default)]
struct Out {
    /// one effect per motor at full power; the level is the effect's gain
    effects: Option<(gilrs::ff::Effect, gilrs::ff::Effect)>,
    pads: Vec<gilrs::GamepadId>,
    last: (f32, f32),
    check: u32,
    #[cfg(windows)]
    ps: Option<std::sync::mpsc::Sender<(u8, u8)>>,
    #[cfg(windows)]
    ps_last: (u8, u8),
}

impl Out {
    fn gilrs(&mut self, g: &mut gilrs::Gilrs, big: f32, small: f32) {
        use gilrs::ff::{BaseEffect, BaseEffectType, EffectBuilder};
        // look for pads coming and going about twice a second
        self.check += 1;
        if self.check % 30 == 1 {
            let pads: Vec<_> = g
                .gamepads()
                .filter(|(_, p)| p.is_ff_supported() && !crate::wheel::is_wheel(p.vendor_id(), p.product_id()))
                .map(|(id, _)| id)
                .collect();
            if pads != self.pads {
                self.effects = None;
                self.pads = pads;
                if !self.pads.is_empty() {
                    let mut make = |kind| {
                        EffectBuilder::new()
                            .add_effect(BaseEffect { kind, ..Default::default() })
                            .gamepads(&self.pads)
                            .gain(0.0)
                            .finish(g)
                            .ok()
                    };
                    if let (Some(a), Some(b)) = (make(BaseEffectType::Strong { magnitude: u16::MAX }), make(BaseEffectType::Weak { magnitude: u16::MAX })) {
                        let _ = a.play();
                        let _ = b.play();
                        self.effects = Some((a, b));
                        self.last = (-1.0, -1.0);
                    }
                }
            }
        }
        if let Some((a, b)) = &self.effects {
            if (big - self.last.0).abs() > 0.01 || (big == 0.0) != (self.last.0 == 0.0) {
                let _ = a.set_gain(big);
            }
            if (small - self.last.1).abs() > 0.01 || (small == 0.0) != (self.last.1 == 0.0) {
                let _ = b.set_gain(small);
            }
            self.last = (big, small);
        }
    }

    /// DualShock 4 / DualSense on USB, written to directly from a helper thread so a slow
    /// device never holds up a frame. (Bluetooth is left to Steam / DS4Windows: writing to a
    /// DualShock over Bluetooth switches it to a report Windows can't read the buttons from.)
    #[cfg(windows)]
    fn playstation(&mut self, big: f32, small: f32) {
        let tx = self.ps.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new().name("rumble".into()).spawn(move || ps::run(rx));
            tx
        });
        let m = ((big * 255.0) as u8, (small * 255.0) as u8);
        if m != self.ps_last {
            self.ps_last = m;
            let _ = tx.send(m);
        }
    }
}

#[cfg(windows)]
mod ps {
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::{Duration, Instant};

    const SONY: u16 = 0x054c;
    /// DualShock 4 (first and second model, USB wireless adaptor)
    const DS4: [u16; 3] = [0x05c4, 0x09cc, 0x0ba0];
    /// DualSense, DualSense Edge
    const DS5: [u16; 2] = [0x0ce6, 0x0df2];

    struct Pad {
        dev: hidapi::HidDevice,
        ds5: bool,
    }

    impl Pad {
        fn write(&self, big: u8, small: u8) -> bool {
            let mut r = [0u8; 48];
            if self.ds5 {
                // report 2: flags (compatible vibration + haptics select), then right, left motor
                r[0] = 0x02;
                r[1] = 0x03;
                r[3] = small;
                r[4] = big;
                self.dev.write(&r[..48]).is_ok()
            } else {
                // report 5: flags (motors only, so the light bar is left alone), then right, left
                r[0] = 0x05;
                r[1] = 0x01;
                r[4] = small;
                r[5] = big;
                self.dev.write(&r[..32]).is_ok()
            }
        }
    }

    fn find(api: &mut hidapi::HidApi) -> Vec<Pad> {
        let _ = api.refresh_devices();
        api.device_list()
            .filter(|d| d.vendor_id() == SONY && matches!(d.bus_type(), hidapi::BusType::Usb))
            .filter(|d| DS4.contains(&d.product_id()) || DS5.contains(&d.product_id()))
            .filter_map(|d| Some(Pad { dev: d.open_device(api).ok()?, ds5: DS5.contains(&d.product_id()) }))
            .collect()
    }

    pub fn run(rx: Receiver<(u8, u8)>) {
        let Ok(mut api) = hidapi::HidApi::new() else { return };
        let mut pads: Vec<Pad> = Vec::new();
        let mut looked = Instant::now() - Duration::from_secs(10);
        let mut m = (0u8, 0u8);
        loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(x) => m = x,
                Err(RecvTimeoutError::Timeout) => {}
                // the game is closing: stop the motors
                Err(RecvTimeoutError::Disconnected) => {
                    for p in &pads {
                        p.write(0, 0);
                    }
                    return;
                }
            }
            if pads.is_empty() && looked.elapsed() > Duration::from_secs(3) {
                looked = Instant::now();
                pads = find(&mut api);
            }
            // unplugged pads drop out; the motors are refreshed now and then in case a
            // report went missing
            pads.retain(|p| p.write(m.0, m.1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{VehicleState, WheelState};
    use glam::Vec3;

    fn rolling(surface: u8, kmh: f32) -> VehicleState {
        let w = WheelState { on_ground: true, surface, load: 3000.0, ..Default::default() };
        VehicleState { vel: Vec3::new(0.0, 0.0, kmh / 3.6), wheels: [w; 4], ..Default::default() }
    }

    fn settle(r: &mut Rumble, s: &VehicleState) -> (f32, f32) {
        let mut m = (0.0, 0.0);
        for _ in 0..60 {
            m = r.mix(s, 1.0 / 60.0);
        }
        m
    }

    #[test]
    fn gravel_buzzes_more_than_tarmac() {
        let mut r = Rumble::new(2);
        let gravel = settle(&mut r, &rolling(SURF_GRAVEL, 80.0)).1;
        let tarmac = settle(&mut r, &rolling(SURF_ASPHALT, 80.0)).1;
        let parked = settle(&mut r, &rolling(SURF_GRAVEL, 0.0)).1;
        assert!(gravel > 0.1 && tarmac < 0.05 && parked < 0.01, "{gravel} {tarmac} {parked}");
    }

    #[test]
    fn crashes_and_landings_thump_then_fade() {
        let mut r = Rumble::new(2);
        let mut s = rolling(SURF_ASPHALT, 60.0);
        s.impact = 8.0;
        let crash = r.mix(&s, 1.0 / 60.0).0;
        s.impact = 0.0;
        let after = settle(&mut r, &s).0;
        assert!(crash > 0.9 && after < 0.05, "{crash} {after}");

        let mut fly = s;
        for w in fly.wheels.iter_mut() {
            w.on_ground = false;
        }
        for _ in 0..60 {
            r.mix(&fly, 1.0 / 60.0);
        }
        let land = r.mix(&s, 1.0 / 60.0).0;
        assert!(land > 0.5, "{land}");
    }

    #[test]
    fn off_is_silent_and_strong_is_stronger() {
        let s = rolling(SURF_ROAD_EDGE, 90.0);
        assert_eq!(settle(&mut Rumble::new(0), &s), (0.0, 0.0));
        assert!(settle(&mut Rumble::new(3), &s).1 > settle(&mut Rumble::new(1), &s).1);
    }
}
