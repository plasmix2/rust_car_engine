//! The minivan ("van"): the Theoyota Silencina, a Toyota Sienna. When the real 3D model is installed
//! at `assets/models/silencina.bin` (next to the game, or in the working directory) it is drawn
//! from that: indexed meshes with their own normals, one per layer and material class, made by
//! `tools/silencina_bake.py`. The model is a personal copy and is not in the repository (see
//! .gitignore), so without it the van falls back to the shape built from code in van_shape.rs.
//!
//! The file is in authoring space: x = metres right of the centreline, h = metres above the road,
//! d = metres behind the nose. `Frame` lines its axles up with the `CarDef`'s.
use super::car::{M_CABIN, Mat, PANE_FRONT_SIDE, PANE_REAR, PANE_REAR_SIDE, PANE_SCREEN};
use super::geom::{M_GLASS, M_HEAD, M_PAINT, M_RIM, M_TAIL, M_TIRE, M_TRIM, MeshBuilder, Vertex};
use crate::car_def::CarDef;
use glam::{Quat, Vec3, vec3};

/// Added to the reference position that paint carries: the shader's van livery (plain paint).
pub(super) const LIVERY_VAN: Vec3 = vec3(0.0, 0.0, 500.0);

const MODEL_PATH: &str = "assets/models/silencina.bin";

/// Front and rear axle, metres behind the model's nose; its tyre radius.
const AXLE_F: f32 = 0.963;
const AXLE_R: f32 = 4.013;
const TYRE_R: f32 = 0.3605;
/// The steering wheel: centre of its rim and how far its face tilts up.
const STEER_HUB: Vec3 = vec3(-0.407, 1.115, 1.881);
const STEER_TILT: f32 = 0.442;

// materials of their own in car.wgsl
const M_SCREEN: f32 = 20.0;
const M_LEATHER: f32 = 21.0;
const M_MIRROR: f32 = 17.0;

// layers in the file
const L_BODY: u8 = 0;
const L_WINDOWS: u8 = 1;
const L_CABIN: u8 = 2;
const L_WHEEL: u8 = 3;
const L_STEERING: u8 = 4;
/// The part of the cabin that shows from outside.
const L_CABIN_SEEN: u8 = 5;

// material classes in the file
const C_PAINT: u8 = 0;
const C_HEAD: u8 = 1;
const C_TAIL: u8 = 2;
const C_CHROME: u8 = 3;
const C_TRIM: u8 = 4;
const C_LINER: u8 = 6;
const C_DASH: u8 = 7;
const C_RUBBER: u8 = 8;
const C_RIM: u8 = 9;
const C_PLATE: u8 = 10;
const C_AMBER: u8 = 11;
const C_MIRROR: u8 = 12;
const C_LEATHER: u8 = 13;
const C_CARPET: u8 = 14;
const C_PANEL: u8 = 15;
const C_ACCENT: u8 = 16;
const C_SCREEN: u8 = 18;
const C_GAUGES: u8 = 19;
/// Glass classes are this plus the pane: 0 screen, 1 front side, 2 rear side, 3 rear, 4 lamp lens, 5 roof.
const C_GLASS: u8 = 20;

/// One mesh of the file, in authoring space.
struct Part {
    /// level of detail, 0 = full
    lod: u16,
    layer: u8,
    class: u8,
    pos: Vec<Vec3>,
    nrm: Vec<Vec3>,
    idx: Vec<u32>,
}
type Model = Vec<Part>;

/// The installed model, if any: looked for in the working directory, beside the executable and
/// in the source tree.
fn model() -> Option<&'static Model> {
    static M: std::sync::OnceLock<Option<Model>> = std::sync::OnceLock::new();
    M.get_or_init(|| {
        let mut places = vec![std::path::PathBuf::from(MODEL_PATH)];
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
            places.push(dir.join(MODEL_PATH));
        }
        places.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(MODEL_PATH));
        places.iter().find_map(|p| std::fs::read(p).ok()).and_then(|b| parse(&b))
    })
    .as_ref()
}

