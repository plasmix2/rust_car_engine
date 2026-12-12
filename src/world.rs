//! The rally stage: procedural closed-loop gravel road through rolling forested hills.
//! Single source of truth for terrain height, surface type and grip. Used by BOTH the sim (via the
//! `Ground` trait) and the renderer (reads the grids directly to build meshes / splat textures).
//! Later a map editor can produce the same grids from a saved file instead of `World::generate`.
use crate::common::Ground;
use glam::{Quat, Vec2, Vec3};

/// Grid spacing in metres. Vertex (i, j) is at x = MIN + i*CELL, z = MIN + j*CELL.
pub const CELL: f32 = 1.0;
pub const HALF_EXTENT: f32 = 700.0;
/// Number of vertices per side.
pub const N: usize = (2.0 * HALF_EXTENT / CELL) as usize + 1;
/// Centreline index of the start / finish gate.
pub const GATE_INDEX: usize = 8;
pub const ROAD_HALF_WIDTH: f32 = 4.0;

/// Surface ids in `World::surface_grid()`.
pub const SURF_GRAVEL: u8 = 0; // the racing line / road centre
pub const SURF_ROAD_EDGE: u8 = 1; // loose gravel + dirt shoulder
pub const SURF_GRASS: u8 = 2; // off road: grass / forest floor
pub const SURF_ASPHALT: u8 = 3; // tarmac sections of the stage
pub const SURF_MUD: u8 = 4; // boggy patches: slippery, draggy, deep ruts
pub const SURF_SNOW: u8 = 5; // packed snow on the road, deep snow off it
pub const SURF_GRIP: [f32; 6] = [0.72, 0.64, 0.52, 0.97, 0.36, 0.46]; // multiplier vs. dry asphalt
/// Rolling resistance each surface adds (sinking in, pushing material aside).
pub const SURF_DRAG: [f32; 6] = [0.012, 0.030, 0.042, 0.010, 0.115, 0.050];
/// Grip off the road in deep snow.
const SNOW_DEEP_GRIP: f32 = 0.34;

/// The road's plan view.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// 1 = round; above 1 the loop is long and thin
    pub stretch: f32,
    /// extra pinch at two opposite sides, making a kidney / peanut shape
    pub lobe: f32,
    /// strength of a run of hairpins zigzagging in and out (0 = none)
    pub switchbacks: f32,
    /// how wiggly the bends are, 1 = normal
    pub twist: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Shape { stretch: 1.0, lobe: 0.0, switchbacks: 0.0, twist: 1.0 }
    }
}

/// The lie of the land.
#[derive(Clone, Copy, Debug)]
pub struct Land {
    /// height of the hills, 1 = normal rolling forest
    pub hills: f32,
    /// 0 = rounded hills, 1 = sharp mountain ridges
    pub ridged: f32,
}

impl Default for Land {
    fn default() -> Self {
        Land { hills: 1.0, ridged: 0.0 }
    }
}

/// How deep rivers cut, and how far either side of one the gorge reaches.
const RIVER_DEPTH: f32 = 7.0;
const RIVER_BANK: (f32, f32) = (4.0, 22.0);
/// Road closer than this to a river runs on a bridge.
const BRIDGE_REACH: f32 = 23.0;
/// Half the width of a bridge deck.
pub const DECK_HALF: f32 = ROAD_HALF_WIDTH + 0.7;

/// A river across the map: roughly straight, gently meandering.
#[derive(Clone, Copy, Debug)]
struct River {
    c: Vec2,
    dir: Vec2,
    ph: f32,
}

impl River {
    fn meander(&self, s: f32) -> f32 {
        38.0 * (s * 0.0075 + self.ph).sin() + 12.0 * (s * 0.021 + self.ph * 2.3).sin()
    }

    fn point(&self, s: f32) -> Vec2 {
        self.c + self.dir * s + self.dir.perp() * self.meander(s)
    }

    /// Distance from the water's centre line (near enough: the meanders are gentle).
    fn dist(&self, p: Vec2) -> f32 {
        let q = p - self.c;
        (q.dot(self.dir.perp()) - self.meander(q.dot(self.dir))).abs()
    }
}

/// A bridge carrying the road over a river.
#[derive(Clone, Debug)]
pub struct Bridge {
    /// centre of the deck surface, every 2 m
    pub deck: Vec<Vec3>,
    lo: Vec2,
    hi: Vec2,
}

/// Half the width inside a tunnel, wall to wall.
pub const TUNNEL_HALF: f32 = ROAD_HALF_WIDTH + 1.4;
/// Height of a tunnel's side walls, and of the top of its arched roof, above the road.
pub const TUNNEL_WALL: f32 = 3.6;
pub const TUNNEL_CROWN: f32 = 5.8;
/// The hill over a tunnel is at least this high above the road.
const TUNNEL_COVER: f32 = 15.0;
/// Road points (2 m apart) in a tunnel, and in the rock cutting leading to each end.
const TUNNEL_POINTS: usize = 42;
const TUNNEL_APPROACH: usize = 16;
/// How far either side of the road the hill over a tunnel is cut away (and covered again by its roof).
pub const TUNNEL_SLOT: f32 = TUNNEL_HALF + 3.2;

/// A tunnel carrying the road through a hill.
#[derive(Clone, Debug)]
pub struct Tunnel {
    /// centreline index of the entry portal; the tunnel runs to `start + len`
    pub start: usize,
    pub len: usize,
    /// the road through it, entry portal to exit portal (2 m apart)
    pub path: Vec<Vec3>,
    /// the hillside over it: for each road point, the ground across the slot from left to right
    pub cover: Vec<Vec<Vec3>>,
}

impl Tunnel {
    /// Is centreline index `i` inside the tunnel?
    pub fn contains(&self, i: usize, n: usize) -> bool {
        (i + n - self.start) % n < self.len
    }
}

/// What a stage is made of, besides its shape.
#[derive(Clone, Copy, Default)]
pub struct Layout<'a> {
    /// tarmac stretches, as fractions of the lap
    pub asphalt: &'a [(f32, f32)],
    /// stretches with mud holes
    pub mud: &'a [(f32, f32)],
    /// the whole stage under snow
    pub snow: bool,
    pub shape: Shape,
    pub land: Land,
    /// rivers across the map; each crossing gets a bridge
    pub rivers: u8,
    /// tunnels through hills
    pub tunnels: u8,
}
/// Stretches of the lap (fraction start, end) that are tarmac, and how long each end blends into gravel.
/// Tarmac stretches of the original stage, as fractions of the lap.
pub const ASPHALT: [(f32, f32); 2] = [(0.18, 0.36), (0.62, 0.78)];
const ASPHALT_FADE: f32 = 0.024;

