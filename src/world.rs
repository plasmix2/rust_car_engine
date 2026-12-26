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
    /// bends the whole loop round into a horseshoe; how far round it goes, in radians either side
    /// of the middle (0 = straight)
    pub bend: f32,
    /// snakes the whole loop into an S, as a share of the base radius (0 = none)
    pub snake: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Shape { stretch: 1.0, lobe: 0.0, switchbacks: 0.0, twist: 1.0, bend: 0.0, snake: 0.0 }
    }
}

/// The lie of the land.
#[derive(Clone, Copy, Debug)]
pub struct Land {
    /// height of the hills, 1 = normal rolling forest
    pub hills: f32,
    /// 0 = rounded hills, 1 = sharp mountain ridges
    pub ridged: f32,
    /// how much of the horizon is open sea: 0 = inland, 0.5 = a coast along one side, 1 = an
    /// island with water all round. The shore follows the outside of the road at a short distance,
    /// so the road runs along it
    pub sea: f32,
    /// how broken up the road is: 0 = a graded track, 1 = moguls, whoops, potholes and loose
    /// rocks the whole way round (a suspension test)
    pub rough: f32,
    /// still lakes in basins away from the road (0 = none)
    pub lakes: u8,
}

impl Default for Land {
    fn default() -> Self {
        Land { hills: 1.0, ridged: 0.0, sea: 0.0, rough: 0.0, lakes: 0 }
    }
}

#[path = "island.rs"]
pub mod island;
#[path = "coastal.rs"]
pub mod coastal;
#[path = "baseplate.rs"]
pub mod baseplate;

/// Height of the sea's surface.
pub const SEA_LEVEL: f32 = 2.0;
/// How far below the sea the bed goes at its deepest.
const SEABED: f32 = SEA_LEVEL - 16.0;
/// Angular resolution of the shoreline.
const SHORE_BINS: usize = 720;

/// The open sea: where the shore is, and how the land falls into the water.
#[derive(Clone, Debug)]
pub struct Coast {
    /// distance of the shoreline from the middle of the map, per angle bin
    shore: Vec<f32>,
    /// 0..1 how open to the sea each bearing is
    open: Vec<f32>,
    seed: u32,
    /// the land rises to a rim round the edge of the map (on a stage), which sinks on the sea side
    rimmed: bool,
    /// on a point-to-point stage: a shore running along one side of the road, across the map
    line: Option<coastal::Line>,
}

impl Coast {
    /// The shore round a road: a short way outside its outermost point at each bearing, within the
    /// sea's share of the horizon (facing a bearing picked by the seed).
    fn new(road: &[Vec2], seed: u32, sea: f32) -> Coast {
        use std::f32::consts::{PI, TAU};
        let bin = |a: f32| ((a.rem_euclid(TAU) / TAU * SHORE_BINS as f32) as usize).min(SHORE_BINS - 1);
        let mut far = vec![0.0f32; SHORE_BINS];
        for p in road {
            let b = bin(p.y.atan2(p.x));
            far[b] = far[b].max(p.length());
        }
        // no narrow inlets between road points: the furthest road within a few degrees, smoothed
        let ring = |v: &[f32], k: isize| v[(k.rem_euclid(SHORE_BINS as isize)) as usize];
        let mut out: Vec<f32> = (0..SHORE_BINS as isize).map(|k| (-10..=10).map(|o| ring(&far, k + o)).fold(0.0, f32::max)).collect();
        for _ in 0..4 {
            let src = out.clone();
            out = (0..SHORE_BINS as isize).map(|k| (-6..=6).map(|o| ring(&src, k + o)).sum::<f32>() / 13.0).collect();
        }
        let facing = hash2(5, 9, seed ^ 0x5EA) * TAU;
        let mut open_at = Vec::with_capacity(SHORE_BINS);
        let shore = (0..SHORE_BINS)
            .map(|k| {
                let a = (k as f32 + 0.5) / SHORE_BINS as f32 * TAU;
                // coves and headlands
                let gap = 24.0 + 38.0 * fbm(a * 4.0, 0.5, seed ^ 0xC0A5, 3);
                let off = ((a - facing + PI).rem_euclid(TAU) - PI).abs();
                let open = if sea >= 1.0 { 1.0 } else { 1.0 - smoothstep(PI * sea - 0.5, PI * sea + 0.5, off) };
                open_at.push(open);
                // where the sea gives way to land the shore swings out past the edge of the map
                let r = out[k] + gap;
                r + (2400.0 - r) * (1.0 - open)
            })
            .collect();
        Coast { shore, open: open_at, seed, rimmed: true, line: None }
    }

    /// The sea along one side of a point-to-point stage.
    fn line(seed: u32) -> Coast {
        Coast { shore: Vec::new(), open: Vec::new(), seed, rimmed: false, line: Some(coastal::Line::new(seed)) }
    }

    /// Distance of the shore from the middle of the map at this bearing.
    fn shore_at(&self, a: f32) -> f32 {
        Self::lerp_bins(&self.shore, a)
    }

    fn lerp_bins(v: &[f32], a: f32) -> f32 {
        let f = a.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * SHORE_BINS as f32 - 0.5;
        let i = f.floor();
        let t = f - i;
        let k = i as isize;
        let at = |k: isize| v[k.rem_euclid(SHORE_BINS as isize) as usize];
        at(k) + (at(k + 1) - at(k)) * t
    }

    /// How far a point is out to sea past the shoreline (negative inland), measured from the
    /// middle of the map, and how much the shore there is cliff rather than beach (0..1).
    fn place(&self, x: f32, z: f32) -> (f32, f32) {
        if let Some(l) = &self.line {
            return (l.sea_dist(x, z), l.cliff(x, z));
        }
        let a = z.atan2(x);
        let shore = self.shore_at(a);
        let along = a.rem_euclid(std::f32::consts::TAU) * shore / 140.0;
        (x.hypot(z) - shore, smoothstep(0.48, 0.62, fbm(along, 3.7, self.seed ^ 0xC1FF, 2)))
    }

    /// The land as the sea shapes it: beaches sloping gently into the water, or cliffs dropping
    /// straight in.
    fn shape(&self, h: f32, x: f32, z: f32) -> f32 {
        // the hills round the edge of the map sink away on the side facing the sea
        let (d, cliff) = self.place(x, z);
        let h = if self.line.is_some() {
            // the land falls to a low coastal shelf along the shore, and the big map's rim is
            // square, and only inland: the coast runs right out to the edge
            let shelf = 0.45 + 0.55 * smoothstep(-80.0, -520.0, d);
            let straight = self.line.as_ref().map_or(d, |l| l.sea_dist_straight(x, z));
            let inland = 1.0 - smoothstep(-320.0, -110.0, straight);
            // and near the edge of the map the shore sinks away, so the land ends in the sea
            // rather than at the edge
            let beyond = self.line.as_ref().map_or(0.0, |l| l.beyond_ends(x, z));
            let sink = coastal::edge_sink(x, z) * (1.0 - inland).max(beyond);
            let inland = inland * (1.0 - beyond);
            SEA_LEVEL + (h - rim(x.hypot(z)) - SEA_LEVEL) * shelf + coastal::rim_square(x, z) * inland - sink
        } else if self.rimmed {
            h - rim(x.hypot(z)) * Self::lerp_bins(&self.open, z.atan2(x))
        } else {
            h
        };
        if d < -320.0 {
            return h;
        }
        let beach = if d < -6.0 { h + (SEA_LEVEL + 1.1 - h) * smoothstep(-80.0, -6.0, d) } else { SEA_LEVEL + 1.1 - (d + 6.0) * 0.2 };
        // cliffs: as steep as rock stands, so the higher the land the further back the drop begins
        let top = h.max(SEA_LEVEL + 9.0);
        let rock = top + (SEA_LEVEL - 7.0 - d.max(0.0) * 0.12 - top) * smoothstep(-9.0 - (top - SEA_LEVEL) * 0.7, 5.0, d);
        (beach + (rock - beach) * cliff).max(SEABED)
    }