fn parse(b: &[u8]) -> Option<Model> {
    let mut o = 0usize;
    let mut take = |n: usize| -> Option<&[u8]> {
        let s = b.get(o..o.checked_add(n)?)?;
        o += n;
        Some(s)
    };
    let u32_of = |s: &[u8]| u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
    // version 3 is the same without the lighter copies
    if take(4)? != b"APXM" || !(3..=4).contains(&u32_of(take(4)?)) {
        return None;
    }
    let unit = f32::from_bits(u32_of(take(4)?));
    let n_parts = u32_of(take(4)?);
    let mut parts = Vec::new();
    for _ in 0..n_parts {
        let h = take(12)?;
        let lod = u16::from_le_bytes([h[2], h[3]]);
        let (layer, class, nv, nf) = (h[0], h[1], u32_of(&h[4..]) as usize, u32_of(&h[8..]) as usize);
        let q = |s: &[u8], i: usize| i16::from_le_bytes([s[i], s[i + 1]]) as f32 * unit;
        let pos = take(nv.checked_mul(6)?)?.chunks_exact(6).map(|s| vec3(q(s, 0), q(s, 2), q(s, 4))).collect();
        let nrm = take(nv.checked_mul(3)?)?.chunks_exact(3).map(|s| vec3(s[0] as i8 as f32, s[1] as i8 as f32, s[2] as i8 as f32).normalize_or(Vec3::Y)).collect();
        let idx: Vec<u32> = take(nf.checked_mul(12)?)?.chunks_exact(4).map(u32_of).collect();
        if idx.iter().any(|&i| i as usize >= nv) {
            return None;
        }
        parts.push(Part { lod, layer, class, pos, nrm, idx });
    }
    Some(parts)
}

/// Where the model sits in body space.
struct Frame {
    z0: f32,
    cg: f32,
}
impl Frame {
    fn new(def: &CarDef) -> Self {
        // put the model's front axle on the CarDef's
        Frame { z0: -def.body.cg_to_front_axle - AXLE_F, cg: def.body.cg_height }
    }
    fn warp(&self) -> impl Fn(Vec3) -> Vec3 {
        let (z0, cg) = (self.z0, self.cg);
        move |p: Vec3| vec3(p.x, p.y - cg, p.z + z0)
    }
    fn to_body(&self, x: f32, h: f32, d: f32) -> Vec3 {
        (self.warp())(vec3(x, h, d))
    }
}

fn mat(c: u8) -> Mat {
    match c {
        C_HEAD => (M_HEAD, [1.0, 0.0, 0.0]),
        C_TAIL => (M_TAIL, [1.0, 0.0, 0.0]),
        C_AMBER => (M_TAIL, [2.0, 0.0, 0.0]),
        C_CHROME => (M_RIM, [0.62, 0.62, 0.64]),
        C_TRIM => (M_TRIM, [0.012, 0.012, 0.013]),
        C_PLATE => (M_CABIN, [0.60, 0.60, 0.58]),
        // mirror glass shows the live view behind the car (see the mirror pass)
        C_MIRROR => (M_MIRROR, [0.78, 0.86, 0.92]),
        C_RUBBER => (M_TIRE, [0.020, 0.019, 0.018]),
        C_RIM => (M_RIM, [0.52, 0.52, 0.53]),
        C_LINER => (M_CABIN, [0.36, 0.34, 0.31]),
        C_DASH => (M_LEATHER, [0.022, 0.022, 0.024]),
        C_LEATHER => (M_LEATHER, [0.165, 0.085, 0.045]),
        C_CARPET => (M_CABIN, [0.040, 0.037, 0.034]),
        C_PANEL => (M_CABIN, [0.060, 0.057, 0.054]),
        C_ACCENT => (M_RIM, [0.42, 0.33, 0.25]),
        // wheel arches and the gaps between panels: no shine at all
        _ => (M_CABIN, [0.008, 0.008, 0.008]),
    }
}

/// Add a mesh of the file, its colour (material in w) worked out per vertex from the authoring position.
fn add(mb: &mut MeshBuilder, p: &Part, warp: impl Fn(Vec3) -> Vec3, turn: Quat, col: impl Fn(Vec3) -> [f32; 4]) {
    let base = mb.verts.len() as u32;
    mb.verts.extend(p.pos.iter().zip(&p.nrm).map(|(&v, &n)| Vertex { pos: warp(v).to_array(), nrm: (turn * n).to_array(), col: col(v) }));
    mb.idx.extend(p.idx.iter().map(|i| i + base));
}

