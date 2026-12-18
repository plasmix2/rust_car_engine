//! The demo valley: a mountain lake that spills into a river, the river running down the valley
//! over rapids and a shallow ford, then widening into an estuary and out into the sea.
//!
//! Everything comes from one "watercourse": a curve from the middle of the lake to past the river
//! mouth, with a water level, a half width and a depth along it. The land is built around it
//! (valley floor = water level + banks, mountains further out), so the water always sits in its
//! bed, and the lake, the river and the sea are one continuous surface: the river level falls
//! smoothly to sea level at the mouth, which is what makes the river-to-ocean transition seamless.
use glam::{Vec2, Vec3};

/// Half the width of the detailed map (metres); one height sample per metre.
pub const HALF: f32 = 512.0;
pub const N: usize = 1025;
pub const SEA: f32 = 0.0;
/// Below this a water texel has no water (the land is dry).
pub const DRY: f32 = -1000.0;

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(i: i32, j: i32, seed: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x8da6_b343) ^ (j as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffffff) as f32 / 16_777_216.0
}

fn vnoise(p: Vec2, seed: u32) -> f32 {
    let (i, j) = (p.x.floor() as i32, p.y.floor() as i32);
    let (fx, fy) = (p.x - p.x.floor(), p.y - p.y.floor());
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash(i, j, seed);
    let b = hash(i + 1, j, seed);
    let c = hash(i, j + 1, seed);
    let d = hash(i + 1, j + 1, seed);
    a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy
}

fn fbm(p: Vec2, oct: u32, seed: u32) -> f32 {
    let (mut s, mut a, mut q) = (0.0, 0.5, p);
    for k in 0..oct {
        s += a * vnoise(q, seed + k);
        q = Vec2::new(q.x * 1.93 + q.y * 0.31, q.y * 1.93 - q.x * 0.31);
        a *= 0.5;
    }
    s
}

/// Sharp mountain ridges, 0..~1.
fn ridged(p: Vec2) -> f32 {
    let (mut s, mut a, mut q, mut w) = (0.0, 0.5, p, 1.0);
    for k in 0..6 {
        let n = 1.0 - (vnoise(q, 40 + k) * 2.0 - 1.0).abs();
        let n = n * n * w;
        w = (n * 1.6).clamp(0.0, 1.0);
        s += a * n;
        q = Vec2::new(q.x * 2.03 + q.y * 0.27, q.y * 2.03 - q.x * 0.27);
        a *= 0.5;
    }
    s
}

/// Where the sea begins: z of the shoreline at this x (the sea is towards +z).
pub fn coast_z(x: f32) -> f32 {
    140.0 + 40.0 * (x * 0.007 + 1.0).sin() + 15.0 * (x * 0.021).sin()
}

/// One sample along the watercourse.
#[derive(Clone, Copy)]
struct Course {
    p: Vec2,
    dir: Vec2,
    level: f32,
    half: f32,
    depth: f32,
    /// how fast the water runs here, m/s
    speed: f32,
}

fn catmull(p: &[Vec2], closed: bool, per: usize) -> Vec<Vec2> {
    let n = p.len();
    let mut out = Vec::new();
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        let g = |k: i32| -> Vec2 {
            if closed { p[k.rem_euclid(n as i32) as usize] } else { p[k.clamp(0, n as i32 - 1) as usize] }
        };
        let (p0, p1, p2, p3) = (g(i as i32 - 1), g(i as i32), g(i as i32 + 1), g(i as i32 + 2));
        for k in 0..per {
            let t = k as f32 / per as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            out.push(0.5 * ((2.0 * p1) + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3));
        }
    }
    if !closed {
        out.push(p[n - 1]);
    }
    out
}

/// Resample a polyline to an even spacing.
fn even(p: &[Vec2], step: f32) -> Vec<(Vec2, f32)> {
    let mut out = vec![(p[0], 0.0)];
    let mut along = 0.0;
    let mut carry = 0.0;
    for w in p.windows(2) {
        let l = w[0].distance(w[1]);
        let mut t = step - carry;
        while t <= l {
            along += step;
            out.push((w[0].lerp(w[1], t / l), along));
            t += step;
        }
        carry = l - (t - step);
    }
    out
}

