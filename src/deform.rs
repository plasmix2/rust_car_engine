//! Deformable ground: tyres press ruts into the surface, spin digs holes, and the dug-out material
//! piles up in berms beside the track. Both the physics and the renderer read this map.
//!
//! The stage is covered by 4 m tiles, allocated only where something has driven.
use glam::{Vec2, Vec3};

use crate::world::HALF_EXTENT;

pub const TEX: f32 = 0.0625; // metres per texel
pub const TILE: usize = 64; // texels per tile side
pub const TILE_M: f32 = TEX * TILE as f32; // 4 m
pub const SIDE: usize = (2.0 * HALF_EXTENT / TILE_M) as usize; // tiles per map side

/// Interleaved [height (m, negative = rut), swept 0..1] per texel.
pub struct Tile {
    pub px: Vec<[f32; 2]>,
}

pub struct Deform {
    tiles: Vec<Option<Box<Tile>>>,
    /// Tiles changed since the renderer last looked.
    pub dirty: Vec<(usize, usize)>,
}

/// One tyre's contact this frame.
pub struct Stamp {
    pub from: Vec3,
    pub to: Vec3,
    /// direction the wheel is pointing (world, flat)
    pub heading: Vec2,
    pub half_width: f32,
    pub load: f32,
    pub slip_speed: f32,
    pub surface: u8,
    pub wet: f32,
    pub dt: f32,
}

impl Deform {
    pub fn new() -> Self {
        Deform { tiles: (0..SIDE * SIDE).map(|_| None).collect(), dirty: Vec::new() }
    }

    pub fn tile(&self, tx: usize, tz: usize) -> Option<&Tile> {
        self.tiles.get(tz * SIDE + tx).and_then(|t| t.as_deref())
    }

    #[inline]
    fn texel(x: f32, z: f32) -> (i32, i32) {
        (((x + HALF_EXTENT) / TEX).floor() as i32, ((z + HALF_EXTENT) / TEX).floor() as i32)
    }

    #[inline]
    fn get(&self, x: f32, z: f32) -> [f32; 2] {
        let (i, j) = Self::texel(x, z);
        let lim = (SIDE * TILE) as i32;
        if i < 0 || j < 0 || i >= lim || j >= lim {
            return [0.0; 2];
        }
        let (i, j) = (i as usize, j as usize);
        match &self.tiles[(j / TILE) * SIDE + i / TILE] {
            Some(t) => t.px[(j % TILE) * TILE + i % TILE],
            None => [0.0; 2],
        }
    }

    /// Height as a tyre feels it: averaged over the contact patch, so ruts guide the wheel without
    /// the point contact rattling over every texel.
    pub fn felt(&self, x: f32, z: f32) -> f32 {
        const R: f32 = 0.11;
        let s = self.get(x, z)[0] * 2.0 + self.get(x + R, z)[0] + self.get(x - R, z)[0] + self.get(x, z + R)[0] + self.get(x, z - R)[0];
        s / 6.0
    }

    /// How clean-swept the surface is (0 = loose, 1 = packed racing line).
    pub fn swept(&self, x: f32, z: f32) -> f32 {
        self.get(x, z)[1]
    }

