//! Theo, the person you play on foot. The body is skinned on the CPU from a baked file
//! (assets/characters/theo.bin, made by tools/make_theo.py); hair and face, hood, shoes and
//! phone are rigid pieces that each follow one bone. Origin at the feet, facing -z.
use super::geom::{Instance, M_PROP, MeshBuilder, Vertex};
use glam::{Mat4, Quat, Vec3};

const DATA: &[u8] = include_bytes!("../../assets/characters/theo.bin");

const HIPS: usize = 0;
const SPINE: usize = 1;
const CHEST: usize = 2;
const NECK: usize = 3;
const HEAD: usize = 4;
const UPPER_L: usize = 6;
const FORE_L: usize = 7;
const HAND_L: usize = 8;
const UPPER_R: usize = 10;
const FORE_R: usize = 11;
const HAND_R: usize = 12;
const THIGH_L: usize = 13;
const SHIN_L: usize = 14;
const FOOT_L: usize = 15;
const THIGH_R: usize = 16;
const SHIN_R: usize = 17;
const FOOT_R: usize = 18;
pub const BONES: usize = 19;
/// flannel, woven by the shader from the rest position the vertex carries in its colour
const M_PLAID: f32 = 22.0;
/// curl ribbons: colour carries (across, along, tone) and the shader cuts the strands out
const M_HAIR: f32 = 23.0;
const PHONE_TWIST: f32 = 2.3;
const PARENT: [usize; BONES] = [0, 0, 1, 2, 3, 2, 5, 6, 7, 2, 9, 10, 11, 0, 13, 14, 0, 16, 17];

/// Where the figure stands and how it moves; the renderer turns it into a posed mesh.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub pos: Vec3,
    /// facing, radians about +y; 0 faces -z
    pub yaw: f32,
    /// walk cycle phase, radians
    pub stride: f32,
    /// ground speed, m/s
    pub speed: f32,
    pub grounded: bool,
    /// seconds spent standing still
    pub idle: f32,
    /// holding a parcel in both arms
    pub carrying: bool,
}

struct SkinVert {
    pos: Vec3,
    nrm: Vec3,
    col: [f32; 4],
    bone: [u8; 4],
    weight: [f32; 4],
}

pub struct Figure {
    skin: Vec<SkinVert>,
    pub indices: Vec<u32>,
    rest: [Vec3; BONES],
    /// rigid pieces and the bone each follows
    pub parts: Vec<(usize, MeshBuilder)>,
    /// the same pieces with far fewer triangles, for when the camera is not close
    pub lite: Vec<MeshBuilder>,
}

/// Merges the vertices of a solid piece that share a 4.5 mm cell (and face the same way).
fn cluster(m: &MeshBuilder) -> MeshBuilder {
    const CELL: f32 = 0.0045;
    let mut seen = std::collections::HashMap::new();
    let mut sum: Vec<(Vec3, Vec3, [f32; 3], f32, f32)> = Vec::new();
    let map: Vec<u32> = m
        .verts
        .iter()
        .map(|v| {
            let (p, n) = (Vec3::from(v.pos), Vec3::from(v.nrm));
            let a = n.abs();
            let axis = if a.x > a.y && a.x > a.z { 0 } else if a.y > a.z { 1 } else { 2 };
            let key = ((p / CELL).floor().as_ivec3(), axis, n[axis] > 0.0);
            let i = *seen.entry(key).or_insert_with(|| {
                sum.push((Vec3::ZERO, Vec3::ZERO, [0.0; 3], v.col[3], 0.0));
                sum.len() as u32 - 1
            });
            let s = &mut sum[i as usize];
            s.0 += p;
            s.1 += n;
            for k in 0..3 {
                s.2[k] += v.col[k];
            }
            s.4 += 1.0;
            i
        })
        .collect();
    let mut out = MeshBuilder::default();
    out.verts = sum.iter().map(|&(p, n, c, mat, k)| Vertex { pos: (p / k).to_array(), nrm: n.normalize_or(Vec3::Y).to_array(), col: [c[0] / k, c[1] / k, c[2] / k, mat] }).collect();
    for t in m.idx.chunks_exact(3) {
        let [a, b, c] = [map[t[0] as usize], map[t[1] as usize], map[t[2] as usize]];
        if a != b && b != c && a != c {
            out.idx.extend([a, b, c]);
        }
    }
    out
}

