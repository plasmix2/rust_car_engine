//! The open world: one big island about three kilometres across, to roam freely. A four-lane
//! highway runs right round it near the coast; two-lane roads cross it from three sides to a town
//! in the middle; gravel tracks climb a mountain, wind through forested hills and run out to a
//! lighthouse. Towns and farms sit along the roads.
//!
//! The highway is the world's `centerline`, so laps, pace notes, the minimap and the map's
//! waypoints work on it as on any stage; the other roads are in `World::roads`.
use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};

use super::*;

/// Half the width of the map (m), and its grid spacing: 4 km square at 2 m.
pub const HALF: f32 = 2000.0;
pub const CELL_M: f32 = 2.0;
pub const GRID_N: usize = (2.0 * HALF / CELL_M) as usize + 1;

/// Half the width of each kind of road.
pub const HW_HIGHWAY: f32 = 9.0;
pub const HW_MAIN: f32 = 5.5;
pub const HW_STREET: f32 = 4.5;
pub const HW_DIRT: f32 = 3.6;

/// Steepest grade each kind of road is graded to.
fn max_grade(k: RoadKind) -> f32 {
    match k {
        RoadKind::Highway => 0.07,
        RoadKind::Main | RoadKind::Street => 0.10,
        RoadKind::Dirt => 0.15,
    }
}

fn half_width(k: RoadKind) -> f32 {
    match k {
        RoadKind::Highway => HW_HIGHWAY,
        RoadKind::Main => HW_MAIN,
        RoadKind::Street => HW_STREET,
        RoadKind::Dirt => HW_DIRT,
    }
}

/// Fractal noise round a circle, so it joins up after a full turn.
fn ring_noise(a: f32, k: f32, seed: u32, oct: u32) -> f32 {
    fbm(a.cos() * k + 40.0, a.sin() * k + 40.0, seed, oct)
}

/// The island's plan: where the shore is, where the mountain and the hills rise.
#[derive(Clone)]
pub struct Plan {
    seed: u32,
    /// shore distance from the middle per bearing (SHORE_BINS)
    shore: Vec<f32>,
    /// the shore smoothed a lot: the highway follows it
    gentle: Vec<f32>,
    /// the mountain's peak, and how far its slopes reach
    pub peak: Vec2,
    pub peak_reach: f32,
    /// bearing from the middle of the map to the peak
    peak_dir: f32,
    /// the forested hills
    pub hills: Vec2,
    hills_reach: f32,
}

fn bin_angle(k: usize) -> f32 {
    (k as f32 + 0.5) / SHORE_BINS as f32 * TAU
}

fn lerp_bins(v: &[f32], a: f32) -> f32 {
    Coast::lerp_bins(v, a)
}

impl Plan {
    pub fn new(seed: u32) -> Plan {
        let ph = |k: i32| hash2(k, 3, seed) * TAU;
        let raw = |a: f32| {
            let r = 1450.0 * (1.0 + 0.09 * (2.0 * a + ph(1)).sin() + 0.06 * (3.0 * a + ph(2)).sin() + 0.035 * (5.0 * a + ph(3)).sin() + 0.02 * (8.0 * a + ph(4)).sin());
            // coves and headlands
            r + (ring_noise(a, 4.0, seed ^ 0xC0A5, 4) - 0.5) * 170.0
        };
        let shore: Vec<f32> = (0..SHORE_BINS).map(|k| raw(bin_angle(k)).clamp(1150.0, 1800.0)).collect();
        // the highway's line: the shore averaged over a wide arc, so its bends are long and fast
        let mut gentle = shore.clone();
        let ring = |v: &[f32], k: isize| v[k.rem_euclid(SHORE_BINS as isize) as usize];
        for _ in 0..6 {
            let src = gentle.clone();
            gentle = (0..SHORE_BINS as isize).map(|k| (-20..=20).map(|o| ring(&src, k + o)).sum::<f32>() / 41.0).collect();
        }
        // highway never closer to the shore than this, even where the coast cuts in
        for k in 0..SHORE_BINS {
            let tight = (-14..=14).map(|o| ring(&shore, k as isize + o)).fold(f32::MAX, f32::min);
            gentle[k] = gentle[k].min(tight - 150.0);
        }
        for _ in 0..8 {
            let src = gentle.clone();
            gentle = (0..SHORE_BINS as isize).map(|k| (-8..=8).map(|o| ring(&src, k + o)).sum::<f32>() / 17.0).collect();
        }
        // the mountain stands in the broadest part of the island
        let kmax = (0..SHORE_BINS).max_by(|a, b| gentle[*a].total_cmp(&gentle[*b])).unwrap_or(0);
        let peak_dir = bin_angle(kmax);
        let s = gentle[kmax];
        let peak = Vec2::new(peak_dir.cos(), peak_dir.sin()) * s * 0.52;
        let peak_reach = s * 0.30;
        let hd = peak_dir + PI * 0.80;
        let hills = Vec2::new(hd.cos(), hd.sin()) * lerp_bins(&gentle, hd) * 0.55;
        Plan { seed, shore, gentle, peak, peak_reach, peak_dir, hills, hills_reach: 330.0 }
    }

    fn shore_at(&self, a: f32) -> f32 {
        lerp_bins(&self.shore, a)
    }

    /// Distance from the middle of the map to the highway at a bearing.
    fn ring_r(&self, a: f32) -> f32 {
        lerp_bins(&self.gentle, a) - 200.0 + 14.0 * (ring_noise(a, 2.5, self.seed ^ 0x41, 2) - 0.5)
    }

    fn ring_at(&self, a: f32) -> Vec2 {
        Vec2::new(a.cos(), a.sin()) * self.ring_r(a)
    }

    pub fn coast(&self) -> Coast {
        Coast { shore: self.shore.clone(), open: vec![1.0; SHORE_BINS], seed: self.seed, rimmed: false, line: None }
    }

    /// The natural land, before towns are levelled and roads cut in (the sea shapes it after).
    fn land(&self, x: f32, z: f32) -> f32 {
        let p = Vec2::new(x, z);
        let a = z.atan2(x);
        let inland = self.shore_at(a) - p.length();
        let k = smoothstep(0.0, 600.0, inland);
        let s = self.seed;
        // rolling lowland
        let mut h = 5.0 + (20.0 * fbm(x * 0.0024, z * 0.0024, s, 4) + 4.0 * fbm(x * 0.018, z * 0.018, s ^ 0x55, 3)) * (0.35 + 0.65 * k);
        // the mountain: a broad cone with ridged flanks and a flat top for the mast
        let dm = p.distance(self.peak) / self.peak_reach;
        if dm < 1.2 {
            let f = fbm(x * 0.006, z * 0.006, s ^ 0x77, 5);
            let ridge = 1.0 - (2.0 * f - 1.0).abs();
            let cone = (1.0 - dm.min(1.0)).powf(1.5);
            let top = smoothstep(0.08, 0.16, dm);
            h += 215.0 * cone * (0.82 + 0.18 * top) + 46.0 * ridge * ridge * cone.sqrt() * top;
            h += 12.0 * (1.0 - smoothstep(1.0, 1.2, dm)) * fbm(x * 0.01, z * 0.01, s ^ 0x99, 3);
        }
        // forested hills
        let dh = p.distance(self.hills) / self.hills_reach;
        if dh < 1.0 {
            let f = fbm(x * 0.008, z * 0.008, s ^ 0x31, 4);
            h += 62.0 * (1.0 - dh).powf(1.2) * (0.6 + 0.6 * f);
        }
        h
    }
}