pub struct Terrain {
    /// final ground height, N x N, row-major in z
    pub h: Vec<f32>,
    /// water: level, flow x, flow z, how open to the ocean swell (0 river/lake .. 1 open sea)
    pub water: Vec<[f32; 4]>,
    /// ground kind: road 0..1, tarmac 0..1, sand 0..1, unused
    pub mat: Vec<[u8; 4]>,
    /// the road loop, 1 m apart: position (with its graded height) and direction
    pub road: Vec<(Vec3, Vec2)>,
    course: Vec<Course>,
}

impl Terrain {
    pub fn generate() -> Terrain {
        let t0 = crate::Instant::now();
        // ---- the watercourse: lake middle, outlet, rapids, ford, estuary, out to sea
        // (point, level, half width, depth)
        let key: [(Vec2, f32, f32, f32); 12] = [
            (Vec2::new(-170.0, -350.0), 34.0, 95.0, 11.0),
            (Vec2::new(-160.0, -290.0), 34.0, 85.0, 9.0),
            (Vec2::new(-140.0, -225.0), 33.9, 26.0, 2.5),
            (Vec2::new(-95.0, -165.0), 29.0, 11.0, 1.4),
            (Vec2::new(-70.0, -105.0), 22.0, 10.0, 1.3),
            (Vec2::new(-78.0, -40.0), 14.0, 12.0, 1.5),
            (Vec2::new(-30.0, 15.0), 7.5, 14.0, 1.6),
            (Vec2::new(30.0, 70.0), 3.2, 19.0, 0.75),
            (Vec2::new(68.0, 108.0), 1.0, 22.0, 1.7),
            (Vec2::new(88.0, 150.0), 0.0, 40.0, 2.5),
            (Vec2::new(96.0, 215.0), 0.0, 75.0, 5.0),
            (Vec2::new(100.0, 330.0), 0.0, 110.0, 12.0),
        ];
        let pts: Vec<Vec2> = key.iter().map(|k| k.0).collect();
        let curve = catmull(&pts, false, 24);
        let ev = even(&curve, 2.0);
        // the key values, spread along the curve by how far along each key point is
        let key_at: Vec<f32> = key
            .iter()
            .map(|k| ev.iter().min_by(|a, b| a.0.distance(k.0).total_cmp(&b.0.distance(k.0))).unwrap().1)
            .collect();
        let interp = |s: f32, f: &dyn Fn(usize) -> f32| -> f32 {
            for i in 0..key.len() - 1 {
                if s <= key_at[i + 1] {
                    let t = ((s - key_at[i]) / (key_at[i + 1] - key_at[i]).max(1e-3)).clamp(0.0, 1.0);
                    let t = t * t * (3.0 - 2.0 * t);
                    return f(i) + (f(i + 1) - f(i)) * t;
                }
            }
            f(key.len() - 1)
        };
        let mut course: Vec<Course> = Vec::with_capacity(ev.len());
        for (i, (p, s)) in ev.iter().enumerate() {
            let a = ev[i.saturating_sub(1)].0;
            let b = ev[(i + 1).min(ev.len() - 1)].0;
            let dir = (b - a).normalize_or(Vec2::Y);
            let level = interp(*s, &|k| key[k].1);
            let half = interp(*s, &|k| key[k].2);
            let depth = interp(*s, &|k| key[k].3);
            course.push(Course { p: *p, dir, level, half, depth, speed: 0.0 });
        }
        // water speed: the same flow through every section (wide, deep water is slow); steep
        // stretches run faster still
        for i in 0..course.len() {
            let c = course[i];
            let ahead = course[(i + 5).min(course.len() - 1)];
            let slope = ((c.level - ahead.level) / 10.0).max(0.0);
            let open = 1.0 - smoothstep(8.0, 2.0, c.level).min(1.0) * smoothstep(40.0, 70.0, c.half);
            course[i].speed = (7.0 / (c.half * c.depth.max(0.4)) * 1.6 + slope * 25.0).min(4.0) * open.max(0.0) * (1.0 - smoothstep(60.0, 90.0, c.half));
        }

        let mut t = Terrain { h: vec![0.0; N * N], water: vec![[DRY, 0.0, 0.0, 0.0]; N * N], mat: vec![[0, 0, 0, 0]; N * N], road: Vec::new(), course };
        // ---- natural land + water, in parallel rows
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).max(1);
        let rows_per = N.div_ceil(threads);
        {
            let course = &t.course;
            let hs: Vec<&mut [f32]> = t.h.chunks_mut(rows_per * N).collect();
            let ws: Vec<&mut [[f32; 4]]> = t.water.chunks_mut(rows_per * N).collect();
            par_map(
                hs.into_iter()
                    .zip(ws)
                    .enumerate()
                    .map(|(k, (hrow, wrow))| {
                        move || {
                        for (r, (hh, ww)) in hrow.chunks_mut(N).zip(wrow.chunks_mut(N)).enumerate() {
                            let j = k * rows_per + r;
                            let z = j as f32 - HALF;
                            for i in 0..N {
                                let x = i as f32 - HALF;
                                let (h, w) = natural(course, x, z);
                                hh[i] = h;
                                ww[i] = w;
                            }
                        }
                        }
                    })
                    .collect(),
            );
        }

