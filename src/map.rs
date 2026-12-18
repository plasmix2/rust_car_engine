//! The stage map (M): a painted plan view of the whole stage built once per stage, and the
//! view state for panning, zooming, hovering and placing a waypoint.
use glam::{Vec2, Vec3};

use crate::world::{self, World, GATE_INDEX};

/// Terrain cells per side of the map picture.
pub const GRID: usize = 256;

/// Road surface as the map colours it.
pub const MS_GRAVEL: u8 = 0;
pub const MS_TARMAC: u8 = 1;
pub const MS_MUD: u8 = 2;
pub const MS_SNOW: u8 = 3;

/// Everything the map draws that does not change while driving.
pub struct MapData {
    pub name: String,
    /// half the width of the map (m): the terrain grid runs from -half to +half
    pub half: f32,
    /// metres per terrain cell
    pub cell: f32,
    /// terrain colour per grid vertex, (GRID + 1)^2, index j * (GRID + 1) + i
    pub colors: Vec<[f32; 4]>,
    /// road centreline (x, z)
    pub road: Vec<[f32; 2]>,
    /// map surface per road point (MS_*)
    pub surf: Vec<u8>,
    /// height per road point (m)
    pub elev: Vec<f32>,
    /// rivers: runs of (one bank, other bank)
    pub water: Vec<Vec<[[f32; 2]; 2]>>,
    /// bridge decks
    pub bridges: Vec<Vec<[f32; 2]>>,
    /// centreline indices of jump crests
    pub jumps: Vec<usize>,
    /// corners: (centreline index, -1 left / +1 right, severity 1..6)
    pub notes: Vec<(usize, f32, u8)>,
    /// trees: x, z, canopy radius (m)
    pub trees: Vec<[f32; 3]>,
    pub length: f32,
    pub start: usize,
    /// the road is a loop; otherwise it runs from its start to its end, with the finish at `finish`
    pub closed: bool,
    pub finish: usize,
    /// bounds of the road, for "fit"
    pub lo: [f32; 2],
    pub hi: [f32; 2],
    pub snow: bool,
    /// the stage is by the sea, which runs on past the edge of the map
    pub sea: bool,
    /// half the width of the main road (m)
    pub road_half: f32,
    /// the open world's other roads: points (x, z; a closed one ends on its first point), half
    /// width (m) and map surface
    pub extra: Vec<(Vec<[f32; 2]>, f32, u8)>,
    /// named places: name and (x, z)
    pub places: Vec<(String, [f32; 2])>,
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

impl MapData {
    /// `notes`: corners as (centreline index, -1 left / +1 right / 0 jump, severity 1..6).
    #[allow(non_snake_case)]
    pub fn build(w: &World, notes: &[(usize, f32, u8)], name: &str) -> MapData {
        let gn = GRID + 1;
        let half = w.half();
        let HALF_EXTENT = half;
        let cell = 2.0 * HALF_EXTENT / GRID as f32;
        let pos = |i: usize| -HALF_EXTENT + i as f32 * cell;

        // heights at the map vertices, and the range for tinting
        let mut hts = vec![0.0f32; gn * gn];
        for j in 0..gn {
            for i in 0..gn {
                hts[j * gn + i] = w.height(pos(i), pos(j));
            }
        }
        // greens by height count from the shore up, on a stage by the sea
        let sea = w.sea_level();
        let (hmin, hmax) = hts.iter().filter(|&&h| h >= sea).fold((f32::MAX, f32::MIN), |(a, b), &h| (a.min(h), b.max(h)));
        let hspan = (hmax - hmin).max(1.0);

        // tree cover: count per cell, then blur
        let mut dens = vec![0.0f32; gn * gn];
        for t in &w.trees {
            let i = ((t.pos.x + HALF_EXTENT) / cell).round() as isize;
            let j = ((t.pos.z + HALF_EXTENT) / cell).round() as isize;
            if i >= 0 && j >= 0 && (i as usize) < gn && (j as usize) < gn {
                dens[j as usize * gn + i as usize] += t.scale;
            }
        }
        let blur = |src: &[f32]| -> Vec<f32> {
            (0..gn * gn)
                .map(|k| {
                    let (i, j) = ((k % gn) as isize, (k / gn) as isize);
                    let (mut s, mut wsum) = (0.0, 0.0);
                    for dj in -2..=2isize {
                        for di in -2..=2isize {
                            let (x, y) = (i + di, j + dj);
                            if x >= 0 && y >= 0 && (x as usize) < gn && (y as usize) < gn {
                                let wt = 1.0 / (1.0 + (di * di + dj * dj) as f32);
                                s += src[y as usize * gn + x as usize] * wt;
                                wsum += wt;
                            }
                        }
                    }
                    s / wsum
                })
                .collect()
        };
        let dens = blur(&blur(&dens));
        let blurred: Vec<f32> = (0..gn * gn)
            .map(|k| {
                let (i, j) = ((k % gn) as isize, (k / gn) as isize);
                let mut s = 0.0;
                for dj in -1..=1isize {
                    for di in -1..=1isize {
                        let (x, y) = (i + di, j + dj);
                        if x >= 0 && y >= 0 && (x as usize) < gn && (y as usize) < gn {
                            s += dens[y as usize * gn + x as usize] * if di == 0 && dj == 0 { 0.4 } else { 0.075 };
                        }
                    }
                }
                (s * 2.4).min(1.0)
            })
            .collect();

        let mud = w.mud_grid();
        let sample_mud = |x: f32, z: f32| mud.get(w.grid_index(x, z)).copied().unwrap_or(0.0);

        // painted look: soft hill shading lit from the top left, greens by height, darker forest
        let light = Vec3::new(-0.55, 0.75, -0.40).normalize();
        let (low, high, forest, bog) = if w.snow {
            ([0.80, 0.84, 0.90], [0.95, 0.97, 1.0], [0.26, 0.36, 0.36], [0.62, 0.58, 0.55])
        } else {
            ([0.30, 0.47, 0.20], [0.62, 0.62, 0.40], [0.11, 0.27, 0.15], [0.40, 0.30, 0.17])
        };
        let mut colors = vec![[0.0f32; 4]; gn * gn];
        for j in 0..gn {
            for i in 0..gn {
                let h = |a: usize, b: usize| hts[b.min(gn - 1) * gn + a.min(gn - 1)];
                let dx = (h(i + 1, j) - h(i.saturating_sub(1), j)) / (2.0 * cell);
                let dz = (h(i, j + 1) - h(i, j.saturating_sub(1))) / (2.0 * cell);
                let n = Vec3::new(-dx, 1.0, -dz).normalize();
                let shade = 0.62 + 0.55 * (n.dot(light) - light.y * 0.9);
                let k = j * gn + i;
                let ht = ((hts[k] - hmin) / hspan).powf(0.8);
                let steep = (1.0 - n.y).clamp(0.0, 0.25) * 3.2;
                let mut c = mix3(low, high, ht);
                c = mix3(c, if w.snow { [0.70, 0.72, 0.76] } else { [0.52, 0.48, 0.40] }, steep);
                c = mix3(c, bog, sample_mud(pos(i), pos(j)) * 0.9);
                c = mix3(c, forest, blurred[k] * 0.85);
                let mut s = shade.clamp(0.45, 1.35);
                if w.coast.is_some() {
                    // sandy beaches, then the sea: pale in the shallows, deep blue offshore
                    let ht = hts[k] - sea;
                    c = mix3(c, [0.86, 0.78, 0.58], (1.0 - (ht - 1.8) / 1.2).clamp(0.0, 1.0) * (1.0 - steep));
                    if ht < 0.0 {
                        c = mix3([0.30, 0.62, 0.70], [0.10, 0.27, 0.48], -ht / 8.0);
                        s = 1.0;
                    }
                }
                colors[k] = [c[0] * s, c[1] * s, c[2] * s, 1.0];
            }
        }

        // soften the colours once: the grid is coarse next to the forest edges and snow lines,
        // and unsmoothed they show as stair steps when zoomed in
        let smooth = |colors: &[[f32; 4]]| -> Vec<[f32; 4]> {
            (0..gn * gn)
            .map(|k| {
                let (i, j) = ((k % gn) as isize, (k / gn) as isize);
                let (mut s, mut wsum) = ([0.0f32; 3], 0.0);
                for dj in -1..=1isize {
                    for di in -1..=1isize {
                        let (x, y) = (i + di, j + dj);
                        if x >= 0 && y >= 0 && (x as usize) < gn && (y as usize) < gn {
                            let wt = if di == 0 && dj == 0 { 4.0 } else if di == 0 || dj == 0 { 2.0 } else { 1.0 };
                            let c = colors[y as usize * gn + x as usize];
                            for n in 0..3 {
                                s[n] += c[n] * wt;
                            }
                            wsum += wt;
                        }
                    }
                }
                [s[0] / wsum, s[1] / wsum, s[2] / wsum, 1.0]
            })
            .collect()
        };
        let colors = smooth(&smooth(&colors));

        // the road, with its surface along it
        let surf_grid = w.surface_grid();
        let asphalt = w.asphalt_grid();
        let road: Vec<[f32; 2]> = w.centerline.iter().map(|p| [p.x, p.z]).collect();
        let surf = w
            .centerline
            .iter()
            .map(|p| {
                let k = w.grid_index(p.x, p.z);
                match surf_grid.get(k).copied().unwrap_or(0) {
                    world::SURF_ASPHALT => MS_TARMAC,
                    world::SURF_MUD => MS_MUD,
                    world::SURF_SNOW => MS_SNOW,
                    _ if asphalt.get(k).copied().unwrap_or(0.0) > 0.5 => MS_TARMAC,
                    _ if mud.get(k).copied().unwrap_or(0.0) > 0.5 => MS_MUD,
                    _ if w.snow => MS_SNOW,
                    _ => MS_GRAVEL,
                }
            })
            .collect();
        let elev = w.centerline.iter().map(|p| w.ground_y(p.x, p.z)).collect();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in &road {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }

        MapData {
            name: name.to_string(),
            half,
            cell,
            colors,
            road,
            surf,
            elev,
            water: w.water.iter().map(|run| run.iter().map(|(c, a)| [[c.x - a.x, c.z - a.z], [c.x + a.x, c.z + a.z]]).collect()).collect(),
            bridges: w.bridges.iter().map(|b| b.deck.iter().map(|p| [p.x, p.z]).collect()).collect(),
            jumps: w.jumps.clone(),
            notes: notes.iter().copied().filter(|n| n.1 != 0.0).collect(),
            trees: w.trees.iter().map(|t| [t.pos.x, t.pos.z, 2.1 * t.scale * if t.kind == 2 { 1.35 } else { 1.0 }]).collect(),
            length: w.length,
            start: GATE_INDEX,
            closed: w.closed,
            finish: w.finish_index(),
            lo,
            hi,
            snow: w.snow,
            sea: w.coast.is_some(),
            road_half: w.all_roads().next().map_or(world::ROAD_HALF_WIDTH, |r| r.2),
            extra: w
                .roads
                .iter()
                .map(|r| {
                    let mut pts: Vec<[f32; 2]> = r.pts.iter().map(|p| [p.x, p.z]).collect();
                    if r.closed {
                        pts.push(pts[0]);
                    }
                    let ms = match r.kind {
                        world::RoadKind::Dirt => MS_GRAVEL,
                        _ => MS_TARMAC,
                    };
                    (pts, r.half, ms)
                })
                .collect(),
            places: w.towns.iter().map(|t| (t.name.to_string(), [t.pos.x, t.pos.y])).collect(),
        }
    }

