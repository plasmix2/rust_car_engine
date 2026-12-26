//! The van's driver door and its rear liftgate. The model is one shell, so each panel is cut out of
//! it when the meshes are built: triangles are clipped against the panel's outline, and what falls
//! inside moves to the end of the vertex list, where it can be swung about its hinge by rewriting
//! just that part.
use super::geom::{MeshBuilder, Vertex};
use glam::{Quat, Vec3};

/// The driver door seen from the side (metres behind the nose, height above the road): sill,
/// B-pillar, roof edge, down the A-pillar to the front edge. Convex, listed anticlockwise in (d, h).
const DOOR: [(f32, f32); 6] = [(1.43, 0.33), (2.52, 0.33), (2.52, 1.66), (2.15, 1.645), (1.85, 1.52), (1.43, 1.20)];
/// Only what is this far left of the centreline belongs to the door (skin, glass, door card,
/// mirror), not the seat beside it.
const INBOARD: f32 = -0.705;
/// The liftgate: half its width, its lower and upper edge, and how far behind the nose it starts
/// at each of those heights. The tail lamps outside its width stay on the body.
const GATE_HALF: f32 = 0.74;
const GATE_H: (f32, f32) = (0.55, 1.70);
const GATE_D: (f32, f32) = (4.78, 4.55);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Panel {
    Door,
    Gate,
}

/// Where the model sits in body space: z of the nose, and the height of the centre of mass.
#[derive(Clone, Copy)]
pub struct Place {
    pub z0: f32,
    pub cg: f32,
}

/// One panel's part of one mesh: its vertices as built (shut), from `first` on.
pub struct PanelVerts {
    pub panel: Panel,
    pub first: usize,
    pub shut: Vec<Vertex>,
    hinge: Vec3,
}

impl PanelVerts {
    /// The panel's vertices `open` of the way (0 = shut, 1 = wide open).
    pub fn swung(&self, open: f32) -> Vec<Vertex> {
        let open = open.clamp(0.0, 1.0);
        let turn = match self.panel {
            // the door's rear edge goes out to the left
            Panel::Door => Quat::from_rotation_y(-1.1 * open),
            // the liftgate's lower edge goes back and up
            Panel::Gate => Quat::from_rotation_x(-1.45 * open),
        };
        self.shut
            .iter()
            .map(|v| Vertex {
                pos: (self.hinge + turn * (Vec3::from_array(v.pos) - self.hinge)).to_array(),
                nrm: (turn * Vec3::from_array(v.nrm)).to_array(),
                col: v.col,
            })
            .collect()
    }
}

/// The panel as half-spaces in body space: a point is inside where all of them are >= 0.
fn planes(panel: Panel, at: Place) -> Vec<(Vec3, f32)> {
    let z = |d: f32| d + at.z0;
    let y = |h: f32| h - at.cg;
    let through = |n: Vec3, p: Vec3| (n, -n.dot(p));
    match panel {
        Panel::Door => {
            let mut v = vec![through(Vec3::NEG_X, Vec3::new(INBOARD, 0.0, 0.0))];
            for k in 0..DOOR.len() {
                let ((d0, h0), (d1, h1)) = (DOOR[k], DOOR[(k + 1) % DOOR.len()]);
                v.push(through(Vec3::new(0.0, d1 - d0, -(h1 - h0)), Vec3::new(0.0, y(h0), z(d0))));
            }
            v
        }
        Panel::Gate => vec![
            through(Vec3::X, Vec3::new(-GATE_HALF, 0.0, 0.0)),
            through(Vec3::NEG_X, Vec3::new(GATE_HALF, 0.0, 0.0)),
            through(Vec3::Y, Vec3::new(0.0, y(GATE_H.0), 0.0)),
            through(Vec3::NEG_Y, Vec3::new(0.0, y(GATE_H.1), 0.0)),
            // behind the line from the lower edge up to the roof
            through(Vec3::new(0.0, GATE_D.0 - GATE_D.1, GATE_H.1 - GATE_H.0).normalize(), Vec3::new(0.0, y(GATE_H.0), z(GATE_D.0))),
        ],
    }
}