    /// 0..1 how much this point is sandy beach.
    fn sand(&self, h: f32, x: f32, z: f32) -> f32 {
        let (d, cliff) = self.place(x, z);
        (1.0 - smoothstep(SEA_LEVEL + 2.2, SEA_LEVEL + 3.4, h)) * smoothstep(-110.0, -70.0, d) * (1.0 - cliff * 0.8)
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

/// A still lake in a basin dug into the land.
#[derive(Clone, Copy, Debug)]
pub struct Lake {
    pub c: Vec2,
    /// radius of the water (m)
    pub r: f32,
    pub level: f32,
    /// how the bowl is turned and stretched (an ellipse of this aspect along this angle, before the wobble)
    pub stretch: f32,
    pub aspect: f32,
}

/// A bridge carrying the road over a river.
#[derive(Clone, Debug)]
pub struct Bridge {
    /// centre of the deck surface, every 2 m
    pub deck: Vec<Vec3>,
    lo: Vec2,
    hi: Vec2,
    /// how it is built; only the looks change, the deck and its railings are the same for all
    pub kind: BridgeKind,
}

/// The kinds of bridge, picked per bridge from where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeKind {
    /// timber deck on deep steel plate girders and stone piers
    Girder,
    /// old stone viaduct: round arches, spandrel walls and a parapet
    StoneArch,
    /// steel through-truss with overhead bracing
    Truss,
    /// two concrete towers, sagging main cables and hangers
    Suspension,
    /// a steel bowstring arch over the road on each side, hangers down to the deck
    Bowstring,
}

impl BridgeKind {
    pub const ALL: [BridgeKind; 5] = [BridgeKind::Girder, BridgeKind::StoneArch, BridgeKind::Truss, BridgeKind::Suspension, BridgeKind::Bowstring];
}

/// How far out from the road centre a guardrail runs (on the verge, clear of the road).
pub const RAIL_OFF: f32 = ROAD_HALF_WIDTH + 0.9;
/// Height of the top of a guardrail above the road.
pub const RAIL_TOP: f32 = 0.78;

/// A run of steel guardrail along the edge of the road, where the land drops away or a bend
/// tightens over a slope.
#[derive(Clone, Debug)]
pub struct Guardrail {
    /// the foot of the rail line at road height, about every 2 m
    pub pts: Vec<Vec3>,
    /// level unit vector pointing away from the road at each point
    pub out: Vec<Vec3>,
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
    /// what each bridge is, in the order they are built (cycles through all kinds past the end)
    pub bridge_kinds: &'a [BridgeKind],
    /// point to point: one road from a start to a finish along a coast (on a bigger map), with
    /// side roads down to the beaches, instead of a loop
    pub point: bool,
}
/// Stretches of the lap (fraction start, end) that are tarmac, and how long each end blends into gravel.
/// Tarmac stretches of the original stage, as fractions of the lap.
pub const ASPHALT: [(f32, f32); 2] = [(0.18, 0.36), (0.62, 0.78)];
const ASPHALT_FADE: f32 = 0.024;

/// How much of the road is tarmac at `t` (0..1 round the lap) for the given stretches.
/// Level unit vector across a bridge deck at point `i` (to the left of the direction of travel).
pub fn deck_side(deck: &[Vec3], i: usize) -> Vec3 {
    let f = (deck[(i + 1).min(deck.len() - 1)] - deck[i.saturating_sub(1)]) * Vec3::new(1.0, 0.0, 1.0);
    Vec3::new(-f.z, 0.0, f.x).normalize_or_zero()
}

/// Where a suspension bridge's towers stand (deck indices), how far out from the centre their legs
/// are, and how far back along the road the cables are anchored.
pub fn suspension_towers(deck: &[Vec3]) -> (usize, usize) {
    (2.min(deck.len() / 3), (deck.len() - 3).max(deck.len() * 2 / 3))
}
pub const TOWER_OUT: f32 = DECK_HALF + 0.75;
pub const ANCHOR_BACK: f32 = 7.0;

/// The anchor block of a suspension cable: on the ground beyond deck end `k` (0 or the last), on
/// side `s`.
pub fn cable_anchor(deck: &[Vec3], k: usize, s: f32) -> Vec3 {
    let inward = if k == 0 { deck[1] - deck[0] } else { deck[k - 1] - deck[k] };
    let f = (inward * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero();
    deck[k] - f * ANCHOR_BACK + deck_side(deck, k) * (s * TOWER_OUT)
}

/// The tower legs and cable anchors of a suspension bridge: (centre, radius) of each footing.
fn suspension_footings(deck: &[Vec3]) -> Vec<(Vec3, f32)> {
    let (t0, t1) = suspension_towers(deck);
    let mut v = Vec::new();
    for s in [-1.0f32, 1.0] {
        for t in [t0, t1] {
            v.push((deck[t] + deck_side(deck, t) * (s * TOWER_OUT), 0.6));
        }
        for k in [0, deck.len() - 1] {
            v.push((cable_anchor(deck, k, s), 0.8));
        }
    }
    v
}

/// Guardrail runs: on each side of the road wherever the land falls away steeply beside it, or on
/// the outside of a bend over a slope; not on bridges (they have railings), in tunnels, at the start
/// or over a river bank. `skip(i)` rules out centreline points.
fn place_guardrails(w: &World, skip: &dyn Fn(usize) -> bool) -> Vec<Guardrail> {
    let n = w.centerline.len();
    let dir = |i: usize| (w.centerline[(i + 1) % n] - w.centerline[i % n]) * Vec3::new(1.0, 0.0, 1.0);
    let side = |i: usize| { let d = (dir(i + n - 1) + dir(i)).normalize_or_zero(); Vec3::new(-d.z, 0.0, d.x) };
    let mut out = Vec::new();
    for s in [-1.0f32, 1.0] {
        // 1. where the land drops away (or a bend runs out over a slope)
        let want: Vec<bool> = (0..n)
            .map(|i| {
                let p = w.centerline[i];
                let sd = side(i) * s;
                let ground = |o: f32| { let q = p + sd * o; w.height(q.x, q.z) };
                let drop = p.y - ground(ROAD_HALF_WIDTH + 6.0).min(ground(ROAD_HALF_WIDTH + 12.0)).min(ground(ROAD_HALF_WIDTH + 18.0));
                let (d0, d1) = (dir(i + n - 6).normalize_or_zero(), dir(i + 6).normalize_or_zero());
                // > 0 when the road bends away from this side, so this side is the outside
                let turn = -(d0.x * d1.z - d0.z * d1.x) * s;
                let sea = w.sea_depth(p.x + sd.x * (ROAD_HALF_WIDTH + 9.0), p.z + sd.z * (ROAD_HALF_WIDTH + 9.0)) > 0.0;
                drop > 3.6 || (turn > 0.10 && drop > 2.0) || (sea && drop > 2.4)
            })
            .collect();
        // 2. bridge small gaps, drop short bits, run on a few metres past each end
        let mut on = want.clone();
        for i in 0..n {
            if want[i] {
                for o in 1..=5 {
                    if want[(i + o + 1) % n] {
                        for k in 1..=o { on[(i + k) % n] = true; }
                        break;
                    }
                }
            }
        }
        let grown: Vec<bool> = (0..n).map(|i| (0..=6).any(|o| on[(i + n + 3 - o) % n])).collect();
        // 3. never where something else stands
        let ok = |i: usize| {
            let p = w.centerline[i];
            let q = p + side(i) * (s * RAIL_OFF);
            !skip(i)
                && (i + n - GATE_INDEX) % n > 12 && (GATE_INDEX + n - i) % n > 6
                && w.deck_height(q.x, q.z).is_none()
                && w.river_dist(q.x, q.z) > 26.0
                && w.trees.iter().all(|t| (t.pos.x - q.x).hypot(t.pos.z - q.z) > 0.9 + 0.2 * t.scale)
                && w.rocks.iter().all(|r| (r.0.x - q.x).hypot(r.0.z - q.z) > 0.75 * r.1 + 0.3)
        };
        let keep: Vec<bool> = (0..n).map(|i| grown[i] && ok(i)).collect();
        // 4. collect the runs (a run may wrap round the lap's end), at least 24 m long
        if keep.iter().all(|&k| k) {
            continue;
        }
        let first = (0..n).find(|&i| !keep[i]).unwrap();
        let mut i = 0;
        while i < n {
            let st = (first + i) % n;
            if !keep[st] { i += 1; continue; }
            let mut len = 0;
            while i + len < n && keep[(st + len) % n] { len += 1; }
            i += len;
            if len < 12 { continue; }
            let (mut pts, mut outs) = (Vec::with_capacity(len), Vec::with_capacity(len));
            for o in 0..len {
                let k = (st + o) % n;
                let sd = side(k) * s;
                pts.push(w.centerline[k] + sd * RAIL_OFF);
                outs.push(sd);
            }
            out.push(Guardrail { pts, out: outs });
        }
    }
    out
}

pub fn asphalt_in(spans: &[(f32, f32)], t: f32) -> f32 {
    spans.iter().map(|&(a, b)| smoothstep(a - ASPHALT_FADE, a + ASPHALT_FADE, t) * (1.0 - smoothstep(b - ASPHALT_FADE, b + ASPHALT_FADE, t))).fold(0.0, f32::max)
}

/// The closed road loop of a stage, before it is resampled: a polar curve with a few harmonics.
fn track_curve(seed: u32, shape: Shape) -> impl Fn(f32) -> Vec2 {
    let ph = move |k: u32| hash2(k as i32, 7, seed) * std::f32::consts::TAU;
    let base_r = 400.0f32;
    let harm: [(f32, f32); 5] = [(2.0, 0.11), (3.0, 0.07), (5.0, 0.032), (7.0, 0.016), (11.0, 0.006)];
    let phases: Vec<f32> = (0..24).map(ph).collect();
    let raw = move |t: f32| -> Vec2 {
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
        if shape.bend <= 0.0 && shape.snake == 0.0 {
            let r = base_r * r;
            let k = shape.stretch.sqrt();
            return Vec2::new(r * t.cos() * k, r * t.sin() / k);
        }
        // bent and snaking loops start as a long capsule: two sides `w` apart joined by round ends,
        // the length along x, with the same wiggles pushed out along its normal
        let w = base_r / shape.stretch.max(1.0);
        let len = (std::f32::consts::TAU * base_r * 1.05 - std::f32::consts::TAU * w) * 0.5;
        let s = t.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * (2.0 * len + std::f32::consts::TAU * w);
        let cap = std::f32::consts::PI * w;
        let (q, n) = if s < len {
            (Vec2::new(-len * 0.5 + s, -w), Vec2::new(0.0, -1.0))
        } else if s < len + cap {
            let a = -std::f32::consts::FRAC_PI_2 + (s - len) / w;
            let n = Vec2::new(a.cos(), a.sin());
            (Vec2::new(len * 0.5, 0.0) + n * w, n)
        } else if s < 2.0 * len + cap {
            (Vec2::new(len * 0.5 - (s - len - cap), w), Vec2::new(0.0, 1.0))
        } else {
            let a = std::f32::consts::FRAC_PI_2 + (s - 2.0 * len - cap) / w;
            let n = Vec2::new(a.cos(), a.sin());
            (Vec2::new(-len * 0.5, 0.0) + n * w, n)
        };
        let mut p = q + n * (r - 1.0) * base_r * 0.55;
        let reach = len * 0.5 + w;
        if shape.snake != 0.0 {
            // one and a half waves, so the loop's ends lie flat on the crests and are not sheared
            p.y += shape.snake * base_r * (1.5 * std::f32::consts::PI * p.x / reach).sin();
        }
        if shape.bend > 0.0 {
            // wrap x round an arc, keeping lengths along the middle of the loop; centred on the map
            let rad = reach / shape.bend;
            let (a, rho) = (p.x / rad, rad - p.y);
            p = Vec2::new(rho * a.sin(), rad - rho * a.cos() - rad * (1.0 - shape.bend.cos()) * 0.5);
        }
        p
    };
    // a bent or snaking loop is shrunk to keep it clear of the hills round the edge of the map
    let fit = if shape.bend > 0.0 || shape.snake != 0.0 {
        let far = (0..720).map(|i| raw(i as f32 / 720.0 * std::f32::consts::TAU).length()).fold(0.0f32, f32::max);
        (FIT_RADIUS / far).min(1.0)
    } else {
        1.0
    };
    move |t: f32| raw(t) * fit
}

/// The furthest a bent or snaking road reaches from the middle of the map.
const FIT_RADIUS: f32 = 510.0;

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
    /// the bare grey test plate: no scenery, drawn plain
    pub plain: bool,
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
    /// Distance along the centreline (m) at each terrain-grid vertex, for marking dashes.
    road_phase: Vec<f32>,
    /// Centreline (x, y, z), ~2 m spacing. On a loop the last point connects back to the first; on
    /// a point-to-point stage (`closed` false) it runs from the start to the end of the road.
    pub centerline: Vec<Vec3>,
    /// the road is a loop (false: point to point, see [`World::finish_index`])
    pub closed: bool,
    pub trees: Vec<Tree>,
    /// (position, scale, yaw) of roadside boulders.
    pub rocks: Vec<(Vec3, f32, f32)>,
    /// Solid things: (x, z, radius) bucketed in 10 m cells.
    solid: std::collections::HashMap<(i32, i32), Vec<(f32, f32, f32, f32)>>,
    /// Rocks small enough for a tyre to climb: (x, z, radius, height), bucketed in
    /// `BUMP_CELL` cells. They are part of the ground the wheels feel, not walls.
    pub stones: Stones,
    pub deform: crate::deform::Deform,
    rivers: Vec<River>,
    pub bridges: Vec<Bridge>,
    pub tunnels: Vec<Tunnel>,
    pub guardrails: Vec<Guardrail>,
    /// guardrail posts and bridge towers, kept apart from `solid` so they do not count as forest
    rail_solid: std::collections::HashMap<(i32, i32), Vec<(f32, f32, f32, f32)>>,
    /// water surface along each river: (centre, half the width across), in runs
    pub water: Vec<Vec<(Vec3, Vec3)>>,
    /// still lakes: a flat sheet at `level` over each basin
    pub lakes: Vec<Lake>,
    /// Centreline indices of the jump crests.
    pub jumps: Vec<usize>,
    /// 0 = dry, 1 = soaked. Wet gravel grips less.
    pub wet: f32,
    pub length: f32,
    /// the open sea, on coastal stages
    pub coast: Option<Coast>,
    /// vertices per side of the grids, half the width of the map (m) and the grid spacing (m):
    /// [`N`], [`HALF_EXTENT`] and [`CELL`] on a stage, bigger and coarser on the open world
    n: usize,
    half: f32,
    cell: f32,
    /// the open world: roads besides the main loop, towns and buildings (empty on a stage)
    pub roads: Vec<Road>,
    pub towns: Vec<Town>,
    pub buildings: Vec<Building>,
}

/// A road of the open world other than the main loop (`centerline`).
#[derive(Clone, Debug)]
pub struct Road {
    /// centreline, about 2 m apart
    pub pts: Vec<Vec3>,
    /// half the width of the surface (m)
    pub half: f32,
    pub kind: RoadKind,
    /// joins back onto its own start
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadKind {
    /// four lanes, two each way, with a hard shoulder
    Highway,
    /// two-lane tarmac
    Main,
    /// narrow tarmac lane through a town
    Street,
    /// gravel track
    Dirt,
}

/// A named place on the open world.
#[derive(Clone, Debug)]
pub struct Town {
    pub name: &'static str,
    pub pos: Vec2,
    pub radius: f32,
}

/// A building: a box with a pitched or flat roof.
#[derive(Clone, Copy, Debug)]
pub struct Building {
    /// centre of the footprint, at ground level (the lowest corner)
    pub pos: Vec3,
    /// half sizes across (x) and along (z) the footprint, and wall height
    pub size: Vec3,
    pub yaw: f32,
    /// 0 house, 1 shop / flat roof, 2 warehouse, 3 tower block, 4 barn, 5 lighthouse, 6 radio mast
    pub kind: u8,
    /// colour of the walls
    pub color: [f32; 3],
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
    8.0 + hills + rim(r)
}

/// Rocks up to this scale (about half a metre tall) are driven over; bigger ones are boulders.
pub const CLIMBABLE_ROCK: f32 = 0.9;
/// Size of a rock of scale 1, as drawn: half its width, and its top above the ground.
const ROCK_HALF_WIDTH: f32 = 0.56;
const ROCK_TOP: f32 = 0.58;
/// How much of a stone's height the tyre feels: loose stones sink into the gravel and roll aside,
/// and the tyre wraps round the top.
const ROCK_FELT: f32 = 0.65;
/// The most a stone lifts a wheel: about what a rally car's suspension can soak up at speed.
const ROCK_FELT_MAX: f32 = 0.22;
/// How far a tyre's curve reaches past a stone's edge as it rolls up onto it.
const TYRE_ROUND: f32 = 0.42;
/// The steepest a stone's face is felt to be, as a slope.
const ROCK_SLOPE_FELT: f32 = 0.35;
const BUMP_CELL: f32 = 4.0;

/// Rocks small enough for a tyre to climb, as part of the ground the wheels feel rather than walls
/// to crash into: (x, z, radius, height) bucketed in `BUMP_CELL` cells.
#[derive(Default, Clone)]
pub struct Stones {
    cells: std::collections::HashMap<(i32, i32), Vec<(f32, f32, f32, f32)>>,
}

impl Stones {
    /// The climbable ones among (position, scale, yaw) rocks.
    pub fn new(rocks: &[(Vec3, f32, f32)]) -> Stones {
        let mut cells: std::collections::HashMap<(i32, i32), Vec<(f32, f32, f32, f32)>> = Default::default();
        for r in rocks.iter().filter(|r| r.1 <= CLIMBABLE_ROCK) {
            let (rad, top) = (ROCK_HALF_WIDTH * r.1 + TYRE_ROUND, (ROCK_TOP * ROCK_FELT * r.1).min(ROCK_FELT_MAX));
            let (x0, x1) = (((r.0.x - rad) / BUMP_CELL).floor() as i32, ((r.0.x + rad) / BUMP_CELL).floor() as i32);
            let (z0, z1) = (((r.0.z - rad) / BUMP_CELL).floor() as i32, ((r.0.z + rad) / BUMP_CELL).floor() as i32);
            for cz in z0..=z1 {
                for cx in x0..=x1 {
                    cells.entry((cx, cz)).or_default().push((r.0.x, r.0.z, rad, top));
                }
            }
        }
        Stones { cells }
    }