    /// Metres along the stage from the start gate to centreline index `i`.
    pub fn km_at(&self, i: usize) -> f32 {
        let n = self.road.len().max(1);
        if !self.closed {
            // behind the start line of a point-to-point stage is short of km 0, not near the end
            return i.saturating_sub(self.start) as f32 * self.length / n as f32;
        }
        ((i + n - self.start % n) % n) as f32 * self.length / n as f32
    }

    /// Nearest road point to `p`, and how far away it is (m).
    pub fn nearest(&self, p: Vec2) -> Option<(usize, f32)> {
        self.road.iter().enumerate().map(|(i, q)| (i, Vec2::from(*q).distance_squared(p))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, d)| (i, d.sqrt()))
    }

    /// The way to drive from `from` to `to`: steps along the centreline and the direction
    /// (+1 with the stage, -1 against it). Time attack always goes with the stage.
    pub fn route(&self, from: usize, to: usize, either_way: bool) -> (usize, i32) {
        let n = self.road.len().max(1);
        if !self.closed {
            // a point-to-point road goes only one way round: along it, or back
            return if to >= from { (to - from, 1) } else { (from - to, -1) };
        }
        let fwd = (to + n - from) % n;
        if either_way && fwd > n / 2 { (n - fwd, -1) } else { (fwd, 1) }
    }

