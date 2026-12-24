//! The minivan ("van"): the Theoyota Silencina, a Toyota Sienna. When the real 3D model is installed
//! at `assets/models/silencina.bin` (next to the game, or in the working directory) it is drawn
//! from that: triangles each tagged with a material class, made by `tools/silencina_convert.py`.
//! The model is a personal copy and is not in the repository (see .gitignore), so without it the
//! van falls back to the shape built from code in van_shape.rs.
//!
//! The file is in authoring space: x = metres right of the centreline, h = metres above the road,
//! d = metres behind the nose. `Frame` lines its axles up with the `CarDef`'s.
use super::car::{BLACK, DARK, Kit, M_CABIN, Mat, PAINT, PANE_FRONT_SIDE, PANE_REAR, PANE_REAR_SIDE, PANE_SCREEN, WHITE};
use super::geom::{M_GLASS, M_HEAD, M_RIM, M_TAIL, M_TIRE, MeshBuilder};
use crate::car_def::CarDef;
use glam::{Vec3, vec3};

/// Added to the reference position that paint carries: the shader's van livery (plain paint).
pub(super) const LIVERY_VAN: Vec3 = vec3(0.0, 0.0, 500.0);

const MODEL_PATH: &str = "assets/models/silencina.bin";

/// Front and rear axle, metres behind the model's nose; its tyre radius.
const AXLE_F: f32 = 0.963;
const AXLE_R: f32 = 4.013;
const TYRE_R: f32 = 0.3605;

// material classes in the file
const C_PAINT: u8 = 0;
const C_HEAD: u8 = 1;
const C_TAIL: u8 = 2;
const C_CHROME: u8 = 3;
const C_TRIM: u8 = 4;
const C_DARK: u8 = 5;
const C_CABIN: u8 = 6;
const C_CABIN_DARK: u8 = 7;
const C_RUBBER: u8 = 8;
const C_RIM: u8 = 9;
const C_PLATE: u8 = 10;
const C_AMBER: u8 = 11;
const C_MIRROR: u8 = 12;
const C_GLASS: u8 = 20;

struct Model {
    body: Vec<([Vec3; 3], u8)>,
    wheel: Vec<([Vec3; 3], u8)>,
}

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
    let u32_at = |o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
    if b.get(0..4)? != b"APXM" || u32_at(4)? != 2 {
        return None;
    }
    let scale = f32::from_le_bytes(b.get(8..12)?.try_into().ok()?);
    let mut o = 12;
    let mut read = |o: &mut usize| -> Option<Vec<([Vec3; 3], u8)>> {
        let n = u32_at(*o)? as usize;
        *o += 4;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            let s = b.get(*o..*o + 19)?;
            let q = |i: usize| i16::from_le_bytes([s[2 * i], s[2 * i + 1]]) as f32 * scale;
            let p = |k: usize| vec3(q(3 * k), q(3 * k + 1), q(3 * k + 2));
            v.push(([p(0), p(1), p(2)], s[18]));
            *o += 19;
        }
        Some(v)
    };
    let body = read(&mut o)?;
    let wheel = read(&mut o)?;
    Some(Model { body, wheel })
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
        C_PAINT => PAINT,
        C_HEAD => (M_HEAD, [1.0, 0.0, 0.0]),
        C_TAIL => (M_TAIL, [1.0, 0.0, 0.0]),
        C_AMBER => (M_TAIL, [2.0, 0.0, 0.0]),
        C_CHROME => (M_RIM, [0.62, 0.62, 0.64]),
        C_TRIM => BLACK,
        C_PLATE => WHITE,
        // mirror glass: material 17 shows the live view behind the car (see the mirror pass)
        C_MIRROR => (17.0, [0.78, 0.86, 0.92]),
        C_CABIN => (M_CABIN, [0.17, 0.162, 0.15]),
        C_CABIN_DARK => (M_CABIN, [0.05, 0.05, 0.052]),
        C_RUBBER => (M_TIRE, [0.020, 0.019, 0.018]),
        C_RIM => (M_RIM, [0.70, 0.70, 0.70]),
        _ => DARK,
    }
}

/// One face, and with `back` its back side too (only the cabin and wheel need that: a back copy
/// on the shell pokes through neighbouring panels as dark speckles). The back copy sits 1.5 mm behind the front one, so the two
/// never share vertices (shared ones would average their opposite normals to nothing) or z-fight.
/// With `c` the front copy is turned to face away from it (the cabin's spine, the wheel's hub),
/// so neighbouring faces agree; the shell's winding was already made consistent when baking.
fn both(k: &mut Kit, t: &[Vec3; 3], m: Mat, c: Option<Vec3>, back: bool) {
    let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
    let mid = (t[0] + t[1] + t[2]) / 3.0;
    let (a, b, cc, n) = if c.is_none_or(|c| n.dot(mid - c) >= 0.0) { (t[0], t[1], t[2], n) } else { (t[0], t[2], t[1], -n) };
    let s = -n * 0.0015;
    k.tri(a, b, cc, m);
    if back {
        k.tri(a + s, cc + s, b + s, m);
    }
}