    /// Height of any stone at a point, and its slope (d/dx, d/dz). The stone is felt through a
    /// tyre, so its rounded top is widened by the tyre's curve into a smooth hump.
    pub fn at(&self, x: f32, z: f32) -> (f32, Vec2) {
        let Some(list) = self.cells.get(&((x / BUMP_CELL).floor() as i32, (z / BUMP_CELL).floor() as i32)) else { return (0.0, Vec2::ZERO) };
        let mut best = (0.0f32, Vec2::ZERO);
        for &(rx, rz, rad, top) in list {
            let (dx, dz) = (x - rx, z - rz);
            let d2 = dx * dx + dz * dz;
            if d2 >= rad * rad { continue; }
            let d = d2.sqrt();
            let a = std::f32::consts::PI * d / rad;
            let h = top * 0.5 * (1.0 + a.cos());
            if h > best.0 {
                let slope = -top * 0.5 * a.sin() * std::f32::consts::PI / rad;
                best = (h, if d > 1e-4 { Vec2::new(dx / d, dz / d) * slope } else { Vec2::ZERO });
            }
        }
        best
    }

    /// The ground normal with a stone's face added: the wheel is lifted over it, and the slope
    /// pushes back only as much as a rolling tyre feels it, not like a step.
    pub fn tilt(&self, n: Vec3, x: f32, z: f32) -> Vec3 {
        let g = self.at(x, z).1.clamp_length_max(ROCK_SLOPE_FELT);
        if g == Vec2::ZERO { return n; }
        (n / n.y.max(0.1) - Vec3::new(g.x, 0.0, g.y)).normalize()
    }
}

/// Moguls, potholes and runs of whoops for a rough road, in metres up from the graded surface,
/// at `s` metres along the lap.
fn rough_road(x: f32, z: f32, s: f32, seed: u32) -> f32 {
    use std::f32::consts::TAU;
    // humps and holes a car-length apart, and smaller lumps between them
    let moguls = (fbm(x * 0.17, z * 0.17, seed ^ 0xB0B, 2) - 0.5) * 0.6 + (fbm(x * 0.55, z * 0.55, seed ^ 0xB0C, 2) - 0.5) * 0.16;
    // whoops: a run of evenly spaced rollers across the road, on some stretches of the lap
    let run = smoothstep(0.48, 0.62, fbm(s * 0.006, 0.5, seed ^ 0x3A9, 2));
    let whoops = 0.10 * (s * TAU / 9.0).sin() * run;
    // and the odd stretch of washboard
    let wash = smoothstep(0.55, 0.68, fbm(s * 0.009, 3.5, seed ^ 0x3AA, 2));
    let washboard = 0.045 * (s * TAU / 2.2).sin() * wash;
    moguls + whoops + washboard
}

/// 0 round the start line, rising to 1 a little way off it either side: the grid lines up and gets
/// away on smooth ground.
fn calm_start(i: usize, n: usize) -> f32 {
    let d = i.abs_diff(GATE_INDEX).min(n - i.abs_diff(GATE_INDEX));
    smoothstep(22.0, 40.0, d as f32)
}

/// The ring of high ground round the edge of the map.
fn rim(r: f32) -> f32 {
    smoothstep(540.0, 700.0, r) * 75.0
}

// ------------------------------------------------------------------------------------------ world
impl World {
    /// The original stage layout (tarmac stretches as in [`ASPHALT`]).
    pub fn generate(seed: u32) -> World {
        Self::generate_with(seed, Layout { asphalt: &ASPHALT, ..Default::default() })
    }