    pub fn stamp(&mut self, s: &Stamp) {
        // tarmac takes no ruts
        if s.load < 200.0 || s.surface == crate::world::SURF_ASPHALT {
            return;
        }
        let Soil { roll, deepest, dig_rate, berm, push } = Soil::of(s.surface);
        let soft = 1.0 + 0.7 * s.wet;
        let press = (s.load / 4000.0).powf(0.7).min(2.0) * soft;
        let dig = (s.slip_speed * s.dt * 0.020 * dig_rate * soft).min(0.02);
        // even a wheel spinning on the spot covers the length of its contact patch
        let h = if s.heading.length_squared() > 1e-6 { s.heading.normalize() } else { Vec2::Y };
        let (mut a, mut b) = (Vec2::new(s.from.x, s.from.z), Vec2::new(s.to.x, s.to.z));
        if (b - a).length() > 3.0 {
            a = b; // teleported (reset): do not draw a line across the map
        }
        let dir = if (b - a).length() > 0.02 { (b - a).normalize() } else { h };
        // Each frame's mark overlaps the last one by 2 * EXT. Weighting every texel by how much of
        // the step it belongs to (a soft start minus a soft end) makes the weights of successive
        // frames add up to exactly one, so a pass leaves the same mark at any speed or frame rate.
        // Without it the overlaps got two coats and the berms came out as pale dashes.
        const EXT: f32 = 0.09;
        let step = (b - a).dot(dir).max(0.0);
        let ramp = |s: f32| ((s + EXT) / (2.0 * EXT)).clamp(0.0, 1.0);
        a -= dir * EXT;
        b += dir * EXT;
        let len = (b - a).length();
        // the footprint is wider when the tyre is sliding sideways
        let cross = (dir.x * h.y - dir.y * h.x).abs();
        let hw = s.half_width * (1.0 - cross) + 0.11 * cross + 0.02;
        let pad = hw + berm;
        let (i0, j0) = Self::texel(a.x.min(b.x) - pad, a.y.min(b.y) - pad);
        let (i1, j1) = Self::texel(a.x.max(b.x) + pad, a.y.max(b.y) + pad);
        let lim = (SIDE * TILE) as i32 - 1;
        for j in j0.max(0)..=j1.min(lim) {
            for i in i0.max(0)..=i1.min(lim) {
                let p = Vec2::new(-HALF_EXTENT + (i as f32 + 0.5) * TEX, -HALF_EXTENT + (j as f32 + 0.5) * TEX);
                let rel = p - a;
                let along = rel.dot(dir);
                if along < 0.0 || along > len {
                    continue;
                }
                let lat = (rel.x * dir.y - rel.y * dir.x).abs();
                if lat > pad {
                    continue;
                }
                let w = ramp(along - EXT) - ramp(along - EXT - step);
                let (ti, tj) = (i as usize / TILE, j as usize / TILE);
                let slot = &mut self.tiles[tj * SIDE + ti];
                if slot.is_none() {
                    *slot = Some(Box::new(Tile { px: vec![[0.0; 2]; TILE * TILE] }));
                }
                if !self.dirty.contains(&(ti, tj)) {
                    self.dirty.push((ti, tj));
                }
                let t = &mut slot.as_mut().unwrap().px[(j as usize % TILE) * TILE + i as usize % TILE];
                // a gentle, smooth unevenness (half-metre scale) so the marks do not look machined
                let n = 1.0 + 0.16 * (smooth_noise(i, j) - 0.5);
                if lat <= hw {
                    // rounded rut: flat-ish bottom easing up to the rim
                    let edge = 0.5 + 0.5 * (std::f32::consts::PI * (lat / hw).powf(1.6)).cos();
                    let target = -roll * press * edge * n * (1.0 + 0.6 * t[1]);
                    if t[0] > target {
                        // 55% of the way per pass, however many frames the pass is split over
                        t[0] += (target - t[0]) * (1.0 - 0.45f32.powf(w));
                    }
                    t[0] = (t[0] - dig * edge * n).max(-deepest * soft.min(1.4));
                    t[1] = (t[1] + 0.06 * w + dig * 4.0).min(1.0);
                } else {
                    // the berm rises from the rim and falls away again, with no step at either side
                    let k = (std::f32::consts::PI * (lat - hw) / berm).sin().max(0.0);
                    let pile = (roll * press * push * 2.0 * w + dig * 0.9) * k * n;
                    // ruts already there get partly refilled; fresh ground gains a berm
                    t[0] = (t[0] + pile).min(deepest * 0.3 * k.max(0.3)).max(t[0]);
                    t[1] *= 1.0 - 0.005 * w;
                }
            }
        }
    }
}

/// How a surface gives under a tyre.
struct Soil {
    /// rut depth (m) from rolling at a normal load
    roll: f32,
    /// deepest a hole can get (m)
    deepest: f32,
    /// how fast wheelspin digs, relative to gravel
    dig_rate: f32,
    /// width (m) of the ridge pushed up beside the rut
    berm: f32,
    /// how much of the rut volume ends up in that ridge
    push: f32,
}

impl Soil {
    fn of(surface: u8) -> Soil {
        use crate::world::*;
        match surface {
            // compacted stones: shallow tracks, a little loose stuff kicked aside
            SURF_GRAVEL => Soil { roll: 0.013, deepest: 0.045, dig_rate: 0.5, berm: 0.14, push: 0.18 },
            SURF_ROAD_EDGE => Soil { roll: 0.022, deepest: 0.065, dig_rate: 0.7, berm: 0.15, push: 0.20 },
            // turf: the blades lie down rather than the ground giving way (the renderer squashes
            // them where it has been swept), so only a faint dent; wheelspin can still tear it up
            SURF_GRASS => Soil { roll: 0.005, deepest: 0.030, dig_rate: 0.35, berm: 0.10, push: 0.04 },
            // mud: deep, and squeezed up into tall ridges
            SURF_MUD => Soil { roll: 0.060, deepest: 0.170, dig_rate: 1.4, berm: 0.22, push: 0.30 },
            // snow: the deepest, packs down rather than digging, pushes up wide banks
            SURF_SNOW => Soil { roll: 0.085, deepest: 0.230, dig_rate: 1.1, berm: 0.26, push: 0.26 },
            _ => Soil { roll: 0.0, deepest: 0.0, dig_rate: 0.0, berm: 0.1, push: 0.0 },
        }
    }
}