    pub fn step_len(&self) -> f32 {
        self.length / self.road.len().max(1) as f32
    }
}

/// Map buttons (on screen, clickable).
pub const BTN_ZOOM_IN: u8 = 0;
pub const BTN_ZOOM_OUT: u8 = 1;
pub const BTN_FIT: u8 = 2;
pub const BTN_CENTRE: u8 = 3;
pub const BTN_CLOSE: u8 = 4;
pub const BTN_TRAVEL: u8 = 5;
pub const BTN_CLEAR: u8 = 6;

/// Where the map is looking, and what the pointer is doing on it.
pub struct MapView {
    pub open: bool,
    /// world (x, z) at the middle of the screen
    pub center: Vec2,
    /// pixels per metre
    pub zoom: f32,
    zoom_target: f32,
    /// keep this world point under this screen point while zooming
    anchor: Option<(Vec2, Vec2)>,
    /// stays on the car until you pan
    pub follow: bool,
    /// road index of the placed waypoint
    pub waypoint: Option<usize>,
    /// road index under the pointer
    pub hover: Option<usize>,
    /// pointer in world space
    pub pointer: Option<Vec2>,
    /// left button held: where it went down, and whether it has moved enough to be a drag
    pub press: Option<(Vec2, bool)>,
    /// held pan keys: left, right, up, down; zoom in, out
    pub keys: [bool; 6],
    /// gamepad: left stick pan, triggers zoom
    pub pad_pan: Vec2,
    pub pad_zoom: f32,
    /// 0..1 fade in
    pub anim: f32,
    /// half the width of the map being shown
    half: f32,
}