    /// A stage from `seed`, with tarmac and mud on the given stretches of the lap (fractions 0..1).
    pub fn generate_with(seed: u32, layout: Layout) -> World {
        // a point-to-point stage is on a bigger map; the grids are the same 1 m
        let closed = !layout.point;
        let (gn, hx) = if closed { (N, HALF_EXTENT) } else { (coastal::GRID_N, coastal::HALF) };
        // ---- 1. the centreline: a closed polar curve with a few harmonics, or the coast road ------
        let (pts2, length, spacing, n_pts) = if closed { Self::loop_points(seed, layout.shape) } else { Self::coast_points(seed, layout.shape) };
        // the road follows the land, smoothed along its length like a real graded track
        let land = layout.land;
        // the sea, its shore tracing the outside of the road
        let coast = if closed { (land.sea > 0.0).then(|| Coast::new(&pts2, seed, land.sea)) } else { Some(Coast::line(seed)) };
        let ground0 = |x: f32, z: f32| {
            let h = base_height(x, z, seed, land);
            coast.as_ref().map_or(h, |c| c.shape(h, x, z))
        };
        let mut ys: Vec<f32> = pts2.iter().map(|p| ground0(p.x, p.y)).collect();
        // grade it until no stretch is steeper than a rally car can climb comfortably
        let steepest = |ys: &[f32]| (0..ys.len() - (!closed) as usize).map(|i| (ys[(i + 1) % ys.len()] - ys[i]).abs() / spacing).fold(0.0f32, f32::max);
        let mut passes = 0;
        while passes < 3 || (steepest(&ys) > 0.12 && passes < 120) {
            passes += 1;
            let src = ys.clone();
            let w = 16i32;
            for i in 0..n_pts as i32 {
                let mut sum = 0.0;
                for k in -w..=w { sum += src[if closed { (i + k).rem_euclid(n_pts as i32) } else { (i + k).clamp(0, n_pts as i32 - 1) } as usize]; }
                ys[i as usize] = sum / (2 * w + 1) as f32;
            }
        }
        Self::build(seed, layout, closed, gn, hx, pts2, ys, length, spacing, n_pts, coast)
    }

    /// A loop's centreline: points evenly 2 m apart round the polar curve, its length, the spacing
    /// and the number of points.
    fn loop_points(seed: u32, shape: Shape) -> (Vec<Vec2>, f32, f32, usize) {
        let curve = track_curve(seed, shape);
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
        (pts2, length, spacing, n_pts)
    }

    /// A point-to-point stage's road along the coast, start to end, 2 m apart.
    fn coast_points(seed: u32, shape: Shape) -> (Vec<Vec2>, f32, f32, usize) {
        let pts = island::resample(&coastal::path(seed, shape), false, 2.0);
        let n = pts.len();
        let length = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum::<f32>();
        (pts, length, length / (n - 1) as f32, n)
    }

    /// The rest of a stage, from its road in plan and graded heights.
    #[allow(clippy::too_many_arguments)]
    fn build(seed: u32, layout: Layout, closed: bool, gn: usize, hx: f32, pts2: Vec<Vec2>, mut ys: Vec<f32>, length: f32, spacing: f32, n_pts: usize, coast: Option<Coast>) -> World {
        let asphalt_spans = layout.asphalt;
        let land = layout.land;
        let ground0 = |x: f32, z: f32| {
            let h = base_height(x, z, seed, land);
            coast.as_ref().map_or(h, |c| c.shape(h, x, z))
        };
        // the point after `i` along the road (round a loop's end back to the first)
        let next = |i: usize, n: usize| if closed { (i + 1) % n } else { (i + 1).min(n - 1) };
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
        let cover: Vec<f32> = (0..n_pts).map(|i| ground0(pts2[i].x, pts2[i].y) - ys[i]).collect();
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
        let land_at = |x: f32, z: f32| ground0(x, z) + mound(x, z);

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
        let mut dist = vec![f32::MAX; gn * gn];
        let mut ry = vec![0.0f32; gn * gn];
        let mut seg = vec![0u32; gn * gn];
        let mut road_phase = vec![0.0f32; gn * gn];
        // where along the lap each cell sits, in road points (only the rough stage needs it)
        let mut along = vec![0.0f32; if land.rough > 0.0 { gn * gn } else { 0 }];
        let to_i = |v: f32| (v + hx) / CELL;
        // a point-to-point road's side roads down to the beach, planned once the road is graded
        let spurs = if closed {
            Vec::new()
        } else {
            let avoid = |i: usize| near_bridge(i, 30) || near_tunnel(i, TUNNEL_APPROACH + 20) || jumps.iter().any(|j| j.abs_diff(i) < 30);
            coastal::spurs(seed, &pts2, &ys, &avoid, &land_at, 5)
        };
        let lines = (0..n_pts - (!closed) as usize).map(|si| (centerline[si], centerline[(si + 1) % n_pts], si, None)).chain(spurs.iter().enumerate().flat_map(|(k, sp)| sp.pts.windows(2).enumerate().map(move |(o, w)| (w[0], w[1], o, Some(k)))));
        // cells nearer a side road than the stage road
        let mut on_spur = vec![false; if closed { 0 } else { gn * gn }];
        for (a, b, si, spur) in lines {
            let (a2, b2) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z));
            let ab = b2 - a2;
            let ab_len2 = ab.length_squared().max(1e-6);
            let (minx, maxx) = (a2.x.min(b2.x) - influence, a2.x.max(b2.x) + influence);
            let (minz, maxz) = (a2.y.min(b2.y) - influence, a2.y.max(b2.y) + influence);
            let i0 = to_i(minx).floor().max(0.0) as usize;
            let i1 = (to_i(maxx).ceil() as usize).min(gn - 1);
            let j0 = to_i(minz).floor().max(0.0) as usize;
            let j1 = (to_i(maxz).ceil() as usize).min(gn - 1);
            for j in j0..=j1 {
                let z = -hx + j as f32 * CELL;
                for i in i0..=i1 {
                    let x = -hx + i as f32 * CELL;
                    let p = Vec2::new(x, z);
                    let t = ((p - a2).dot(ab) / ab_len2).clamp(0.0, 1.0);
                    // a side road is narrower: its edge falls where the stage road's would
                    let d = (p - (a2 + ab * t)).length() + if spur.is_some() { ROAD_HALF_WIDTH - coastal::SPUR_HALF } else { 0.0 };
                    let idx = j * gn + i;
                    if d < dist[idx] {
                        dist[idx] = d;
                        ry[idx] = a.y + (b.y - a.y) * t;
                        road_phase[idx] = (si as f32 + t) * spacing;
                        if let Some(k) = spur {
                            seg[idx] = spurs[k].from as u32;
                            on_spur[idx] = true;
                        } else {
                            seg[idx] = si as u32;
                            if let Some(s) = on_spur.get_mut(idx) { *s = false; }
                        }
                        if let Some(a) = along.get_mut(idx) { *a = si as f32 + t; }
                    }
                }
            }
        }

