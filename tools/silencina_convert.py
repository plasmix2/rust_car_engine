"""Convert the Sienna glb (already baked by flat.py) into the game's car mesh file.
Output: little-endian
  magic b'APXM', u32 version=2, f32 scale (metres per unit)
  u32 n_body_tris, then per tri: 9 i16 (times scale) (3 verts, authoring space x,h,d) + u8 class
  u32 n_wheel_tris, then per tri: 9 i16 (times scale) (wheel space, axle along x, metres) + u8 class
Authoring space: x = metres right of the centreline, h = metres above the road, d = metres behind the nose.
"""
import pickle, struct, sys, numpy as np
import fast_simplification as fs
import trimesh
parts = pickle.load(open(sys.argv[1], 'rb'))
out = sys.argv[2]

PAINT, HEAD, TAIL, CHROME, TRIM, DARK, CABIN, CABIN_DARK, RUBBER, RIM, PLATE, AMBER, MIRROR = range(13)
GLASS = 20  # + kind: 0 screen, 1 front side, 2 rear side, 3 rear

def cls(i, name, grp, v):
    lo, hi = v.min(0), v.max(0)
    p = name.split('_')
    part = p[1] if len(p) > 2 and p[0] == '' else ''
    # mirror glass: the door mirrors' flat face (87940 ..._24_) and the rear-view mirror (87810)
    if part == '87810' or (part == '87940' and p[3] == '24'): return MIRROR
    if grp in ('qiandadeng', 'deng2') or part in ('81110',) and grp != 'qianke.001': return HEAD
    if grp == 'buqiandeng' or part == '81210': return HEAD
    if grp in ('houchedeng', 'houdeng-bu') or part in ('81550', '81580'): return TAIL
    if part in ('81910', '89348'): return TAIL
    if part in ('75362', '75445', '75403', '90975', '67149', '69478', '74811', '63407'): return CHROME
    if name in ('chepai', 'chepai.001', '对象002'): return PLATE
    if name == 'Object026.001': return TAIL
    if part in ('68101', '68103', '68105', '56101', '62730') or grp == 'ke-boli' and part != '60117' or name in ('对象002.001', 'Object025', 'Object041', '_63210_08010_02_', 'Object048'):
        xm = 0.5 * (lo[0] + hi[0])
        if part == '56101' or (hi[0] < -0.6 and lo[1] > 1.0 and hi[0] - lo[0] > 0.8 and name != 'Object014'): return GLASS + 0
        if part == '68105' or lo[0] > 1.9: return GLASS + 3
        if xm < 0.0 and part == '68101': return GLASS + 1
        if lo[1] > 1.55: return GLASS + 2  # sunroof
        return GLASS + 2
    if part in ('60117', '68171', '87915', '87940') and name not in ('_87940_08260_10_', '_87940_08260_10_001'): return TRIM
    if name in ('_87940_08260_10_', '_87940_08260_10_001'): return PAINT
    if name in ('Object049',) or part in ('52751',): return TRIM
    if name in ('Object019',) or grp == 'chejia' or part in ('17430',) or name == 'Object037': return DARK
    if grp in ('neishi', 'seat', 'bashou') or part in ('84802', '74240', '84927', '67610', '67680', '84810', '67750', '68171') or name == 'Plane001': return CABIN
    if name in ('ding',): return PAINT
    if name == '_63200_08100_17_': return TRIM
    if grp == 'ke-bu': return TRIM
    return PAINT

DROP = lambda name, v: v[:, 1].max() < 0.02  # shadow planes on the ground

body, wheel = [], []
budget = {PAINT: 1.0, HEAD: 0.6, TAIL: 0.6, CHROME: 0.6, TRIM: 1.0, DARK: 0.5, CABIN: 0.5, MIRROR: 1.0, PLATE: 1.0, AMBER: 0.2}
from collections import Counter
cc = Counter()
for i, (name, grp, v, f) in enumerate(parts):
    if DROP(name, v): continue
    if grp == 'luntai1':
        wheel.append((name, v, f)); continue
    c = cls(i, name, grp, v)
    keep = budget.get(c, 0.15) if c < 20 else 0.15
    if len(f) > 200:
        tgt = max(120, int(len(f) * keep))
        if tgt < len(f):
            v, f = fs.simplify(v, f, target_reduction=1 - tgt / len(f))
    cc[c] += len(f)
    # the source winding flips from face to face: make each part consistent and outward facing
    tm = trimesh.Trimesh(v, f, process=True)
    trimesh.repair.fix_winding(tm)
    trimesh.repair.fix_inversion(tm, multibody=True)
    v, f = np.asarray(tm.vertices), np.asarray(tm.faces)
    body.append((c, v, f))