/// Keeps every other lock of hair, half as wide again. A lock is stored as its front then
/// its back, each a run of (left, right) pairs starting at `along` = 0.
fn thin_hair(m: &MeshBuilder) -> MeshBuilder {
    let starts: Vec<usize> = (0..m.verts.len()).step_by(2).filter(|&i| m.verts[i].col[1] < 0.001).chain([m.verts.len()]).collect();
    let mut keep = vec![u32::MAX; m.verts.len()];
    let mut out = MeshBuilder::default();
    for (lock, s) in starts.windows(2).enumerate() {
        if (lock / 2) % 2 != 0 {
            continue;
        }
        for i in (s[0]..s[1]).step_by(2) {
            let (a, b) = (Vec3::from(m.verts[i].pos), Vec3::from(m.verts[i + 1].pos));
            let (mid, half) = ((a + b) * 0.5, (b - a) * 0.75);
            for (j, p) in [(i, mid - half), (i + 1, mid + half)] {
                keep[j] = out.verts.len() as u32;
                let mut v = m.verts[j];
                v.pos = p.to_array();
                out.verts.push(v);
            }
        }
    }
    for t in m.idx.chunks_exact(3) {
        if t.iter().all(|&i| keep[i as usize] != u32::MAX) {
            out.idx.extend(t.iter().map(|&i| keep[i as usize]));
        }
    }
    out
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    fn u32(&mut self) -> usize {
        u32::from_le_bytes(self.take(4).try_into().unwrap()) as usize
    }
    fn vec3(&mut self) -> Vec3 {
        let b = self.take(12);
        Vec3::from_array(std::array::from_fn(|i| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap())))
    }
    /// position, normal, colour
    fn vertex(&mut self) -> (Vec3, Vec3, [f32; 3], u8) {
        let p = self.vec3();
        let n = self.take(4);
        let c = self.take(4);
        let n = Vec3::new(n[0] as i8 as f32, n[1] as i8 as f32, n[2] as i8 as f32) / 127.0;
        // colours are stored square-root coded
        (p, n, std::array::from_fn(|i| (c[i] as f32 / 255.0).powi(2)), c[3])
    }
}

impl Figure {
    pub fn load() -> Figure {
        let mut r = Reader(DATA);
        assert_eq!(r.take(8), b"THEO1\0\0\0");
        assert_eq!(r.u32(), BONES);
        let rest = std::array::from_fn(|_| r.vec3());
        let (nv, ni) = (r.u32(), r.u32());
        let skin = (0..nv)
            .map(|_| {
                let (pos, nrm, c, flag) = r.vertex();
                let col = if flag == 0 { [pos.x, pos.y, pos.z, M_PLAID] } else { [c[0], c[1], c[2], M_PROP] };
                let bone = r.take(4).try_into().unwrap();
                let w = r.take(4);
                SkinVert { pos, nrm, col, bone, weight: std::array::from_fn(|i| w[i] as f32 / 255.0) }
            })
            .collect();
        let indices = (0..ni).map(|_| r.u32() as u32).collect();
        let parts = (0..r.u32())
            .map(|_| {
                let (bone, nv, ni) = (r.u32(), r.u32(), r.u32());
                let mut m = MeshBuilder::default();
                m.verts = (0..nv)
                    .map(|_| {
                        let (p, n, mut c, flag) = r.vertex();
                        let mut mat = M_PROP;
                        if flag == 1 {
                            // stored plainly, not square-root coded
                            c = c.map(f32::sqrt);
                            mat = M_HAIR;
                        }
                        Vertex { pos: p.to_array(), nrm: n.to_array(), col: [c[0], c[1], c[2], mat] }
                    })
                    .collect();
                m.idx = (0..ni).map(|_| r.u32() as u32).collect();
                (bone, m)
            })
            .collect::<Vec<(usize, MeshBuilder)>>();
        let mut parts = parts;
        // the parcel, held against the chest; it has to stay the last part
        let mut parcel = MeshBuilder::default();
        let at = rest[CHEST] + Vec3::new(0.0, -0.10, -0.34);
        parcel.add_box(at, Vec3::new(0.21, 0.14, 0.15), Quat::IDENTITY, [0.23, 0.13, 0.055], M_PROP);
        parcel.add_box(at, Vec3::new(0.035, 0.142, 0.152), Quat::IDENTITY, [0.45, 0.36, 0.20], M_PROP);
        parts.push((CHEST, parcel));
        // the box is already as light as it gets
        let lite = parts.iter().enumerate().map(|(i, (_, m))| if i + 1 == parts.len() { MeshBuilder { verts: m.verts.clone(), idx: m.idx.clone() } } else if m.verts.first().is_some_and(|v| v.col[3] == M_HAIR) { thin_hair(m) } else { cluster(m) }).collect();
        Figure { skin, indices, rest, parts, lite }
    }