        // tarmac along chosen stretches, by where each cell sits along the lap
        // (the side roads are gravel)
        let asphalt: Vec<f32> = (0..gn * gn).map(|k| if dist[k] < ROAD_HALF_WIDTH + 6.0 && !on_spur.get(k).copied().unwrap_or(false) { asphalt_in(asphalt_spans, seg[k] as f32 / n_pts as f32) } else { 0.0 }).collect();

        // mud holes: blobs on and beside the road within the muddy stretches, never on tarmac
        let mud: Vec<f32> = (0..gn * gn)
            .map(|k| {
                if layout.mud.is_empty() || dist[k] > ROAD_HALF_WIDTH + 4.0 || on_spur.get(k).copied().unwrap_or(false) {
                    return 0.0;
                }
                let (x, z) = (-hx + (k % gn) as f32 * CELL, -hx + (k / gn) as f32 * CELL);
                let blob = smoothstep(0.36, 0.50, fbm(x * 0.045, z * 0.045, seed ^ 0x6D75, 3));
                let edge = 1.0 - smoothstep(ROAD_HALF_WIDTH + 1.0, ROAD_HALF_WIDTH + 4.0, dist[k]);
                asphalt_in(layout.mud, seg[k] as f32 / n_pts as f32) * blob * edge * (1.0 - asphalt[k])
            })
            .collect();