/// 0..1 value noise over texels, varying over about half a metre.
fn smooth_noise(i: i32, j: i32) -> f32 {
    const S: i32 = 8;
    let h = |a: i32, b: i32| {
        let h = (a.wrapping_mul(374_761_393) ^ b.wrapping_mul(668_265_263)) as u32;
        let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h >> 16) & 0xff) as f32 / 255.0
    };
    let (ci, cj) = (i.div_euclid(S), j.div_euclid(S));
    let (fx, fz) = (i.rem_euclid(S) as f32 / S as f32, j.rem_euclid(S) as f32 / S as f32);
    let (ux, uz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let a = h(ci, cj) + (h(ci + 1, cj) - h(ci, cj)) * ux;
    let b = h(ci, cj + 1) + (h(ci + 1, cj + 1) - h(ci, cj + 1)) * ux;
    a + (b - a) * uz
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruts_deepen_with_wheelspin_and_stay_bounded() {
        let mk = |slip: f32| Stamp { from: Vec3::ZERO, to: Vec3::new(0.0, 0.0, -0.3), heading: Vec2::new(0.0, -1.0), half_width: 0.1, load: 4000.0, slip_speed: slip, surface: 0, wet: 0.0, dt: 1.0 / 60.0 };
        let mut roll = Deform::new();
        for _ in 0..20 { roll.stamp(&mk(0.0)); }
        let mut spin = Deform::new();
        for _ in 0..200 { spin.stamp(&mk(8.0)); }
        let (r, s) = (roll.felt(0.0, -0.15), spin.felt(0.0, -0.15));
        println!("rut: rolling {:.1} cm, wheelspin {:.1} cm", r * 100.0, s * 100.0);
        assert!(r < -0.005 && r > -0.09);
        assert!(s < r && s > -0.16);
        // berm beside the hole
        let side = spin.get(0.2, -0.15)[0];
        assert!(side > 0.005, "no berm: {side}");
    }

    /// A straight run at speed leaves an even berm, not a dashed one, at any frame rate.
    #[test]
    fn berms_are_even_along_the_track() {
        for (speed, fps) in [(25.0f32, 60.0f32), (12.0, 144.0), (35.0, 40.0)] {
            let mut d = Deform::new();
            let dir = Vec3::new(0.6, 0.0, -0.8);
            let step = speed / fps;
            for k in 0..((20.0 / step) as usize) {
                let from = dir * (k as f32 * step);
                d.stamp(&Stamp { from, to: from + dir * step, heading: Vec2::new(dir.x, dir.z), half_width: 0.1, load: 4000.0, slip_speed: 0.0, surface: crate::world::SURF_GRAVEL, wet: 0.0, dt: 1.0 / fps });
            }
            // along the crest of the berm, beside the tyre
            let side = Vec3::new(0.8, 0.0, 0.6);
            let crest: Vec<f32> = (0..200)
                .map(|i| (0..16).map(|j| { let p = dir * (4.0 + i as f32 * 0.06) + side * (0.1 + j as f32 * 0.01); d.get(p.x, p.z)[0] }).fold(f32::MIN, f32::max))
                .collect();
            // (10th and 90th percentiles: single texels dip where the line crosses the grid)
            let mut c = crest.clone();
            c.sort_by(f32::total_cmp);
            let (lo, hi) = (c[20], c[180]);
            println!("berm at {speed} m/s, {fps} fps: {:.2}..{:.2} mm", lo * 1000.0, hi * 1000.0);
            assert!(lo > 0.003, "berm too faint to see: {lo}");
            assert!(hi < lo * 1.35, "dashed berm: {lo}..{hi}");
        }
    }

    #[test]
    fn softer_ground_takes_deeper_ruts() {
        use crate::world::*;
        let depth = |surface: u8| {
            let mut d = Deform::new();
            for _ in 0..30 {
                d.stamp(&Stamp { from: Vec3::ZERO, to: Vec3::new(0.0, 0.0, -0.3), heading: Vec2::new(0.0, -1.0), half_width: 0.1, load: 4000.0, slip_speed: 1.0, surface, wet: 0.0, dt: 1.0 / 60.0 });
            }
            -d.felt(0.0, -0.15)
        };
        let (g, m, s) = (depth(SURF_GRAVEL), depth(SURF_MUD), depth(SURF_SNOW));
        println!("ruts: gravel {:.1} cm, mud {:.1} cm, snow {:.1} cm", g * 100.0, m * 100.0, s * 100.0);
        assert!(g > 0.003 && g < m && m < s, "{g} {m} {s}");
        // across the rut the ground rises steadily from the bottom to the top of the berm, then falls
        // away: no lumps or steps
        let mut d = Deform::new();
        for _ in 0..30 {
            d.stamp(&Stamp { from: Vec3::ZERO, to: Vec3::new(0.0, 0.0, -0.3), heading: Vec2::new(0.0, -1.0), half_width: 0.1, load: 4000.0, slip_speed: 1.0, surface: SURF_SNOW, wet: 0.0, dt: 1.0 / 60.0 });
        }
        let row: Vec<f32> = (0..=8).map(|k| d.get(k as f32 * TEX, -0.15)[0]).collect();
        let top = row.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert!(row[..=top].windows(2).all(|w| w[1] >= w[0] - 1e-4), "lumpy rut: {row:?}");
        assert!(row[top..].windows(2).all(|w| w[1] <= w[0] + 1e-4), "lumpy berm: {row:?}");
        assert!(row[top] < 0.6 * -row[0], "berm taller than the rut is deep: {row:?}");
    }
}