impl Default for MapView {
    fn default() -> Self {
        MapView { open: false, center: Vec2::ZERO, zoom: 0.0, zoom_target: 0.0, anchor: None, follow: true, waypoint: None, hover: None, pointer: None, press: None, keys: [false; 6], pad_pan: Vec2::ZERO, pad_zoom: 0.0, anim: 0.0, half: world::HALF_EXTENT }
    }
}

impl MapView {
    fn limits(&self, w: f32, h: f32) -> (f32, f32) {
        let u = (h / 1080.0).max(0.5);
        (0.85 * w.min(h) / (2.0 * self.half), 14.0 * u)
    }

    /// Open on the car, at a zoom that shows the roads around it.
    pub fn open_at(&mut self, car: Vec2, w: f32, h: f32) {
        let (lo, hi) = self.limits(w, h);
        self.open = true;
        self.center = car;
        self.follow = true;
        if self.zoom <= 0.0 {
            self.zoom = (h / 700.0).clamp(lo, hi);
        }
        self.zoom_target = self.zoom;
        self.anchor = None;
        self.press = None;
        self.keys = [false; 6];
        self.anim = 0.0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.press = None;
        self.hover = None;
        self.keys = [false; 6];
    }

    #[allow(dead_code)]
    pub fn to_screen(&self, p: Vec2, w: f32, h: f32) -> Vec2 {
        Vec2::new(w, h) * 0.5 + (p - self.center) * self.zoom
    }