        // ---- the road loop: along the coast, onto the beach and through the shallows, across the
        // river at the ford, up the valley to the lake shore and back down the west side
        let ctrl = [
            Vec2::new(-430.0, 95.0),
            Vec2::new(-330.0, 112.0),
            Vec2::new(-245.0, 128.0),
            Vec2::new(-175.0, 147.0),
            Vec2::new(-110.0, 152.0),
            Vec2::new(-45.0, 132.0),
            Vec2::new(5.0, 104.0),
            Vec2::new(37.0, 74.0),
            Vec2::new(75.0, 40.0),
            Vec2::new(95.0, -30.0),
            Vec2::new(40.0, -120.0),
            Vec2::new(-10.0, -205.0),
            Vec2::new(-52.0, -280.0),
            Vec2::new(-70.0, -345.0),
            Vec2::new(-120.0, -432.0),
            Vec2::new(-230.0, -455.0),
            Vec2::new(-330.0, -380.0),
            Vec2::new(-360.0, -250.0),
            Vec2::new(-350.0, -120.0),
            Vec2::new(-400.0, -10.0),
        ];
        let rc = catmull(&ctrl, true, 30);
        let mut rc2 = rc.clone();
        rc2.push(rc[0]);
        let ev = even(&rc2, 1.0);
        let n = ev.len();
        let raw: Vec<f32> = ev.iter().map(|(p, _)| t.height(p.x, p.y)).collect();
        // graded: a moving average along the road, never above the water, and wading through it
        // a hand's depth where it goes into the sea, the river or the lake
        let mut y = vec![0.0; n];
        for i in 0..n {
            let mut s = 0.0;
            let mut wsum = 0.0;
            for k in -18i32..=18 {
                let w = 1.0 - (k.abs() as f32 / 19.0);
                s += raw[(i as i32 + k).rem_euclid(n as i32) as usize] * w;
                wsum += w;
            }
            y[i] = s / wsum;
        }
        let wading: Vec<f32> = ev.iter().map(|(p, _)| t.water_at(p.x, p.y)[0]).collect();
        for i in 0..n {
            let lv = wading[i];
            if lv > DRY + 1.0 {
                // water here: the road runs a little under it
                y[i] = lv - 0.32;
            }
        }
        // smooth once more so the road eases into the water
        let mut y2 = y.clone();
        for i in 0..n {
            let mut s = 0.0;
            for k in -6i32..=6 {
                s += y[(i as i32 + k).rem_euclid(n as i32) as usize];
            }
            y2[i] = s / 13.0;
        }
        for i in 0..n {
            let (p, _) = ev[i];
            let d = (ev[(i + 1) % n].0 - ev[(i + n - 1) % n].0).normalize_or(Vec2::X);
            t.road.push((Vec3::new(p.x, y2[i], p.y), d));
        }
        // stamp the road into the land: flat across, blended into the slope either side
        let mut best = vec![(f32::MAX, 0usize); N * N];
        for (k, (p, _)) in t.road.iter().enumerate() {
            let (ci, cj) = ((p.x + HALF).round() as i32, (p.z + HALF).round() as i32);
            for dj in -16..=16 {
                for di in -16..=16 {
                    let (i, j) = (ci + di, cj + dj);
                    if i < 0 || j < 0 || i >= N as i32 || j >= N as i32 {
                        continue;
                    }
                    let q = Vec2::new(i as f32 - HALF, j as f32 - HALF);
                    let d = q.distance(Vec2::new(p.x, p.z));
                    let c = &mut best[j as usize * N + i as usize];
                    if d < c.0 {
                        *c = (d, k);
                    }
                }
            }
        }
        for idx in 0..N * N {
            let (d, k) = best[idx];
            if d > 16.0 {
                continue;
            }
            let ry = t.road[k].0.y;
            let b = 1.0 - smoothstep(4.6, 15.0, d);
            t.h[idx] += (ry - t.h[idx]) * b;
            let road = 1.0 - smoothstep(3.6, 5.2, d);
            // tarmac along the coast and up the valley, gravel round the lake and down the west
            let pz = t.road[k].0.z;
            let px = t.road[k].0.x;
            let tarmac = if pz > -150.0 && px > -250.0 && !(px < 30.0 && pz > 120.0) { 1.0 } else { 0.0 };
            t.mat[idx][0] = (road * 255.0) as u8;
            t.mat[idx][1] = (tarmac * 255.0) as u8;
        }
        // sand: beaches by the sea, shingle along the river and lake
        for j in 0..N {
            for i in 0..N {
                let idx = j * N + i;
                let (x, z) = (i as f32 - HALF, j as f32 - HALF);
                let h = t.h[idx];
                let w = t.water[idx];
                let sea_side = smoothstep(-70.0, -20.0, z - coast_z(x));
                let shore = if w[0] > DRY + 1.0 { 1.0 - smoothstep(0.8, 2.6, h - w[0]) } else { 0.0 };
                let beach = sea_side * (1.0 - smoothstep(2.2, 4.5, h));
                t.mat[idx][2] = ((beach.max(shore * 0.85)) * 255.0) as u8;
            }
        }
        eprintln!("terrain: {} road samples, built in {:.2}s", t.road.len(), t0.elapsed().as_secs_f32());
        t
    }

    fn cell(&self, x: f32, z: f32) -> (usize, f32, f32) {
        let fx = (x + HALF).clamp(0.0, N as f32 - 1.001);
        let fz = (z + HALF).clamp(0.0, N as f32 - 1.001);
        let (i, j) = (fx.floor() as usize, fz.floor() as usize);
        (j * N + i, fx - i as f32, fz - j as f32)
    }

    /// Ground height (bilinear; the analytic land outside the detailed map).
    pub fn height(&self, x: f32, z: f32) -> f32 {
        if x.abs() > HALF - 1.0 || z.abs() > HALF - 1.0 {
            return natural(&self.course, x, z).0;
        }
        let (k, u, v) = self.cell(x, z);
        let h = &self.h;
        let a = h[k] + (h[k + 1] - h[k]) * u;
        let b = h[k + N] + (h[k + N + 1] - h[k + N]) * u;
        a + (b - a) * v
    }

    pub fn normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.5;
        Vec3::new(self.height(x - e, z) - self.height(x + e, z), 2.0 * e, self.height(x, z - e) - self.height(x, z + e)).normalize()
    }

    /// Water texel at this point: level (DRY with none), flow, openness.
    pub fn water_at(&self, x: f32, z: f32) -> [f32; 4] {
        if x.abs() > HALF - 1.0 || z.abs() > HALF - 1.0 {
            return natural(&self.course, x, z).1;
        }
        let (k, _, _) = self.cell(x + 0.5, z + 0.5);
        self.water[k]
    }

    /// How deep the water is over the ground here (0 on dry land).
    pub fn water_depth(&self, x: f32, z: f32) -> f32 {
        let w = self.water_at(x, z);
        if w[0] <= DRY + 1.0 { 0.0 } else { (w[0] - self.height(x, z)).max(0.0) }
    }

    pub fn mat_at(&self, x: f32, z: f32) -> [u8; 4] {
        let (k, _, _) = self.cell(x + 0.5, z + 0.5);
        self.mat[k]
    }

    /// Ground for the far terrain ring outside the detailed map.
    pub fn far_height(&self, x: f32, z: f32) -> f32 {
        natural(&self.course, x, z).0
    }
}

