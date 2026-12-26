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
    /// something the right hand is on (world), and how much
    pub reach: Option<(Vec3, f32)>,
}

/// Getting in or out of the van by the driver's door.
#[derive(Clone, Copy, Debug)]
pub struct Climb {
    /// 0 standing beside the door .. 1 sat at the wheel
    pub sat: f32,
    /// 0 where he walked from (or is walking to) .. 1 beside the door
    pub near: f32,
    /// how much a hand is on the door's handle
    pub hand: f32,
    /// his feet on the ground (car frame), while the game has him on foot
    pub from: Option<Vec3>,
    /// how open the door is
    pub door: f32,
}

/// Theo at the wheel. Everything is in the car's own frame (which faces -z like the figure).
#[derive(Clone, Copy, Debug)]
pub struct Drive {
    /// where his hips rest on the seat
    pub hips: Vec3,
    /// the steering wheel as it is turned now, and its radius
    pub wheel: Mat4,
    pub radius: f32,
    /// how far the wheel is turned, radians, positive = right
    pub turn: f32,
    /// top of the gear selector
    pub shifter: Vec3,
    /// right hand on the selector: 0 on the wheel .. 1 there
    pub reach: f32,
}

/// Elbow position for an arm from `from` to `to` with bone lengths `a` and `b`, bent towards `pole`.
fn elbow(from: Vec3, to: Vec3, a: f32, b: f32, pole: Vec3) -> Vec3 {
    let d = to - from;
    let len = d.length().clamp((a - b).abs() + 1e-3, a + b - 1e-3);
    let dir = d.normalize_or(Vec3::NEG_Z);
    let along = (a * a - b * b + len * len) / (2.0 * len);
    let out = (a * a - along * along).max(0.0).sqrt();
    from + dir * along + (pole - dir * pole.dot(dir)).normalize_or(Vec3::NEG_Y) * out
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

        if let Some((at, weight)) = p.reach {
            let local = ry(-p.yaw) * (at - p.pos);
            let [u, f, h] = self.arm(&self.chain(&q, self.rest[0]), UPPER_R, local, Vec3::NEG_Z, Vec3::new(0.6, -1.0, 0.3));
            for (bone, to) in [(UPPER_R, u), (FORE_R, f), (HAND_R, h)] {
                q[bone] = q[bone].slerp(to, weight);
            }
        }
        let world = self.chain(&q, self.rest[0]);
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

    /// Local rotations of the upper arm, forearm and hand that put the wrist at `wrist` with the
    /// palm facing `palm` and the elbow towards `pole`, the body being posed as in `world`.
    fn arm(&self, world: &[Mat4; BONES], upper: usize, wrist: Vec3, palm: Vec3, pole: Vec3) -> [Quat; 3] {
        let (fore, hand) = (upper + 1, upper + 2);
        let shoulder = world[PARENT[upper]].transform_point3(self.rest[upper] - self.rest[PARENT[upper]]);
        let (ua, fa) = (self.rest[fore] - self.rest[upper], self.rest[hand] - self.rest[fore]);
        let bend = elbow(shoulder, wrist, ua.length(), fa.length(), pole);
        let parent = Quat::from_mat4(&world[PARENT[upper]]);
        // upper arm: bring it down from the rest pose first, so the shoulder is not wrung
        let down = Quat::from_rotation_arc(ua.normalize(), Vec3::NEG_Y);
        let r_up = Quat::from_rotation_arc(Vec3::NEG_Y, (bend - shoulder).normalize_or(Vec3::NEG_Y)) * down;
        let have = r_up * fa.normalize();
        let want = (wrist - bend).normalize_or(have);
        let r_fore = Quat::from_rotation_arc(have, want) * r_up;
        // turn the forearm so the palm faces what it holds (palms face down at rest)
        let flat = |v: Vec3| (v - want * v.dot(want)).normalize_or_zero();
        let (now, to) = (flat(r_fore * Vec3::NEG_Y), flat(palm));
        let angle = now.cross(to).dot(want).atan2(now.dot(to));
        let half = Quat::from_axis_angle(fa.normalize(), 0.5 * angle);
        [parent.inverse() * r_up, r_up.inverse() * r_fore * half, half]
    }

    /// World transforms of the bones, the hips at `hips`.
    fn chain(&self, q: &[Quat; BONES], hips: Vec3) -> [Mat4; BONES] {
        let mut world = [Mat4::IDENTITY; BONES];
        for b in 0..BONES {
            let at = if b == 0 { hips } else { self.rest[b] - self.rest[PARENT[b]] };
            let local = Mat4::from_rotation_translation(q[b], at);
            world[b] = if b == 0 { local } else { world[PARENT[b]] * local };
        }
        world
    }

    /// Climbing in (or, run backwards, out), in the car's frame. `d` is the seated pose.
    pub fn climb(&self, d: &Drive, c: &Climb) -> [Mat4; BONES] {
        let rx = Quat::from_rotation_x;
        let ry = Quat::from_rotation_y;
        let rz = Quat::from_rotation_z;
        let seated = self.drive_rig(d);
        // beside the open door, behind the arc it swings through
        let ground = c.from.map_or(d.hips.y - 0.62, |f| f.y);
        let spot = Vec3::new(d.hips.x - 0.82, ground, d.hips.z + 0.35);
        let feet = c.from.unwrap_or(spot).lerp(spot, c.near);
        let stand_hips = feet + Vec3::Y * (self.rest[HIPS].y + 0.02);
        let mut stand = [Quat::IDENTITY; BONES];
        stand[HIPS] = ry(-0.55);
        for (upper, side) in [(UPPER_L, -1.0f32), (UPPER_R, 1.0)] {
            let dir = (self.rest[upper + 1] - self.rest[upper]).normalize();
            stand[upper] = Quat::from_rotation_arc(dir, Vec3::new(side * 0.09, -1.0, 0.02).normalize());
            stand[upper + 1] = rx(0.2);
        }
        // ducking in: right leg into the footwell first
        let mut duck = stand;
        duck[HIPS] = ry(-0.15) * rx(-0.15);
        duck[SPINE] = rx(-0.3);
        duck[CHEST] = rx(-0.25);
        duck[NECK] = rx(-0.15);
        duck[HEAD] = rx(0.25);
        (duck[THIGH_R], duck[SHIN_R]) = (rx(1.35), rx(-1.1));
        (duck[THIGH_L], duck[SHIN_L]) = (rx(0.25), rx(-0.4));
        // on the seat with the left leg still to come in
        let mut perch = seated;
        perch[SPINE] = rx(-0.15);
        perch[HEAD] = rx(0.1);
        (perch[THIGH_L], perch[SHIN_L]) = (rz(-0.55) * rx(0.9), rx(-0.7));
        let mid = stand_hips.lerp(d.hips, 0.45) + Vec3::new(0.0, 0.02, 0.0);
        let keys = [(0.0, stand, stand_hips), (0.38, duck, mid), (0.7, perch, d.hips + Vec3::new(-0.07, 0.03, 0.0)), (1.0, seated, d.hips)];
        let k = (0..3).find(|&k| c.sat <= keys[k + 1].0).unwrap_or(2);
        let ((a, qa, ha), (b, qb, hb)) = (keys[k], keys[k + 1]);
        let t = ((c.sat - a) / (b - a)).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let mut q: [Quat; BONES] = std::array::from_fn(|i| qa[i].slerp(qb[i], t));
        let hips = ha.lerp(hb, t);
        if c.hand > 0.0 {
            // the handle goes round with the door; the nearer hand takes it
            let hinge = Vec3::new(-0.90, d.hips.y + 0.45, d.hips.z - 0.97);
            let shut = Vec3::new(-1.0, d.hips.y + 0.45, d.hips.z - 0.04);
            let handle = hinge + ry(-1.1 * c.door) * (shut - hinge);
            let world = self.chain(&q, hips);
            let upper = if c.sat > 0.5 { UPPER_L } else { UPPER_R };
            let pole = Vec3::new(if upper == UPPER_L { -0.6 } else { 0.6 }, -1.0, 0.3);
            let [u, f, h] = self.arm(&world, upper, handle + Vec3::new(0.03, 0.0, 0.06), Vec3::X, pole);
            for (bone, to) in [(upper, u), (upper + 1, f), (upper + 2, h)] {
                q[bone] = q[bone].slerp(to, c.hand);
            }
        }
        let world = self.chain(&q, hips);
        std::array::from_fn(|b| world[b] * Mat4::from_translation(-self.rest[b]))
    }

    /// Bone matrices for sitting at the wheel, taking rest positions to the car's frame.
    pub fn drive(&self, d: &Drive) -> [Mat4; BONES] {
        let world = self.chain(&self.drive_rig(d), d.hips);
        std::array::from_fn(|b| world[b] * Mat4::from_translation(-self.rest[b]))
    }

    fn drive_rig(&self, d: &Drive) -> [Quat; BONES] {
        let rx = Quat::from_rotation_x;
        let ry = Quat::from_rotation_y;
        let mut q = [Quat::IDENTITY; BONES];
        // lean back into the seat, legs out to the pedals, head up and into the corner
        q[HIPS] = rx(0.16);
        q[SPINE] = rx(0.02);
        q[CHEST] = rx(-0.05);
        q[NECK] = rx(-0.08);
        q[HEAD] = rx(-0.05) * ry(-0.12 * d.turn.clamp(-2.0, 2.0));
        for (thigh, shin, foot) in [(THIGH_L, SHIN_L, FOOT_L), (THIGH_R, SHIN_R, FOOT_R)] {
            q[thigh] = rx(1.22);
            q[shin] = rx(-0.95);
            q[foot] = rx(-0.32);
        }
        let mut world = [Mat4::IDENTITY; BONES];
        let place = |b: usize, q: &[Quat; BONES], world: &mut [Mat4; BONES]| {
            let at = if b == 0 { d.hips } else { self.rest[b] - self.rest[PARENT[b]] };
            let local = Mat4::from_rotation_translation(q[b], at);
            world[b] = if b == 0 { local } else { world[PARENT[b]] * local };
        };
        for b in 0..BONES {
            place(b, &q, &mut world);
        }
        for (upper, fore, hand, side) in [(UPPER_L, FORE_L, HAND_L, -1.0f32), (UPPER_R, FORE_R, HAND_R, 1.0)] {
            // ten and two, going round with the wheel but never so far that the arms cross
            let clock = side * 1.15 + 0.7 * (d.turn / 1.0).tanh();
            let rim = d.wheel.transform_point3(Vec3::new(clock.sin(), clock.cos(), 0.0) * d.radius);
            let centre = d.wheel.transform_point3(Vec3::ZERO);
            let mut grip = rim;
            let mut palm = (centre - rim).normalize_or(Vec3::X);
            if upper == UPPER_R && d.reach > 0.0 {
                grip = grip.lerp(d.shifter, d.reach) + Vec3::Y * 0.05 * (d.reach * std::f32::consts::PI).sin();
                palm = palm.lerp(Vec3::NEG_Y, d.reach).normalize_or(Vec3::NEG_Y);
            }
            // the wrist sits a palm's length short of what the fingers hold
            let shoulder = world[upper].w_axis.truncate();
            // The fingers roll round a point past the knuckles and off the palm (see `closed`):
            // put the wrist where that point lands on what is held, along the way the forearm
            // really points, which is only known once the arm is solved
            let mut wrist = grip + (shoulder - grip).normalize_or_zero() * 0.085;
            for _ in 0..4 {
                let [u, f, h] = self.arm(&world, upper, wrist, palm, Vec3::new(side * 0.55, -1.0, 0.15));
                (q[upper], q[fore], q[hand]) = (u, f, h);
                for b in [upper, fore, hand] {
                    place(b, &q, &mut world);
                }
                let along = (world[hand].w_axis - world[fore].w_axis).truncate().normalize_or(Vec3::NEG_Z);
                let off = (palm - along * palm.dot(along)).normalize_or(Vec3::NEG_Y);
                wrist = grip - along * 0.082 - off * 0.03;
            }
            let [u, f, h] = self.arm(&world, upper, wrist, palm, Vec3::new(side * 0.55, -1.0, 0.15));
            (q[upper], q[fore], q[hand]) = (u, f, h);
            for b in [upper, fore, hand] {
                place(b, &q, &mut world);
            }
        }
        q
    }

    /// Instances for the driver. From his own eyes the head and everything on it is left out.
    pub fn driver_instances(&self, car: Mat4, m: &[Mat4; BONES], own_eyes: bool) -> Vec<Instance> {
        let tint = [1.0, 1.0, 1.0, -1.0];
        let gone = Instance::new(Mat4::from_scale(Vec3::ZERO), tint);
        let parcel = self.parts.len() - 1;
        std::iter::once(Instance::new(car, tint))
            .chain(self.parts.iter().enumerate().map(|(i, (b, _))| {
                // the phone stays in his pocket, and there is no parcel on his lap
                let hidden = i == parcel || *b == HAND_R || (own_eyes && (*b == HEAD || *b == CHEST));
                if hidden { gone } else { Instance::new(car * m[*b], tint) }
            }))
            .collect()
    }

    /// A vertex of the hand with the fingers closed round something: everything past the
    /// knuckles is rolled towards the palm.
    fn closed(&self, v: &SkinVert) -> (Vec3, Vec3) {
        const KNUCKLES: f32 = 0.08;
        let k = (0..4).filter(|&k| [HAND_L, HAND_R].contains(&(v.bone[k] as usize))).map(|k| (v.bone[k] as usize, v.weight[k])).find(|&(_, w)| w > 0.5);
        let Some((hand, _)) = k else { return (v.pos, v.nrm) };
        let fore = if hand == HAND_L { FORE_L } else { FORE_R };
        let along = (self.rest[hand] - self.rest[fore]).normalize();
        let s = (v.pos - self.rest[hand]).dot(along) - KNUCKLES;
        if s <= 0.0 {
            return (v.pos, v.nrm);
        }
        let palm = (Vec3::NEG_Y - along * along.dot(Vec3::NEG_Y)).normalize();
        let axis = along.cross(palm).normalize();
        // an arc: the further past the knuckle, the further round
        const RADIUS: f32 = 0.032;
        let turn = Quat::from_axis_angle(axis, (s / RADIUS).min(2.4));
        let centre = v.pos - along * s + palm * (RADIUS - (v.pos - self.rest[hand]).dot(palm));
        let flat = v.pos - along * s;
        (centre + turn * (flat - centre), turn * v.nrm)
    }

    /// The posed skin, in the figure's own space. `grip` closes both hands.
    pub fn skin(&self, m: &[Mat4; BONES], grip: bool, out: &mut Vec<Vertex>) {
        out.clear();
        out.extend(self.skin.iter().map(|v| {
            let (pos, nrm) = if grip { self.closed(v) } else { (v.pos, v.nrm) };
            let mut mat = m[v.bone[0] as usize] * v.weight[0];
            for k in 1..4 {
                if v.weight[k] > 0.0 {
                    mat += m[v.bone[k] as usize] * v.weight[k];
                }
            }
            Vertex { pos: mat.transform_point3(pos).to_array(), nrm: mat.transform_vector3(nrm).normalize_or_zero().to_array(), col: v.col }
        }));
    }

    pub fn hips_rest(&self) -> Vec3 {
        self.rest[HIPS]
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
    fn hands_reach_the_wheel_and_the_selector() {
        let f = Figure::load();
        let wheel = Mat4::from_translation(Vec3::new(-0.4, 0.45, -0.3)) * Mat4::from_rotation_x(-0.44);
        let mut d = Drive { hips: Vec3::new(-0.4, -0.05, 0.22), wheel, radius: 0.18, turn: 0.0, shifter: Vec3::new(-0.08, 0.3, -0.25), reach: 0.0 };
        for (turn, reach) in [(0.0, 0.0), (2.5, 0.0), (-2.5, 1.0)] {
            d.turn = turn;
            d.reach = reach;
            d.wheel = wheel * Mat4::from_rotation_z(-turn);
            let m = f.drive(&d);
            for hand in [HAND_L, HAND_R] {
                let at = m[hand].transform_point3(f.rest[hand]);
                let near = if hand == HAND_R && reach == 1.0 { at.distance(d.shifter) } else { (at.distance(d.wheel.transform_point3(Vec3::ZERO)) - d.radius).abs() };
                assert!(near < 0.2, "{hand} {turn} {reach}: {near}");
            }
        }
    }

    #[test]
    fn theo_stands_six_foot_one_on_the_ground() {
        let f = Figure::load();
        let pose = Pose { pos: Vec3::ZERO, yaw: 0.0, stride: 0.0, speed: 0.0, grounded: true, idle: 0.0, carrying: false, reach: None };
        let m = f.pose(&pose);
        let mut v = Vec::new();
        f.skin(&m, false, &mut v);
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