fn hinge(panel: Panel, at: Place) -> Vec3 {
    match panel {
        Panel::Door => Vec3::new(-0.90, 0.0, 1.45 + at.z0),
        Panel::Gate => Vec3::new(0.0, 1.66 - at.cg, GATE_D.1 + 0.05 + at.z0),
    }
}

fn lerp(a: &Vertex, b: &Vertex, t: f32) -> Vertex {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Vertex {
        pos: std::array::from_fn(|i| l(a.pos[i], b.pos[i])),
        nrm: std::array::from_fn(|i| l(a.nrm[i], b.nrm[i])),
        // the material in w is the same at all three corners
        col: std::array::from_fn(|i| l(a.col[i], b.col[i])),
    }
}

/// Split a convex polygon by a plane: (where `side` >= 0, where it is < 0).
fn split(poly: &[Vertex], side: &dyn Fn(&Vertex) -> f32) -> (Vec<Vertex>, Vec<Vertex>) {
    let (mut inside, mut outside) = (Vec::new(), Vec::new());
    for i in 0..poly.len() {
        let (a, b) = (&poly[i], &poly[(i + 1) % poly.len()]);
        let (da, db) = (side(a), side(b));
        if da >= 0.0 { inside.push(*a) } else { outside.push(*a) }
        if (da >= 0.0) != (db >= 0.0) {
            let m = lerp(a, b, da / (da - db));
            inside.push(m);
            outside.push(m);
        }
    }
    (inside, outside)
}

/// The outline of a panel's outer face in body space, `open` of the way, for highlighting it.
pub fn outline(panel: Panel, at: Place, open: f32) -> Vec<Vec3> {
    let p = |x: f32, h: f32, d: f32| Vec3::new(x, h - at.cg, d + at.z0);
    let shut: Vec<Vec3> = match panel {
        Panel::Door => DOOR.iter().map(|&(d, h)| p(-0.99, h, d)).collect(),
        // round the back of the van, following the curve of the liftgate
        Panel::Gate => {
            let side = [(0.62, 5.05), (1.05, 5.10), (1.55, 4.93), (1.68, 4.68)];
            let left = side.iter().map(|&(h, d)| p(-GATE_HALF, h, d));
            left.chain(side.iter().rev().map(|&(h, d)| p(GATE_HALF, h, d))).collect()
        }
    };
    let verts = shut.iter().map(|q| Vertex { pos: q.to_array(), nrm: [0.0, 1.0, 0.0], col: [0.0; 4] }).collect();
    let part = PanelVerts { panel, first: 0, shut: verts, hinge: hinge(panel, at) };
    part.swung(open).iter().map(|v| Vec3::from_array(v.pos)).collect()
}

