//! Point-to-point coastal stages: one road from a start on a headland to a finish on another,
//! winding along a coast with the open sea always on the same side. Gravel tracks branch off it
//! down to the beaches.
//!
//! The plan is laid out in a frame turned to one of the map's diagonals: `u` runs along the coast
//! (start to finish), `v` across it, with the sea at large `v`. The shore is a curve `v = shore(u)`
//! and the road follows it a varying way inland, so it never strays far from the water.
use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};

use super::*;

/// Half the width of the map on a point-to-point stage (m): 2 km square, at 1 m like the loops.
pub const HALF: f32 = 1000.0;
pub const GRID_N: usize = (2.0 * HALF / CELL) as usize + 1;
/// The road runs out this many points (2 m apart) past the finish line, to a lay-by at the end.
pub const RUNOUT: usize = 60;
/// Half the width of a side road down to the beach.
pub const SPUR_HALF: f32 = 2.9;
/// Steepest grade of a side road.
const SPUR_GRADE: f32 = 0.13;

/// Where the coast is: the frame along it and the shore curve.
#[derive(Clone, Debug)]
pub struct Line {
    /// unit vector along the coast, start to finish; the sea is on its left-hand perpendicular
    along: Vec2,
    /// how far either way along the coast the road reaches before the land ends in sea
    reach: f32,
    seed: u32,
}

impl Line {
    pub fn new(seed: u32) -> Line {
        // one of the four diagonals, so the road has the most room
        let k = (hash2(41, 3, seed ^ 0xD1A6) * 4.0) as u32 % 4;
        let a = PI * 0.25 + k as f32 * PI * 0.5;
        let mut l = Line { along: Vec2::new(a.cos(), a.sin()), reach: 2000.0, seed };
        // the road must stay this far in from the edge of the map; find how far along it can go
        let edge = HALF - 120.0;
        let fits = |l: &Line, u: f32| {
            let p = l.world(u, l.road_v(u, 1.0));
            p.x.abs() < edge && p.y.abs() < edge
        };
        let mut u = 0.0;
        while fits(&l, u + 4.0) && fits(&l, -(u + 4.0)) {
            u += 4.0;
        }
        l.reach = u;
        l
    }

    fn across(&self) -> Vec2 {
        self.along.perp()
    }

    /// The point at (along, across) in map coordinates (x, z).
    fn world(&self, u: f32, v: f32) -> Vec2 {
        self.along * u + self.across() * v
    }

    fn local(&self, x: f32, z: f32) -> (f32, f32) {
        let p = Vec2::new(x, z);
        (p.dot(self.along), p.dot(self.across()))
    }

    fn ph(&self, k: i32) -> f32 {
        hash2(k, 17, self.seed ^ 0xC0A57) * TAU
    }

    /// Smooth 1D noise along the coast, 0..1.
    fn wave(&self, u: f32, scale: f32, k: u32) -> f32 {
        fbm(u / scale, 0.37 * k as f32, self.seed ^ (0xA11 + k), 2)
    }

    /// The shore's natural line: big bays and headlands, smaller coves.
    fn shore_v(&self, u: f32) -> f32 {
        80.0 + 95.0 * (u * TAU / 1100.0 + self.ph(1)).sin() + 38.0 * (u * TAU / 430.0 + self.ph(2)).sin() + 9.0 * (u * TAU / 170.0 + self.ph(3)).sin()
    }

    /// The shore, wrapping round past each end of the road so the land ends in a headland.
    fn shore(&self, u: f32) -> f32 {
        let past = (u.abs() - self.reach - 50.0).max(0.0);
        self.shore_v(u) - past * past / 130.0
    }

    /// How far inland of the shore the road runs: right on the clifftops in places, back behind
    /// the dunes and woods in others.
    fn gap(&self, u: f32) -> f32 {
        36.0 + 95.0 * smoothstep(0.38, 0.72, self.wave(u, 520.0, 1))
    }

    /// The bends: a slow swing that comes and goes, and tighter rally corners on top.
    fn wiggle(&self, u: f32, twist: f32) -> f32 {
        let strength = smoothstep(0.25, 0.75, self.wave(u, 380.0, 2));
        let sweep = 42.0 * (u * TAU / 640.0 + self.ph(6)).sin() + 22.0 * (u * TAU / 340.0 + self.ph(7)).sin();
        sweep + twist * (14.0 * (u * TAU / 230.0 + self.ph(4)).sin() + (3.0 + 5.0 * strength) * (u * TAU / 140.0 + self.ph(5)).sin())
    }