    pub fn to_world(&self, s: Vec2, w: f32, h: f32) -> Vec2 {
        self.center + (s - Vec2::new(w, h) * 0.5) / self.zoom.max(1e-4)
    }

    /// Zoom by a factor, keeping the world point under `at` (screen) still.
    pub fn zoom_by(&mut self, f: f32, at: Option<Vec2>, w: f32, h: f32) {
        let (lo, hi) = self.limits(w, h);
        self.zoom_target = (self.zoom_target * f).clamp(lo, hi);
        self.anchor = at.map(|s| (s, self.to_world(s, w, h)));
        if at.is_some() {
            self.follow = false;
        }
    }

    /// Show the whole stage.
    pub fn fit(&mut self, d: &MapData, w: f32, h: f32) {
        self.half = d.half;
        let (lo, hi) = self.limits(w, h);
        let size = Vec2::from(d.hi) - Vec2::from(d.lo);
        let u = (h / 1080.0).max(0.5);
        // the free area: right of the title and legend column, clear of the buttons and the
        // key hints along the bottom
        let (l, r, t, b) = (520.0 * u, w - 190.0 * u, 120.0 * u, h - 120.0 * u);
        let z = ((r - l) / size.x.max(1.0)).min((b - t) / size.y.max(1.0));
        self.zoom_target = z.clamp(lo, hi);
        let off = Vec2::new((l + r) * 0.5 - w * 0.5, (t + b) * 0.5 - h * 0.5);
        self.center = (Vec2::from(d.hi) + Vec2::from(d.lo)) * 0.5 - off / self.zoom_target;
        self.anchor = None;
        self.follow = false;
    }

    pub fn centre_on_car(&mut self) {
        self.follow = true;
        self.anchor = None;
    }

    /// Drag the map by a screen offset.
    pub fn pan_px(&mut self, d: Vec2) {
        self.center -= d / self.zoom.max(1e-4);
        self.follow = false;
        self.anchor = None;
    }

    /// Per frame: smooth zoom, held keys, following the car, and what the pointer is over.
    pub fn update(&mut self, d: &MapData, car: Vec2, mouse: Option<Vec2>, dt: f32, w: f32, h: f32) {
        self.half = d.half;
        if self.zoom <= 0.0 {
            self.open_at(car, w, h);
        }
        self.anim = (self.anim + dt * 6.0).min(1.0);
        let k = |b: bool| b as u8 as f32;
        let pan = Vec2::new(k(self.keys[1]) - k(self.keys[0]), k(self.keys[3]) - k(self.keys[2])) + self.pad_pan;
        if pan.length_squared() > 1e-4 {
            self.pan_px(pan * 900.0 * (h / 1080.0).max(0.5) * dt);
        }
        let zin = k(self.keys[4]) - k(self.keys[5]) + self.pad_zoom;
        if zin.abs() > 1e-3 {
            self.zoom_by((zin * 2.2 * dt).exp(), None, w, h);
        }
        let before = self.zoom;
        self.zoom += (self.zoom_target - self.zoom) * (1.0 - (-dt * 14.0).exp());
        if (self.zoom - self.zoom_target).abs() < 1e-4 * self.zoom_target {
            self.zoom = self.zoom_target;
        }
        if let Some((s, p)) = self.anchor {
            self.center = p - (s - Vec2::new(w, h) * 0.5) / self.zoom.max(1e-4);
            if self.zoom == self.zoom_target {
                self.anchor = None;
            }
        } else if self.follow {
            self.center += (car - self.center) * (1.0 - (-dt * 10.0).exp());
        }
        let _ = before;
        self.center = self.center.clamp(Vec2::splat(-self.half), Vec2::splat(self.half));

        self.pointer = mouse.map(|m| self.to_world(m, w, h));
        let u = (h / 1080.0).max(0.5);
        let reach = (18.0 * u / self.zoom.max(1e-4)).max(6.0);
        self.hover = self.pointer.and_then(|p| d.nearest(p)).filter(|(_, dist)| *dist < reach).map(|(i, _)| i);
    }