/// Cut a panel out of `mb`. None if the mesh has nothing in it.
pub fn cut(mb: &mut MeshBuilder, panel: Panel, at: Place) -> Option<PanelVerts> {
    let planes = planes(panel, at);
    let tris = std::mem::take(&mut mb.idx);
    let mut cut_tris: Vec<[Vertex; 3]> = Vec::new();
    for t in tris.chunks_exact(3) {
        let v = [mb.verts[t[0] as usize], mb.verts[t[1] as usize], mb.verts[t[2] as usize]];
        let dist = |(n, k): &(Vec3, f32), p: &Vertex| n.dot(Vec3::from_array(p.pos)) + k;
        // all three corners beyond one side: nothing to do
        if planes.iter().any(|pl| v.iter().all(|p| dist(pl, p) < 0.0)) {
            mb.idx.extend_from_slice(t);
            continue;
        }
        let mut rest: Vec<Vec<Vertex>> = Vec::new();
        let mut poly = v.to_vec();
        for pl in &planes {
            let (inside, outside) = split(&poly, &|p| dist(pl, p));
            rest.push(outside);
            poly = inside;
        }
        if poly.len() < 3 {
            // nothing of it is in the panel: keep the triangle whole
            mb.idx.extend_from_slice(t);
            continue;
        }
        for k in 1..poly.len() - 1 {
            cut_tris.push([poly[0], poly[k], poly[k + 1]]);
        }
        for r in rest.iter().filter(|r| r.len() >= 3) {
            let base = mb.verts.len() as u32;
            mb.verts.extend_from_slice(r);
            mb.idx.extend((1..r.len() as u32 - 1).flat_map(|k| [base, base + k, base + k + 1]));
        }
    }
    if cut_tris.is_empty() {
        return None;
    }
    let first = mb.verts.len();
    for t in cut_tris {
        let base = mb.verts.len() as u32;
        mb.verts.extend_from_slice(&t);
        mb.idx.extend([base, base + 1, base + 2]);
    }
    Some(PanelVerts { panel, first, shut: mb.verts[first..].to_vec(), hinge: hinge(panel, at) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(v: &[Vertex], idx: &[u32]) -> f32 {
        idx.chunks_exact(3)
            .map(|t| {
                let p = |i: u32| Vec3::from_array(v[i as usize].pos);
                (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).length() * 0.5
            })
            .sum()
    }

    fn quad(mb: &mut MeshBuilder, corners: [[f32; 3]; 4]) {
        let base = mb.verts.len() as u32;
        mb.verts.extend(corners.map(|pos| Vertex { pos, nrm: [-1.0, 0.0, 0.0], col: [0.0; 4] }));
        mb.idx.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }

    /// Cutting loses no surface; the door's rear edge swings out to the left and the liftgate's
    /// lower edge goes back and up.
    #[test]
    fn panels_are_cut_out_whole_and_swing_the_right_way() {
        let mut mb = MeshBuilder::default();
        // a left flank and a tail, each far larger than the panel in it
        quad(&mut mb, [[-0.9, 0.0, 0.0], [-0.9, 0.0, 5.0], [-0.9, 2.0, 5.0], [-0.9, 2.0, 0.0]]);
        quad(&mut mb, [[-1.0, 0.0, 5.0], [1.0, 0.0, 5.0], [1.0, 2.0, 5.0], [-1.0, 2.0, 5.0]]);
        let at = Place { z0: 0.0, cg: 0.0 };
        let whole = area(&mb.verts, &mb.idx);
        let door = cut(&mut mb, Panel::Door, at).expect("a door");
        let gate = cut(&mut mb, Panel::Gate, at).expect("a liftgate");
        assert!((area(&mb.verts, &mb.idx) - whole).abs() < 1e-2);
        for v in &door.shut {
            assert!((1.42..=2.53).contains(&v.pos[2]) && (0.32..=1.67).contains(&v.pos[1]), "{:?}", v.pos);
        }
        for v in &gate.shut {
            assert!(v.pos[0].abs() < 0.75 && v.pos[2] > 4.5, "{:?}", v.pos);
        }
        let open = door.swung(1.0);
        let rear = door.shut.iter().position(|v| v.pos[2] > 2.5).unwrap();
        assert!(open[rear].pos[0] < -1.5, "rear edge out: {:?}", open[rear].pos);
        let up = gate.swung(1.0);
        let low = gate.shut.iter().position(|v| v.pos[1] < 0.6).unwrap();
        assert!(up[low].pos[1] > 1.4 && up[low].pos[2] > 5.0, "lower edge up and back: {:?}", up[low].pos);
        assert!(door.swung(0.0).iter().zip(&door.shut).all(|(a, b)| Vec3::from_array(a.pos).distance(Vec3::from_array(b.pos)) < 1e-5));
    }
}