    /// Across the coast to the road: inland of the shore by the gap, swinging about it but never
    /// closer than 30 m to the water (eased in, so the bends stay round).
    fn road_v(&self, u: f32, twist: f32) -> f32 {
        let (wig, room) = (self.wiggle(u, twist), self.gap(u) - 30.0);
        let k = 12.0;
        let soft_min = -k * ((-wig / k).exp() + (-room / k).exp()).ln();
        self.shore_v(u) - self.gap(u) + soft_min
    }

    /// Signed distance (roughly) out to sea past the shoreline at a point: negative inland.
    pub fn sea_dist(&self, x: f32, z: f32) -> f32 {
        let (u, v) = self.local(x, z);
        v - self.shore(u)
    }

    /// The same, as if the coast ran on past the ends of the road without turning in: how far
    /// inland a point is for the hills round the edge of the map.
    pub fn sea_dist_straight(&self, x: f32, z: f32) -> f32 {
        let (u, v) = self.local(x, z);
        v - self.shore_v(u)
    }

    /// 0 along the road, rising to 1 past either end of it.
    pub fn beyond_ends(&self, x: f32, z: f32) -> f32 {
        smoothstep(self.reach + 20.0, self.reach + 160.0, self.local(x, z).0.abs())
    }

    /// How much the shore near here is cliff rather than beach, 0..1.
    pub fn cliff(&self, x: f32, z: f32) -> f32 {
        let (u, _) = self.local(x, z);
        smoothstep(0.48, 0.62, fbm(u / 140.0, 3.7, self.seed ^ 0xC1FF, 2))
    }
}

/// The road from start to finish, densely sampled (about every half metre).
pub fn path(seed: u32, shape: Shape) -> Vec<Vec2> {
    let l = Line::new(seed);
    let mut out = Vec::new();
    let mut u = -l.reach;
    while u <= l.reach {
        out.push(l.world(u, l.road_v(u, shape.twist)));
        u += 0.5;
    }
    out
}

/// The road's plan for menu pictures: `n` points start to finish, and its length.
pub fn outline(seed: u32, shape: Shape, n: usize) -> (Vec<Vec2>, f32) {
    let dense = path(seed, shape);
    let len: f32 = dense.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    let pts = island::resample(&dense, false, len / (n - 1) as f32);
    (pts.into_iter().take(n).collect(), len)
}

/// A side road: from the stage road at `from` down to the beach, about every 2 m.
pub struct Spur {
    pub from: usize,
    pub pts: Vec<Vec3>,
}