    /// Put the waypoint on the road nearest the pointer, or take it away if clicked again.
    pub fn click(&mut self, d: &MapData) {
        let Some(p) = self.pointer else { return };
        let target = self.hover.or_else(|| d.nearest(p).map(|(i, _)| i));
        let n = d.road.len().max(1);
        self.waypoint = match (self.waypoint, target) {
            (Some(old), Some(new)) if (old as i32 - new as i32).rem_euclid(n as i32).min((new as i32 - old as i32).rem_euclid(n as i32)) < 4 => None,
            (_, t) => t,
        };
    }

    /// Gamepad: the waypoint goes on the road nearest the middle of the screen.
    pub fn mark_centre(&mut self, d: &MapData) {
        self.waypoint = d.nearest(self.center).map(|(i, _)| i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> MapData {
        let w = World::generate(7);
        MapData::build(&w, &[], "Test")
    }

    #[test]
    fn map_covers_the_world() {
        let d = data();
        assert_eq!(d.colors.len(), (GRID + 1) * (GRID + 1));
        assert_eq!(d.road.len(), d.surf.len());
        assert!(d.colors.iter().all(|c| c.iter().all(|v| v.is_finite())));
        assert!(d.lo[0] < d.hi[0] && d.lo[1] < d.hi[1]);
    }

    #[test]
    fn screen_and_world_round_trip() {
        let mut v = MapView::default();
        v.open_at(Vec2::new(120.0, -40.0), 1920.0, 1080.0);
        let p = Vec2::new(150.0, 10.0);
        let s = v.to_screen(p, 1920.0, 1080.0);
        assert!((v.to_world(s, 1920.0, 1080.0) - p).length() < 1e-3);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let d = data();
        let (w, h) = (1920.0, 1080.0);
        let mut v = MapView::default();
        v.open_at(Vec2::ZERO, w, h);
        let at = Vec2::new(1400.0, 300.0);
        let before = v.to_world(at, w, h);
        v.zoom_by(2.0, Some(at), w, h);
        for _ in 0..120 {
            v.update(&d, Vec2::ZERO, Some(at), 1.0 / 60.0, w, h);
        }
        assert!((v.to_world(at, w, h) - before).length() < 0.5);
    }

    #[test]
    fn clicking_the_road_sets_and_clears_a_waypoint() {
        let d = data();
        let (w, h) = (1920.0, 1080.0);
        let mut v = MapView::default();
        let target = Vec2::from(d.road[100]);
        v.open_at(target, w, h);
        let s = v.to_screen(target, w, h);
        v.update(&d, target, Some(s), 0.0, w, h);
        v.click(&d);
        assert_eq!(v.waypoint, Some(100));
        v.click(&d);
        assert_eq!(v.waypoint, None);
    }

    #[test]
    fn routes_go_with_the_stage_in_time_attack() {
        let d = data();
        let n = d.road.len();
        assert_eq!(d.route(10, 5, false), (n - 5, 1));
        assert_eq!(d.route(10, 5, true), (5, -1));
    }
}