/// The land before the road is cut in, and the water over it.
fn natural(course: &[Course], x: f32, z: f32) -> (f32, [f32; 4]) {
    let p = Vec2::new(x, z);
    // ragged shores: warp the point a little before measuring how far it is from the water
    let warp = Vec2::new(fbm(p * 0.018, 3, 7) - 0.5, fbm(p * 0.018 + Vec2::new(31.0, 17.0), 3, 9) - 0.5) * 26.0;
    let q = p + warp;
    let mut best = (f32::MAX, 0usize, 0.0f32);
    // a soft blend of the water level over the nearby course, so the valley floor has no seams
    let (mut lsum, mut wsum) = (0.0f32, 0.0f32);
    for (i, c) in course.iter().enumerate() {
        let d2 = q.distance_squared(c.p);
        let gap = d2.sqrt() - c.half;
        if gap < best.0 {
            best = (gap, i, d2.sqrt());
        }
        if i % 4 == 0 {
            let w = (-gap.max(0.0) / 60.0).exp() + 1e-6;
            lsum += c.level * w;
            wsum += w;
        }
    }
    // the closest point properly, between course samples
    let (gap, i, _) = best;
    let c = course[i];
    let level = c.level;
    let base = lsum / wsum;
    let d = gap + c.half; // distance to the centre line
    let rel = d / c.half.max(1.0);
    let lumpy = (fbm(p * 0.09, 3, 3) - 0.5) * 0.8;
    let mut h = if rel < 1.0 {
        // the bed: deepest in the middle, a gravel shelf near the edge
        level + 0.6 - (c.depth + 0.6) * (1.0 - rel * rel).max(0.0).powf(0.55) + lumpy * 0.5
    } else {
        let dd = gap;
        let floor = base.max(level) + 0.6 + 7.0 * smoothstep(0.0, 28.0, dd) + 0.10 * dd + lumpy;
        // hills and then mountains further from the water
        let m = ridged(p * 0.0042) * 170.0 + fbm(p * 0.02, 4, 11) * 20.0;
        // lower hills by the sea, mountains inland
        let inland = 0.35 + 0.65 * smoothstep(-40.0, -420.0, z - coast_z(x));
        floor + m * smoothstep(25.0, 300.0, dd) * inland
    };
    // the coast: beaches and dunes, cliffs east of the river mouth and in the far west
    let cd = z - coast_z(x);
    let cliff = smoothstep(130.0, 190.0, x) + 0.8 * smoothstep(-280.0, -360.0, x);
    let coast = if cd >= 0.0 {
        0.9 - cd * 0.075 - cd * cd * 0.00012 - cliff * 4.0 * smoothstep(0.0, 6.0, cd)
    } else {
        0.9 + (-cd) * 0.11 + cliff * 22.0 * smoothstep(-1.0, -14.0, cd) + (fbm(p * 0.05, 3, 21) - 0.5) * 1.5 * smoothstep(-5.0, -25.0, cd)
    };
    h = h.min(coast.max(-40.0));
    // water: the lake/river level over the watercourse (a few metres past its banks, so the
    // surface meets the land under the ground rather than short of it), the sea everywhere seaward
    let mut w = [DRY, 0.0, 0.0, 0.0];
    if rel < 1.25 && h < level + 3.0 {
        let open = smoothstep(1.2, 0.0, level) * smoothstep(30.0, 90.0, c.half);
        w = [level, c.dir.x * c.speed, c.dir.y * c.speed, open];
    }
    if cd > -45.0 && (w[0] <= DRY + 1.0 || level < 0.05) && (h < 1.5 || cd > 0.0) {
        let open = smoothstep(-30.0, 120.0, cd);
        let open = if rel < 1.25 { open.max(w[3]) } else { open.max(0.3) };
        // the river keeps running a little way out to sea, fading
        let fade = if rel < 1.25 { 1.0 - open } else { 0.0 };
        w = [SEA, c.dir.x * c.speed * fade, c.dir.y * c.speed * fade, open];
    }
    (h, w)
}

/// Run the jobs on threads (one each), or one after another in the browser, which has none.
pub fn par_map<R: Send, F: FnOnce() -> R + Send>(jobs: Vec<F>) -> Vec<R> {
    #[cfg(target_arch = "wasm32")]
    return jobs.into_iter().map(|f| f()).collect();
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::scope(|sc| {
        let hs: Vec<_> = jobs.into_iter().map(|f| sc.spawn(f)).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    })
}