print('classes', dict(cc), 'total', sum(cc.values()))

# Paint seen through the side windows (the inner skin of the pillars and sills) reads as red
# bars across the glass: anything painted inboard of a side window becomes dark cabin trim.
G = 0.02
reach = {}
for c, v, f in body:
    if c < 20: continue
    for tri in v[f]:
        m = tri.mean(0)
        if abs(m[2]) < 0.5: continue
        lo, hi = tri.min(0), tri.max(0)
        for gx in range(int(lo[0] // G), int(hi[0] // G) + 1):
            for gy in range(int(lo[1] // G), int(hi[1] // G) + 1):
                k = (gx, gy, m[2] > 0)
                reach[k] = min(reach.get(k, 9.0), abs(m[2]))
kept = []
moved = 0
for c, v, f in body:
    if c != PAINT:
        kept.append((c, v, f)); continue
    mid = v[f].mean(1)
    inner = np.array([abs(m[2]) < reach.get((int(m[0] // G), int(m[1] // G), m[2] > 0), 0.0) - 0.015 for m in mid], bool)
    moved += int(inner.sum())
    if inner.any(): kept.append((CABIN_DARK, v, f[inner]))
    kept.append((c, v, f[~inner]))
body = kept

# Side windows are modelled as thick panes (and some as two overlapping sheets): every layer
# drawn as see-through glass stacks into bars. Keep only the outermost skin of each side window.
outer = {}
for c, v, f in body:
    if c < 20: continue
    for m in v[f].mean(1):
        if abs(m[2]) < 0.5: continue
        k = (int(m[0] // G), int(m[1] // G), m[2] > 0)
        outer[k] = max(outer.get(k, 0.0), abs(m[2]))
kept, dropped = [], 0
for c, v, f in body:
    if c < 20:
        kept.append((c, v, f)); continue
    mid = v[f].mean(1)
    tri = v[f]
    n = np.cross(tri[:, 1] - tri[:, 0], tri[:, 2] - tri[:, 0])
    n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
    side = np.abs(mid[:, 2]) >= 0.5
    deep = np.array([abs(m[2]) < outer.get((int(m[0] // G), int(m[1] // G), m[2] > 0), 0.0) - 0.006 for m in mid], bool)
    edge = side & (np.abs(n[:, 2]) < 0.35)  # the pane's rim, seen edge-on
    drop = side & (deep | edge)
    dropped += int(drop.sum())
    kept.append((c, v, f[~drop]))
body = kept
print('inner glass layers dropped:', dropped)
print('paint behind side glass made trim:', moved)

X0 = min(p[1][:, 0].min() for p in body)
def to_auth(v):  # model: x back (front = -x), y up, z left
    return np.stack([-v[:, 2], v[:, 1], v[:, 0] - X0], 1)

# the wheel: tyre rubber outside 0.27 m from the axle, the alloy inside
wtris = []
for name, v, f in wheel:
    if len(f) > 400:
        v, f = fs.simplify(v, f, target_reduction=1 - max(400, len(f) * 0.9) / len(f))
    t = v[f]
    r = np.hypot(t[:, :, 0], t[:, :, 1]).mean(1)
    for k, tri in enumerate(t):
        c = RUBBER if (r[k] > 0.262 and name.startswith('Obj3d66')) else RIM
        # axle z -> x, keeping handedness: (x, y, z) -> (z, y, -x)
        g = np.stack([tri[:, 2], tri[:, 1], -tri[:, 0]], 1)
        wtris.append((g, c))
        # and the same alloy face on the other side
        gm = g * np.array([-1, 1, 1]); wtris.append((gm[[0, 2, 1]], c))

Q = 6000.0
with open(out, 'wb') as o:
    o.write(b'APXM'); o.write(struct.pack('<If', 2, 1.0 / Q))
    n = sum(len(f) for _, _, f in body)
    o.write(struct.pack('<I', n))
    for c, v, f in body:
        a = np.round(to_auth(v)[f] * Q).astype('<i2')
        rec = np.zeros(len(f), dtype=[('p', '<i2', 9), ('c', 'u1')])
        rec['p'] = a.reshape(-1, 9); rec['c'] = c
        o.write(rec.tobytes())
    o.write(struct.pack('<I', len(wtris)))
    for g, c in wtris:
        o.write(np.round(g * Q).astype('<i2').tobytes()); o.write(struct.pack('<B', c))
print('nose at model x', X0, 'body tris', n, 'wheel tris', len(wtris))