/// Add a mesh with the material of its class.
fn add_solid(mb: &mut MeshBuilder, p: &Part, warp: impl Fn(Vec3) -> Vec3, turn: Quat) {
    let (id, c) = mat(p.class);
    match p.class {
        // paint carries where it is on the car instead of a colour (see `livery`)
        C_PAINT => add(mb, p, warp, turn, |v| (v + LIVERY_VAN).extend(M_PAINT).to_array()),
        C_SCREEN | C_GAUGES => {
            // displays carry where on the display they are, from the lower left
            let (lo, hi) = p.pos.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), &v| (l.min(v), h.max(v)));
            let size = (hi - lo).max(Vec3::splat(1e-3));
            let cluster = (p.class == C_GAUGES) as u8 as f32;
            add(mb, p, warp, turn, |v| [(v.x - lo.x) / size.x, (v.y - lo.y) / size.y, cluster, M_SCREEN]);
        }
        _ => add(mb, p, warp, turn, |_| [c[0], c[1], c[2], id]),
    }
}

fn build_layer(m: &Model, layer: u8, lod: u16, f: &Frame) -> MeshBuilder {
    let mut mb = MeshBuilder::default();
    for p in m.iter().filter(|p| p.layer == layer && p.lod == lod) {
        add_solid(&mut mb, p, f.warp(), Quat::IDENTITY);
        if p.class == C_LEATHER {
            // the covers have hairline gaps where their panels meet: the same leather on their
            // inside, lit like the outside, closes them
            let (id, c) = mat(p.class);
            let base = mb.verts.len() as u32;
            mb.verts.extend(p.pos.iter().zip(&p.nrm).map(|(&v, &n)| Vertex { pos: f.warp()(v).to_array(), nrm: n.to_array(), col: [c[0], c[1], c[2], id] }));
            mb.idx.extend(p.idx.chunks_exact(3).flat_map(|t| [t[0], t[2], t[1]]).map(|i| i + base));
        }
    }
    mb
}

pub fn build_body(def: &CarDef) -> MeshBuilder {
    let Some(m) = model() else { return super::van_shape::build_body(def) };
    build_layer(m, L_BODY, 0, &Frame::new(def))
}

/// The windows: the outside face, and a slightly sunk inside face that only shows cracks (see
/// `glass_pane` in car.rs).
pub fn build_glass(def: &CarDef) -> MeshBuilder {
    let Some(m) = model() else { return super::van_shape::build_glass(def) };
    let f = Frame::new(def);
    let mut mb = MeshBuilder::default();
    for p in m.iter().filter(|p| p.layer == L_WINDOWS && p.class >= C_GLASS) {
        // (pane, privacy tint: below 0 is clearer than a windscreen)
        let (kind, privacy) = match p.class - C_GLASS {
            0 => (PANE_SCREEN, 0.0),
            1 => (PANE_FRONT_SIDE, 0.0),
            2 => (PANE_REAR_SIDE, 1.0),
            3 => (PANE_REAR, 1.0),
            4 => (PANE_LENS, -1.6),
            _ => (PANE_LENS, 1.0),
        };
        add(&mut mb, p, f.warp(), Quat::IDENTITY, |_| [kind, 0.0, privacy, M_GLASS]);
        if kind == PANE_LENS {
            continue;
        }
        let inner = Part {
            lod: 0,
            layer: p.layer,
            class: p.class,
            pos: p.pos.iter().zip(&p.nrm).map(|(&v, &n)| v - n * 0.003).collect(),
            nrm: p.nrm.iter().map(|&n| -n).collect(),
            idx: p.idx.chunks_exact(3).flat_map(|t| [t[0], t[2], t[1]]).collect(),
        };
        add(&mut mb, &inner, f.warp(), Quat::IDENTITY, |_| [kind, 1.0, 0.0, M_GLASS]);
    }
    mb
}
/// Lamp covers and the glass roof: no pane of the damage model.
const PANE_LENS: f32 = 5.0;

/// The cabin: dashboard, seats, door cards. `lite` is what shows through the windows from outside,
/// where the steering wheel (drawn apart from the driver's seat) has to be part of it.
pub fn build_interior(def: &CarDef, lite: bool) -> MeshBuilder {
    let Some(m) = model() else { return super::van_shape::build_interior(def, lite) };
    let f = Frame::new(def);
    build_layer(m, if lite { L_CABIN_SEEN } else { L_CABIN }, 0, &f)
}

/// The model's own wheel (tyre and alloy), scaled to the CarDef's tyre. Axle along x.
pub fn build_wheel(def: &CarDef) -> MeshBuilder {
    let Some(m) = model() else { return super::car::build_wheel_generic(def) };
    wheel_lod(m, def, 0)
}