        // ---- 3. terrain height, surface, grip -----------------------------------------------------
        let mut heights = vec![0.0f32; gn * gn];
        let mut surf = vec![SURF_GRASS; gn * gn];
        let mut under_bridge = Vec::new();
        let mut grip = vec![SURF_GRIP[2]; gn * gn];
        for j in 0..gn {
            let z = -hx + j as f32 * CELL;
            for i in 0..gn {
                let x = -hx + i as f32 * CELL;
                let idx = j * gn + i;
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
                if land.rough > 0.0 && d < f32::MAX {
                    // on the road and its verges, fading out into the land beyond
                    let near = 1.0 - smoothstep(ROAD_HALF_WIDTH + 6.0, 30.0, d);
                    h += land.rough * near * rough_road(x, z, along[idx] * spacing, seed) * calm_start(seg[idx] as usize, n_pts);
                }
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
                if let Some(c) = &coast {
                    if h < SEA_LEVEL - 0.3 {
                        // under the sea: soft sand and weed
                        (s, g) = (SURF_GRASS, 0.30);
                    } else if s == SURF_GRASS && c.sand(h, x, z) > 0.5 {
                        // beach: soft, loose sand
                        (s, g) = (SURF_ROAD_EDGE, 0.50);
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
        // ---- lakes: basins dug into the land well away from the road, rivers and the sea ---------------
        let mut lakes: Vec<Lake> = Vec::new();
        if layout.land.lakes > 0 {
            let at = |hs: &Vec<f32>, x: f32, z: f32| {
                let fx = ((x + hx) / CELL).clamp(0.0, (gn - 1) as f32 - 1.001);
                let fz = ((z + hx) / CELL).clamp(0.0, (gn - 1) as f32 - 1.001);
                let (ix, iz) = (fx as usize, fz as usize);
                let (u, v) = (fx - ix as f32, fz - iz as f32);
                let (a, b) = (hs[iz * gn + ix] + (hs[iz * gn + ix + 1] - hs[iz * gn + ix]) * u, hs[(iz + 1) * gn + ix] + (hs[(iz + 1) * gn + ix + 1] - hs[(iz + 1) * gn + ix]) * u);
                a + (b - a) * v
            };
            for k in 0..layout.land.lakes as i32 {
                for attempt in 0..500 {
                    let c = Vec2::new((hash2(k, attempt, seed ^ 0x1A4E) - 0.5) * 2.0 * (hx - 150.0), (hash2(k, attempt + 500, seed ^ 0x1A4F) - 0.5) * 2.0 * (hx - 150.0));
                    let r = 48.0 + 38.0 * hash2(k, attempt + 900, seed ^ 0x1A50);
                    let road = dist[(((c.y + hx) / CELL) as usize).min(gn - 1) * gn + (((c.x + hx) / CELL) as usize).min(gn - 1)];
                    if road < r * 2.8 + 50.0 || rivers.iter().any(|rv| rv.dist(c) < r * 2.8 + 40.0) || lakes.iter().any(|l| (l.c - c).length() < l.r + r + 90.0) {
                        continue;
                    }
                    let stretch = hash2(k, attempt + 1300, seed ^ 0x1A52) * 3.14;
                    let aspect = 1.0 + 0.9 * hash2(k, attempt + 1700, seed ^ 0x1A53);
                    // the land all round the bowl, out past the wobbly shore
                    let ring: Vec<f32> = (0..48).map(|i| { let a = i as f32 / 48.0 * std::f32::consts::TAU; let (ex, ez) = (a.cos() * r * aspect * 1.4, a.sin() * r * 1.4); at(&heights, c.x + ex * stretch.cos() - ez * stretch.sin(), c.y + ex * stretch.sin() + ez * stretch.cos()) }).collect();
                    let (lo, hi) = ring.iter().fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
                    // flat enough that the bowl does not need cliffs, and high enough to be dry land
                    let sea_ok = coast.as_ref().map_or(true, |_| lo > SEA_LEVEL + 6.0);
                    if hi - lo > 8.0 || !sea_ok || lo < 3.0 {
                        continue;
                    }
                    lakes.push(Lake { c, r, level: lo - 0.35, stretch, aspect });
                    break;
                }
            }
            // dig the bowls
            for lake in &lakes {
                let depth = 6.0;
                let reach = lake.r * lake.aspect.max(1.0) * 1.9;
                let (i0, i1) = ((((lake.c.x - reach + hx) / CELL).floor().max(0.0)) as usize, (((lake.c.x + reach + hx) / CELL).ceil() as usize).min(gn - 1));
                let (j0, j1) = ((((lake.c.y - reach + hx) / CELL).floor().max(0.0)) as usize, (((lake.c.y + reach + hx) / CELL).ceil() as usize).min(gn - 1));
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let (x, z) = (i as f32 * CELL - hx, j as f32 * CELL - hx);
                        let d = (Vec2::new(x, z) - lake.c).length();
                        if d >= reach { continue; }
                        // an irregular shore: stretched one way, with bays and points, deepest in the middle
                        let (ca, sa) = (lake.stretch.cos(), lake.stretch.sin());
                        let (rx, rz) = ((x - lake.c.x) * ca + (z - lake.c.y) * sa, -(x - lake.c.x) * sa + (z - lake.c.y) * ca);
                        let wob = 1.0 + 0.55 * (fbm(x * 0.02, z * 0.02, seed ^ 0x1A51, 3) - 0.5);
                        let q = (rx * rx / (lake.aspect * lake.aspect) + rz * rz).sqrt() / (lake.r * wob);
                        let idx = j * gn + i;
                        let tgt = if q < 1.0 { lake.level - depth * (1.0 - q).powf(1.25) - 0.05 } else { lake.level };
                        let wgt = if q < 1.0 { 1.0 } else { 1.0 - smoothstep(1.0, 1.9, q) };
                        let mut h = heights[idx] - wgt * (heights[idx] - tgt);
                        // a low bank all round, so the water never has a bare edge
                        if q >= 1.0 { h = h.max(lake.level + 0.3 * (1.0 - smoothstep(1.0, 1.7, q))); }
                        heights[idx] = h;
                        if h < lake.level - 0.3 {
                            surf[idx] = SURF_GRASS;
                            grip[idx] = 0.30;
                        }
                    }
                }
            }
        }

        // soften grip transitions so the tyre force does not jump (1 box-blur pass)
        let g0 = grip.clone();
        for j in 1..gn - 1 {
            for i in 1..gn - 1 {
                let idx = j * gn + i;
                grip[idx] = (g0[idx] * 4.0 + g0[idx - 1] + g0[idx + 1] + g0[idx - gn] + g0[idx + gn]) / 8.0;
            }
        }

        // ---- 4. trees -----------------------------------------------------------------------------
        let mut w = World { plain: false, heights, surf, asphalt, mud, snow: layout.snow, grip, road_dist: dist.clone(), road_phase, centerline, closed, trees: Vec::new(), rocks: Vec::new(), solid: Default::default(), stones: Default::default(), deform: crate::deform::Deform::new(), rivers: rivers.clone(), bridges: Vec::new(), tunnels: Vec::new(), guardrails: Vec::new(), rail_solid: Default::default(), water: Vec::new(), lakes: lakes.clone(), jumps, wet: 0.0, length, coast: coast.clone(), n: gn, half: hx, cell: CELL, roads: Vec::new(), towns: Vec::new(), buildings: Vec::new() };
        w.roads = spurs.into_iter().map(|s| Road { pts: s.pts, half: coastal::SPUR_HALF, kind: RoadKind::Dirt, closed: false }).collect();
        // bridge decks follow the road over the gorge, a little past each bank
        for &(st, len) in &spans {
            let deck: Vec<Vec3> = (0..len + 6).map(|o| w.centerline[(st + n_pts + o - 3) % n_pts]).collect();
            let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
            for p in &deck {
                lo = lo.min(Vec2::new(p.x, p.z));
                hi = hi.max(Vec2::new(p.x, p.z));
            }
            let k = w.bridges.len();
            let kind = layout.bridge_kinds.get(k).copied().unwrap_or(BridgeKind::ALL[k % BridgeKind::ALL.len()]);
            w.bridges.push(Bridge { deck, lo: lo - DECK_HALF, hi: hi + DECK_HALF, kind });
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
                let inside = |q: Vec2| q.x.abs() < hx - 3.0 && q.y.abs() < hx - 3.0;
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
        // (on the bigger map of a point-to-point stage, a little thinner where nobody drives)
        let target = if !closed { (19_000.0 * 0.75 * (hx / HALF_EXTENT).powi(2)) as usize } else if layout.land.sea > 0.0 { 19_000 } else { 14_000 };
        let mut attempts = 0;
        while trees.len() < target && attempts < 400_000 {
            attempts += 1;
            let x = (rnd() * 2.0 - 1.0) * (hx - 8.0);
            let z = (rnd() * 2.0 - 1.0) * (hx - 8.0);
            let ii = ((x + hx) / CELL) as usize;
            let jj = ((z + hx) / CELL) as usize;
            let d = dist[jj * gn + ii];
            let clear = ROAD_HALF_WIDTH + 5.5 + 6.0 * fbm(x * 0.05, z * 0.05, seed ^ 0x77, 2);
            if d < clear || w.river_dist(x, z) < 26.0 { continue; }
            // forest patches
            let mut density = smoothstep(0.38, 0.62, fbm(x * 0.006, z * 0.006, seed ^ 0x31, 3));
            // the sea air keeps the coast green: woods everywhere, thickest in the hollows
            if layout.land.sea > 0.0 {
                density = (density * 0.7 + 0.35).min(1.0);
            }
            if rnd() > density * 0.9 + 0.04 { continue; }
            let key = ((x / 3.2) as i32, (z / 3.2) as i32);
            if !occ.insert(key) { continue; }
            let h = w.height(x, z);
            if h > 95.0 { continue; }
            if w.lakes.iter().any(|l| (Vec2::new(x, z) - l.c).length() < l.r * l.aspect.max(1.0) * 1.8 && h < l.level + 1.2) { continue; }
            // nothing grows on the beach or in the sea, and the trees thin out right by the shore
            if let Some(c) = &w.coast {
                let d = c.place(x, z).0;
                if h < SEA_LEVEL + 2.4 || c.sand(h, x, z) > 0.1 || rnd() < 0.6 * smoothstep(-45.0, -15.0, d) { continue; }
                // along a point-to-point coast road the woods open out between the road and the
                // sea, so the water is in view
                if !closed && rnd() < 0.8 * smoothstep(-190.0, -100.0, d) { continue; }
            }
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
            let (a, b) = (w.centerline[i], w.centerline[next(i, w.centerline.len())]);
            let d = (b - a).normalize_or_zero();
            let off = (ROAD_HALF_WIDTH + 1.6 + rnd() * 13.0) * if rnd() < 0.5 { -1.0 } else { 1.0 };
            let (x, z) = (a.x - d.z * off, a.z + d.x * off);
            let k = (((z + hx) / CELL) as usize).min(gn - 1) * gn + (((x + hx) / CELL) as usize).min(gn - 1);
            if w.road_dist[k] < ROAD_HALF_WIDTH + 1.4 || w.river_dist(x, z) < 26.0 || near_tunnel(i, TUNNEL_APPROACH) || w.height(x, z) < w.sea_level() + 0.3 || w.still_water(x, z).is_some() { continue; }
            let scale = 0.35 + 0.65 * rnd() + rnd().powi(6) * 1.8;
            w.rocks.push((Vec3::new(x, w.height(x, z), z), scale, rnd() * 6.28));
        }
        // the rough stage: loose stones strewn over the road itself (never at the start, on a
        // bridge or in a tunnel), from a separate random stream so nothing else moves
        if land.rough > 0.0 {
            let mut rng = hash2(11, 5, seed ^ 0x5701).to_bits() | 1;
            let mut rnd = move || {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                (rng & 0x00FF_FFFF) as f32 / 16_777_216.0
            };
            for i in 0..n_pts {
                if rnd() > 0.55 * land.rough || calm_start(i, n_pts) < 1.0 || near_bridge(i, 6) || near_tunnel(i, 4) { continue; }
                let (a, b) = (w.centerline[i], w.centerline[(i + 1) % n_pts]);
                let d = (b - a).normalize();
                let off = (rnd() * 2.0 - 1.0) * (ROAD_HALF_WIDTH + 0.5);
                let along_ = rnd() * 2.0;
                let (x, z) = (a.x + d.x * along_ - d.z * off, a.z + d.z * along_ + d.x * off);
                let scale = 0.28 + 0.5 * rnd() * rnd();
                w.rocks.push((Vec3::new(x, w.height(x, z), z), scale, rnd() * 6.28));
            }
        }
        // stones a tyre can climb are part of the ground; bigger boulders are crashed into
        w.stones = Stones::new(&w.rocks);

        // what the car can crash into
        // (x, z, radius, top): trees and posts are taller than any car; a boulder is low enough to
        // catch the car under its sill and throw it over
        let mut solids: Vec<(f32, f32, f32, f32)> = w.trees.iter().map(|t| (t.pos.x, t.pos.z, 0.20 * t.scale + 0.04, f32::INFINITY)).collect();
        solids.extend(w.rocks.iter().filter(|r| r.1 > CLIMBABLE_ROCK).map(|r| (r.0.x, r.0.z, 0.45 * r.1, r.0.y + 0.58 * r.1)));
        // the start gate's towers (and the finish gate's, on a point-to-point stage)
        for g in std::iter::once(GATE_INDEX).chain((!closed).then(|| w.finish_index())) {
            let (p, q) = (w.centerline[g], w.centerline[g + 1]);
            let d = (q - p).normalize();
            for s in [-1.0, 1.0] {
                let o = s * (ROAD_HALF_WIDTH + 1.3);
                solids.push((p.x - d.z * o, p.z + d.x * o, 0.3, f32::INFINITY));
            }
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

        // guardrails, along drops and over the outside of bends on slopes. Placed after everything
        // else and from no random numbers, so the rest of the stage is just as it was
        // (and not round the ends of a point-to-point road, where a run would join them up)
        w.guardrails = place_guardrails(&w, &|i| near_tunnel(i, 14) || near_bridge(i, 8) || (!closed && i + 4 >= n_pts));
        // suspension bridge towers and cable anchors stand on the banks beside the road (kept with
        // the guardrails, apart from the trees, so the forest sounds just as before)
        for b in &w.bridges {
            if b.kind == BridgeKind::Suspension {
                for (p, r) in suspension_footings(&b.deck) {
                    w.rail_solid.entry(((p.x / 10.0).floor() as i32, (p.z / 10.0).floor() as i32)).or_default().push((p.x, p.z, r, f32::INFINITY));
                }
            }
        }
        for g in &w.guardrails {
            for pair in g.pts.windows(2) {
                for f in [0.0, 0.5] {
                    let p = pair[0].lerp(pair[1], f);
                    w.rail_solid.entry(((p.x / 10.0).floor() as i32, (p.z / 10.0).floor() as i32)).or_default().push((p.x, p.z, 0.2, p.y + RAIL_TOP));
                }
            }
            let p = *g.pts.last().unwrap();
            w.rail_solid.entry(((p.x / 10.0).floor() as i32, (p.z / 10.0).floor() as i32)).or_default().push((p.x, p.z, 0.2, p.y + RAIL_TOP));
        }
        w
    }

    /// Solid obstacles (x, z, radius, height of the top) near a point.
    pub fn solids_near(&self, x: f32, z: f32) -> impl Iterator<Item = &(f32, f32, f32, f32)> {
        let (cx, cz) = ((x / 10.0).floor() as i32, (z / 10.0).floor() as i32);
        let cells = move || (-1..=1).flat_map(move |j| (-1..=1).map(move |i| (cx + i, cz + j)));
        cells().filter_map(|k| self.solid.get(&k)).flatten().chain(cells().filter_map(|k| self.rail_solid.get(&k)).flatten())
    }

    /// Trees, rocks and posts (not guardrails) near a point.
    fn things_near(&self, x: f32, z: f32) -> impl Iterator<Item = &(f32, f32, f32, f32)> {
        let (cx, cz) = ((x / 10.0).floor() as i32, (z / 10.0).floor() as i32);
        (-1..=1).flat_map(move |j| (-1..=1).map(move |i| (cx + i, cz + j))).filter_map(|k| self.solid.get(&k)).flatten()
    }

    /// Height of the sea's surface; far below the land on stages without one.
    pub fn sea_level(&self) -> f32 {
        if self.coast.is_some() { SEA_LEVEL } else { -1000.0 }
    }

    /// How deep the sea is here (0 on land or with no sea).
    pub fn sea_depth(&self, x: f32, z: f32) -> f32 {
        (self.sea_level() - self.height(x, z)).max(0.0)
    }

    /// Height of the still water at a point if there is some (the sea, or a lake's sheet), and
    /// how deep it is there.
    pub fn still_water(&self, x: f32, z: f32) -> Option<(f32, f32)> {
        let h = self.height(x, z);
        if self.coast.is_some() && h < SEA_LEVEL {
            return Some((SEA_LEVEL, SEA_LEVEL - h));
        }
        for l in &self.lakes {
            let d = l.level - h;
            if d > 0.0 && (Vec2::new(x, z) - l.c).length() < l.r * l.aspect.max(1.0) * 1.6 {
                return Some((l.level, d));
            }
        }
        None
    }

    /// Where a boat starts, for a stage whose road start is at `p` facing `rot`: afloat on the sea
    /// off the road, or else on the nearest lake. None when the stage has no water to launch into.
    pub fn boat_pose(&self, p: Vec3, rot: Quat) -> Option<(Vec3, Quat)> {
        if self.coast.is_some() {
            let right = rot * Vec3::X;
            for k in 1..60 {
                for sgn in [1.0f32, -1.0] {
                    let q = p + right * sgn * (k as f32 * 8.0);
                    if let Some((l, d)) = self.still_water(q.x, q.z) {
                        if d > 3.5 {
                            return Some((Vec3::new(q.x, l + 0.5, q.z), rot));
                        }
                    }
                }
            }
        }
        let l = self.lakes.iter().min_by(|a, b| (a.c - Vec2::new(p.x, p.z)).length().total_cmp(&(b.c - Vec2::new(p.x, p.z)).length()))?;
        Some((Vec3::new(l.c.x, l.level + 0.5, l.c.y), rot))
    }

    /// Distance from the open sea (0 in it or at the shore; f32::MAX with no sea).
    pub fn sea_dist(&self, x: f32, z: f32) -> f32 {
        self.coast.as_ref().map_or(f32::MAX, |c| (-c.place(x, z).0).max(0.0))
    }

    /// Whether the stage has any water for the water renderer to drive.
    pub fn has_water(&self) -> bool {
        self.coast.is_some() || !self.water.is_empty() || !self.lakes.is_empty()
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
        (self.things_near(x, z).count() as f32 / 14.0).min(1.0)
    }

    /// Centreline index of the finish line on a point-to-point stage (where the road ends, less a
    /// run-out to stop in); the number of points on a loop, whose finish is its start.
    pub fn finish_index(&self) -> usize {
        let n = self.centerline.len();
        if self.closed { n } else { n - coastal::RUNOUT }
    }

    /// Pose on the road at centreline index `i`, facing along the stage.
    pub fn pose_at(&self, i: usize) -> (Vec3, Quat) {
        let n = self.centerline.len();
        let i = if self.closed { i % n } else { i.min(n - 3) };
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

    /// Vertices per side of the grids.
    pub fn grid_n(&self) -> usize {
        self.n
    }
    /// Half the width of the map (m): the grids run from -half to +half on x and z.
    pub fn half(&self) -> f32 {
        self.half
    }
    /// Grid spacing (m).
    pub fn grid_cell(&self) -> f32 {
        self.cell
    }
    /// Grid index nearest a point.
    pub fn grid_index(&self, x: f32, z: f32) -> usize {
        let lim = (self.n - 1) as f32;
        let i = ((x + self.half) / self.cell).round().clamp(0.0, lim) as usize;
        let j = ((z + self.half) / self.cell).round().clamp(0.0, lim) as usize;
        j * self.n + i
    }
    /// Is this the open world rather than a stage?
    pub fn open(&self) -> bool {
        self.plain || !self.towns.is_empty()
    }

    /// Raw grids for the renderer. Index = j * grid_n() + i (j along z, i along x).
    pub fn height_grid(&self) -> &[f32] { &self.heights }
    pub fn surface_grid(&self) -> &[u8] { &self.surf }
    pub fn asphalt_grid(&self) -> &[f32] { &self.asphalt }
    pub fn mud_grid(&self) -> &[f32] { &self.mud }
    pub fn grip_grid(&self) -> &[f32] { &self.grip }
    pub fn road_dist_grid(&self) -> &[f32] { &self.road_dist }
    pub fn road_phase_grid(&self) -> &[f32] { &self.road_phase }

    #[inline]
    fn cell(&self, x: f32, z: f32) -> (usize, f32, f32) {
        let fx = ((x + self.half) / self.cell).clamp(0.0, (self.n - 1) as f32 - 1e-3);
        let fz = ((z + self.half) / self.cell).clamp(0.0, (self.n - 1) as f32 - 1e-3);
        let (ix, iz) = (fx as usize, fz as usize);
        (iz * self.n + ix, fx - ix as f32, fz - iz as f32)
    }

    pub fn height(&self, x: f32, z: f32) -> f32 {
        let (i, u, v) = self.cell(x, z);
        let (h, n) = (&self.heights, self.n);
        let a = h[i] + (h[i + 1] - h[i]) * u;
        let b = h[i + n] + (h[i + n + 1] - h[i + n]) * u;
        a + (b - a) * v
    }
}

impl Ground for World {
    fn height(&self, x: f32, z: f32) -> f32 {
        match self.deck_height(x, z) {
            Some(y) => y,
            None => World::height(self, x, z) + self.deform.felt(x, z) + self.stones.at(x, z).0,
        }
    }

    fn body_height(&self, x: f32, z: f32) -> f32 {
        match self.deck_height(x, z) {
            Some(y) => y,
            // a loose stone mostly scrapes along under the floor and is shoved aside
            None => World::height(self, x, z) + self.deform.felt(x, z) + 0.5 * self.stones.at(x, z).0,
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
        let (h, n) = (&self.heights, self.n);
        let dx = ((h[i + 1] - h[i]) * (1.0 - v) + (h[i + n + 1] - h[i + n]) * v) / self.cell;
        let dz = ((h[i + n] - h[i]) * (1.0 - u) + (h[i + n + 1] - h[i + 1]) * u) / self.cell;
        // slope of any rut under the tyre, gentled so it tugs at the wheel rather than tripping it
        const E: f32 = 0.16;
        let d = &self.deform;
        let rx = ((d.felt(x + E, z) - d.felt(x - E, z)) / (2.0 * E)).clamp(-0.25, 0.25) * 0.5;
        let rz = ((d.felt(x, z + E) - d.felt(x, z - E)) / (2.0 * E)).clamp(-0.25, 0.25) * 0.5;
        self.stones.tilt(Vec3::new(-dx - rx, 1.0, -dz - rz).normalize(), x, z)
    }

    fn surface(&self, x: f32, z: f32) -> u8 {
        if self.deck_height(x, z).is_some() {
            return SURF_ASPHALT;
        }
        let (i, u, v) = self.cell(x, z);
        self.surf[i + (u > 0.5) as usize + if v > 0.5 { self.n } else { 0 }]
    }

    fn drag(&self, x: f32, z: f32) -> f32 {
        let s = self.surface(x, z);
        // wading into the sea: the water holds the car back harder the deeper it gets
        let sea = self.still_water(x, z).map_or(0.0, |w| w.1);
        if sea > 0.05 && self.deck_height(x, z).is_none() {
            return SURF_DRAG[2] + 0.45 * smoothstep(0.05, 1.0, sea);
        }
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
        let (g, n) = (&self.grip, self.n);
        let a = g[i] + (g[i + 1] - g[i]) * u;
        let b = g[i + n] + (g[i + n + 1] - g[i + n]) * u;
        // a swept line grips better than loose stones; rain takes grip away
        (a + (b - a) * v) * (1.0 + 0.10 * self.deform.swept(x, z)) * (1.0 - 0.17 * self.wet)
    }
}

#[cfg(test)]
mod tests {
    /// Point-to-point coast stages get lakes: still water sitting in a dug bowl, away from the road.
    #[test]
    fn lakes_hold_water_away_from_the_road() {
        let st = crate::stages::OLD.iter().find(|s| s.id == "bay").unwrap();
        let w = World::generate_with(st.seed, st.layout());
        assert!(!w.lakes.is_empty(), "no lake on the bay stage");
        for l in &w.lakes {
            let (lvl, d) = w.still_water(l.c.x, l.c.y).expect("water at the lake's middle");
            assert!((lvl - l.level).abs() < 1e-3 && d > 2.0);
            let k = (((l.c.y + w.half()) / w.grid_cell()) as usize) * w.grid_n() + ((l.c.x + w.half()) / w.grid_cell()) as usize;
            assert!(w.road_dist[k] > l.r * 2.0, "lake too near the road");
        }
    }
    use super::*;

    /// Every stage on the menu generates a drivable road.
    #[test]
    fn all_stages_are_drivable() {
        for st in crate::stages::OLD.iter() {
            let w = World::generate_with(st.seed, st.layout());
            let n = w.centerline.len();
            let (mut max_grade, mut min_radius) = (0.0f32, f32::MAX);
            for i in 0..if w.closed { n } else { n - 2 } {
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
                println!("  {:?} bridge at {:.3} of the lap, {:.0} m long, {:.1} m above the river bed", b.kind, i as f32 / n as f32, b.deck.len() as f32 * 2.0, b.deck[b.deck.len() / 2].y - w.height(b.deck[b.deck.len() / 2].x, b.deck[b.deck.len() / 2].z));
            }
            let rail: f32 = w.guardrails.iter().map(|g| g.pts.len() as f32 * 2.0).sum();
            println!("  {} guardrails, {rail:.0} m in all", w.guardrails.len());
            if std::env::var("DROPS").is_ok() {
                let mut ds: Vec<f32> = (0..n).flat_map(|i| { let p = w.centerline[i]; let d = (w.centerline[(i + 1) % n] - p).normalize(); [-1.0f32, 1.0].map(|s| { let q = p + Vec3::new(-d.z, 0.0, d.x) * s * 22.0; p.y - w.height(q.x, q.z) }) }).collect();
                ds.sort_by(|a, b| a.total_cmp(b));
                println!("  drop at 22 m: p50 {:.1} p75 {:.1} p90 {:.1} p97 {:.1}", ds[ds.len() / 2], ds[ds.len() * 3 / 4], ds[ds.len() * 9 / 10], ds[ds.len() * 97 / 100]);
            }
            for g in &w.guardrails {
                // on the verge, never across the road or into a tunnel
                for p in &g.pts {
                    let d = w.centerline.iter().map(|c| Vec2::new(c.x - p.x, c.z - p.z).length()).fold(f32::MAX, f32::min);
                    assert!(d > ROAD_HALF_WIDTH + 0.5, "{}: guardrail on the road", st.name);
                }
            }
            assert!(w.length > 2000.0 && w.length < 5000.0, "{}", st.name);
            assert!(max_grade < 0.22, "{} too steep", st.name);
            // hairpins are tight on purpose, but still drivable (a coast road has a few tight corners)
            assert!(min_radius > if st.shape.switchbacks > 0.0 { 9.0 } else if st.point { 20.0 } else { 25.0 }, "{} too tight", st.name);
            let (p, _) = w.spawn();
            assert!(Ground::grip(&w, p.x, p.z) > if st.snow { 0.4 } else { 0.6 }, "{}", st.name);
            let muddy = w.surface_grid().iter().filter(|s| **s == SURF_MUD).count();
            assert_eq!(muddy > 0, !st.mud.is_empty(), "{}: {muddy} mud cells", st.name);
            println!("  {muddy} mud cells");
            let (outline, len) = st.outline(64);
            assert_eq!(outline.len(), 64);
            assert!((len - w.length).abs() / w.length < 0.05, "{}: outline length {len} vs {}", st.name, w.length);
        }
    }

    /// Point-to-point stages run from a start to a finish along the coast, the sea close by on one
    /// side the whole way, with gravel side roads down to the beaches.
    #[test]
    fn coast_stages_run_start_to_finish() {
        for st in crate::stages::OLD.iter().filter(|s| s.point) {
            let t = std::time::Instant::now();
            let w = World::generate_with(st.seed, st.layout());
            let n = w.centerline.len();
            assert!(!w.closed && w.grid_n() == coastal::GRID_N);
            let (a, b) = (w.centerline[0], w.centerline[n - 1]);
            let apart = Vec2::new(a.x - b.x, a.z - b.z).length();
            // the sea within 200 m, and always on the same side
            let mut sides = [0usize; 2];
            for i in (0..n).step_by(5) {
                let (p, q) = (w.centerline[i], w.centerline[(i + 1).min(n - 1)]);
                let d = (q - p).normalize_or_zero();
                for (k, s) in [-1.0f32, 1.0].iter().enumerate() {
                    if (1..=20).any(|o| { let r = p + Vec3::new(-d.z, 0.0, d.x) * (*s * o as f32 * 10.0); w.sea_depth(r.x, r.z) > 0.3 }) {
                        sides[k] += 1;
                    }
                }
            }
            let by_sea = sides[0].max(sides[1]) as f32 / (n / 5) as f32;
            let tarmac = (0..n).filter(|&i| { let p = w.centerline[i]; w.surface_grid()[w.grid_index(p.x, p.z)] == SURF_ASPHALT }).count() as f32 / n as f32;
            println!("{}: {:.0} m, start and finish {apart:.0} m apart, {:.0}% by the sea ({sides:?}), {:.0}% tarmac, {} side roads, {} trees, {} rails, generated in {:?}", st.name, w.length, by_sea * 100.0, tarmac * 100.0, w.roads.len(), w.trees.len(), w.guardrails.len(), t.elapsed());
            assert!(w.length > 2400.0, "{}: only {:.0} m", st.name, w.length);
            assert!(apart > 1500.0, "{}: start and finish only {apart:.0} m apart", st.name);
            assert!(by_sea > 0.85 && sides[0].min(sides[1]) < (n / 5) / 10, "{}: sea {sides:?}", st.name);
            assert!(tarmac > 0.5, "{}: {:.0}% tarmac", st.name, tarmac * 100.0);
            assert!(w.roads.len() >= 2, "{}: {} side roads", st.name, w.roads.len());
            let lowest = w.centerline.iter().map(|p| w.ground_y(p.x, p.z)).fold(f32::MAX, f32::min);
            assert!(lowest > SEA_LEVEL + 0.5, "{}: road dips to {lowest}", st.name);
            // nothing joins the finish back to the start: the ground between them is not road
            let mid = (Vec2::new(a.x, a.z) + Vec2::new(b.x, b.z)) * 0.5;
            assert!(w.road_dist_grid()[w.grid_index(mid.x, mid.y)] > ROAD_HALF_WIDTH * 2.0 || w.centerline.iter().any(|c| Vec2::new(c.x, c.z).distance(mid) < 10.0));
            for r in &w.roads {
                // each side road is gravel, runs down to the sand, and is not too steep
                let end = *r.pts.last().unwrap();
                let top = r.pts[0];
                let steep = r.pts.windows(2).map(|p| (p[1].y - p[0].y).abs() / Vec2::new(p[1].x - p[0].x, p[1].z - p[0].z).length()).fold(0.0f32, f32::max);
                let mid = r.pts[r.pts.len() / 2];
                println!("  side road {:.0} m long, from {:.1} m down to {:.1} m, steepest {:.0}%", r.pts.len() as f32 * 2.0, top.y, end.y, steep * 100.0);
                assert!(end.y < SEA_LEVEL + 3.0 && w.height(end.x, end.z) > SEA_LEVEL - 0.5, "{}: side road ends at {:.1} m", st.name, w.height(end.x, end.z));
                assert!(steep < 0.2, "{}: side road {:.0}% steep", st.name, steep * 100.0);
                assert_ne!(w.surface_grid()[w.grid_index(mid.x, mid.z)], SURF_ASPHALT);
                assert!((w.height(mid.x, mid.z) - mid.y).abs() < 0.6, "{}: side road off the ground", st.name);
            }
        }
    }

    /// Stages by the sea keep the road dry, with water close beside it, and the sea holds back a
    /// car that drives in.
    #[test]
    fn coastal_roads_run_by_the_sea() {
        for st in crate::stages::OLD.iter().filter(|s| s.land.sea > 0.0 && !s.point) {
            let w = World::generate_with(st.seed, st.layout());
            assert!(w.coast.is_some());
            let n = w.centerline.len();
            let lowest = w.centerline.iter().map(|p| w.ground_y(p.x, p.z)).fold(f32::MAX, f32::min);
            assert!(lowest > SEA_LEVEL + 0.5, "{}: road dips to {lowest}", st.name);
            // share of the road with the sea within 60 m on one side
            let by_sea = (0..n)
                .filter(|&i| {
                    let (a, b) = (w.centerline[i], w.centerline[(i + 1) % n]);
                    let d = (b - a).normalize();
                    [-60.0f32, 60.0].iter().any(|o| w.sea_depth(a.x - d.z * o, a.z + d.x * o) > 0.5)
                })
                .count() as f32
                / n as f32;
            println!("{}: lowest road {lowest:.1} m, {:.0}% of the lap beside the sea", st.name, by_sea * 100.0);
            assert!(by_sea > if st.land.sea >= 1.0 { 0.6 } else { 0.25 }, "{}: only {:.0}% by the sea", st.name, by_sea * 100.0);
            // somewhere a few metres deep, the water drags far harder than gravel
            let deep = (0..N * N).step_by(97).map(|k| (-HALF_EXTENT + (k % N) as f32 * CELL, -HALF_EXTENT + (k / N) as f32 * CELL)).find(|&(x, z)| w.sea_depth(x, z) > 2.0).expect("no sea");
            assert!(Ground::drag(&w, deep.0, deep.1) > 0.3);
        }
        // inland stages have no sea at all
        let w = World::generate(7);
        assert!(w.coast.is_none() && w.sea_depth(0.0, 0.0) == 0.0);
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