/// Plan the side roads down to the beaches: off the seaward side of the road where the shore is
/// sand rather than cliff, the road is not too high above it, and well apart from each other, the
/// start and the finish. Heights follow the land and fall to the sand at a drivable grade.
pub fn spurs(seed: u32, road: &[Vec2], ys: &[f32], avoid: &dyn Fn(usize) -> bool, ground: &dyn Fn(f32, f32) -> f32, want: usize) -> Vec<Spur> {
    let l = Line::new(seed);
    let n = road.len();
    let mut out: Vec<Spur> = Vec::new();
    // candidates every 10 m, best (closest to a sandy shore, lowest) first
    let mut cands: Vec<(usize, f32)> = (120..n.saturating_sub(RUNOUT + 120))
        .step_by(5)
        .filter(|&i| !avoid(i))
        .filter_map(|i| {
            let p = road[i];
            let to_sea = l.sea_dist(p.x, p.y).abs();
            let beach = l.world(l.local(p.x, p.y).0, l.shore(l.local(p.x, p.y).0));
            let high = ys[i] - SEA_LEVEL;
            (l.cliff(beach.x, beach.y) < 0.2 && high < 34.0 && to_sea > 40.0).then_some((i, high + to_sea * 0.05))
        })
        .collect();
    cands.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (i, _) in cands {
        if out.len() >= want {
            break;
        }
        if out.iter().any(|s| s.from.abs_diff(i) < 220) {
            continue;
        }
        let p0 = road[i];
        let fwd = (road[(i + 2).min(n - 1)] - road[i.saturating_sub(2)]).normalize_or_zero();
        let sea = l.across();
        // which way along the road the track drops: towards the side with more room
        let dir = if hash2(i as i32, 5, seed) < 0.5 { 1.0 } else { -1.0 };
        let (u0, _) = l.local(p0.x, p0.y);
        let drop = (ys[i] - (SEA_LEVEL + 1.7)).max(0.0);
        let need = drop / (SPUR_GRADE * 0.75) + 30.0;
        let across = (l.shore(u0) - 6.0 - l.local(p0.x, p0.y).1).max(30.0);
        let slide = (need * need - across * across).max(0.0).sqrt().min(340.0) * dir;
        let end = l.world(u0 + slide, l.shore(u0 + slide) - 6.0);
        // leave the road square-on, then sweep down to the beach
        let c1 = p0 + sea * 26.0 + fwd * dir * 6.0;
        let c2 = end - (end - c1).normalize_or_zero() * 30.0;
        let mut dense = Vec::new();
        for k in 0..=400 {
            let t = k as f32 / 400.0;
            let a = 1.0 - t;
            dense.push(p0 * a * a * a + c1 * 3.0 * a * a * t + c2 * 3.0 * a * t * t + end * t * t * t);
        }
        let plan = island::resample(&dense, false, 2.0);
        // stay clear of the stage road once off it (no running alongside it)
        let clear = plan.iter().skip(8).all(|q| road.iter().step_by(2).all(|r| r.distance_squared(*q) > 13.0f32.powi(2)));
        let inside = plan.iter().all(|q| q.x.abs() < HALF - 60.0 && q.y.abs() < HALF - 60.0);
        if !clear || !inside || plan.len() < 20 {
            continue;
        }
        // heights: the land, held within a drivable grade of the road at the top and the sand at
        // the bottom, then smoothed
        let m = plan.len();
        let (y0, ye, g) = (ys[i], SEA_LEVEL + 1.7, SPUR_GRADE * 2.0);
        let mut hy: Vec<f32> = plan.iter().map(|q| ground(q.x, q.y)).collect();
        for k in 0..m {
            let (a, b) = (k as f32 * g, (m - 1 - k) as f32 * g);
            let (lo, hi) = ((y0 - a).max(ye - b), (y0 + a).min(ye + b));
            hy[k] = if lo <= hi { hy[k].clamp(lo, hi) } else { (lo + hi) * 0.5 };
        }
        for k in 1..m {
            hy[k] = hy[k].clamp(hy[k - 1] - g, hy[k - 1] + g);
        }
        for k in (0..m - 1).rev() {
            hy[k] = hy[k].clamp(hy[k + 1] - g, hy[k + 1] + g);
        }
        for _ in 0..4 {
            let src = hy.clone();
            for k in 1..m - 1 {
                hy[k] = (src[k.saturating_sub(2)] + src[k - 1] + src[k] + src[k + 1] + src[(k + 2).min(m - 1)]) / 5.0;
            }
            (hy[0], hy[m - 1]) = (y0, ye);
        }
        // too big a drop for its length: no road here
        if hy.windows(2).any(|w| (w[1] - w[0]).abs() > g * 1.35) {
            continue;
        }
        let pts = plan.iter().zip(&hy).map(|(q, y)| Vec3::new(q.x, *y, q.y)).collect();
        out.push(Spur { from: i, pts });
    }
    out.sort_by_key(|s| s.from);
    out
}

/// How far the land near the edge of the map sinks under the sea (on the coast side).
pub fn edge_sink(x: f32, z: f32) -> f32 {
    smoothstep(HALF - 115.0, HALF - 20.0, x.abs().max(z.abs())) * 40.0
}

/// The square ring of high ground round the edge of the big map (the loops' rim is round and
/// smaller).
pub fn rim_square(x: f32, z: f32) -> f32 {
    smoothstep(HALF - 170.0, HALF - 10.0, x.abs().max(z.abs())) * 75.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_road_keeps_inland_of_the_shore() {
        for seed in [229u32, 241, 263] {
            let l = Line::new(seed);
            let dense = path(seed, Shape::default());
            let len: f32 = dense.windows(2).map(|w| (w[1] - w[0]).length()).sum();
            let closest = dense.iter().map(|p| -l.sea_dist(p.x, p.y)).fold(f32::MAX, f32::min);
            let (a, b) = (dense[0], *dense.last().unwrap());
            println!("seed {seed}: reach {:.0}, {len:.0} m, start {a:?} finish {b:?}, closest to shore {closest:.0} m", l.reach);
            assert!(closest > 20.0);
            assert!(len > 2400.0, "{len}");
            assert!(dense.iter().all(|p| p.x.abs() < HALF - 100.0 && p.y.abs() < HALF - 100.0));
        }
    }
}
