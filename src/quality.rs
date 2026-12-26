//! Graphics presets and the automatic resolution scaler that keeps the frame rate up.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    Potato,
    Performance,
    Balanced,
    Quality,
    Ultra,
}

pub const PRESETS: [Preset; 5] = [Preset::Potato, Preset::Performance, Preset::Balanced, Preset::Quality, Preset::Ultra];

impl Preset {
    pub fn name(self) -> &'static str {
        match self {
            Preset::Potato => "Potato",
            Preset::Performance => "Performance",
            Preset::Balanced => "Balanced",
            Preset::Quality => "Quality",
            Preset::Ultra => "Ultra",
        }
    }
    pub fn from_name(s: &str) -> Option<Preset> {
        PRESETS.iter().copied().find(|p| p.name().eq_ignore_ascii_case(s))
    }
    /// The preset a fresh install starts on. A build can pick it with APEX_DEFAULT_PRESET
    /// (the Linux performance build uses Potato).
    pub fn default_for_build() -> Preset {
        option_env!("APEX_DEFAULT_PRESET").and_then(Preset::from_name).unwrap_or(Preset::Balanced)
    }
    /// Most pixels the 3D scene is drawn at, and the widest the HUD layer is drawn. Laptop screens
    /// are often 2880x1800, five million pixels, far more than integrated graphics can fill.
    pub fn limits(self) -> (f32, u32) {
        match self {
            Preset::Potato => (0.8e6, 1600),
            Preset::Performance => (1.3e6, 1920),
            _ => (f32::INFINITY, u32::MAX),
        }
    }
    /// The settings for a window of this size, with the resolution held under [`Preset::limits`].
    pub fn settings_for(self, w: u32, h: u32) -> Quality {
        let mut q = self.settings();
        let cap = (self.limits().0 / (w.max(1) as f32 * h.max(1) as f32)).sqrt();
        q.max_scale = q.max_scale.min(cap);
        q.min_scale = q.min_scale.min(q.max_scale);
        q
    }
    pub fn settings(self) -> Quality {
        match self {
            Preset::Potato => Quality { msaa: 1, shadow_px: 1024, shadows: false, far_shadow: false, wide_pcf: false, bloom_levels: 2, shafts: false, speed_blur: false, view: 0.35, min_scale: 0.35, max_scale: 0.7, auto_scale: true, ssaa: false, soft_shadows: false, grass: 0.5, bloom_boost: false, ssao: false, water: false, car_lod: 2 },
            Preset::Performance => Quality { msaa: 1, shadow_px: 1024, shadows: true, far_shadow: false, wide_pcf: false, bloom_levels: 3, shafts: false, speed_blur: false, view: 0.5, min_scale: 0.35, max_scale: 0.8, auto_scale: true, ssaa: false, soft_shadows: false, grass: 0.3, bloom_boost: false, ssao: false, water: false, car_lod: 1 },
            Preset::Balanced => Quality { msaa: 1, shadow_px: 1024, shadows: true, far_shadow: true, wide_pcf: false, bloom_levels: 4, shafts: false, speed_blur: false, view: 0.8, min_scale: 0.5, max_scale: 1.0, auto_scale: true, ssaa: false, soft_shadows: false, grass: 0.5, bloom_boost: false, ssao: true, water: true, car_lod: 0 },
            Preset::Quality => Quality { msaa: 4, shadow_px: 2048, shadows: true, far_shadow: true, wide_pcf: true, bloom_levels: 5, shafts: true, speed_blur: true, view: 1.0, min_scale: 0.5, max_scale: 1.0, auto_scale: true, ssaa: false, soft_shadows: false, grass: 0.5, bloom_boost: false, ssao: true, water: true, car_lod: 0 },
            // the real thing: supersampled on top of MSAA, 4K soft shadows, twice the grass, and the
            // forest drawn in full detail much further out. The supersampling is the costly part
            // (1.5x per side is 2.25x the pixels), so it eases off towards native resolution when
            // the frame rate falls below about 55 and comes back when there is room again.
            Preset::Ultra => Quality { msaa: 4, shadow_px: 4096, shadows: true, far_shadow: true, wide_pcf: true, bloom_levels: 6, shafts: true, speed_blur: true, view: 1.5, min_scale: 1.0, max_scale: 1.5, auto_scale: true, ssaa: true, soft_shadows: true, grass: 1.0, bloom_boost: true, ssao: true, water: true, car_lod: 0 },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Quality {
    /// 1 or 4
    pub msaa: u32,
    /// 1024, 2048 or 4096
    pub shadow_px: u32,
    /// sun shadows at all
    pub shadows: bool,
    pub far_shadow: bool,
    /// 3x3 shadow filter instead of 2x2
    pub wide_pcf: bool,
    pub bloom_levels: usize,
    pub shafts: bool,
    pub speed_blur: bool,
    /// multiplier on how far plants are drawn
    pub view: f32,
    pub min_scale: f32,
    pub max_scale: f32,
    pub auto_scale: bool,
    /// render above window resolution and filter down (max_scale > 1)
    pub ssaa: bool,
    /// 16-tap rotated Poisson shadow filter with contact hardening
    pub soft_shadows: bool,
    /// fraction of the grass tufts drawn (0..1)
    pub grass: f32,
    /// wider, richer bloom and lens glow
    pub bloom_boost: bool,
    /// screen-space ambient occlusion: contact shade where things meet and in nooks
    pub ssao: bool,
    /// the FFT ocean (waves, foam, deep colour) on the sea, rivers and lakes; off: the simple procedural water
    pub water: bool,
    /// which copy of a detailed car to draw up close: 0 full, 1 and 2 ever lighter
    pub car_lod: usize,
}

/// Steps of render resolution (fraction of the window size per side).
const STEPS: [f32; 13] = [1.5, 1.35, 1.2, 1.0, 0.9, 0.8, 0.72, 0.65, 0.58, 0.5, 0.45, 0.4, 0.35];
const TARGET_FPS: f32 = 40.0;
/// Supersampling is a luxury: it is only kept while the game runs at least this smoothly.
const SSAA_FPS: f32 = 55.0;

pub struct Scaler {
    pub step: usize,
    slow: f32,
    fast: f32,
    hold: f32,
    raise_after: f32,
    since_change: f32,
}

impl Scaler {
    pub fn new(q: &Quality) -> Self {
        let mut s = Scaler { step: 0, slow: 0.0, fast: 0.0, hold: 1.5, raise_after: 6.0, since_change: 0.0 };
        s.reset(q);
        s
    }
    pub fn reset(&mut self, q: &Quality) {
        // start from a safe guess so the first seconds are not a slideshow
        self.step = STEPS.iter().position(|&v| v <= q.max_scale + 1e-3).unwrap_or(0);
        // (supersampled presets start at full quality and back off only if they have to)
        if q.auto_scale && q.max_scale <= 1.0 + 1e-3 {
            self.step = (self.step + 1).min(STEPS.len() - 1).max(STEPS.iter().position(|&v| v <= q.max_scale + 1e-3).unwrap_or(0));
        }
        self.slow = 0.0;
        self.fast = 0.0;
        self.hold = 1.5;
        self.since_change = 0.0;
    }
    pub fn scale(&self, q: &Quality) -> f32 {
        if !q.auto_scale {
            return q.max_scale;
        }
        STEPS[self.step].clamp(q.min_scale, q.max_scale)
    }
    /// Feed one frame time; returns true if the resolution step changed.
    pub fn update(&mut self, dt: f32, q: &Quality) -> bool {
        if !q.auto_scale || !(1e-4..0.5).contains(&dt) {
            return false;
        }
        self.since_change += dt;
        let lo = STEPS.iter().position(|&v| v <= q.max_scale + 1e-3).unwrap_or(0);
        let hi = STEPS.iter().rposition(|&v| v >= q.min_scale - 1e-3).unwrap_or(STEPS.len() - 1);
        let slow_t = if STEPS[self.step] > 1.0 + 1e-3 { 1.0 / SSAA_FPS } else { 1.0 / TARGET_FPS };
        if dt > slow_t {
            self.slow += dt;
            self.fast = 0.0;
        } else {
            self.slow = (self.slow - dt).max(0.0);
            // 60 Hz vsync pins dt near 16.7 ms, so "fast" means we are sitting at the refresh limit
            if dt < 1.0 / 52.0 {
                self.fast += dt;
            } else {
                self.fast = 0.0;
            }
        }
        if self.slow > 0.6 && self.since_change > self.hold && self.step < hi {
            // dropping fast after a recent raise means that step is too heavy: wait longer before trying again
            if self.since_change < 12.0 {
                self.raise_after = (self.raise_after * 2.0).min(60.0);
            }
            self.step += 1;
            self.slow = 0.0;
            self.since_change = 0.0;
            return true;
        }
        if self.fast > self.raise_after && self.step > lo {
            self.step -= 1;
            self.fast = 0.0;
            self.since_change = 0.0;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Scaler, q: &Quality, fps: f32, secs: f32) {
        for _ in 0..(secs * fps) as usize {
            s.update(1.0 / fps, q);
        }
    }

    #[test]
    fn laptop_presets_cap_the_pixels_on_a_big_screen() {
        for p in [Preset::Potato, Preset::Performance] {
            let q = p.settings_for(2880, 1800);
            let s = Scaler::new(&q).scale(&q);
            assert!(2880.0 * s * 1800.0 * s <= p.limits().0 * 1.01, "{p:?} draws at {s}");
        }
        assert_eq!(Preset::Balanced.settings_for(3840, 2160), Preset::Balanced.settings());
    }

    #[test]
    fn ultra_supersampling_backs_off_when_slow_and_returns_with_headroom() {
        let q = Preset::Ultra.settings();
        let mut s = Scaler::new(&q);
        assert_eq!(s.scale(&q), 1.5, "Ultra starts at full supersampling");
        // a card that manages 45 fps at 1.5x: the supersampling is given up step by step
        run(&mut s, &q, 45.0, 20.0);
        assert_eq!(s.scale(&q), 1.0, "still supersampling at 45 fps: {}", s.scale(&q));
        // but Ultra never drops below native resolution
        run(&mut s, &q, 30.0, 30.0);
        assert_eq!(s.scale(&q), 1.0);
        // with lots of headroom it climbs back up
        run(&mut s, &q, 144.0, 60.0);
        assert!(s.scale(&q) > 1.0, "never came back: {}", s.scale(&q));
        // 45 fps is fine for presets that render at or below native resolution
        let qq = Preset::Quality.settings();
        let mut s = Scaler::new(&qq);
        let start = s.scale(&qq);
        run(&mut s, &qq, 45.0, 20.0);
        assert_eq!(s.scale(&qq), start);
    }
}