/// How much of the road is tarmac at `t` (0..1 round the lap) for the given stretches.
pub fn asphalt_in(spans: &[(f32, f32)], t: f32) -> f32 {
    spans.iter().map(|&(a, b)| smoothstep(a - ASPHALT_FADE, a + ASPHALT_FADE, t) * (1.0 - smoothstep(b - ASPHALT_FADE, b + ASPHALT_FADE, t))).fold(0.0, f32::max)
}

/// The closed road loop of a stage, before it is resampled: a polar curve with a few harmonics.
fn track_curve(seed: u32, shape: Shape) -> impl Fn(f32) -> Vec2 {
    let ph = move |k: u32| hash2(k as i32, 7, seed) * std::f32::consts::TAU;
    let base_r = 400.0f32;
    let harm: [(f32, f32); 5] = [(2.0, 0.11), (3.0, 0.07), (5.0, 0.032), (7.0, 0.016), (11.0, 0.006)];
    let phases: Vec<f32> = (0..24).map(ph).collect();
    move |t: f32| -> Vec2 {
        let mut r = 1.0;
        for (i, (k, a)) in harm.iter().enumerate() {
            r += a * (k * t + phases[i + 1]).sin();
        }
        // rally wiggle: tight bends whose strength varies around the loop, leaving faster sections between
        let amp = 0.5 + 0.5 * (3.0 * t + phases[21]).sin();
        r += shape.twist * ((0.004 + 0.026 * amp) * (14.0 * t + phases[22]).sin() + 0.010 * (1.0 - amp) * (9.0 * t + phases[23]).sin());
        r += shape.lobe * (2.0 * t + phases[19]).sin();
        // a run of hairpins: the road zigzags in and out, well away from the start
        if shape.switchbacks > 0.0 {
            let c = 1.2 + phases[18] / std::f32::consts::TAU * (std::f32::consts::TAU - 2.4);
            let da = (t - c + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            r += shape.switchbacks * (-(da / 0.30).powi(2)).exp() * (20.0 * t + phases[17]).sin();
        }
        let r = base_r * r;
        let k = shape.stretch.sqrt();
        Vec2::new(r * t.cos() * k, r * t.sin() / k)
    }
}

/// A stage's road from above, for menu pictures: `n` points round the loop (x, z in metres) and its length.
pub fn track_outline(seed: u32, shape: Shape, n: usize) -> (Vec<Vec2>, f32) {
    let curve = track_curve(seed, shape);
    let pts: Vec<Vec2> = (0..n).map(|i| curve(i as f32 / n as f32 * std::f32::consts::TAU)).collect();
    let dense = 4000;
    let len = (0..dense).map(|i| (curve((i + 1) as f32 / dense as f32 * std::f32::consts::TAU) - curve(i as f32 / dense as f32 * std::f32::consts::TAU)).length()).sum();
    (pts, len)
}

/// 0..1 how much tarmac the road has at this fraction of the lap.
pub fn asphalt_at(t: f32) -> f32 {
    asphalt_in(&ASPHALT, t)
}

#[derive(Clone, Copy, Debug)]
pub struct Tree {
    pub pos: Vec3,   // base of the trunk, on the terrain
    pub scale: f32,  // 0.8 .. 1.7 (1.0 ~ 9 m tall conifer)
    pub yaw: f32,
    pub kind: u8,    // 0 = pine, 1 = spruce, 2 = deciduous (birch / oak style)
}

pub struct World {
    heights: Vec<f32>,
    surf: Vec<u8>,
    /// 0..1 tarmac on the road surface (blends at the ends of each section)
    asphalt: Vec<f32>,
    /// 0..1 how boggy the ground is
    mud: Vec<f32>,
    /// covered in snow
    pub snow: bool,
    grip: Vec<f32>,
    /// Distance (m) to the road centreline per grid vertex; f32::MAX when far away.
    road_dist: Vec<f32>,
    /// Closed loop centreline (x, y, z), ~2 m spacing. Last point connects back to the first.
    pub centerline: Vec<Vec3>,
    pub trees: Vec<Tree>,
    /// (position, scale, yaw) of roadside boulders.
    pub rocks: Vec<(Vec3, f32, f32)>,
    /// Solid things: (x, z, radius) bucketed in 10 m cells.
    solid: std::collections::HashMap<(i32, i32), Vec<(f32, f32, f32, f32)>>,
    pub deform: crate::deform::Deform,
    rivers: Vec<River>,
    pub bridges: Vec<Bridge>,
    pub tunnels: Vec<Tunnel>,
    /// water surface along each river: (centre, half the width across), in runs
    pub water: Vec<Vec<(Vec3, Vec3)>>,
    /// Centreline indices of the jump crests.
    pub jumps: Vec<usize>,
    /// 0 = dry, 1 = soaked. Wet gravel grips less.
    pub wet: f32,
    pub length: f32,
}

// ------------------------------------------------------------------------------------------ noise
fn hash2(ix: i32, iz: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x9E37_79B1) ^ (iz as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0x00FF_FFFF) as f32 / 16_777_216.0
}