/// The body's spine below `p`: a line along the van at mid width, a little above the sills.
fn spine(t: &[Vec3; 3]) -> Vec3 {
    let z = (t[0].z + t[1].z + t[2].z) / 3.0;
    vec3(0.0, 0.85, z.clamp(0.9, 4.2))
}

fn is_cabin(c: u8) -> bool {
    c == C_CABIN || c == C_CABIN_DARK
}

pub fn build_body(def: &CarDef) -> MeshBuilder {
    let Some(m) = model() else { return super::van_shape::build_body(def) };
    let f = Frame::new(def);
    let mut k = Kit::new(false);
    k.rp_shift = LIVERY_VAN;
    for (t, c) in &m.body {
        if *c < C_GLASS && !is_cabin(*c) {
            both(&mut k, t, mat(*c), None, *c != C_PAINT);
        }
    }
    k.finish(&f.warp(), 35.0)
}

/// The windows: each triangle twice, the outside face and a slightly sunk inside face that only
/// shows cracks (see `glass_pane` in car.rs).
pub fn build_glass(def: &CarDef) -> MeshBuilder {
    let Some(m) = model() else { return super::van_shape::build_glass(def) };
    let f = Frame::new(def);
    let mut k = Kit::new(false);
    let centre = vec3(0.0, 1.0, 2.6);
    for (t, c) in &m.body {
        if *c < C_GLASS {
            continue;
        }
        let kind = match c - C_GLASS {
            0 => PANE_SCREEN,
            1 => PANE_FRONT_SIDE,
            3 => PANE_REAR,
            _ => PANE_REAR_SIDE,
        };
        let mut n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        let mid = (t[0] + t[1] + t[2]) / 3.0;
        let (a, b, cc) = if n.dot(mid - centre) >= 0.0 { (t[0], t[1], t[2]) } else { n = -n; (t[0], t[2], t[1]) };
        let privacy = if kind == PANE_REAR_SIDE || kind == PANE_REAR { 1.0 } else { 0.0 };
        k.tri(a, b, cc, (M_GLASS, [kind, 0.0, privacy]));
        let s = -n * 0.003;
        k.tri(a + s, cc + s, b + s, (M_GLASS, [kind, 1.0, 0.0]));
    }
    k.finish(&f.warp(), 30.0)
}

/// The cabin: dashboard, seats, door cards. `lite` (seen through the windows from outside) keeps
/// only the bigger pieces.
pub fn build_interior(def: &CarDef, lite: bool) -> MeshBuilder {
    let Some(m) = model() else { return super::van_shape::build_interior(def, lite) };
    let f = Frame::new(def);
    let mut k = Kit::new(false);
    for (t, c) in &m.body {
        if !is_cabin(*c) {
            continue;
        }
        if lite && (t[1] - t[0]).cross(t[2] - t[0]).length() < 2e-3 {
            continue;
        }
        both(&mut k, t, mat(*c), Some(spine(t)), true);
    }
    if !lite {
        // from the driver's seat the shell is seen from inside: the roof lining, pillars and door
        // skins, as a pale trim face 4 mm in from the paint (the outside is drawn one-sided)
        for (t, c) in &m.body {
            if *c == C_PAINT {
                let s = -(t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero() * 0.004;
                k.tri(t[0] + s, t[2] + s, t[1] + s, (M_CABIN, [0.30, 0.29, 0.27]));
            }
        }
    }
    k.finish(&f.warp(), 35.0)
}

/// The model's own wheel (tyre and alloy), scaled to the CarDef's tyre. Axle along x, both faces dressed.
pub fn build_wheel(def: &CarDef) -> MeshBuilder {
    let Some(m) = model() else { return super::car::build_wheel_generic(def) };
    let s = def.tires.radius / TYRE_R;
    let mut k = Kit::new(false);
    for (t, c) in &m.wheel {
        both(&mut k, &[t[0] * s, t[1] * s, t[2] * s], mat(*c), Some(Vec3::ZERO), true);
    }
    k.finish(&|p| p, 30.0)
}

pub fn steering_wheel_mount(def: &CarDef) -> (Vec3, f32) {
    if model().is_none() {
        return super::van_shape::steering_wheel_mount(def);
    }
    (Frame::new(def).to_body(-0.41, 1.02, 1.78), 0.42)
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
        assert!(m.body.len() > 50_000 && m.wheel.len() > 1000);
        let glass = m.body.iter().filter(|(_, c)| *c >= super::C_GLASS).count();
        assert!(glass > 100, "glass tris {glass}");
        let def = crate::car_def::CarDef::load("assets/cars/silencina.toml").unwrap();
        let (full, lite) = (super::build_interior(&def, false), super::build_interior(&def, true));
        println!("interior {} lite {}", full.idx.len() / 3, lite.idx.len() / 3);
        assert!(lite.idx.len() * 3 < full.idx.len());
    }
}