/// A smooth curve through control points (Catmull-Rom), sampled densely.
fn spline(ctrl: &[Vec2], closed: bool) -> Vec<Vec2> {
    let n = ctrl.len();
    let at = |i: isize| -> Vec2 {
        if closed {
            ctrl[i.rem_euclid(n as isize) as usize]
        } else {
            ctrl[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let segs = if closed { n } else { n - 1 };
    let mut out = Vec::new();
    for i in 0..segs as isize {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let steps = ((p2 - p1).length() / 0.5).ceil().max(1.0) as usize;
        for k in 0..steps {
            let t = k as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            out.push(0.5 * ((2.0 * p1) + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3));
        }
    }
    if !closed {
        out.push(ctrl[n - 1]);
    }
    out
}

/// Points evenly `step` apart along a dense line.
pub(crate) fn resample(dense: &[Vec2], closed: bool, step: f32) -> Vec<Vec2> {
    let m = dense.len();
    let segs = if closed { m } else { m - 1 };
    let mut cum = vec![0.0f32; segs + 1];
    for i in 0..segs {
        cum[i + 1] = cum[i] + (dense[(i + 1) % m] - dense[i]).length();
    }
    let len = cum[segs];
    let n = (len / step).round().max(2.0) as usize;
    let count = if closed { n } else { n + 1 };
    let mut out = Vec::with_capacity(count);
    let mut k = 0;
    for i in 0..count {
        let target = len * i as f32 / n as f32;
        while k + 1 < segs && cum[k + 1] < target {
            k += 1;
        }
        let f = ((target - cum[k]) / (cum[k + 1] - cum[k]).max(1e-6)).clamp(0.0, 1.0);
        out.push(dense[k].lerp(dense[(k + 1) % m], f));
    }
    out
}

/// Smooth heights along a road until no stretch is steeper than `limit`.
pub(crate) fn grade(ys: &mut [f32], closed: bool, limit: f32, spacing: f32) {
    let n = ys.len() as i32;
    let at = |v: &[f32], i: i32| if closed { v[i.rem_euclid(n) as usize] } else { v[i.clamp(0, n - 1) as usize] };
    let steepest = |v: &[f32]| (0..n - 1).map(|i| (v[i as usize + 1] - v[i as usize]).abs() / spacing).fold(0.0f32, f32::max);
    let mut passes = 0;
    while passes < 3 || (steepest(ys) > limit && passes < 160) {
        passes += 1;
        let src = ys.to_vec();
        let w = 16;
        for i in 0..n {
            let sum: f32 = (-w..=w).map(|k| at(&src, i + k)).sum();
            ys[i as usize] = sum / (2 * w + 1) as f32;
        }
    }
}

/// xorshift: the island's own dice.
struct Dice(u32);
impl Dice {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 & 0x00FF_FFFF) as f32 / 16_777_216.0
    }
    fn r(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

/// A road being laid out: plan view first, heights later.
struct Draft {
    pts: Vec<Vec2>,
    kind: RoadKind,
    closed: bool,
    /// stretches (fractions of its length) with mud holes
    mud: Vec<(f32, f32)>,
}

/// The highway round the island, from above: `n` points and its length. Cheap, for menu pictures.
pub fn ring_outline(seed: u32, n: usize) -> (Vec<Vec2>, f32) {
    let plan = Plan::new(seed);
    let (pts, start) = ring_points(&plan);
    let m = pts.len();
    let out = (0..n).map(|i| pts[(start + i * m / n) % m]).collect();
    (out, m as f32 * 2.0)
}

/// The highway's points 2 m apart, and the index where the lap starts (just past the harbour).
fn ring_points(plan: &Plan) -> (Vec<Vec2>, usize) {
    let dense: Vec<Vec2> = (0..8000).map(|i| plan.ring_at(i as f32 / 8000.0 * TAU)).collect();
    let pts = resample(&dense, true, 2.0);
    let harbour = plan.peak_dir + PI;
    let target = Vec2::new(harbour.cos(), harbour.sin()) * plan.ring_r(harbour);
    let near = (0..pts.len()).min_by(|a, b| pts[*a].distance_squared(target).total_cmp(&pts[*b].distance_squared(target))).unwrap_or(0);
    // start a little past the junction, on the way round anticlockwise (the order the points run)
    let start = (near + 60) % pts.len().max(1);
    (pts, start)
}

/// Nearest point of a polyline to `p`: (index, distance).
fn nearest(pts: &[Vec2], p: Vec2) -> (usize, f32) {
    let mut best = (0, f32::MAX);
    for (i, q) in pts.iter().enumerate() {
        let d = q.distance_squared(p);
        if d < best.1 {
            best = (i, d);
        }
    }
    (best.0, best.1.sqrt())
}

/// Do two rectangles (centre, half sizes, yaw) overlap? Separating axis test.
fn rects_overlap(a: (Vec2, Vec2, f32), b: (Vec2, Vec2, f32)) -> bool {
    let axes = |yaw: f32| [Vec2::new(yaw.cos(), -yaw.sin()), Vec2::new(yaw.sin(), yaw.cos())];
    let corners = |(c, h, yaw): (Vec2, Vec2, f32)| {
        let [ax, az] = axes(yaw);
        [c + ax * h.x + az * h.y, c - ax * h.x + az * h.y, c - ax * h.x - az * h.y, c + ax * h.x - az * h.y]
    };
    let (ca, cb) = (corners(a), corners(b));
    for axis in axes(a.2).into_iter().chain(axes(b.2)) {
        let pa = ca.iter().map(|p| p.dot(axis));
        let pb = cb.iter().map(|p| p.dot(axis));
        let (amin, amax) = pa.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let (bmin, bmax) = pb.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        if amax < bmin || bmax < amin {
            return false;
        }
    }
    true
}

impl World {
    /// The open-world island from `seed`.
    pub fn generate_island(seed: u32) -> World {
        let plan = Plan::new(seed);
        let coast = plan.coast();
        let mut dice = Dice(hash2(9, 9, seed).to_bits() | 1);
        let dir = |a: f32| Vec2::new(a.cos(), a.sin());
        let pd = plan.peak_dir;

        // ---- towns ---------------------------------------------------------------------------------
        let harbour_a = pd + PI;
        let mut towns = vec![Town { name: "MIDTOWN", pos: Vec2::ZERO + dir(pd + PI) * 40.0, radius: 230.0 }];
        let spoke_dirs = [pd + PI * 0.5, pd + PI, pd + PI * 1.5];
        let ring_pt = |a: f32| plan.ring_at(a);
        towns.push(Town { name: "PINEWOOD", pos: ring_pt(spoke_dirs[0]) * 0.55, radius: 150.0 });
        towns.push(Town { name: "HARBOUR BAY", pos: ring_pt(harbour_a) + dir(harbour_a) * 60.0, radius: 210.0 });
        towns.push(Town { name: "MILLBROOK FARMS", pos: ring_pt(spoke_dirs[2]) * 0.58, radius: 190.0 });
        // the lighthouse on a headland a quarter of the way round from the harbour, away from the hills
        let light_a = (0..SHORE_BINS)
            .map(bin_angle)
            .filter(|a| {
                let off = ((a - (pd + PI * 1.25)) + PI).rem_euclid(TAU) - PI;
                off.abs() < 0.5
            })
            .max_by(|a, b| plan.shore_at(*a).total_cmp(&plan.shore_at(*b)))
            .unwrap_or(pd + PI * 1.25);
        let light_pos = dir(light_a) * (plan.shore_at(light_a) - 45.0);
        towns.push(Town { name: "LIGHTHOUSE POINT", pos: light_pos, radius: 60.0 });
        let summit = plan.peak;
        towns.push(Town { name: "SUMMIT STATION", pos: summit, radius: 45.0 });
        towns.push(Town { name: "PINE HILLS", pos: plan.hills, radius: 0.0 });
        // the level each town is built on
        let town_y: Vec<f32> = towns.iter().map(|t| plan.land(t.pos.x, t.pos.y)).collect();
        let flat_towns: Vec<(Vec2, f32, f32)> = towns.iter().zip(&town_y).filter(|(t, _)| t.radius > 50.0 && t.name != "SUMMIT STATION").map(|(t, y)| (t.pos, t.radius, *y)).collect();
        let ground0 = |x: f32, z: f32| -> f32 {
            let mut h = plan.land(x, z);
            let p = Vec2::new(x, z);
            for (c, r, y) in &flat_towns {
                let w = 1.0 - smoothstep(r * 0.75, r * 1.35, p.distance(*c));
                h += (y - h) * w;
            }
            // the summit is levelled for the mast
            let ws = 1.0 - smoothstep(40.0, 70.0, p.distance(summit));
            h += (plan.land(summit.x, summit.y) - 2.0 - h) * ws;
            coast.shape(h, x, z)
        };

        // ---- roads, in plan view -------------------------------------------------------------------
        let (ring2, start) = ring_points(&plan);
        let ring2: Vec<Vec2> = (0..ring2.len()).map(|i| ring2[(start + i) % ring2.len()]).collect();
        let mut drafts: Vec<Draft> = Vec::new();
        // spokes: from the middle of Midtown out to the highway, bending a little on the way
        for (k, &a) in spoke_dirs.iter().enumerate() {
            let end = nearest(&ring2, ring_pt(a)).0;
            let e = ring2[end];
            let side = dir(a + PI * 0.5);
            let mut ctrl = vec![Vec2::ZERO, dir(a) * 120.0];
            for (f, wob) in [(0.35, 1.0), (0.62, -0.8), (0.85, 0.4)] {
                let q = e * f + side * (dice.r(30.0, 75.0) * wob * if k == 1 { 0.4 } else { 1.0 });
                ctrl.push(q);
            }
            ctrl.push(e - dir(a) * 60.0);
            ctrl.push(e);
            // the harbour road carries on through the town to the quay
            if k == 1 {
                ctrl.push(e + dir(a) * 140.0);
            }
            drafts.push(Draft { pts: resample(&spline(&ctrl, false), false, 2.0), kind: RoadKind::Main, closed: false, mud: vec![] });
        }
        // Midtown's ring street, and the harbour's waterfront street
        let mid_ring: Vec<Vec2> = (0..48).map(|i| towns[0].pos + dir(i as f32 / 48.0 * TAU) * (125.0 + 8.0 * (i as f32 / 48.0 * TAU * 3.0).sin())).collect();
        drafts.push(Draft { pts: resample(&spline(&mid_ring, true), true, 2.0), kind: RoadKind::Street, closed: true, mud: vec![] });
        {
            let c = ring_pt(harbour_a) + dir(harbour_a) * 95.0;
            let t = dir(harbour_a + PI * 0.5);
            let ctrl: Vec<Vec2> = (-3..=3).map(|i| c + t * (i as f32 * 55.0) - dir(harbour_a) * (i as f32 * 0.25).powi(2) * 40.0).collect();
            drafts.push(Draft { pts: resample(&spline(&ctrl, false), false, 2.0), kind: RoadKind::Street, closed: false, mud: vec![] });
        }
        // the summit track: off the ring street towards the mountain, then spiralling up it
        {
            let to_peak = (summit - towns[0].pos).normalize_or_zero();
            let start = towns[0].pos + to_peak * 128.0;
            let mut ctrl = vec![start];
            let base = plan.peak_reach * 0.92;
            let a0 = (start - summit).y.atan2((start - summit).x);
            ctrl.push(summit + dir(a0) * (base + 70.0));
            let turns = 1.6;
            let steps = 30;
            for i in 1..=steps {
                let f = i as f32 / steps as f32;
                let r = base + (62.0 - base) * f.powf(0.85);
                let a = a0 + 0.45 + TAU * turns * f;
                ctrl.push(summit + dir(a) * r * (1.0 + 0.035 * (f * 13.0).sin()));
            }
            drafts.push(Draft { pts: resample(&spline(&ctrl, false), false, 2.0), kind: RoadKind::Dirt, closed: false, mud: vec![] });
        }
        // the forest loop through the hills, with a link from the nearest spoke
        {
            let c = plan.hills;
            let ctrl: Vec<Vec2> = (0..14).map(|i| {
                let a = i as f32 / 14.0 * TAU;
                c + dir(a) * (190.0 + 70.0 * (ring_noise(a, 1.5, seed ^ 0xF0, 2) - 0.5) * 2.0)
            }).collect();
            let lp = resample(&spline(&ctrl, true), true, 2.0);
            // link: the spoke point nearest the hills to the nearest point of the loop
            let (si, sp) = drafts[..3].iter().enumerate().map(|(k, d)| (k, nearest(&d.pts, c))).min_by(|a, b| a.1 .1.total_cmp(&b.1 .1)).unwrap();
            let from = drafts[si].pts[sp.0];
            let to = lp[nearest(&lp, from).0];
            let mid = (from + to) * 0.5 + (to - from).perp().normalize_or_zero() * 30.0;
            let link = resample(&spline(&[from, mid, to], false), false, 2.0);
            drafts.push(Draft { pts: lp, kind: RoadKind::Dirt, closed: true, mud: vec![(0.20, 0.32), (0.62, 0.70)] });
            if (to - from).length() > 20.0 {
                drafts.push(Draft { pts: link, kind: RoadKind::Dirt, closed: false, mud: vec![] });
            }
        }
        // the lighthouse track, off the highway
        {
            let ri = nearest(&ring2, light_pos).0;
            let from = ring2[ri];
            let to = light_pos - dir(light_a) * 18.0;
            let mid = (from + to) * 0.5 + (to - from).perp().normalize_or_zero() * 25.0;
            drafts.push(Draft { pts: resample(&spline(&[from, mid, to], false), false, 2.0), kind: RoadKind::Dirt, closed: false, mud: vec![] });
        }
        // farm tracks out of Millbrook into the fields
        {
            let sp = drafts[2].pts.clone();
            let (i, _) = nearest(&sp, towns[3].pos);
            for (k, s) in [(i.saturating_sub(40), 1.0f32), ((i + 50).min(sp.len() - 2), -1.0)] {
                let a = sp[k];
                let f = (sp[k + 1] - sp[k]).normalize_or_zero();
                let n = f.perp() * s;
                let ctrl = [a, a + n * 120.0 + f * 30.0, a + n * 240.0 - f * 20.0, a + n * 330.0 + f * 50.0];
                drafts.push(Draft { pts: resample(&spline(&ctrl, false), false, 2.0), kind: RoadKind::Dirt, closed: false, mud: vec![(0.55, 0.75)] });
            }
        }

        // ---- road heights: graded along each road, matched where roads meet ------------------------
        let mut ring_y: Vec<f32> = ring2.iter().map(|p| ground0(p.x, p.y)).collect();
        grade(&mut ring_y, true, max_grade(RoadKind::Highway), 2.0);
        let mut done: Vec<(Vec<Vec2>, Vec<f32>)> = vec![(ring2.clone(), ring_y.clone())];
        let mut roads: Vec<Road> = Vec::new();
        let mut road_mud: Vec<Vec<(f32, f32)>> = Vec::new();
        for d in &drafts {
            let mut ys: Vec<f32> = d.pts.iter().map(|p| ground0(p.x, p.y)).collect();
            grade(&mut ys, d.closed, max_grade(d.kind), 2.0);
            // where it meets a road already laid, it is lifted or lowered to that road's height,
            // easing back to its own over a distance along it that keeps the grade gentle
            let near: Vec<(f32, f32)> = d
                .pts
                .iter()
                .map(|p| {
                    done.iter()
                        .map(|(pts, ys)| {
                            let (i, dist) = nearest(pts, *p);
                            (dist, ys[i])
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .unwrap_or((f32::MAX, 0.0))
                })
                .collect();
            let m = d.pts.len();
            let mut joins: Vec<(usize, f32)> = Vec::new();
            let mut i = 0;
            while i < m {
                if near[i].0 < 14.0 {
                    let mut best = i;
                    while i < m && near[i].0 < 14.0 {
                        if near[i].0 < near[best].0 {
                            best = i;
                        }
                        i += 1;
                    }
                    joins.push((best, near[best].1 - ys[best]));
                } else {
                    i += 1;
                }
            }
            let lim = max_grade(d.kind) * 0.7;
            let src = ys.clone();
            for (j, y) in ys.iter_mut().enumerate() {
                let mut shift = (0.0f32, 0.0f32);
                for &(at, dy) in &joins {
                    let gap = j.abs_diff(at);
                    let along = if d.closed { gap.min(m - gap) } else { gap } as f32 * 2.0;
                    let reach = (dy.abs() / lim * 1.3).max(60.0);
                    let w = 1.0 - smoothstep(0.0, reach, along);
                    if w > shift.0 {
                        shift = (w, dy);
                    }
                }
                *y = src[j] + shift.1 * shift.0;
            }
            done.push((d.pts.clone(), ys.clone()));
            roads.push(Road { pts: d.pts.iter().zip(&ys).map(|(p, y)| Vec3::new(p.x, *y, p.y)).collect(), half: half_width(d.kind), kind: d.kind, closed: d.closed });
            road_mud.push(d.mud.clone());
        }
        let centerline: Vec<Vec3> = ring2.iter().zip(&ring_y).map(|(p, y)| Vec3::new(p.x, *y, p.y)).collect();
        let n_ring = centerline.len();
        let length = n_ring as f32 * 2.0;

        // ---- rasterise every road: distance from its edge (as if it were a stage road), its height -
        let n = GRID_N;
        let to_i = |v: f32| (v + HALF) / CELL_M;
        let mut dist = vec![f32::MAX; n * n];
        let mut ry = vec![0.0f32; n * n];
        // which road (0 = highway, k + 1 = roads[k]) and where along it (fraction)
        let mut which = vec![(0u16, 0.0f32); n * n];
        let mut lay = |pts: &[Vec3], closed: bool, hw: f32, id: u16| {
            let m = pts.len();
            let segs = if closed { m } else { m - 1 };
            let widen = hw - ROAD_HALF_WIDTH;
            let reach = 46.0 + widen;
            for si in 0..segs {
                let (a, b) = (pts[si], pts[(si + 1) % m]);
                let (a2, b2) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z));
                let ab = b2 - a2;
                let ab_len2 = ab.length_squared().max(1e-6);
                let i0 = to_i(a2.x.min(b2.x) - reach).floor().max(0.0) as usize;
                let i1 = (to_i(a2.x.max(b2.x) + reach).ceil() as usize).min(n - 1);
                let j0 = to_i(a2.y.min(b2.y) - reach).floor().max(0.0) as usize;
                let j1 = (to_i(a2.y.max(b2.y) + reach).ceil() as usize).min(n - 1);
                for j in j0..=j1 {
                    let z = -HALF + j as f32 * CELL_M;
                    for i in i0..=i1 {
                        let x = -HALF + i as f32 * CELL_M;
                        let p = Vec2::new(x, z);
                        let t = ((p - a2).dot(ab) / ab_len2).clamp(0.0, 1.0);
                        let d = (p - (a2 + ab * t)).length() - widen;
                        let k = j * n + i;
                        if d < dist[k] {
                            dist[k] = d;
                            ry[k] = a.y + (b.y - a.y) * t;
                            which[k] = (id, (si as f32 + t) / segs as f32);
                        }
                    }
                }
            }
        };
        lay(&centerline, true, HW_HIGHWAY, 0);
        for (k, r) in roads.iter().enumerate() {
            lay(&r.pts, r.closed, r.half, k as u16 + 1);
        }
        drop(lay);
        let kind_of = |id: u16| if id == 0 { RoadKind::Highway } else { roads[id as usize - 1].kind };
        let asphalt: Vec<f32> = (0..n * n).map(|k| if dist[k] < ROAD_HALF_WIDTH + 6.0 && kind_of(which[k].0) != RoadKind::Dirt { 1.0 } else { 0.0 }).collect();
        let mud: Vec<f32> = (0..n * n)
            .map(|k| {
                let (id, f) = which[k];
                if id == 0 || dist[k] > ROAD_HALF_WIDTH + 4.0 || road_mud[id as usize - 1].is_empty() {
                    return 0.0;
                }
                let (x, z) = (-HALF + (k % n) as f32 * CELL_M, -HALF + (k / n) as f32 * CELL_M);
                let blob = smoothstep(0.36, 0.50, fbm(x * 0.045, z * 0.045, seed ^ 0x6D75, 3));
                let edge = 1.0 - smoothstep(ROAD_HALF_WIDTH + 1.0, ROAD_HALF_WIDTH + 4.0, dist[k]);
                asphalt_in(&road_mud[id as usize - 1], f) * blob * edge
            })
            .collect();

        // ---- terrain height, surface and grip ------------------------------------------------------
        let mut heights = vec![0.0f32; n * n];
        let mut surf = vec![SURF_GRASS; n * n];
        let mut grip = vec![SURF_GRIP[2]; n * n];
        for j in 0..n {
            let z = -HALF + j as f32 * CELL_M;
            for i in 0..n {
                let x = -HALF + i as f32 * CELL_M;
                let k = j * n + i;
                let h_base = ground0(x, z);
                let d = dist[k];
                let w = smoothstep(ROAD_HALF_WIDTH + 2.5, ROAD_HALF_WIDTH + 34.0, d);
                let mut h = if d < f32::MAX { ry[k] + (h_base - ry[k]) * w } else { h_base };
                if d < f32::MAX {
                    h -= 0.35 * smoothstep(ROAD_HALF_WIDTH + 0.5, ROAD_HALF_WIDTH + 2.5, d) * (1.0 - smoothstep(ROAD_HALF_WIDTH + 2.5, ROAD_HALF_WIDTH + 6.0, d));
                    h += 0.06 * (1.0 - (d.max(0.0) / ROAD_HALF_WIDTH).min(1.0));
                }
                h += (fbm(x * 0.35, z * 0.35, seed ^ 0xAB, 2) - 0.5) * (0.07 * (1.0 - 0.75 * asphalt[k]) + 0.35 * w);
                heights[k] = h;

                let dn = d + (fbm(x * 0.5, z * 0.5, seed ^ 0x13, 3) - 0.5) * 1.6 * (1.0 - 0.8 * asphalt[k]);
                let (mut s, mut g) = if dn < ROAD_HALF_WIDTH - 0.5 {
                    let a = asphalt[k];
                    (if a > 0.5 { SURF_ASPHALT } else { SURF_GRAVEL }, SURF_GRIP[0] + (SURF_GRIP[3] - SURF_GRIP[0]) * a)
                } else if dn < ROAD_HALF_WIDTH + 1.8 {
                    (SURF_ROAD_EDGE, SURF_GRIP[1])
                } else {
                    (SURF_GRASS, SURF_GRIP[2])
                };
                let m = mud[k];
                if m > 0.0 {
                    g += (SURF_GRIP[4] - g) * m;
                    if m > 0.5 {
                        s = SURF_MUD;
                    }
                }
                if h < SEA_LEVEL - 0.3 {
                    (s, g) = (SURF_GRASS, 0.30);
                } else if s == SURF_GRASS && coast.sand(h, x, z) > 0.5 {
                    (s, g) = (SURF_ROAD_EDGE, 0.50);
                }
                surf[k] = s;
                grip[k] = g;
            }
        }
        let g0 = grip.clone();
        for j in 1..n - 1 {
            for i in 1..n - 1 {
                let k = j * n + i;
                grip[k] = (g0[k] * 4.0 + g0[k - 1] + g0[k + 1] + g0[k - n] + g0[k + n]) / 8.0;
            }
        }
        // wide roads: the painted centre line of a stage road would be a broad white stripe down the
        // middle, so the shader is never told it is right on the centre; lanes are painted on instead
        let road_dist: Vec<f32> = dist.iter().map(|d| if *d < 0.3 { 0.3 } else { *d }).collect();
        let mut road_lengths = Vec::with_capacity(roads.len() + 1);
        road_lengths.push(length);
        road_lengths.extend(roads.iter().map(|r| {
            let open_length: f32 = r.pts.windows(2).map(|p| p[0].distance(p[1])).sum();
            if r.closed { open_length + r.pts.last().unwrap().distance(r.pts[0]) } else { open_length }
        }));
        let road_phase: Vec<f32> = which.iter().map(|(id, f)| *f * road_lengths[*id as usize]).collect();

        let mut w = World {
            plain: false,
            heights,
            surf,
            asphalt,
            mud,
            snow: false,
            grip,
            road_dist,
            road_phase,
            centerline,
            closed: true,
            trees: Vec::new(),
            rocks: Vec::new(),
            solid: Default::default(),
            deform: crate::deform::Deform::new(),
            rivers: Vec::new(),
            bridges: Vec::new(),
            tunnels: Vec::new(),
            guardrails: Vec::new(),
            rail_solid: Default::default(),
            stones: Default::default(),
            water: Vec::new(), lakes: Vec::new(),
            jumps: Vec::new(),
            wet: 0.0,
            length,
            coast: Some(coast),
            n,
            half: HALF,
            cell: CELL_M,
            roads,
            towns,
            buildings: Vec::new(),
        };
        drop(dist);

        // ---- buildings along the roads in each town ------------------------------------------------
        let mut placed: Vec<(Vec2, Vec2, f32)> = Vec::new();
        let mut buildings: Vec<Building> = Vec::new();
        let clear = |w: &World, c: Vec2, h: Vec2, yaw: f32, margin: f32| -> Option<(f32, f32)> {
            let (ax, az) = (Vec2::new(yaw.cos(), -yaw.sin()), Vec2::new(yaw.sin(), yaw.cos()));
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for (u, v) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 0.0)] {
                let q = c + ax * h.x * u + az * h.y * v;
                if q.x.abs() > HALF - 20.0 || q.y.abs() > HALF - 20.0 {
                    return None;
                }
                if w.road_dist[w.grid_index(q.x, q.y)] < ROAD_HALF_WIDTH + margin {
                    return None;
                }
                let y = w.height(q.x, q.y);
                lo = lo.min(y);
                hi = hi.max(y);
            }
            (lo > SEA_LEVEL + 1.2 && hi - lo < 3.5).then_some((lo, hi))
        };
        let town_specs: Vec<(usize, Vec<u8>)> = vec![(0, vec![3, 3, 1, 1, 0, 3, 1]), (1, vec![0, 0, 0, 1, 4]), (2, vec![2, 2, 0, 1, 0, 2]), (3, vec![4, 0, 4, 2, 0])];
        for (ti, mix) in &town_specs {
            let t = w.towns[*ti].clone();
            let lines: Vec<(Vec<Vec3>, f32)> = std::iter::once((w.centerline.clone(), HW_HIGHWAY)).chain(w.roads.iter().filter(|r| r.kind != RoadKind::Dirt).map(|r| (r.pts.clone(), r.half))).collect();
            for (pts, hw) in &lines {
                let m = pts.len();
                let mut i = 0;
                while i + 1 < m {
                    let p = Vec2::new(pts[i].x, pts[i].z);
                    if p.distance(t.pos) > t.radius {
                        i += 3;
                        continue;
                    }
                    let f = (Vec2::new(pts[i + 1].x, pts[i + 1].z) - p).normalize_or_zero();
                    for s in [-1.0f32, 1.0] {
                        let kind = mix[(dice.f() * mix.len() as f32) as usize % mix.len()];
                        let (hx, hz, tall) = match kind {
                            0 => (dice.r(4.0, 6.0), dice.r(4.0, 6.5), dice.r(3.0, 6.2)),
                            1 => (dice.r(5.0, 8.0), dice.r(6.0, 10.0), dice.r(4.5, 8.0)),
                            2 => (dice.r(9.0, 14.0), dice.r(7.0, 11.0), dice.r(6.5, 9.0)),
                            3 => (dice.r(8.0, 11.0), dice.r(8.0, 11.0), dice.r(16.0, 42.0) * (1.0 - t.pos.distance(p) / t.radius * 0.5)),
                            _ => (dice.r(6.0, 8.0), dice.r(9.0, 12.0), dice.r(5.0, 7.0)),
                        };
                        // across the road is the building's z: its front faces the road
                        let nrm = f.perp() * s;
                        let c = p + nrm * (hw + 6.0 + hz + dice.r(0.0, 4.0));
                        let yaw = (-nrm.x).atan2(-nrm.y);
                        let size = Vec2::new(hx, hz);
                        if placed.iter().any(|o| o.0.distance(c) < o.1.length() + size.length() + 1.0 && rects_overlap(*o, (c, size + 1.5, yaw))) {
                            continue;
                        }
                        let Some((lo, hi)) = clear(&w, c, size + 2.0, yaw, 2.0) else { continue };
                        placed.push((c, size + 1.5, yaw));
                        let palette: &[[f32; 3]] = match kind {
                            0 => &[[0.38, 0.34, 0.26], [0.34, 0.37, 0.38], [0.42, 0.40, 0.35], [0.30, 0.21, 0.16], [0.37, 0.31, 0.22]],
                            1 => &[[0.34, 0.19, 0.14], [0.25, 0.29, 0.32], [0.38, 0.36, 0.30], [0.19, 0.26, 0.22]],
                            2 => &[[0.26, 0.27, 0.28], [0.22, 0.25, 0.29], [0.31, 0.27, 0.21]],
                            3 => &[[0.32, 0.33, 0.34], [0.27, 0.30, 0.32], [0.36, 0.33, 0.30], [0.22, 0.24, 0.26]],
                            _ => &[[0.31, 0.07, 0.05], [0.28, 0.09, 0.06], [0.34, 0.31, 0.25]],
                        };
                        let color = palette[(dice.f() * palette.len() as f32) as usize % palette.len()];
                        buildings.push(Building { pos: Vec3::new(c.x, (lo + hi) * 0.5, c.y), size: Vec3::new(hx, tall, hz), yaw, kind, color });
                    }
                    i += ((buildings.last().map_or(8.0, |b| b.size.x) * 2.0 + 5.0) / 2.0 / 2.0).max(3.0) as usize;
                }
            }
        }
        // the lighthouse, and the mast and hut on the summit
        {
            let lp = w.towns[4].pos;
            let y = w.height(lp.x, lp.y);
            buildings.push(Building { pos: Vec3::new(lp.x, y, lp.y), size: Vec3::new(3.2, 24.0, 3.2), yaw: 0.0, kind: 5, color: [0.85, 0.84, 0.80] });
            let hut = lp + dir(light_a + PI * 0.5) * 12.0;
            buildings.push(Building { pos: Vec3::new(hut.x, w.height(hut.x, hut.y), hut.y), size: Vec3::new(4.0, 3.2, 3.0), yaw: light_a, kind: 0, color: [0.80, 0.78, 0.72] });
            let s = summit + dir(pd) * 18.0;
            buildings.push(Building { pos: Vec3::new(s.x, w.height(s.x, s.y), s.y), size: Vec3::new(2.6, 46.0, 2.6), yaw: 0.3, kind: 6, color: [0.75, 0.10, 0.06] });
            let hut = summit + dir(pd + 2.0) * 22.0;
            buildings.push(Building { pos: Vec3::new(hut.x, w.height(hut.x, hut.y), hut.y), size: Vec3::new(4.5, 3.4, 3.5), yaw: pd, kind: 1, color: [0.55, 0.56, 0.58] });
        }
        // level a pad under each building, easing out to the land round it (but never into a road)
        for b in &buildings {
            let (yaw, pad) = (b.yaw, b.pos.y);
            let (ax, az) = (Vec2::new(yaw.cos(), -yaw.sin()), Vec2::new(yaw.sin(), yaw.cos()));
            let c = Vec2::new(b.pos.x, b.pos.z);
            let reach = b.size.x.max(b.size.z) * 1.5 + 9.0;
            let (i0, i1) = (((c.x - reach + HALF) / CELL_M).floor().max(0.0) as usize, (((c.x + reach + HALF) / CELL_M).ceil() as usize).min(n - 1));
            let (j0, j1) = (((c.y - reach + HALF) / CELL_M).floor().max(0.0) as usize, (((c.y + reach + HALF) / CELL_M).ceil() as usize).min(n - 1));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let q = Vec2::new(-HALF + i as f32 * CELL_M, -HALF + j as f32 * CELL_M) - c;
                    let (u, v) = (q.dot(ax).abs() - b.size.x, q.dot(az).abs() - b.size.z);
                    let out = u.max(v);
                    let k = j * n + i;
                    let wgt = (1.0 - smoothstep(1.5, 8.0, out)) * smoothstep(ROAD_HALF_WIDTH + 0.5, ROAD_HALF_WIDTH + 3.0, w.road_dist[k]);
                    w.heights[k] += (pad - w.heights[k]) * wgt;
                    if out < 0.5 && w.surf[k] == SURF_GRASS {
                        w.surf[k] = SURF_ROAD_EDGE;
                    }
                }
            }
        }

        // ---- trees ---------------------------------------------------------------------------------
        let mut trees = Vec::new();
        let mut occ = std::collections::HashSet::new();
        let target = 42_000;
        let mut attempts = 0;
        let farm = w.towns[3].clone();
        while trees.len() < target && attempts < 1_200_000 {
            attempts += 1;
            let x = dice.r(-1.0, 1.0) * (HALF - 30.0);
            let z = dice.r(-1.0, 1.0) * (HALF - 30.0);
            let d = w.road_dist[w.grid_index(x, z)];
            if d < ROAD_HALF_WIDTH + 5.5 + 6.0 * fbm(x * 0.05, z * 0.05, seed ^ 0x77, 2) {
                continue;
            }
            let p = Vec2::new(x, z);
            if w.towns.iter().any(|t| t.radius > 50.0 && p.distance(t.pos) < t.radius * if t.name == "MILLBROOK FARMS" { 1.9 } else { 1.05 }) {
                continue;
            }
            let mut density = smoothstep(0.36, 0.60, fbm(x * 0.005, z * 0.005, seed ^ 0x31, 3)) * 0.85 + 0.12;
            // thick forest on the hills and round Pinewood, thinning on the mountain's upper slopes
            density += 0.8 * (1.0 - smoothstep(0.5, 1.1, p.distance(plan.hills) / plan.hills_reach));
            density += 0.5 * (1.0 - smoothstep(0.6, 1.6, p.distance(w.towns[1].pos) / w.towns[1].radius / 2.0));
            density *= 1.0 - 0.7 * (1.0 - smoothstep(1.4, 2.6, p.distance(farm.pos) / farm.radius));
            if dice.f() > density.min(1.0) * 0.9 {
                continue;
            }
            if !occ.insert(((x / 3.2) as i32, (z / 3.2) as i32)) {
                continue;
            }
            let h = w.height(x, z);
            if h > 150.0 + 40.0 * fbm(x * 0.01, z * 0.01, seed ^ 0x5, 2) || w.normal_at(x, z).y < 0.78 {
                continue;
            }
            let (dc, _) = w.coast.as_ref().unwrap().place(x, z);
            if h < SEA_LEVEL + 2.4 || w.coast.as_ref().unwrap().sand(h, x, z) > 0.1 || dice.f() < 0.6 * smoothstep(-45.0, -15.0, dc) {
                continue;
            }
            if buildings.iter().any(|b| Vec2::new(b.pos.x, b.pos.z).distance(p) < b.size.x.max(b.size.z) * 1.45 + 2.5) {
                continue;
            }
            let kind_r = dice.f();
            let alt = fbm(x * 0.01, z * 0.01, seed ^ 0x91, 2) + (h - 60.0).max(0.0) * 0.004;
            let kind = if alt > 0.55 { if kind_r < 0.35 { 2 } else if kind_r < 0.7 { 0 } else { 1 } } else if kind_r < 0.45 { 2 } else if kind_r < 0.75 { 0 } else { 1 };
            trees.push(Tree { pos: Vec3::new(x, h - 0.1, z), scale: 0.8 + dice.f() * 0.9, yaw: dice.f() * TAU, kind });
        }
        w.trees = trees;

        // boulders beside the gravel tracks and strewn over the mountain
        for r in w.roads.clone().iter().filter(|r| r.kind == RoadKind::Dirt) {
            for i in 0..r.pts.len() - 1 {
                if dice.f() > 0.22 {
                    continue;
                }
                let (a, b) = (r.pts[i], r.pts[i + 1]);
                let f = (b - a).normalize_or_zero();
                let off = (r.half + 1.8 + dice.f() * 12.0) * if dice.f() < 0.5 { -1.0 } else { 1.0 };
                let (x, z) = (a.x - f.z * off, a.z + f.x * off);
                if w.road_dist[w.grid_index(x, z)] < ROAD_HALF_WIDTH + 1.4 || w.height(x, z) < SEA_LEVEL + 0.5 {
                    continue;
                }
                let scale = 0.35 + 0.65 * dice.f() + dice.f().powi(6) * 1.8;
                w.rocks.push((Vec3::new(x, w.height(x, z), z), scale, dice.f() * 6.28));
            }
        }
        for _ in 0..900 {
            let a = dice.f() * TAU;
            let p = plan.peak + dir(a) * plan.peak_reach * dice.f().sqrt();
            if w.road_dist[w.grid_index(p.x, p.y)] < ROAD_HALF_WIDTH + 3.0 || p.distance(summit) < 75.0 {
                continue;
            }
            let scale = 0.6 + dice.f() * 1.4 + dice.f().powi(4) * 2.0;
            w.rocks.push((Vec3::new(p.x, w.height(p.x, p.y) - 0.2 * scale, p.y), scale, dice.f() * 6.28));
        }

        // ---- what the car can crash into ----------------------------------------------------------
        let mut solids: Vec<(f32, f32, f32, f32)> = w.trees.iter().map(|t| (t.pos.x, t.pos.z, 0.20 * t.scale + 0.04, f32::INFINITY)).collect();
        solids.extend(w.rocks.iter().filter(|r| r.1 > 0.55).map(|r| (r.0.x, r.0.z, 0.45 * r.1, r.0.y + 0.58 * r.1)));
        for b in &buildings {
            let c = Vec2::new(b.pos.x, b.pos.z);
            if b.kind >= 5 {
                solids.push((c.x, c.y, b.size.x, f32::INFINITY));
                continue;
            }
            // the walls: a ring of posts round the footprint, close enough that no wheel slips between
            let (ax, az) = (Vec2::new(b.yaw.cos(), -b.yaw.sin()), Vec2::new(b.yaw.sin(), b.yaw.cos()));
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(u, v)| c + ax * (b.size.x - 0.4) * u + az * (b.size.z - 0.4) * v);
            for k in 0..4 {
                let (p, q) = (corners[k], corners[(k + 1) % 4]);
                let steps = ((q - p).length() / 0.7).ceil().max(1.0) as usize;
                for s in 0..steps {
                    let o = p.lerp(q, s as f32 / steps as f32);
                    solids.push((o.x, o.y, 0.5, f32::INFINITY));
                }
            }
        }
        w.buildings = buildings;
        for s in solids {
            w.solid.entry(((s.0 / 10.0).floor() as i32, (s.1 / 10.0).floor() as i32)).or_default().push(s);
        }
        w
    }

    /// Ground normal from the height grid alone.
    fn normal_at(&self, x: f32, z: f32) -> Vec3 {
        let e = self.cell;
        Vec3::new(self.height(x - e, z) - self.height(x + e, z), 2.0 * e, self.height(x, z - e) - self.height(x, z + e)).normalize()
    }

    /// Every road as (points, closed, half width): the main loop first.
    pub fn all_roads(&self) -> impl Iterator<Item = (&[Vec3], bool, f32)> {
        let main_half = if self.open() { HW_HIGHWAY } else { ROAD_HALF_WIDTH };
        std::iter::once((self.centerline.as_slice(), self.closed, main_half)).chain(self.roads.iter().map(|r| (r.pts.as_slice(), r.closed, r.half)))
    }

    /// Where to put a car back on the nearest road to `p`: on the ground, facing along it (the
    /// way the car was facing, `fwd`), on the right-hand side of a wide road.
    pub fn nearest_road_pose(&self, p: Vec3, fwd: Vec3) -> (Vec3, glam::Quat) {
        let mut best = (f32::MAX, Vec3::ZERO, Vec3::Z, ROAD_HALF_WIDTH);
        for (pts, closed, half) in self.all_roads() {
            let m = pts.len();
            for i in 0..m {
                let d = (pts[i].x - p.x).powi(2) + (pts[i].z - p.z).powi(2);
                if d < best.0 {
                    let j = if i + 1 < m { i + 1 } else if closed { 0 } else { i - 1 };
                    let mut f = pts[j] - pts[i];
                    if j < i && !closed {
                        f = -f;
                    }
                    best = (d, pts[i], f, half);
                }
            }
        }
        let (_, at, mut f, half) = best;
        f.y = 0.0;
        let mut f = f.normalize_or_zero();
        if f.dot(fwd) < 0.0 {
            f = -f;
        }
        // keep to the right on a road wide enough for lanes
        let right = Vec3::new(-f.z, 0.0, f.x);
        let side = if half > ROAD_HALF_WIDTH + 0.4 { half * 0.45 } else { 0.0 };
        let q = at + right * side;
        (Vec3::new(q.x, self.ground_y(q.x, q.z) + 0.75, q.z), glam::Quat::from_rotation_y((-f.x).atan2(-f.z)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_is_drivable() {
        let t = std::time::Instant::now();
        let w = World::generate_island(211);
        println!("island generated in {:?}: highway {:.1} km, {} roads, {} trees, {} rocks, {} buildings", t.elapsed(), w.length / 1000.0, w.roads.len(), w.trees.len(), w.rocks.len(), w.buildings.len());
        assert!(w.open());
        assert!(w.length > 5500.0 && w.length < 10_000.0, "{}", w.length);
        assert!(w.trees.len() > 20_000);
        assert!(w.buildings.len() > 60, "{} buildings", w.buildings.len());
        for t in &w.towns {
            println!("  {} at ({:.0}, {:.0}) height {:.0} m", t.name, t.pos.x, t.pos.y, w.height(t.pos.x, t.pos.y));
        }
        let peak = w.heights.iter().fold(f32::MIN, |a, b| a.max(*b));
        println!("  highest ground {peak:.0} m");
        assert!(peak > 150.0, "no mountain");
        for (pts, closed, half) in w.all_roads() {
            let m = pts.len();
            let segs = if closed { m } else { m - 1 };
            let (mut steep, mut low, mut off, mut radius) = (0.0f32, f32::MAX, 0.0f32, f32::MAX);
            for i in 0..segs {
                let (a, b) = (pts[i], pts[(i + 1) % m]);
                steep = steep.max((b.y - a.y).abs() / Vec2::new(b.x - a.x, b.z - a.z).length());
                low = low.min(w.ground_y(a.x, a.z));
                off = off.max((w.ground_y(a.x, a.z) - a.y).abs());
                if i + 2 < m || closed {
                    let c = pts[(i + 2) % m];
                    let (p, q, r) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z), Vec2::new(c.x, c.z));
                    let area = ((q - p).perp_dot(r - p)).abs() * 0.5;
                    if area > 1e-3 {
                        radius = radius.min((q - p).length() * (r - q).length() * (r - p).length() / (4.0 * area));
                    }
                }
            }
            println!("  road {:.0} m wide, {:.1} km: steepest {:.1}%, lowest {:.1} m, off the ground by {:.2} m, tightest bend {:.0} m", half * 2.0, m as f32 * 2.0 / 1000.0, steep * 100.0, low, off, radius);
            assert!(steep < 0.20, "too steep");
            assert!(low > SEA_LEVEL + 0.5, "road under the sea");
            assert!(off < 0.8, "road and ground disagree");
            assert!(radius > if half > 6.0 { 60.0 } else { 12.0 }, "bend too tight");
        }
        // the highway is tarmac all the way round, the dirt tracks gravel
        for p in w.centerline.iter().step_by(37) {
            assert_eq!(Ground::surface(&w, p.x, p.z), SURF_ASPHALT);
            assert!(Ground::grip(&w, p.x, p.z) > 0.85);
        }
        let dirt = w.roads.iter().find(|r| r.kind == RoadKind::Dirt).unwrap();
        let mid = dirt.pts[dirt.pts.len() / 2];
        assert!(matches!(Ground::surface(&w, mid.x, mid.z), SURF_GRAVEL | SURF_MUD));
        // nothing solid on any road
        for (pts, _, half) in w.all_roads() {
            for p in pts.iter().step_by(5) {
                for s in w.solids_near(p.x, p.z) {
                    assert!(Vec2::new(s.0 - p.x, s.1 - p.z).length() - s.2 > half * 0.7, "something on the road at ({:.0}, {:.0})", p.x, p.z);
                }
            }
        }
        // the spawn is on the highway, and a car put back on the road lands on one
        let (sp, _) = w.spawn();
        assert!(Ground::grip(&w, sp.x, sp.z) > 0.85);
        let (rp, _) = w.nearest_road_pose(Vec3::new(w.towns[5].pos.x + 30.0, 0.0, w.towns[5].pos.y), Vec3::X);
        assert!(w.road_dist[w.grid_index(rp.x, rp.z)] < ROAD_HALF_WIDTH);
        // the outline for the menu matches the highway
        let (outline, len) = ring_outline(211, 64);
        assert_eq!(outline.len(), 64);
        assert!((len - w.length).abs() < 1.0);
    }
}