    /// Bone matrices in the figure's own space (feet at the origin), taking rest positions
    /// to posed ones.
    pub fn pose(&self, p: &Pose) -> [Mat4; BONES] {
        let moving = (p.speed / 1.2).clamp(0.0, 1.0);
        let run = ((p.speed - 2.6) / 2.4).clamp(0.0, 1.0);
        let t = p.stride;
        let mix = |a: f32, b: f32| a + (b - a) * run;
        let rx = Quat::from_rotation_x;
        let ry = Quat::from_rotation_y;
        let rz = Quat::from_rotation_z;
        let mut q = [Quat::IDENTITY; BONES];
        // standing: breathe, and after a while take the phone out and look at it
        let breath = (p.idle * 1.7).sin();
        let cycle = p.idle % 16.0;
        let ease = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let phone = if p.grounded && moving < 0.05 && !p.carrying { ease(5.0, 6.2, cycle) * (1.0 - ease(12.5, 13.7, cycle)) } else { 0.0 };

        // legs: swing from the hip, the knee bends as the foot comes forward
        for (thigh, shin, foot, ph) in [(THIGH_L, SHIN_L, FOOT_L, 0.0), (THIGH_R, SHIN_R, FOOT_R, std::f32::consts::PI)] {
            let a = t + ph;
            let hip = mix(0.42, 0.68) * a.sin() * moving + run * 0.18;
            let swing = a.cos().max(0.0);
            let knee = (mix(1.05, 1.75) * swing * swing + mix(0.08, 0.35) + 0.12 * (-a.sin()).max(0.0)) * moving;
            let (hip, knee) = if p.grounded { (hip, knee) } else if thigh == THIGH_L { (0.75, 1.25) } else { (0.25, 0.85) };
            q[thigh] = rx(hip);
            q[shin] = rx(-knee);
            // keep the sole near level, with a heel strike and a push off
            q[foot] = rx(-(hip - knee) * 0.85 + 0.25 * a.cos() * a.sin().max(0.0) * moving);
        }
        let lean = -(mix(0.05, 0.24)) * moving;
        q[HIPS] = ry(0.09 * t.sin() * moving) * rx(lean * 0.4);
        q[SPINE] = rx(lean * 0.35 + 0.008 * breath) * ry(-0.09 * t.sin() * moving);
        q[CHEST] = rx(lean * 0.25 + 0.014 * breath) * ry(-0.11 * t.sin() * moving);
        q[NECK] = rx(-lean * 0.5 - phone * 0.22);
        q[HEAD] = rx(-lean * 0.3 - phone * 0.3) * ry(0.12 * (p.idle * 0.37).sin() * (1.0 - moving) * (1.0 - phone));

        // arms: bring them down from the rest pose, then swing against the legs
        for (upper, fore, hand, side, ph) in [(UPPER_L, FORE_L, HAND_L, -1.0f32, std::f32::consts::PI), (UPPER_R, FORE_R, HAND_R, 1.0, 0.0)] {
            let dir = (self.rest[fore] - self.rest[upper]).normalize();
            let down = Quat::from_rotation_arc(dir, Vec3::new(side * 0.09, -1.0, 0.02).normalize());
            let swing = mix(0.40, 0.75) * (t + ph).sin() * moving;
            let flex = mix(0.28, 1.45) * moving + 0.12 + 0.2 * (t + ph).sin().max(0.0) * moving;
            let air = if p.grounded { 0.0 } else { 0.55 };
            q[upper] = rz(side * air) * rx(swing - run * 0.1) * down;
            q[fore] = rx(flex);
            if upper == UPPER_R && phone > 0.0 {
                q[upper] = q[upper].slerp(rz(-0.04) * rx(0.22) * down, phone);
                q[fore] = q[fore].slerp(ry(0.8) * rx(1.15), phone);
            }
            if p.carrying {
                // upper arms a little forward, forearms out under the parcel
                q[upper] = ry(side * 0.12) * rx(0.30) * down;
                q[fore] = rx(1.30);
            }
            q[hand] = Quat::IDENTITY;
            if upper == UPPER_R && phone > 0.0 {
                // turn the wrist over so the screen faces him
                let axis = (self.rest[hand] - self.rest[fore]).normalize();
                let twist = Quat::from_axis_angle(axis, 0.5 * PHONE_TWIST * phone);
                // shared between elbow and wrist, so neither wrings the skin
                q[fore] *= twist;
                q[hand] = twist;
            }
        }

        let mut world = [Mat4::IDENTITY; BONES];
        for b in 0..BONES {
            let at = if b == 0 { self.rest[0] } else { self.rest[b] - self.rest[PARENT[b]] };
            let local = Mat4::from_rotation_translation(q[b], at);
            world[b] = if b == 0 { local } else { world[PARENT[b]] * local };
        }
        let mut m: [Mat4; BONES] = std::array::from_fn(|b| world[b] * Mat4::from_translation(-self.rest[b]));
        // plant the lower foot on the ground, whatever the legs are doing
        let low = [FOOT_L, FOOT_R].map(|f| world[f].w_axis.y - self.rest[f].y);
        let flight = run * (p.stride * 2.0).cos().max(0.0) * 0.05 * moving;
        let lift = Mat4::from_translation(Vec3::Y * (-low[0].min(low[1]) + 0.03 + flight));
        for x in m.iter_mut() {
            *x = lift * *x;
        }
        m
    }

