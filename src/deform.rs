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
        // how soft each surface is: (rolling rut, deepest hole)
        let (roll, deepest) = match s.surface {
            0 => (0.034, 0.10),
            1 => (0.048, 0.13),
            _ => (0.042, 0.13),
        };
        let soft = 1.0 + 0.7 * s.wet;
        let press = (s.load / 4000.0).powf(0.7).min(2.0) * soft;
        let dig = (s.slip_speed * s.dt * 0.020 * soft).min(0.02);
        // even a wheel spinning on the spot covers the length of its contact patch
        let h = if s.heading.length_squared() > 1e-6 { s.heading.normalize() } else { Vec2::Y };
        let (mut a, mut b) = (Vec2::new(s.from.x, s.from.z), Vec2::new(s.to.x, s.to.z));
        if (b - a).length() > 3.0 {
            a = b; // teleported (reset): do not draw a line across the map
        }
        let dir = if (b - a).length() > 0.02 { (b - a).normalize() } else { h };
        a -= dir * 0.09;
        b += dir * 0.09;
        let len = (b - a).length();
        // the footprint is wider when the tyre is sliding sideways
        let cross = (dir.x * h.y - dir.y * h.x).abs();
        let hw = s.half_width * (1.0 - cross) + 0.11 * cross + 0.02;
        let berm = 0.16;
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
                let (ti, tj) = (i as usize / TILE, j as usize / TILE);
                let slot = &mut self.tiles[tj * SIDE + ti];
                if slot.is_none() {
                    *slot = Some(Box::new(Tile { px: vec![[0.0; 2]; TILE * TILE] }));
                }
                if !self.dirty.contains(&(ti, tj)) {
                    self.dirty.push((ti, tj));
                }
                let t = &mut slot.as_mut().unwrap().px[(j as usize % TILE) * TILE + i as usize % TILE];
                // lumpy, so the marks do not look machined
                let n = {
                    let h = (i.wrapping_mul(374_761_393) ^ j.wrapping_mul(668_265_263)) as u32;
                    let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
                    0.75 + 0.5 * ((h >> 16) & 0xff) as f32 / 255.0
                };
                if lat <= hw {
                    let edge = 1.0 - (lat / hw).powi(4) * 0.5;
                    let target = -roll * press * edge * n * (1.0 + 0.6 * t[1]);
                    if t[0] > target {
                        t[0] += (target - t[0]) * 0.7;
                    }
                    t[0] = (t[0] - dig * edge * n).max(-deepest * soft.min(1.4));
                    t[1] = (t[1] + 0.06 + dig * 4.0).min(1.0);
                } else {
                    let k = 1.0 - (lat - hw) / berm;
                    let pile = (roll * press * 0.22 + dig * 0.9) * k * n;
                    // ruts already there get partly refilled; fresh ground gains a berm
                    t[0] = (t[0] + pile).min(0.05 * k.max(0.3)).max(t[0]);
                    t[1] *= 0.995;
                }
            }
        }
    }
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
}