fn value_noise(x: f32, z: f32, seed: u32) -> f32 {
    let (ix, iz) = (x.floor() as i32, z.floor() as i32);
    let (fx, fz) = (x - ix as f32, z - iz as f32);
    let (ux, uz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let a = hash2(ix, iz, seed);
    let b = hash2(ix + 1, iz, seed);
    let c = hash2(ix, iz + 1, seed);
    let d = hash2(ix + 1, iz + 1, seed);
    (a + (b - a) * ux) + ((c + (d - c) * ux) - (a + (b - a) * ux)) * uz
}

/// Fractal noise in roughly 0..1.
pub fn fbm(x: f32, z: f32, seed: u32, octaves: u32) -> f32 {
    let (mut amp, mut freq, mut sum, mut norm) = (0.5f32, 1.0f32, 0.0f32, 0.0f32);
    for o in 0..octaves {
        sum += amp * value_noise(x * freq, z * freq, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    sum / norm
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Natural terrain before the road is cut in: rolling hills plus a rim that closes in the map.
fn base_height(x: f32, z: f32, seed: u32, land: Land) -> f32 {
    let r = (x * x + z * z).sqrt();
    let f = fbm(x * 0.0045, z * 0.0045, seed, 5);
    // ridged: folds the noise so its middle becomes sharp crests
    let ridge = 1.0 - (2.0 * f - 1.0).abs();
    let big = f + (ridge * ridge * 1.25 - f) * land.ridged;
    let hills = land.hills * (38.0 * big + 6.0 * fbm(x * 0.02, z * 0.02, seed ^ 0x55, 3));
    8.0 + hills + smoothstep(540.0, 700.0, r) * 75.0
}

// ------------------------------------------------------------------------------------------ world
impl World {
    /// The original stage layout (tarmac stretches as in [`ASPHALT`]).
    pub fn generate(seed: u32) -> World {
        Self::generate_with(seed, Layout { asphalt: &ASPHALT, ..Default::default() })
    }

    /// A stage from `seed`, with tarmac and mud on the given stretches of the lap (fractions 0..1).
    pub fn generate_with(seed: u32, layout: Layout) -> World {
        let asphalt_spans = layout.asphalt;
        // ---- 1. closed centreline from a polar curve with a few harmonics -------------------------
        let curve = track_curve(seed, layout.shape);
        // dense sample then resample at uniform arc length
        let dense_n = 20_000;
        let dense: Vec<Vec2> = (0..dense_n).map(|i| curve(i as f32 / dense_n as f32 * std::f32::consts::TAU)).collect();
        let mut cum = vec![0.0f32; dense_n + 1];
        for i in 0..dense_n {
            cum[i + 1] = cum[i] + (dense[(i + 1) % dense_n] - dense[i]).length();
        }
        let length = cum[dense_n];
        let spacing = 2.0f32;
        let n_pts = (length / spacing).round() as usize;
        let mut pts2 = Vec::with_capacity(n_pts);
        let mut k = 0;
        for i in 0..n_pts {
            let target = length * i as f32 / n_pts as f32;
            while k + 1 < dense_n && cum[k + 1] < target { k += 1; }
            let f = (target - cum[k]) / (cum[k + 1] - cum[k]).max(1e-6);
            pts2.push(dense[k].lerp(dense[(k + 1) % dense_n], f));
        }
        // the road follows the land, smoothed along its length like a real graded track
        let land = layout.land;
        let mut ys: Vec<f32> = pts2.iter().map(|p| base_height(p.x, p.y, seed, land)).collect();
        // grade it until no stretch is steeper than a rally car can climb comfortably
        let steepest = |ys: &[f32]| (0..ys.len()).map(|i| (ys[(i + 1) % ys.len()] - ys[i]).abs() / spacing).fold(0.0f32, f32::max);
        let mut passes = 0;
        while passes < 3 || (steepest(&ys) > 0.12 && passes < 120) {
            passes += 1;
            let src = ys.clone();
            let w = 16i32;
            for i in 0..n_pts as i32 {
                let mut sum = 0.0;
                for k in -w..=w { sum += src[(i + k).rem_euclid(n_pts as i32) as usize]; }
                ys[i as usize] = sum / (2 * w + 1) as f32;
            }
        }
        // rivers: each crosses the loop twice; the road goes over on a bridge. Tried a few ways until
        // no bridge lands on the start or runs along the water
        let mut rivers: Vec<River> = Vec::new();
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for k in 0..layout.rivers as i32 {
            for attempt in 0..12 {
                let a = hash2(k, attempt, seed ^ 0xB1D6) * std::f32::consts::PI;
                let dir = Vec2::new(a.cos(), a.sin());
                let river = River { c: dir.perp() * (hash2(k, attempt + 50, seed) - 0.5) * 260.0, dir, ph: hash2(k, attempt + 99, seed) * 6.28 };
                let near: Vec<bool> = pts2.iter().map(|p| river.dist(*p) < BRIDGE_REACH).collect();
                // runs of road points on the bridge
                let Some(gap) = (0..n_pts).find(|&i| !near[i]) else { continue };
                let mut runs = Vec::new();
                let mut i = 0;
                while i < n_pts {
                    let j = (gap + i) % n_pts;
                    if near[j] {
                        let start = j;
                        let mut len = 0;
                        while near[(gap + i) % n_pts] && i < n_pts {
                            len += 1;
                            i += 1;
                        }
                        runs.push((start, len));
                    } else {
                        i += 1;
                    }
                }
                let ok = !runs.is_empty()
                    && runs.iter().all(|&(st, len)| len < 36 && (0..len + 8).all(|o| {
                        let idx = (st + n_pts + o - 4) % n_pts;
                        idx > 45 && idx < n_pts - 15
                    }))
                    && runs.iter().all(|&(st, _)| spans.iter().all(|&(s2, _)| st.abs_diff(s2) > 60));
                if ok {
                    rivers.push(river);
                    spans.extend(runs);
                    break;
                }
            }
        }
        let near_bridge = |i: usize, margin: usize| spans.iter().any(|&(st, len)| (0..len).any(|o| ((st + o) % n_pts).abs_diff(i).min(n_pts - ((st + o) % n_pts).abs_diff(i)) <= margin));
        let ring = |a: usize, b: usize| a.abs_diff(b).min(n_pts - a.abs_diff(b));

        // tunnels: where the road already runs deepest below the land and bends least, away from the
        // start and the bridges. A hill is raised over each so there is always rock to go through
        let cover: Vec<f32> = (0..n_pts).map(|i| base_height(pts2[i].x, pts2[i].y, seed, land) - ys[i]).collect();
        let heading = |i: usize| { let d = pts2[(i + 1) % n_pts] - pts2[i]; d.y.atan2(d.x) };
        let mut tunnel_spans: Vec<(usize, usize, f32)> = Vec::new();
        for _ in 0..layout.tunnels {
            let room = TUNNEL_POINTS + 2 * TUNNEL_APPROACH;
            let best = (90..n_pts - room - 40)
                .filter(|&s| (0..=room).all(|o| !near_bridge(s + o, 30)))
                .filter(|&s| tunnel_spans.iter().all(|&(t, _, _)| ring(s, t) > 3 * room))
                .filter_map(|s| {
                    let mid = s + TUNNEL_APPROACH;
                    let turn: f32 = (mid..mid + TUNNEL_POINTS).map(|i| { let a = heading(i + 1) - heading(i); a.sin().atan2(a.cos()).abs() }).sum();
                    (turn < 0.9).then(|| (s, (mid..mid + TUNNEL_POINTS).map(|i| cover[i]).fold(f32::MAX, f32::min) - turn * 8.0))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((s, _)) = best {
                let start = s + TUNNEL_APPROACH;
                let low = (start..start + TUNNEL_POINTS).map(|i| cover[i]).fold(f32::MAX, f32::min);
                tunnel_spans.push((start, TUNNEL_POINTS, (TUNNEL_COVER + 3.0 - low).max(0.0)));
            }
        }
        let near_tunnel = |i: usize, margin: usize| tunnel_spans.iter().any(|&(st, len, _)| (i + n_pts + margin - st) % n_pts < len + 2 * margin);
        // the hill raised over a tunnel: full height along it, falling away over 60 m
        let mounds: Vec<(Vec<Vec2>, f32, Vec2, Vec2)> = tunnel_spans
            .iter()
            .map(|&(st, len, need)| {
                let path: Vec<Vec2> = (0..=len).map(|o| pts2[(st + o) % n_pts]).collect();
                let lo = path.iter().fold(Vec2::splat(f32::MAX), |a, p| a.min(*p)) - 62.0;
                let hi = path.iter().fold(Vec2::splat(f32::MIN), |a, p| a.max(*p)) + 62.0;
                (path, need, lo, hi)
            })
            .collect();
        let mound = |x: f32, z: f32| -> f32 {
            let p = Vec2::new(x, z);
            mounds
                .iter()
                .filter(|m| m.1 > 0.0 && p.x > m.2.x && p.y > m.2.y && p.x < m.3.x && p.y < m.3.y)
                .map(|(path, need, _, _)| {
                    let d = path.iter().map(|q| q.distance_squared(p)).fold(f32::MAX, f32::min).sqrt();
                    need * (1.0 - smoothstep(4.0, 60.0, d))
                })
                .fold(0.0, f32::max)
        };
        let land_at = |x: f32, z: f32| base_height(x, z, seed, land) + mound(x, z);

        // jumps: crests on the straightest stretches, well apart from each other and the start
        let bend = |i: usize| -> f32 {
            (0..20).map(|k| {
                let p = |o: usize| pts2[(i + n_pts + k * 2 + o - 20) % n_pts];
                ((p(4) - p(2)).normalize()).perp_dot((p(2) - p(0)).normalize()).abs()
            }).sum()
        };
        let mut order: Vec<usize> = (70..n_pts - 70).filter(|&i| !near_bridge(i, 40) && !near_tunnel(i, TUNNEL_APPROACH + 30)).collect();
        let bends: Vec<f32> = (0..n_pts).map(bend).collect();
        order.sort_by(|a, b| bends[*a].total_cmp(&bends[*b]));
        let mut jumps: Vec<usize> = Vec::new();
        for i in order {
            if jumps.len() < 5 && jumps.iter().all(|j| j.abs_diff(i) > 110) { jumps.push(i); }
        }
        for &j in &jumps {
            for k in -14i32..=14 {
                let m = k as f32 * spacing / 6.5;
                ys[(j as i32 + k).rem_euclid(n_pts as i32) as usize] += 0.85 * (-m * m).exp();
            }
        }
        let centerline: Vec<Vec3> = pts2.iter().zip(&ys).map(|(p, y)| Vec3::new(p.x, *y, p.y)).collect();

        // ---- 2. rasterise the road corridor into per-cell (distance, road height) -----------------
        let influence = 46.0f32;
        let mut dist = vec![f32::MAX; N * N];
        let mut ry = vec![0.0f32; N * N];
        let mut seg = vec![0u32; N * N];
        let to_i = |v: f32| ((v + HALF_EXTENT) / CELL);
        for si in 0..n_pts {
            let a = centerline[si];
            let b = centerline[(si + 1) % n_pts];
            let (a2, b2) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z));
            let ab = b2 - a2;
            let ab_len2 = ab.length_squared().max(1e-6);
            let (minx, maxx) = (a2.x.min(b2.x) - influence, a2.x.max(b2.x) + influence);
            let (minz, maxz) = (a2.y.min(b2.y) - influence, a2.y.max(b2.y) + influence);
            let i0 = to_i(minx).floor().max(0.0) as usize;
            let i1 = (to_i(maxx).ceil() as usize).min(N - 1);
            let j0 = to_i(minz).floor().max(0.0) as usize;
            let j1 = (to_i(maxz).ceil() as usize).min(N - 1);
            for j in j0..=j1 {
                let z = -HALF_EXTENT + j as f32 * CELL;
                for i in i0..=i1 {
                    let x = -HALF_EXTENT + i as f32 * CELL;
                    let p = Vec2::new(x, z);
                    let t = ((p - a2).dot(ab) / ab_len2).clamp(0.0, 1.0);
                    let d = (p - (a2 + ab * t)).length();
                    let idx = j * N + i;
                    if d < dist[idx] {
                        dist[idx] = d;
                        ry[idx] = a.y + (b.y - a.y) * t;
                        seg[idx] = si as u32;
                    }
                }
            }
        }

        // tarmac along chosen stretches, by where each cell sits along the lap
        let asphalt: Vec<f32> = (0..N * N).map(|k| if dist[k] < ROAD_HALF_WIDTH + 6.0 { asphalt_in(asphalt_spans, seg[k] as f32 / n_pts as f32) } else { 0.0 }).collect();

        // mud holes: blobs on and beside the road within the muddy stretches, never on tarmac
        let mud: Vec<f32> = (0..N * N)
            .map(|k| {
                if layout.mud.is_empty() || dist[k] > ROAD_HALF_WIDTH + 4.0 {
                    return 0.0;
                }
                let (x, z) = (-HALF_EXTENT + (k % N) as f32 * CELL, -HALF_EXTENT + (k / N) as f32 * CELL);
                let blob = smoothstep(0.36, 0.50, fbm(x * 0.045, z * 0.045, seed ^ 0x6D75, 3));
                let edge = 1.0 - smoothstep(ROAD_HALF_WIDTH + 1.0, ROAD_HALF_WIDTH + 4.0, dist[k]);
                asphalt_in(layout.mud, seg[k] as f32 / n_pts as f32) * blob * edge * (1.0 - asphalt[k])
            })
            .collect();

        // ---- 3. terrain height, surface, grip -----------------------------------------------------
        let mut heights = vec![0.0f32; N * N];
        let mut surf = vec![SURF_GRASS; N * N];
        let mut under_bridge = Vec::new();
        let mut grip = vec![SURF_GRIP[2]; N * N];
        for j in 0..N {
            let z = -HALF_EXTENT + j as f32 * CELL;
            for i in 0..N {
                let x = -HALF_EXTENT + i as f32 * CELL;
                let idx = j * N + i;
                let h_base = land_at(x, z);
                let d = dist[idx];
                // the road is cut into the land, in a gentle cutting; through a tunnel the slot is
                // only as wide as the tunnel, and it narrows to a rock cutting on the way in
                let (mut inner, mut outer) = (ROAD_HALF_WIDTH + 2.5, ROAD_HALF_WIDTH + 34.0);
                if d < 60.0 {
                    let sg = seg[idx] as usize;
                    for &(st, len, _) in &tunnel_spans {
                        let off = (sg + n_pts + TUNNEL_APPROACH - st) % n_pts;
                        if off < len + 2 * TUNNEL_APPROACH {
                            // 0 at the far end of an approach, 0.8 at a portal, 1 inside the tunnel
                            let a = TUNNEL_APPROACH as f32;
                            let k = if off < TUNNEL_APPROACH { off as f32 / a * 0.8 } else if off < TUNNEL_APPROACH + len { 1.0 } else { (len + 2 * TUNNEL_APPROACH - off) as f32 / a * 0.8 };
                            inner += (TUNNEL_HALF + 1.0 - inner) * k;
                            outer += (TUNNEL_SLOT - outer) * k;
                        }
                    }
                }
                let w = smoothstep(inner, outer, d);
                let mut h = if d < f32::MAX { ry[idx] + (h_base - ry[idx]) * w } else { h_base };
                // shallow ditch beside the road, small camber / crown
                if d < f32::MAX {
                    h -= 0.35 * smoothstep(ROAD_HALF_WIDTH + 0.5, ROAD_HALF_WIDTH + 2.5, d) * (1.0 - smoothstep(ROAD_HALF_WIDTH + 2.5, ROAD_HALF_WIDTH + 6.0, d));
                    h += 0.06 * (1.0 - (d / ROAD_HALF_WIDTH).min(1.0));
                }
                // fine bumpiness, bigger off-road
                h += (fbm(x * 0.35, z * 0.35, seed ^ 0xAB, 2) - 0.5) * (0.07 * (1.0 - 0.75 * asphalt[idx]) + 0.35 * w);
                // rivers cut a gorge, right through the road: a bridge carries it over
                let rd = rivers.iter().map(|r| r.dist(Vec2::new(x, z))).fold(f32::MAX, f32::min);
                h -= RIVER_DEPTH * (1.0 - smoothstep(RIVER_BANK.0, RIVER_BANK.1, rd));
                heights[idx] = h;
                if rd < BRIDGE_REACH - 2.0 && d < ROAD_HALF_WIDTH + 8.0 {
                    under_bridge.push(idx);
                }

                let dn = d + (fbm(x * 0.5, z * 0.5, seed ^ 0x13, 3) - 0.5) * 1.6;
                let (mut s, mut g) = if dn < ROAD_HALF_WIDTH - 0.5 {
                    let a = asphalt[idx];
                    (if a > 0.5 { SURF_ASPHALT } else { SURF_GRAVEL }, SURF_GRIP[0] + (SURF_GRIP[3] - SURF_GRIP[0]) * a)
                } else if dn < ROAD_HALF_WIDTH + 1.8 {
                    (SURF_ROAD_EDGE, SURF_GRIP[1])
                } else {
                    (SURF_GRASS, SURF_GRIP[2])
                };
                if layout.snow && s != SURF_ASPHALT {
                    // packed snow where the road is, deep snow beyond the shoulder
                    g = if s == SURF_GRASS { SNOW_DEEP_GRIP } else { SURF_GRIP[5] };
                    s = SURF_SNOW;
                }
                let m = mud[idx];
                if m > 0.0 {
                    g += (SURF_GRIP[4] - g) * m;
                    if m > 0.5 {
                        s = SURF_MUD;
                    }
                }
                surf[idx] = s;
                grip[idx] = g;
            }
        }
        // the gorge floor under a bridge is wild ground, not road
        let (mut asphalt, mut mud) = (asphalt, mud);
        for &k in &under_bridge {
            surf[k] = SURF_GRASS;
            grip[k] = SURF_GRIP[2];
            dist[k] = f32::MAX;
            asphalt[k] = 0.0;
            mud[k] = 0.0;
        }
        // soften grip transitions so the tyre force does not jump (1 box-blur pass)
        let g0 = grip.clone();
        for j in 1..N - 1 {
            for i in 1..N - 1 {
                let idx = j * N + i;
                grip[idx] = (g0[idx] * 4.0 + g0[idx - 1] + g0[idx + 1] + g0[idx - N] + g0[idx + N]) / 8.0;
            }
        }

        // ---- 4. trees -----------------------------------------------------------------------------
        let mut w = World { heights, surf, asphalt, mud, snow: layout.snow, grip, road_dist: dist.clone(), centerline, trees: Vec::new(), rocks: Vec::new(), solid: Default::default(), deform: crate::deform::Deform::new(), rivers: rivers.clone(), bridges: Vec::new(), tunnels: Vec::new(), water: Vec::new(), jumps, wet: 0.0, length };
        // bridge decks follow the road over the gorge, a little past each bank
        for &(st, len) in &spans {
            let deck: Vec<Vec3> = (0..len + 6).map(|o| w.centerline[(st + n_pts + o - 3) % n_pts]).collect();
            let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
            for p in &deck {
                lo = lo.min(Vec2::new(p.x, p.z));
                hi = hi.max(Vec2::new(p.x, p.z));
            }
            w.bridges.push(Bridge { deck, lo: lo - DECK_HALF, hi: hi + DECK_HALF });
        }
        // tunnels: the road through each, and the hillside that roofs it over
        for &(st, len, _) in &tunnel_spans {
            let path: Vec<Vec3> = (0..=len).map(|o| w.centerline[(st + o) % n_pts]).collect();
            let cover = (0..=len)
                .map(|o| {
                    let i = st + o;
                    let f = w.centerline[(i + 1) % n_pts] - w.centerline[(i + n_pts - 1) % n_pts];
                    let side = Vec2::new(-f.z, f.x).normalize_or_zero();
                    let c = Vec2::new(path[o].x, path[o].z);
                    (0..=12)
                        .map(|k| {
                            let q = c + side * (k as f32 / 6.0 - 1.0) * (TUNNEL_SLOT + 1.5);
                            Vec3::new(q.x, land_at(q.x, q.y).max(path[o].y + TUNNEL_CROWN + 1.2), q.y)
                        })
                        .collect()
                })
                .collect();
            w.tunnels.push(Tunnel { start: st, len, path, cover });
        }
        // the water: a strip along each river, a little below the lower bank
        for r in &rivers {
            let mut run = Vec::new();
            let mut s = -1100.0;
            while s <= 1100.0 {
                let p = r.point(s);
                let fwd = (r.point(s + 1.0) - p).normalize_or_zero();
                let across = fwd.perp() * 9.5;
                let inside = |q: Vec2| q.x.abs() < HALF_EXTENT - 3.0 && q.y.abs() < HALF_EXTENT - 3.0;
                if inside(p - across) && inside(p + across) {
                    let y = w.height(p.x, p.y).min(w.height(p.x + across.x * 0.85, p.y + across.y * 0.85)).min(w.height(p.x - across.x * 0.85, p.y - across.y * 0.85)) + 0.7;
                    run.push((Vec3::new(p.x, y, p.y), Vec3::new(across.x, 0.0, across.y)));
                } else if run.len() > 1 {
                    w.water.push(std::mem::take(&mut run));
                } else {
                    run.clear();
                }
                s += 3.0;
            }
            if run.len() > 1 {
                w.water.push(run);
            }
        }

        let mut trees = Vec::new();
        let mut occ = std::collections::HashSet::new();
        let mut rng = hash2(3, 3, seed).to_bits() | 1;
        let mut rnd = move || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng & 0x00FF_FFFF) as f32 / 16_777_216.0
        };
        let target = 14_000;
        let mut attempts = 0;
        while trees.len() < target && attempts < 400_000 {
            attempts += 1;
            let x = (rnd() * 2.0 - 1.0) * (HALF_EXTENT - 8.0);
            let z = (rnd() * 2.0 - 1.0) * (HALF_EXTENT - 8.0);
            let ii = ((x + HALF_EXTENT) / CELL) as usize;
            let jj = ((z + HALF_EXTENT) / CELL) as usize;
            let d = dist[jj * N + ii];
            let clear = ROAD_HALF_WIDTH + 5.5 + 6.0 * fbm(x * 0.05, z * 0.05, seed ^ 0x77, 2);
            if d < clear || w.river_dist(x, z) < 26.0 { continue; }
            // forest patches
            let density = smoothstep(0.38, 0.62, fbm(x * 0.006, z * 0.006, seed ^ 0x31, 3));
            if rnd() > density * 0.9 + 0.04 { continue; }
            let key = ((x / 3.2) as i32, (z / 3.2) as i32);
            if !occ.insert(key) { continue; }
            let h = w.height(x, z);
            if h > 95.0 { continue; }
            let kind_r = rnd();
            let alt = fbm(x * 0.01, z * 0.01, seed ^ 0x91, 2);
            let mut kind = if alt > 0.55 { if kind_r < 0.55 { 2 } else { 0 } } else if kind_r < 0.55 { 1 } else if kind_r < 0.8 { 0 } else { 2 };
            // only evergreens keep their needles through the winter
            if layout.snow && kind == 2 {
                kind = if kind_r < 0.3 { 0 } else { 1 };
            }
            trees.push(Tree { pos: Vec3::new(x, h - 0.1, z), scale: 0.8 + rnd() * 0.9, yaw: rnd() * std::f32::consts::TAU, kind });
        }
        w.trees = trees;

        // boulders along the verge
        for i in 0..w.centerline.len() {
            if rnd() > 0.30 { continue; }
            let (a, b) = (w.centerline[i], w.centerline[(i + 1) % w.centerline.len()]);
            let d = (b - a).normalize();
            let off = (ROAD_HALF_WIDTH + 1.6 + rnd() * 13.0) * if rnd() < 0.5 { -1.0 } else { 1.0 };
            let (x, z) = (a.x - d.z * off, a.z + d.x * off);
            let k = (((z + HALF_EXTENT) / CELL) as usize).min(N - 1) * N + (((x + HALF_EXTENT) / CELL) as usize).min(N - 1);
            if w.road_dist[k] < ROAD_HALF_WIDTH + 1.4 || w.river_dist(x, z) < 26.0 || near_tunnel(i, TUNNEL_APPROACH) { continue; }
            let scale = 0.35 + 0.65 * rnd() + rnd().powi(6) * 1.8;
            w.rocks.push((Vec3::new(x, w.height(x, z), z), scale, rnd() * 6.28));
        }

        // what the car can crash into
        // (x, z, radius, top): trees and posts are taller than any car; a boulder is low enough to
        // catch the car under its sill and throw it over
        let mut solids: Vec<(f32, f32, f32, f32)> = w.trees.iter().map(|t| (t.pos.x, t.pos.z, 0.20 * t.scale + 0.04, f32::INFINITY)).collect();
        solids.extend(w.rocks.iter().filter(|r| r.1 > 0.55).map(|r| (r.0.x, r.0.z, 0.45 * r.1, r.0.y + 0.58 * r.1)));
        let (p, q) = (w.centerline[GATE_INDEX], w.centerline[GATE_INDEX + 1]);
        let d = (q - p).normalize();
        for s in [-1.0, 1.0] {
            let o = s * (ROAD_HALF_WIDTH + 1.3);
            solids.push((p.x - d.z * o, p.z + d.x * o, 0.3, f32::INFINITY));
        }
        // bridge railings
        for b in &w.bridges {
            for pair in b.deck.windows(2) {
                let d = (pair[1] - pair[0]).normalize_or_zero();
                for s in [-1.0, 1.0] {
                    let o = s * (DECK_HALF - 0.15);
                    solids.push((pair[0].x - d.z * o, pair[0].z + d.x * o, 0.14, f32::INFINITY));
                }
            }
        }
        // tunnel walls, and the rock face either side of each portal
        for t in &w.tunnels {
            // the bore and its walkways run on 1.2 m into each portal's headwall
            let (f0, f1) = ((t.path[1] - t.path[0]).normalize_or_zero(), (t.path[t.len] - t.path[t.len - 1]).normalize_or_zero());
            let mut bore = vec![t.path[0] - f0 * 1.2];
            bore.extend(t.path.iter().copied());
            bore.push(t.path[t.len] + f1 * 1.2);
            for pair in bore.windows(2) {
                let d = (pair[1] - pair[0]).normalize_or_zero();
                for f in [0.0, 0.5] {
                    let p = pair[0].lerp(pair[1], f);
                    for s in [-1.0, 1.0] {
                        // the walkway kerb
                        let o = s * (TUNNEL_HALF - 0.6);
                        solids.push((p.x - d.z * o, p.z + d.x * o, 0.4, f32::INFINITY));
                    }
                }
            }
            for (p, q) in [(bore[0], bore[1]), (bore[t.len + 2], bore[t.len + 1])] {
                let d = (q - p).normalize_or_zero();
                let mut o = TUNNEL_HALF - 0.6;
                while o < TUNNEL_SLOT + 2.0 {
                    for s in [-1.0, 1.0] {
                        solids.push((p.x - d.z * o * s, p.z + d.x * o * s, 0.4, f32::INFINITY));
                    }
                    o += 0.6;
                }
            }
        }
        for s in solids {
            w.solid.entry(((s.0 / 10.0).floor() as i32, (s.1 / 10.0).floor() as i32)).or_default().push(s);
        }
        w
    }

    /// Solid obstacles (x, z, radius, height of the top) near a point.
    pub fn solids_near(&self, x: f32, z: f32) -> impl Iterator<Item = &(f32, f32, f32, f32)> {
        let (cx, cz) = ((x / 10.0).floor() as i32, (z / 10.0).floor() as i32);
        (-1..=1).flat_map(move |j| (-1..=1).map(move |i| (cx + i, cz + j))).filter_map(|k| self.solid.get(&k)).flatten()
    }

    /// Distance to the nearest river's centre line (f32::MAX with none).
    pub fn river_dist(&self, x: f32, z: f32) -> f32 {
        self.rivers.iter().map(|r| r.dist(Vec2::new(x, z))).fold(f32::MAX, f32::min)
    }

    /// Height of a bridge deck at this point, if there is one.
    pub fn deck_height(&self, x: f32, z: f32) -> Option<f32> {
        let p = Vec2::new(x, z);
        for b in &self.bridges {
            if p.x < b.lo.x || p.y < b.lo.y || p.x > b.hi.x || p.y > b.hi.y {
                continue;
            }
            for pair in b.deck.windows(2) {
                let (a, c) = (Vec2::new(pair[0].x, pair[0].z), Vec2::new(pair[1].x, pair[1].z));
                let ab = c - a;
                let t = (p - a).dot(ab) / ab.length_squared().max(1e-6);
                if !(0.0..=1.0).contains(&t) {
                    continue;
                }
                if (p - (a + ab * t)).length() <= DECK_HALF {
                    return Some(pair[0].y + (pair[1].y - pair[0].y) * t);
                }
            }
        }
        None
    }

    /// The surface a car drives on: a bridge deck where there is one, otherwise the ground.
    pub fn ground_y(&self, x: f32, z: f32) -> f32 {
        self.deck_height(x, z).unwrap_or_else(|| self.height(x, z))
    }

    /// Rough tree density around a point, 0..1.
    pub fn forest(&self, x: f32, z: f32) -> f32 {
        (self.solids_near(x, z).count() as f32 / 14.0).min(1.0)
    }

    /// Pose on the road at centreline index `i`, facing along the stage.
    pub fn pose_at(&self, i: usize) -> (Vec3, Quat) {
        let n = self.centerline.len();
        let (a, b) = (self.centerline[i % n], self.centerline[(i + 2) % n]);
        let d = (b - a).normalize();
        (Vec3::new(a.x, self.ground_y(a.x, a.z) + 0.75, a.z), Quat::from_rotation_y((-d.x).atan2(-d.z)))
    }

    /// Where to place the car at the start line, and its orientation (facing along the road).
    pub fn spawn(&self) -> (Vec3, Quat) {
        let a = self.centerline[0];
        let b = self.centerline[3];
        let d = (b - a).normalize();
        let yaw = (-d.x).atan2(-d.z);
        (Vec3::new(a.x, a.y + 0.8, a.z), Quat::from_rotation_y(yaw))
    }

    /// Raw grids for the renderer. Index = j * N + i (j along z, i along x).
    pub fn height_grid(&self) -> &[f32] { &self.heights }
    pub fn surface_grid(&self) -> &[u8] { &self.surf }
    pub fn asphalt_grid(&self) -> &[f32] { &self.asphalt }
    pub fn mud_grid(&self) -> &[f32] { &self.mud }
    pub fn grip_grid(&self) -> &[f32] { &self.grip }
    pub fn road_dist_grid(&self) -> &[f32] { &self.road_dist }

    #[inline]
    fn cell(&self, x: f32, z: f32) -> (usize, f32, f32) {
        let fx = ((x + HALF_EXTENT) / CELL).clamp(0.0, (N - 1) as f32 - 1e-3);
        let fz = ((z + HALF_EXTENT) / CELL).clamp(0.0, (N - 1) as f32 - 1e-3);
        let (ix, iz) = (fx as usize, fz as usize);
        (iz * N + ix, fx - ix as f32, fz - iz as f32)
    }

    pub fn height(&self, x: f32, z: f32) -> f32 {
        let (i, u, v) = self.cell(x, z);
        let h = &self.heights;
        let a = h[i] + (h[i + 1] - h[i]) * u;
        let b = h[i + N] + (h[i + N + 1] - h[i + N]) * u;
        a + (b - a) * v
    }
}

impl Ground for World {
    fn height(&self, x: f32, z: f32) -> f32 {
        match self.deck_height(x, z) {
            Some(y) => y,
            None => World::height(self, x, z) + self.deform.felt(x, z),
        }
    }

    fn normal(&self, x: f32, z: f32) -> Vec3 {
        if let Some(y) = self.deck_height(x, z) {
            const E: f32 = 0.5;
            let dx = self.deck_height(x + E, z).unwrap_or(y) - self.deck_height(x - E, z).unwrap_or(y);
            let dz = self.deck_height(x, z + E).unwrap_or(y) - self.deck_height(x, z - E).unwrap_or(y);
            return Vec3::new(-dx / (2.0 * E), 1.0, -dz / (2.0 * E)).normalize();
        }
        let (i, u, v) = self.cell(x, z);
        let h = &self.heights;
        let dx = ((h[i + 1] - h[i]) * (1.0 - v) + (h[i + N + 1] - h[i + N]) * v) / CELL;
        let dz = ((h[i + N] - h[i]) * (1.0 - u) + (h[i + N + 1] - h[i + 1]) * u) / CELL;
        // slope of any rut under the tyre, gentled so it tugs at the wheel rather than tripping it
        const E: f32 = 0.16;
        let d = &self.deform;
        let rx = ((d.felt(x + E, z) - d.felt(x - E, z)) / (2.0 * E)).clamp(-0.25, 0.25) * 0.5;
        let rz = ((d.felt(x, z + E) - d.felt(x, z - E)) / (2.0 * E)).clamp(-0.25, 0.25) * 0.5;
        Vec3::new(-dx - rx, 1.0, -dz - rz).normalize()
    }

    fn surface(&self, x: f32, z: f32) -> u8 {
        if self.deck_height(x, z).is_some() {
            return SURF_ASPHALT;
        }
        let (i, u, v) = self.cell(x, z);
        self.surf[i + (u > 0.5) as usize + if v > 0.5 { N } else { 0 }]
    }

    fn drag(&self, x: f32, z: f32) -> f32 {
        let s = self.surface(x, z);
        if s == SURF_MUD {
            // rain turns a bog to soup, and old ruts in mud are no easier going: the tyre sinks into them
            return SURF_DRAG[4] * (1.0 + 0.25 * self.wet) * (1.0 - 0.1 * self.deform.swept(x, z));
        }
        SURF_DRAG[s as usize] * (1.0 + 0.5 * self.wet) * (1.0 - 0.4 * self.deform.swept(x, z))
    }

    fn grip(&self, x: f32, z: f32) -> f32 {
        if self.deck_height(x, z).is_some() {
            return 0.9 * (1.0 - 0.17 * self.wet);
        }
        let (i, u, v) = self.cell(x, z);
        let g = &self.grip;
        let a = g[i] + (g[i + 1] - g[i]) * u;
        let b = g[i + N] + (g[i + N + 1] - g[i + N]) * u;
        // a swept line grips better than loose stones; rain takes grip away
        (a + (b - a) * v) * (1.0 + 0.10 * self.deform.swept(x, z)) * (1.0 - 0.17 * self.wet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every stage on the menu generates a drivable road.
    #[test]
    fn all_stages_are_drivable() {
        for st in crate::stages::STAGES.iter() {
            let w = World::generate_with(st.seed, st.layout());
            let n = w.centerline.len();
            let (mut max_grade, mut min_radius) = (0.0f32, f32::MAX);
            for i in 0..n {
                let (a, b, c) = (w.centerline[i], w.centerline[(i + 1) % n], w.centerline[(i + 2) % n]);
                max_grade = max_grade.max((b.y - a.y).abs() / Vec2::new(b.x - a.x, b.z - a.z).length());
                let (p, q, r) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z), Vec2::new(c.x, c.z));
                let area = ((q - p).perp_dot(r - p)).abs() * 0.5;
                if area > 1e-3 { min_radius = min_radius.min((q - p).length() * (r - q).length() * (r - p).length() / (4.0 * area)); }
                assert!((w.ground_y(a.x, a.z) - a.y).abs() < 0.6, "{}: road height mismatch at {i}: {} vs {}", st.name, w.ground_y(a.x, a.z), a.y);
            }
            println!("{}: {:.0} m, grade {:.1}%, radius {:.0} m, {} trees, {} bridges", st.name, w.length, max_grade * 100.0, min_radius, w.trees.len(), w.bridges.len());
            assert_eq!(w.bridges.len(), 2 * st.rivers as usize, "{}: every river is crossed twice", st.name);
            assert_eq!(w.tunnels.len(), st.tunnels as usize, "{}: tunnels", st.name);
            for t in &w.tunnels {
                // the road through is clear of the walls, there is rock over the roof, and no jump inside
                let over = t.path.iter().zip(&t.cover).map(|(p, row)| row[row.len() / 2].y - p.y).fold(f32::MAX, f32::min);
                println!("  tunnel at {:.3} of the lap, {:.0} m long, at least {over:.1} m of hill above the road", t.start as f32 / n as f32, t.len as f32 * 2.0);
                assert!(over > TUNNEL_CROWN + 1.0, "{}: tunnel roof sticks out", st.name);
                assert!(w.jumps.iter().all(|&j| !t.contains(j, n)), "{}: jump in a tunnel", st.name);
                for p in &t.path {
                    assert!(w.solids_near(p.x, p.z).all(|s| Vec2::new(s.0 - p.x, s.1 - p.z).length() - s.2 > ROAD_HALF_WIDTH), "{}: something blocks the tunnel", st.name);
                }
                // the land beside the slot really is a hill
                let mid = t.path[t.len / 2];
                let row = &t.cover[t.len / 2];
                let edge = row[0];
                assert!(w.height(edge.x, edge.z) > mid.y + TUNNEL_CROWN, "{}: no hill beside the tunnel", st.name);
            }
            for b in &w.bridges {
                let i = w.centerline.iter().position(|p| *p == b.deck[0]).unwrap();
                println!("  bridge at {:.3} of the lap, {:.0} m long, {:.1} m above the river bed", i as f32 / n as f32, b.deck.len() as f32 * 2.0, b.deck[b.deck.len() / 2].y - w.height(b.deck[b.deck.len() / 2].x, b.deck[b.deck.len() / 2].z));
            }
            assert!(w.length > 2000.0 && w.length < 5000.0, "{}", st.name);
            assert!(max_grade < 0.22, "{} too steep", st.name);
            // hairpins are tight on purpose, but still drivable
            assert!(min_radius > if st.shape.switchbacks > 0.0 { 9.0 } else { 25.0 }, "{} too tight", st.name);
            let (p, _) = w.spawn();
            assert!(Ground::grip(&w, p.x, p.z) > if st.snow { 0.4 } else { 0.6 }, "{}", st.name);
            let muddy = w.surface_grid().iter().filter(|s| **s == SURF_MUD).count();
            assert_eq!(muddy > 0, !st.mud.is_empty(), "{}: {muddy} mud cells", st.name);
            println!("  {muddy} mud cells");
            let (outline, len) = track_outline(st.seed, st.shape, 64);
            assert_eq!(outline.len(), 64);
            assert!((len - w.length).abs() / w.length < 0.05, "{}: outline length {len} vs {}", st.name, w.length);
        }
    }

    #[test]
    fn world_is_sane() {
        let t = std::time::Instant::now();
        let w = World::generate(7);
        println!("generated in {:?}: road {:.0} m, {} trees", t.elapsed(), w.length, w.trees.len());
        assert!(w.length > 2000.0 && w.length < 5000.0);
        assert!(w.trees.len() > 3000);
        // road cells are gravel and the road is smooth and drivable (max grade)
        let mut max_grade = 0.0f32;
        let mut min_radius = f32::MAX;
        let n = w.centerline.len();
        for i in 0..n {
            let (a, b, c) = (w.centerline[i], w.centerline[(i + 1) % n], w.centerline[(i + 2) % n]);
            max_grade = max_grade.max((b.y - a.y).abs() / Vec2::new(b.x - a.x, b.z - a.z).length());
            let (p, q, r) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z), Vec2::new(c.x, c.z));
            let area = ((q - p).perp_dot(r - p)).abs() * 0.5;
            let (l1, l2, l3) = ((q - p).length(), (r - q).length(), (r - p).length());
            if area > 1e-3 { min_radius = min_radius.min(l1 * l2 * l3 / (4.0 * area)); }
            let s = w.surface_grid();
            let ii = ((a.x + HALF_EXTENT) / CELL).round() as usize;
            let jj = ((a.z + HALF_EXTENT) / CELL).round() as usize;
            // the road centre is gravel, except on the tarmac stretches
            let a_here = asphalt_at(i as f32 / n as f32);
            if (a_here - 0.5).abs() > 0.15 {
                let want = if a_here > 0.5 { SURF_ASPHALT } else { SURF_GRAVEL };
                assert_eq!(s[jj * N + ii], want, "surface at {:.3} of the lap", i as f32 / n as f32);
            }
            assert!((w.height(a.x, a.z) - a.y).abs() < 0.6, "road height mismatch {} vs {}", w.height(a.x, a.z), a.y);
        }
        println!("max grade {:.1}%  min radius {:.0} m", max_grade * 100.0, min_radius);
        assert!(max_grade < 0.22);
        assert!(min_radius > 30.0);
        let (p, _) = w.spawn();
        assert!(Ground::grip(&w, p.x, p.z) > 0.6);
        // tarmac grips more than gravel
        let mid = w.centerline[(n as f32 * 0.27) as usize];
        assert!(Ground::grip(&w, mid.x, mid.z) > Ground::grip(&w, p.x, p.z) + 0.15);
    }
}