fn wheel_lod(m: &Model, def: &CarDef, lod: u16) -> MeshBuilder {
    let s = def.tires.radius / TYRE_R;
    let mut mb = MeshBuilder::default();
    for p in m.iter().filter(|p| p.layer == L_WHEEL && p.lod == lod) {
        add_solid(&mut mb, p, |v| v * s, Quat::IDENTITY);
    }
    mb
}

/// The model's own steering wheel, centred on the origin and facing +Z; None without the model.
pub fn build_steering_wheel(def: &CarDef) -> Option<MeshBuilder> {
    if def.body.style != crate::car_def::BodyStyle::Van {
        return None;
    }
    Some(steering_lod(model()?, 0))
}

fn steering_lod(m: &Model, lod: u16) -> MeshBuilder {
    let turn = Quat::from_rotation_x(STEER_TILT);
    let mut mb = MeshBuilder::default();
    for p in m.iter().filter(|p| p.layer == L_STEERING && p.lod == lod) {
        add_solid(&mut mb, p, |v| turn * (v - STEER_HUB), turn);
    }
    mb
}

/// The lighter copies of everything but the glass, heaviest first; none without the model (or with
/// a file made before it had them).
pub fn build_lods(def: &CarDef) -> Vec<super::car::CarLod> {
    let Some(m) = model() else { return Vec::new() };
    let f = Frame::new(def);
    let most = m.iter().map(|p| p.lod).max().unwrap_or(0);
    (1..=most)
        .map(|lod| super::car::CarLod {
            body: build_layer(m, L_BODY, lod, &f),
            interior: build_layer(m, L_CABIN, lod, &f),
            interior_lite: build_layer(m, L_CABIN_SEEN, lod, &f),
            steering: steering_lod(m, lod),
            wheel: wheel_lod(m, def, lod),
        })
        .collect()
}

/// Where the model (or the built shape) sits in body space, for cutting the driver door.
pub fn door_place(def: &CarDef) -> super::door::Place {
    if model().is_none() {
        return super::van_shape::door_place(def);
    }
    let f = Frame::new(def);
    super::door::Place { z0: f.z0, cg: f.cg }
}

pub fn steering_wheel_mount(def: &CarDef) -> (Vec3, f32) {
    if model().is_none() {
        return super::van_shape::steering_wheel_mount(def);
    }
    (Frame::new(def).to_body(STEER_HUB.x, STEER_HUB.y, STEER_HUB.z), STEER_TILT)
}

pub fn driver_eye(def: &CarDef) -> Vec3 {
    if model().is_none() {
        return super::van_shape::driver_eye(def);
    }
    Frame::new(def).to_body(-0.41, 1.33, 2.30)
}

pub fn hood_eye(def: &CarDef) -> Vec3 {
    if model().is_none() {
        return super::van_shape::hood_eye(def);
    }
    Frame::new(def).to_body(0.0, 1.20, 1.10)
}

#[cfg(test)]
mod tests {
    #[test]
    fn model_file_parses() {
        // only where the personal model is installed
        let Some(m) = super::model() else { return };
        let tris = |l: u8| m.iter().filter(|p| p.layer == l && p.lod == 0).map(|p| p.idx.len() / 3).sum::<usize>();
        assert!(tris(super::L_BODY) > 50_000 && tris(super::L_WHEEL) > 1000 && tris(super::L_STEERING) > 1000);
        assert!(tris(super::L_WINDOWS) > 100);
        let def = crate::car_def::CarDef::load("assets/cars/silencina.toml").unwrap();
        let (full, lite) = (super::build_interior(&def, false), super::build_interior(&def, true));
        println!("interior {} lite {}", full.idx.len() / 3, lite.idx.len() / 3);
        assert!(lite.idx.len() < full.idx.len());
        let mut last = super::build_body(&def).idx.len();
        for l in super::build_lods(&def) {
            println!("lod: body {} cabin {} seen {} steering {} wheel {}", l.body.idx.len() / 3, l.interior.idx.len() / 3, l.interior_lite.idx.len() / 3, l.steering.idx.len() / 3, l.wheel.idx.len() / 3);
            assert!(l.body.idx.len() * 3 < last * 2 && !l.wheel.idx.is_empty() && !l.interior.idx.is_empty());
            last = l.body.idx.len();
        }
    }
}