    /// The posed skin, in the figure's own space.
    pub fn skin(&self, m: &[Mat4; BONES], out: &mut Vec<Vertex>) {
        out.clear();
        out.extend(self.skin.iter().map(|v| {
            let mut mat = m[v.bone[0] as usize] * v.weight[0];
            for k in 1..4 {
                if v.weight[k] > 0.0 {
                    mat += m[v.bone[k] as usize] * v.weight[k];
                }
            }
            Vertex { pos: mat.transform_point3(v.pos).to_array(), nrm: mat.transform_vector3(v.nrm).normalize_or_zero().to_array(), col: v.col }
        }));
    }

    pub fn vertex_count(&self) -> usize {
        self.skin.len()
    }

    /// Instance 0 places the skin; the rest place the rigid parts, in order.
    pub fn instances(&self, p: &Pose, m: &[Mat4; BONES]) -> Vec<Instance> {
        let base = Mat4::from_translation(p.pos) * Mat4::from_rotation_y(p.yaw);
        let tint = [1.0, 1.0, 1.0, -1.0];
        let mut all: Vec<Instance> = std::iter::once(Instance::new(base, tint)).chain(self.parts.iter().map(|(b, _)| Instance::new(base * m[*b], tint))).collect();
        if !p.carrying && let Some(parcel) = all.last_mut() {
            *parcel = Instance::new(Mat4::from_scale(Vec3::ZERO), tint);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_far_model_is_much_lighter() {
        let f = Figure::load();
        let full: usize = f.parts.iter().map(|(_, m)| m.idx.len() / 3).sum();
        let lite: usize = f.lite.iter().map(|m| m.idx.len() / 3).sum();
        println!("full {full} lite {lite}");
        assert!(lite * 3 < full, "{lite} of {full}");
        assert!(f.lite.iter().all(|m| m.idx.iter().all(|&i| (i as usize) < m.verts.len())));
    }

    #[test]
    fn theo_stands_six_foot_one_on_the_ground() {
        let f = Figure::load();
        let pose = Pose { pos: Vec3::ZERO, yaw: 0.0, stride: 0.0, speed: 0.0, grounded: true, idle: 0.0, carrying: false };
        let m = f.pose(&pose);
        let mut v = Vec::new();
        f.skin(&m, &mut v);
        let mut top = v.iter().map(|v| v.pos[1]).fold(0.0, f32::max);
        for (b, part) in &f.parts {
            top = part.verts.iter().map(|v| m[*b].transform_point3(Vec3::from(v.pos)).y).fold(top, f32::max);
        }
        // hair stands a few centimetres over the skull
        assert!((1.83..1.95).contains(&top), "{top}");
        for p in &v {
            assert!(p.pos[1] > -0.08 && p.pos[0].abs() < 0.6, "{:?}", p.pos);
        }
    }
}
