#!/usr/bin/env python3
"""Bakes the walking character into assets/characters/theo.bin.

The body is MakeHuman's base mesh, its targets, skeleton and skin weights, all CC0
(github.com/makehumancommunity/makehuman, LICENSE.ASSETS.md). Clothes, hair, eyes,
earbuds, phone and shoes are built here by hand.

    python3 tools/make_theo.py <folder with base.obj default.mhskel default_weights.mhw targets/> <out.bin>
"""
import json, struct, sys
import numpy as np

SRC, OUT = sys.argv[1], sys.argv[2]
# optional: a near-frontal photo of the face, to fit its shape and colour it from
FACE = sys.argv[sys.argv.index("--face") + 1] if "--face" in sys.argv else None
HEIGHT = 1.854  # 6 ft 1 in
rng = np.random.default_rng(7)

# ---------------------------------------------------------------- base mesh and shape
verts, faces, group = [], {}, None
for line in open(f"{SRC}/base.obj"):
    p = line.split()
    if not p:
        continue
    if p[0] == "v":
        verts.append([float(v) for v in p[1:4]])
    elif p[0] == "g":
        group = p[1]
    elif p[0] == "f":
        faces.setdefault(group, []).append([int(x.split("/")[0]) - 1 for x in p[1:]])
V = np.array(verts)

def target(name, w):
    for line in open(f"{SRC}/targets/{name}.target"):
        p = line.split()
        if len(p) == 4 and not line.startswith("#"):
            V[int(p[0])] += w * np.array([float(x) for x in p[1:]])

for name, w in [
    ("caucasian-male-young", 1.0),
    ("universal-male-young-averagemuscle-averageweight", 1.0),
    ("male-young-averagemuscle-averageweight-maxheight", 0.35),
    ("male-young-averagemuscle-averageweight-idealproportions", 0.5),
    ("head-oval", 0.45),
    ("nose-scale-vert-incr", 0.25),
    ("nose-volume-incr", 0.2),
    ("mouth-lowerlip-volume-incr", 0.35),
    ("chin-height-incr", 0.15),
    ("mouth-upperlip-volume-incr", 0.25),
    ("chin-width-incr", 0.15),
    ("l-eye-height2-incr", 0.4), ("r-eye-height2-incr", 0.4),
    ("l-eye-scale-incr", 0.15), ("r-eye-scale-incr", 0.15),
]:
    try:
        target(name, w)
    except FileNotFoundError:
        print("no target", name)

# the base mesh's fingers are straight and spread: curl them into a relaxed hand
_sk = json.load(open(f"{SRC}/default.mhskel"))
_w = json.load(open(f"{SRC}/default_weights.mhw"))["weights"]
_J = lambda b, e="head": V[_sk["joints"][_sk["bones"][b][e]]].mean(axis=0)
for side in "LR":
    wrist = _J(f"wrist.{side}")
    palm_n = np.cross(_J(f"finger2-1.{side}") - wrist, _J(f"finger5-1.{side}") - wrist)
    palm_n /= np.linalg.norm(palm_n)
    if palm_n[1] > 0:
        palm_n = -palm_n  # palms face down in the base pose
    for f in range(2, 6):
        for seg, ang in ((3, 0.35), (2, 0.45), (1, 0.22)):
            if side == "R":
                ang *= 2.2 if f == 5 else 1.6  # the hand that holds the phone closes further
            base = _J(f"finger{f}-{seg}.{side}")
            d = _J(f"finger{f}-{seg}.{side}", "tail") - base
            axis = np.cross(d / np.linalg.norm(d), palm_n)
            axis /= np.linalg.norm(axis)
            w = np.zeros(len(V))
            for k in range(seg, 4):
                for i, v in _w.get(f"finger{f}-{k}.{side}", []):
                    w[i] += v
            w = np.clip(w, 0, 1)
            m = w > 0
            th = (ang * w[m])[:, None]
            r = V[m] - base
            V[m] = base + r * np.cos(th) + np.cross(axis, r) * np.sin(th) + axis * (r @ axis)[:, None] * (1 - np.cos(th))

# to the game's frame: metres, y up, facing -z (so the character's left is -x)
V = V * np.array([-0.1, 0.1, -0.1])
body_ids = sorted({i for f in faces["body"] for i in f})
ground = V[body_ids, 1].min()
V[:, 1] -= ground
S = (HEIGHT - 0.03) / V[body_ids, 1].max()  # the shoe soles add the rest
V *= S

# ---------------------------------------------------------------- skeleton and weights
BONES = ["hips", "spine", "chest", "neck", "head", "clavL", "upperL", "foreL", "handL",
         "clavR", "upperR", "foreR", "handR", "thighL", "shinL", "footL", "thighR", "shinR", "footR"]
B = {n: i for i, n in enumerate(BONES)}
skel = json.load(open(f"{SRC}/default.mhskel"))
mhw = json.load(open(f"{SRC}/default_weights.mhw"))["weights"]

def joint(bone, end="head"):
    return V[skel["joints"][skel["bones"][bone][end]]].mean(axis=0)

REST = np.array([joint(n) for n in [
    "spine05", "spine04", "spine02", "neck01", "head",
    "clavicle.L", "upperarm01.L", "lowerarm01.L", "wrist.L",
    "clavicle.R", "upperarm01.R", "lowerarm01.R", "wrist.R",
    "upperleg01.L", "lowerleg01.L", "foot.L", "upperleg01.R", "lowerleg01.R", "foot.R"]])

def mine(name):
    side = "R" if name.endswith(".R") else "L"
    n = name.split(".")[0]
    if n in ("root", "pelvis"): return B["hips"]
    if n in ("spine05", "spine04"): return B["spine"]
    if n.startswith("spine") or n.startswith("breast"): return B["chest"]
    if n.startswith("neck"): return B["neck"]
    if n in ("clavicle", "shoulder01"): return B["clav" + side]
    if n.startswith("upperarm"): return B["upper" + side]
    if n.startswith("lowerarm"): return B["fore" + side]
    if n.startswith(("wrist", "finger", "metacarpal")): return B["hand" + side]
    if n.startswith("upperleg"): return B["thigh" + side]
    if n.startswith("lowerleg"): return B["shin" + side]
    if n.startswith(("foot", "toe")): return B["foot" + side]
    return B["head"]

W = np.zeros((len(V), len(BONES)))
for name, lst in mhw.items():
    for i, w in lst:
        W[i, mine(name)] += w
W[W.sum(1) == 0, B["hips"]] = 1
W /= W.sum(1, keepdims=True)

# ---------------------------------------------------------------- subdivide the skin once (Catmull-Clark)
def catmull(P, A, quads):
    """P positions, A per-vertex attributes, quads (n,4) -> finer mesh."""
    n, nf = len(P), len(quads)
    edges = np.sort(np.stack([quads, np.roll(quads, -1, 1)], 2).reshape(-1, 2), 1)
    E, inv = np.unique(edges, axis=0, return_inverse=True)
    inv = inv.reshape(nf, 4)
    ne = len(E)
    FP, FA = P[quads].mean(1), A[quads].mean(1)
    esum = P[E[:, 0]] + P[E[:, 1]]
    ef, ec = np.zeros((ne, 3)), np.zeros(ne)
    for k in range(4):
        np.add.at(ef, inv[:, k], FP)
        np.add.at(ec, inv[:, k], 1)
    EP = np.where((ec == 2)[:, None], (esum + ef) / 4, esum / 2)
    EA = (A[E[:, 0]] + A[E[:, 1]]) / 2
    F, R, val, nfc = np.zeros((n, 3)), np.zeros((n, 3)), np.zeros(n), np.zeros(n)
    for k in range(4):
        np.add.at(F, quads[:, k], FP)
        np.add.at(nfc, quads[:, k], 1)
    for k in range(2):
        np.add.at(R, E[:, k], esum / 2)
        np.add.at(val, E[:, k], 1)
    val = np.maximum(val, 1)
    VP = (F / np.maximum(nfc, 1)[:, None] + 2 * R / val[:, None] + (val - 3)[:, None] * P) / val[:, None]
    border = np.zeros(n, bool)
    border[E[ec == 1].ravel()] = True
    VP[border] = P[border]
    P2 = np.vstack([VP, EP, FP])
    A2 = np.vstack([A, EA, FA])
    out = []
    for k in range(4):
        out.append(np.stack([quads[:, k], n + inv[:, k], n + ne + np.arange(nf), n + inv[:, (k - 1) % 4]], 1))
    return P2, A2, np.vstack(out)

remap = -np.ones(len(V), int)
remap[body_ids] = np.arange(len(body_ids))
Q = remap[np.array(faces["body"])]
P, A, Q = catmull(V[body_ids], W[body_ids], Q)

# ---------------------------------------------------------------- fit the face to a photo
# (mm right of centre towards his right, mm above (eyes - 30)) on the mesh  ->  pixel in the photo
MARKS = [
    ((43, 27), (221, 405)), ((20, 23.5), (289, 398)), ((30, 28), (261, 398)),
    ((-20, 23.5), (393, 377)), ((-43, 27), (468, 354)), ((-30, 28), (431, 361)),
    ((0, -12), (350, 503)), ((16, -13), (305, 513)), ((-16, -13), (410, 497)), ((0, -22), (363, 525)),
    ((0, 27), (338, 370)), ((24, -42), (302, 592)), ((-24, -42), (450, 570)), ((0, -35), (370, 560)),
    ((0, -40), (372, 582)), ((0, -52), (372, 616)), ((0, -92), (397, 685)),
    ((64, -42), (238, 550)), ((-64, -42), (542, 560)), ((74, 27), (190, 403)), ((-74, 27), (558, 357)),
    ((-12, 40), (373, 302)), ((-50, 40), (508, 305)),
]
EYE_Y = V[sorted({i for f in faces["helper-l-eye"] for i in f}), 1].mean()
base_y = EYE_Y - 0.03

def mark3(m):
    x, y = m[0] / 1000, base_y + m[1] / 1000
    head_v = P[(P[:, 1] > base_y - 0.12) & (P[:, 2] < 0.0)]
    if abs(m[0]) >= 60:  # outline points: the widest skin at that height, ahead of the ear
        q = head_v[(np.abs(head_v[:, 1] - y) < 0.004) & (head_v[:, 2] < -0.075)]
        return q[(np.sign(x) * q[:, 0]).argmax()]
    near = head_v[(np.abs(head_v[:, 0] - x) < 0.004) & (np.abs(head_v[:, 1] - y) < 0.004)]
    return np.array([x, y, near[:, 2].min()])

X3 = np.array([mark3(m) for m, _ in MARKS])
UV = np.array([u for _, u in MARKS], float)
CENTRE = np.array([0, base_y, X3[:, 2].mean()])
DIST = 0.55  # arm's length

def rot(r):
    th = np.linalg.norm(r)
    if th < 1e-9:
        return np.eye(3)
    k = r / th
    K = np.array([[0, -k[2], k[1]], [k[2], 0, -k[0]], [-k[1], k[0], 0]])
    return np.eye(3) + np.sin(th) * K + (1 - np.cos(th)) * K @ K

def project(X, q):
    """camera in front of the face looking +z; image x runs towards his left (-x)"""
    c = (X - CENTRE) @ rot(q[:3]).T
    c = c * [-1, -1, 1] + [q[3], q[4], DIST]
    return q[5] * c[:, :2] / c[:, 2:3] + [368, 396]

def fit(X):
    q = np.array([0, 0, 0, 0, 0, 2000.0])
    w = np.ones(len(X))
    w[[17, 18, 19, 20]] = 0.4
    res = lambda q: np.concatenate([((project(X, q) - UV) * w[:, None]).ravel(), q[:3] * 40])
    lam = 1e-2
    for _ in range(200):
        r = res(q)
        J = np.stack([(res(q + e) - r) / 1e-5 for e in np.eye(6) * 1e-5], 1)
        step = np.linalg.solve(J.T @ J + lam * np.diag(np.diag(J.T @ J)), -J.T @ r)
        if (res(q + step) ** 2).sum() < (r ** 2).sum():
            q += step; lam *= 0.5
        else:
            lam *= 3
    return q

TEX = P.copy()  # where each skin vertex lands on the photo's face
cam = None
if FACE:
    cam = fit(X3)
    R = rot(cam[:3])
    c = (X3 - CENTRE) @ R.T * [-1, -1, 1] + [cam[3], cam[4], DIST]
    want = (UV - [368, 396]) / cam[5] * c[:, 2:3]
    dc = np.zeros_like(c)
    dc[:, :2] = want - c[:, :2]
    D = (dc * [-1, -1, 1]) @ R
    D[:, 2] = 0
    # the geometry keeps a symmetrical version of the change; the colour is looked up exactly
    Ds = D.copy()
    for i, (m, _) in enumerate(MARKS):
        j = [k for k, (n, _) in enumerate(MARKS) if n == (-m[0], m[1])]
        if j:
            Ds[i] = (D[i] + D[j[0]] * [-1, 1, 1]) / 2
    anchors = np.array([[0, base_y + 0.03, 0.06], [0, base_y + 0.14, -0.05], [0.08, base_y + 0.03, 0.01],
                        [-0.08, base_y + 0.03, 0.01], [0, base_y - 0.17, -0.06], [0.06, base_y - 0.12, 0.0],
                        [-0.06, base_y - 0.12, 0.0], [0, base_y + 0.11, -0.12]])
    K = np.vstack([X3, anchors])
    kern = lambda a, b: np.exp(-((a[:, None] - b[None]) ** 2).sum(2) / (2 * 0.022 ** 2))
    G = kern(K, K) + 0.03 * np.eye(len(K))
    ws = np.linalg.solve(G, np.vstack([Ds, anchors * 0]))
    we = np.linalg.solve(G, np.vstack([D, anchors * 0]))
    def warp(X, w):
        fade = np.clip((X[:, 1] - (base_y - 0.16)) / 0.05, 0, 1)[:, None]
        out = X.copy()
        m = X[:, 1] > base_y - 0.17
        out[m] += (kern(X[m], K) @ w) * fade[m]
        return out
    TEX = warp(P, we)
    P = warp(P, ws)
    V = warp(V, ws)
    def rounder(X):
        """his face is broader and shorter than the fit comes out"""
        eye = base_y + 0.03
        X = X.copy()
        wide = np.clip((X[:, 1] - (base_y - 0.12)) / 0.07, 0, 1)
        short = np.clip((X[:, 1] - (base_y - 0.19)) / 0.09, 0, 1)
        X[:, 1] += 0.065 * np.clip(eye - X[:, 1], 0, 0.11) * short
        X[:, 0] *= 1 + 0.055 * wide
        return X
    P, V = rounder(P), rounder(V)
    print("fit error px", np.abs(project(warp(X3, we), cam) - UV).mean())
    if "--cam" in sys.argv:
        json.dump(dict(R=R.tolist(), eye_y=float(EYE_Y)), open(sys.argv[sys.argv.index("--cam") + 1], "w"))

def normals(P, T):
    n = np.zeros_like(P)
    fn = np.cross(P[T[:, 1]] - P[T[:, 0]], P[T[:, 2]] - P[T[:, 0]])
    for k in range(3):
        np.add.at(n, T[:, k], fn)
    return n / np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-9)

def tris(q):
    return np.vstack([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])

T = tris(Q)
N = normals(P, T)
# make sure normals point outwards
if (N[:, 1] * (P[:, 1] > P[:, 1].max() - 0.01)).sum() < 0:
    T = T[:, ::-1]
    N = -N

# ---------------------------------------------------------------- face landmarks
def cent(g):
    return V[sorted({i for f in faces[g] for i in f})].mean(0)

eyes = [cent("helper-l-eye"), cent("helper-r-eye")]
eye_r = np.linalg.norm(V[sorted({i for f in faces["helper-l-eye"] for i in f})] - eyes[0], axis=1).mean()
EY = (eyes[0][1] + eyes[1][1]) / 2
EZ = (eyes[0][2] + eyes[1][2]) / 2
mouth_y = (cent("helper-upper-teeth")[1] + cent("helper-lower-teeth")[1]) / 2
dom = A.argmax(1)
is_head = (dom == B["head"]) | ((dom == B["neck"]) & (P[:, 1] > EY - 0.09))
front = lambda m: P[m, 2].min()
# nose tip, lips: the front-most skin in narrow bands down the middle
mid = is_head & (np.abs(P[:, 0]) < 0.006)
band = lambda lo, hi: mid & (P[:, 1] > lo) & (P[:, 1] < hi)
nose = P[np.where(band(EY - 0.07, EY - 0.015))[0]]
nose = nose[nose[:, 2].argmin()]
lipz = front(band(mouth_y - 0.008, mouth_y + 0.008))
top_y = P[:, 1].max()
print("eye", EY, EZ, "mouth", mouth_y, lipz, "nose", nose, "top", top_y)

# ---------------------------------------------------------------- colours and clothes
lin = lambda r, g, b: (np.array([r, g, b]) / 255.0) ** 2.2
SKIN, PINK, LIP, STUBBLE = lin(226, 174, 148), lin(212, 126, 116), lin(186, 100, 100), lin(110, 82, 68)
HAIR_D, HAIR_L, SCALP = lin(29, 22, 18), lin(84, 66, 52), lin(32, 25, 20)
POLO, TROUSER, SOCK, HOOD = lin(30, 39, 62), lin(72, 63, 57), lin(24, 22, 22), lin(27, 26, 27)
SHOE, SOLE = lin(30, 29, 30), lin(214, 205, 188)

def noise(p, s):
    q = np.floor(p / s).astype(np.int64)
    h = (q[..., 0] * 73856093) ^ (q[..., 1] * 19349663) ^ (q[..., 2] * 83492791)
    return ((h % 1009) / 1009.0)

def blend(c, col, w):
    w = np.clip(w, 0, 1)[:, None]
    return c * (1 - w) + col * w

x, y, z = P[:, 0], P[:, 1], P[:, 2]
C = np.tile(SKIN, (len(P), 1))
C *= (0.95 + 0.1 * noise(P, 0.004))[:, None]

def blob(cx, cy, cz, rx, ry, rz):
    d = ((x - cx) / rx) ** 2 + ((y - cy) / ry) ** 2 + ((z - cz) / rz) ** 2
    return np.clip(1.6 * (1 - d), 0, 1)

# rosy cheeks and nose, lips
for s in (-1, 1):
    C = blend(C, PINK, blob(s * 0.042, EY - 0.042, EZ + 0.01, 0.028, 0.026, 0.05) * 0.5)
C = blend(C, PINK, blob(0, nose[1], nose[2], 0.02, 0.018, 0.02) * 0.45)
face_front = is_head & (z < lipz + 0.035)
lip_w = blob(0, mouth_y, lipz + 0.008, 0.028, 0.0115, 0.022) * face_front
C = blend(C, LIP, lip_w * 1.3)
C = blend(C, LIP * 0.35, blob(0, mouth_y, lipz + 0.008, 0.024, 0.0022, 0.022) * face_front)
# stubble over chin and jaw
jaw = is_head & (y < mouth_y - 0.008) & (y > mouth_y - 0.075) & (z < EZ + 0.075)
C = blend(C, STUBBLE, jaw * (0.55 + 0.15 * noise(P, 0.003)) * (lip_w < 0.2) * np.clip((z < EZ + 0.04) * 1.0 + 0.4, 0, 1))
lipup = is_head & (np.abs(x) < 0.033) & (y > mouth_y + 0.008) & (y < nose[1] - 0.006) & (z < lipz + 0.03)
C = blend(C, STUBBLE, lipup * 0.6)

# scalp: where hair grows. zr = behind the eyes, m
zr = z - EZ
def hairline(zr):
    return EY + np.interp(zr, [-0.03, 0.02, 0.04, 0.055, 0.075, 0.09, 0.13], [0.052, 0.05, 0.03, -0.012, 0.012, -0.035, -0.055])
ear = (np.abs(x) > 0.066) & (y < EY + 0.028) & (y > EY - 0.055) & (zr > 0.055) & (zr < 0.125)
scalp = is_head & (y > hairline(zr)) & ~ear
C[scalp] = SCALP

P2 = P.copy()
P2[scalp] += N[scalp] * 0.004

def arm_t(side):
    """how far down the arm each vertex is: 0 shoulder, 1 elbow, 2 wrist"""
    s, e, w = REST[B["upper" + side]], REST[B["fore" + side]], REST[B["hand" + side]]
    t1 = (P - s) @ (e - s) / ((e - s) @ (e - s))
    t2 = (P - e) @ (w - e) / ((w - e) @ (w - e))
    return np.where(t1 < 1, t1, 1 + t2)

aL = A[:, [B["upperL"], B["foreL"], B["handL"]]].sum(1)
aR = A[:, [B["upperR"], B["foreR"], B["handR"]]].sum(1)
TL, TR = arm_t("L"), arm_t("R")
sleeve = ((aL > 0.4) & (TL < 1.93)) | ((aR > 0.4) & (TR < 1.93))
arm = (aL > 0.4) | (aR > 0.4)
hip_y = REST[B["thighL"], 1]
waist = hip_y + 0.085
neck_y = REST[B["neck"], 1]
# neckline: lower at the front (polo collar, open), higher behind
neckline = neck_y + np.clip((z - REST[B["neck"], 2]) * 0.6, -0.045, 0.03) + np.abs(x) * 0.1
near = ~arm & (np.abs(y - neckline) < 0.007) & (dom != B["head"])
P[near, 1] = neckline[near]
y = P[:, 1]
torso = ~arm & (y > waist - 0.06) & (y <= neckline + 1e-6) & (dom != B["head"])
legs = ~arm & ~torso & (y <= waist) & (y > 0.135)
legs &= (dom != B["handL"]) & (dom != B["handR"])

# the open shirt jacket: polo shows down the middle of the front
fz = REST[B["chest"], 2]
open_w = np.interp(y, [waist, neck_y - 0.2, neck_y], [0.07, 0.062, 0.048])
edge_ = torso & (z < fz - 0.02) & (np.abs(np.abs(x) - open_w) < 0.006)
P[edge_, 0] = np.sign(P[edge_, 0]) * open_w[edge_]
x = P[:, 0]
polo = torso & (np.abs(x) < open_w - 1e-4) & (z < fz - 0.02)
jacket = (torso & ~polo) | sleeve

def plaid(u, v):
    base = np.tile(lin(62, 48, 44), (len(u), 1))
    for coord in (u, v):
        f = np.mod(coord / 0.085, 1.0)
        base = blend(base, lin(112, 96, 88), ((f > 0.05) & (f < 0.32)) * 0.55)
        base = blend(base, lin(24, 21, 22), ((f > 0.52) & (f < 0.74)) * 0.65)
        base = blend(base, lin(140, 118, 108), ((f > 0.84) & (f < 0.89)) * 0.5)
    return base

u = np.where(np.abs(N[:, 0]) > 0.7, z, x)
C[jacket] = plaid(u[jacket], y[jacket]) * (0.9 + 0.2 * noise(P[jacket], 0.006))[:, None]
C[polo] = POLO * (0.9 + 0.2 * noise(P[polo], 0.004))[:, None]
C[torso & (np.abs(np.abs(x) - open_w) < 0.012) & (z < fz - 0.02)] = lin(28, 24, 24)  # zip edge
C[polo & (np.abs(x) < 0.006) & (y > neck_y - 0.2)] = POLO * 0.45                       # placket

# cloth hangs over the muscles: relax it before pushing it off the skin
edges = np.unique(np.sort(np.vstack([T[:, [0, 1]], T[:, [1, 2]], T[:, [2, 0]]]), axis=1), axis=0)
def relax(mask, times):
    for _ in range(times):
        acc, cnt = np.zeros_like(P2), np.zeros(len(P2))
        for a_, b_ in ((0, 1), (1, 0)):
            np.add.at(acc, edges[:, a_], P2[edges[:, b_]])
            np.add.at(cnt, edges[:, a_], 1)
        P2[mask] += 0.6 * (acc[mask] / np.maximum(cnt[mask], 1)[:, None] - P2[mask])
relax(torso & ~polo, 30)
relax(sleeve, 8)
N = normals(P2, T)

# push the cloth off the skin
off = np.zeros(len(P))
off[torso] = np.interp(y[torso], [neck_y - 0.2, neck_y - 0.09, neck_y], [0.026, 0.013, 0.008])
off[polo] = 0.007
off[sleeve] = np.where(aL > aR, np.interp(TL, [0.0, 0.6], [0.008, 0.017]), np.interp(TR, [0.0, 0.6], [0.008, 0.017]))[sleeve]
hem = jacket & ~arm & (y < waist)
off[hem] = 0.032
off *= np.clip((neckline - y) / 0.035, 0.0, 1.0) * (~arm) + arm
P2[jacket | polo] += N[jacket | polo] * off[jacket | polo][:, None]

# trousers: round each leg out into a loose tube
for side in "LR":
    hip, knee, ankle = REST[B["thigh" + side]], REST[B["shin" + side]], REST[B["foot" + side]]
    m = legs & ((x < 0) == (side == "L"))
    cy = P2[m, 1]
    cx = np.interp(cy, [ankle[1], knee[1], hip[1]], [ankle[0], knee[0], hip[0]])
    cz = np.interp(cy, [ankle[1], knee[1], hip[1]], [ankle[2] + 0.005, knee[2] + 0.012, hip[2]])
    d = P2[m][:, [0, 2]] - np.stack([cx, cz], 1)
    r = np.linalg.norm(d, axis=1)
    want = np.interp(cy, [0.14, knee[1], hip[1] - 0.12, hip[1]], [0.07, 0.074, 0.092, 0.0])
    fold = 0.0035 * np.sin(cy * 95 + d[:, 0] * 60) * np.exp(-((cy - knee[1]) / 0.09) ** 2) \
         + 0.004 * np.sin(cy * 120) * np.exp(-((cy - 0.2) / 0.07) ** 2)
    nr = np.maximum(r + 0.007, want) + fold
    P2[m, 0] = cx + d[:, 0] / np.maximum(r, 1e-6) * nr
    P2[m, 2] = cz + d[:, 1] / np.maximum(r, 1e-6) * nr
pants = legs | (torso & (y < waist - 0.045))
C[pants] = TROUSER * (0.88 + 0.22 * noise(P[pants], 0.005))[:, None]
C[pants & (y > waist - 0.03)] = TROUSER * 0.5  # belt line
socks = (y <= 0.135) & ~arm
C[socks] = SOCK
P2[socks] += N[socks] * 0.004

# the feet go inside shoes, so drop their skin
foot = (y < 0.085) & ~arm
T = T[~foot[T].all(1)]
N2 = normals(P2, T)
N2[np.linalg.norm(N2, axis=1) < 0.5] = [0, 1, 0]

# ---------------------------------------------------------------- hand-built pieces
class Mesh:
    def __init__(self):
        self.p, self.n, self.c, self.t = [], [], [], []
        self.count = 0

    def add(self, p, t, c, n=None):
        p = np.asarray(p, float)
        t = np.asarray(t, int)
        n = normals(p, t) if n is None else np.array(n, float)
        n[np.linalg.norm(n, axis=1) < 0.5] = [0, 1, 0]
        c = np.broadcast_to(c, p.shape).copy()
        self.p.append(p); self.n.append(n); self.c.append(c); self.t.append(t + self.count)
        self.count += len(p)

    def grid(self, rows, c, closed=True):
        """rows: (R, S, 3) rings; faces wound outward"""
        R, S, _ = rows.shape
        t = []
        for i in range(R - 1):
            for j in range(S if closed else S - 1):
                a, b = i * S + j, i * S + (j + 1) % S
                t += [[a, b, b + S], [a, b + S, a + S]]
        p = rows.reshape(-1, 3)
        t = np.array(t)
        n = normals(p, t)
        centre = np.repeat(rows.mean(1), S, 0)
        if ((p - centre) * n).sum() < 0:
            t = t[:, ::-1]
            n = -n
        self.add(p, t, c, n)

    def ribbon(self, pts, nrm, width, tone):
        """a flat lock of hair; colour carries (across, along, tone) for the hair material"""
        pts = np.asarray(pts)
        d = np.gradient(pts, axis=0)
        side = np.cross(d, nrm)
        side /= np.maximum(np.linalg.norm(side, axis=1, keepdims=True), 1e-9)
        v = np.linspace(0, 1, len(pts))
        half = (width / 2 * np.minimum(1, 0.55 + 2 * v) * (1 - 0.55 * v ** 2))[:, None]
        p = np.stack([pts - side * half, pts + side * half], 1).reshape(-1, 3)
        c = np.stack([np.stack([np.zeros_like(v), v, np.full_like(v, tone)], 1), np.stack([np.ones_like(v), v, np.full_like(v, tone)], 1)], 1).reshape(-1, 3)
        t = []
        for i in range(len(pts) - 1):
            a = 2 * i
            t += [[a, a + 1, a + 3], [a, a + 3, a + 2]]
        # both faces are lit as the outside of the head
        hair.add(p, t, c, np.tile(nrm, (len(p), 1)))
        hair.add(p, np.array(t)[:, ::-1], c, np.tile(nrm, (len(p), 1)))

    def ball(self, centre, radii, colf, rings=14, segs=20):
        th = np.linspace(0.02, np.pi - 0.02, rings)[:, None]
        ph = np.linspace(0, 2 * np.pi, segs, endpoint=False)[None, :]
        d = np.stack([np.sin(th) * np.cos(ph), np.cos(th) * np.ones_like(ph), np.sin(th) * np.sin(ph)], 2)
        rows = centre + d * np.array(radii)
        col = colf(d.reshape(-1, 3)) if callable(colf) else colf
        self.grid(rows, col)

    def strand(self, pts, r0, r1, col, sides=3):
        pts = np.asarray(pts)
        d = np.gradient(pts, axis=0)
        d /= np.maximum(np.linalg.norm(d, axis=1, keepdims=True), 1e-9)
        ref = np.array([0.37, 0.61, 0.70])
        a = np.cross(d, ref); a /= np.maximum(np.linalg.norm(a, axis=1, keepdims=True), 1e-9)
        b = np.cross(d, a)
        rad = np.linspace(r0, r1, len(pts))[:, None]
        rows = np.stack([pts + rad * (np.cos(k * 2 * np.pi / sides) * a + np.sin(k * 2 * np.pi / sides) * b) for k in range(sides)], 1)
        self.grid(rows, col)

parts = {k: Mesh() for k in ("head", "hair", "chest", "footL", "footR", "handR")}
head = parts["head"]
hair = parts["hair"]

def unit(v):
    return v / np.maximum(np.linalg.norm(v), 1e-9)

# eyes: white, blue-grey iris with a darker rim, pupil
def eye(e):
    ang = [0.0, 0.07, 0.125, 0.135, 0.24, 0.34, 0.40, 0.41, 0.455, 0.47, 0.7, 1.0, 1.4, 1.9, 2.5, 3.1]
    col = [lin(14, 12, 12)] * 3 + [lin(80, 92, 100), lin(112, 126, 134), lin(98, 112, 122), lin(70, 82, 92), lin(44, 50, 56), lin(44, 50, 56), lin(150, 134, 130)] + [lin(160, 142, 136)] * 6
    ph = np.linspace(0, 2 * np.pi, 28, endpoint=False)
    rows = np.array([[e + eye_r * 0.98 * np.array([np.sin(a) * np.cos(q), np.sin(a) * np.sin(q), -np.cos(a)]) for q in ph] for a in ang])
    head.grid(rows, np.repeat(np.array(col), len(ph), 0))
    # the light caught in each eye
    head.ball(e + np.array([-0.0022, 0.0018, -eye_r * 1.02]), [0.0012] * 3, lin(245, 248, 252), 6, 8)
for e in eyes:
    eye(e + [0, 0, -0.0006])

def lower_lids(q):
    """bring the upper lids down a little, so he is not staring"""
    q = q.copy()
    for e in eyes:
        w = np.clip(1 - ((q[:, 0] - e[0]) / 0.019) ** 2, 0, 1) * np.clip(1 - np.abs(q[:, 1] - (e[1] + 0.0065)) / 0.0075, 0, 1)
        q[:, 1] -= 0.0020 * w * (q[:, 2] < e[2] - 0.002)
    return q

# eyelashes: MakeHuman's own lash strips, dark
for g in faces:
    if "eyelashes" in g and np.mean([V[i][1] for f in faces[g] for i in f]) > EY:
        ids = sorted({i for f in faces[g] for i in f})
        mp = {v: k for k, v in enumerate(ids)}
        q = np.array([[mp[i] for i in f] for f in faces[g]])
        t = tris(q)
        lv = V[ids]
        lid = np.array([0, EY, lv[:, 2].max()])
        lv = lv + (lv - [np.sign(lv[:, 0].mean()) * eyes[1][0], EY, lv[:, 2].max()]) * [0, -0.6, -0.6]
        lv = lower_lids(lv)
        t = t[(np.abs(np.abs(lv[t][:, :, 0].mean(1)) - abs(eyes[0][0])) < 0.0135)]
        head.add(lv, t, lin(36, 26, 21))
        head.add(lv, t[:, ::-1], lin(36, 26, 21))

# nearest skin, for laying hairs onto the face
face_pts = P2[is_head]
face_nrm = N2[is_head]
def on_skin(px, py, lift):
    m = (np.abs(face_pts[:, 0] - px) < 0.006) & (np.abs(face_pts[:, 1] - py) < 0.006) & (face_pts[:, 2] < EZ + 0.06)
    if not m.any():
        d = (face_pts[:, 0] - px) ** 2 + (face_pts[:, 1] - py) ** 2 + np.maximum(face_pts[:, 2] - EZ - 0.04, 0)
        i = d.argmin()
    else:
        idx = np.where(m)[0]
        i = idx[face_pts[idx, 2].argmin()]
    return np.array([px, py, face_pts[i, 2] - lift])

# the face gets its own, much finer mesh: it only turns with the head
def linear_split(T, *attrs):
    e = np.sort(np.stack([T, np.roll(T, -1, 1)], 2).reshape(-1, 2), 1)
    E, inv = np.unique(e, axis=0, return_inverse=True)
    inv = inv.reshape(-1, 3) + len(attrs[0])
    attrs = [np.vstack([a, (a[E[:, 0]] + a[E[:, 1]]) / 2]) for a in attrs]
    a, b, c = T.T
    ab, bc, ca = inv.T
    T = np.concatenate([np.stack(t, 1) for t in ((a, ab, ca), (ab, b, bc), (ca, bc, c), (ab, bc, ca))])
    return (T, *attrs)

rigid = A[:, B["head"]] > 0.93
inface = rigid & (z < EZ + 0.05) & (np.abs(x) < 0.068) & (y < EY + 0.062) & (y > base_y - 0.115)
ft = inface[T].all(1)
ids, loc = np.unique(T[ft], return_inverse=True)
T = T[~ft]
FT, FP, FN, FC, FX = loc.reshape(-1, 3), P2[ids], N2[ids], C[ids], TEX[ids]
cen = FP[FT].mean(1)
fine = (np.abs(cen[:, 0]) < 0.058) & (cen[:, 1] > mouth_y - 0.014) & (cen[:, 1] < EY + 0.032) & (cen[:, 2] < EZ + 0.02)
T2, FP, FN, FC, FX = linear_split(FT[fine], FP, FN, FC, FX)
FT = np.vstack([FT[~fine], T2])
cen = FP[FT].mean(1)
ax_ = np.abs(cen[:, 0])
brow = (ax_ < 0.062) & (np.abs(cen[:, 1] - EY - 0.019) < 0.011) & (cen[:, 2] < EZ + 0.03)
lips_ = (ax_ < 0.032) & (np.abs(cen[:, 1] - mouth_y) < 0.022) & (cen[:, 2] < lipz + 0.03)
fine = brow | lips_
T2, FP, FN, FC, FX = linear_split(FT[fine], FP, FN, FC, FX)
FT = np.vstack([FT[~fine], T2])
# soften the shading: a face lit facet by facet looks carved
_e = np.unique(np.sort(np.vstack([FT[:, [0, 1]], FT[:, [1, 2]], FT[:, [2, 0]]]), axis=1), axis=0)
for _ in range(14):
    acc = FN.copy()
    np.add.at(acc, _e[:, 0], FN[_e[:, 1]])
    np.add.at(acc, _e[:, 1], FN[_e[:, 0]])
    FN = acc / np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9)
FN /= np.linalg.norm(FN, axis=1, keepdims=True)

if FACE:
    from PIL import Image, ImageDraw, ImageFilter
    img = Image.open(FACE).convert("RGB")
    px = (np.asarray(img.filter(ImageFilter.GaussianBlur(0.5)), float) / 255) ** 2.2
    H, Wd = px.shape[:2]
    Z = lambda pts: [(150 + a / 3, 230 + b / 3) for a, b in pts]  # read off a 3x crop
    def mask(pts, blur):
        m = Image.new("L", (Wd, H), 0)
        ImageDraw.Draw(m).polygon(Z(pts), fill=255)
        return np.asarray(m.filter(ImageFilter.GaussianBlur(blur)), float) / 255
    face_m = mask([(150, 470), (150, 640), (230, 850), (330, 990), (470, 1170), (600, 1290), (740, 1345), (890, 1270), (1040, 1120),
                   (1140, 960), (1200, 740), (1200, 420), (1130, 190), (930, 115), (800, 140), (660, 200), (520, 310), (330, 330), (200, 420)], 7)
    def look(q):
        u = np.clip(q[:, 0], 0, Wd - 1.001); v = np.clip(q[:, 1], 0, H - 1.001)
        i, j = v.astype(int), u.astype(int)
        fv, fu = (v - i)[:, None], (u - j)[:, None]
        rgb = (px[i, j] * (1 - fu) + px[i, j + 1] * fu) * (1 - fv) + (px[i + 1, j] * (1 - fu) + px[i + 1, j + 1] * fu) * fv
        return rgb, face_m[i, j]
    src = FX.copy()
    # both eyes from the side the photo shows clearly
    for e in eyes:
        pass
    rgb, m = look(project(src, cam))
    flip = src * [-1, 1, 1]
    other = look(project(flip, cam))[0]
    r_ = np.sqrt(((src[:, 0] - eyes[1][0] if eyes[1][0] > 0 else src[:, 0] - eyes[0][0]) / 0.028) ** 2 + ((src[:, 1] - EY) / 0.018) ** 2)
    fw = np.clip((1.4 - r_) / 0.6, 0, 1)[:, None]
    rgb = rgb * (1 - fw) + other * fw
    cheek = np.median(look(np.array([[490, 455], [500, 470], [225, 470], [235, 485], [345, 340]], float))[0], axis=0)
    rgb = np.clip(rgb * (SKIN / cheek) ** 0.75, 0, 1)
    camdir = rot(cam[:3]).T @ np.array([0, 0, -1.0])
    w = np.clip((FN @ camdir - 0.2) / 0.35, 0, 1) * np.clip((m - 0.15) / 0.7, 0, 1)
    w *= np.clip((EY + 0.016 - FP[:, 1]) / 0.008, 0, 1)
    stub = np.clip((mouth_y - 0.005 - FP[:, 1]) / 0.02, 0, 1)[:, None]
    base = SKIN * (1 - 0.3 * stub) + STUBBLE * 0.3 * stub
    # take the photo's own shadows out: bring the broad brightness of the skin level
    lum = rgb @ [0.25, 0.65, 0.1]
    skinny = (w > 0.5) & (lum > 0.5 * (SKIN @ [0.25, 0.65, 0.1])) & ~((np.abs(FP[:, 1] - mouth_y) < 0.016) & (np.abs(FP[:, 0]) < 0.03))
    pick = rng.choice(np.where(skinny)[0], 2500, replace=False)
    broad = np.empty(len(FP))
    for i in range(0, len(FP), 4000):
        k = np.exp(-((FP[i:i + 4000, None] - FP[None, pick]) ** 2).sum(2) / (2 * 0.016 ** 2)) + 1e-12
        broad[i:i + 4000] = (k @ lum[pick]) / k.sum(1)
    rgb = np.clip(rgb * ((SKIN @ [0.25, 0.65, 0.1]) / np.maximum(broad, 0.05))[:, None] ** 0.75, 0, 1)
    FC = base * (1 - w[:, None]) + rgb * w[:, None]
    # a closed mouth: what is between the lips is lip, not shadow
    seam = (np.abs(FP[:, 1] - mouth_y) < 0.003) & (np.abs(FP[:, 0]) < 0.022) & (FP[:, 2] > lipz + 0.005) & (FP[:, 2] < lipz + 0.035)
    soft = lambda a, b, v: np.clip((v - a) / (b - a), 0, 1)
    across = soft(0.025, 0.018, np.abs(FP[:, 0])) * (FP[:, 2] < lipz + 0.035)
    dy = FP[:, 1] - mouth_y
    bow = 0.0012 * np.exp(-((np.abs(FP[:, 0]) - 0.007) / 0.006) ** 2)
    taper = np.clip(1 - (FP[:, 0] / 0.026) ** 2, 0, 1)
    upper = soft(-0.001, 0.0005, dy) * soft(0.001, -0.0008, dy - 0.0062 * taper - bow) * across
    lower = soft(0.0005, -0.001, dy) * soft(-0.002, 0.0, dy + 0.0115 * taper) * across
    FC = blend(FC, lin(172, 94, 90), upper * 0.75)
    FC = blend(FC, lin(196, 112, 108), lower * 0.8)
    shine = np.exp(-(FP[:, 0] / 0.009) ** 2 - ((dy + 0.006) / 0.0025) ** 2)
    FC = blend(FC, lin(222, 156, 148), shine * lower * 0.7)
    line = np.exp(-((dy + 0.0003) / 0.0011) ** 2) * across * soft(0.024, 0.02, np.abs(FP[:, 0]))
    FC = blend(FC, lin(112, 54, 52), line)
    # no red round the mouth and under the nose: keep the light and dark, take the hue from the skin
    lum = np.array([0.25, 0.65, 0.1])
    ax = np.abs(FP[:, 0])
    around = soft(0.052, 0.04, ax) * soft(0.03, 0.022, np.abs(dy)) * (FP[:, 2] < lipz + 0.045) * (1 - np.maximum(upper, lower))
    FC = blend(FC, SKIN * ((FC @ lum) / (SKIN @ lum))[:, None], around * 0.75)
    # the moustache: full and wide, drooping past the corners, ragged along both edges
    ax = np.abs(FP[:, 0])
    mmid = mouth_y + 0.0108 - 0.0075 * (ax / 0.031) ** 2
    mhalf = 0.0066 * np.clip(1 - (ax / 0.034) ** 4, 0, 1)
    rag = (noise(FP * [3.0, 1, 1], 0.0022) - 0.5) * 0.0032
    mk = np.clip(2.2 - 2.0 * np.abs(FP[:, 1] - mmid + rag) / np.maximum(mhalf, 1e-4), 0, 1) * (FP[:, 2] < lipz + 0.03)
    hairs = lin(68, 49, 36) * (0.6 + 0.9 * noise(FP * [3.5, 1, 1], 0.0018))[:, None]
    FC = blend(FC, hairs, mk * 0.93)
    chin = stub[:, 0] * soft(0.012, 0.018, np.abs(FP[:, 1] - mouth_y)) * (FP[:, 2] < EZ + 0.05)
    FC = blend(FC, STUBBLE * 0.8, chin * (0.2 + 0.22 * (noise(FP, 0.0009) > 0.6)))

# thick, straight, dark brows
for s_ in (-1, 1):
    t = np.clip((s_ * FP[:, 0] - 0.009) / 0.047, 0, 1)
    mid_ = EY + 0.0172 + 0.0032 * np.minimum(t * 1.8, 1) - 0.0035 * np.clip((t - 0.7) / 0.3, 0, 1)
    half = 0.0062 - 0.0032 * t ** 2
    ragged = (noise(FP * [1, 3.5, 1] + FP[:, [1, 0, 2]] * [1.2, 0, 0], 0.0022) - 0.5) * 0.0028
    d = np.abs(FP[:, 1] - mid_ + ragged) / half
    ends = np.clip((s_ * FP[:, 0] - 0.007) / 0.004, 0, 1) * np.clip((0.058 - s_ * FP[:, 0]) / 0.006, 0, 1)
    k = np.clip(2.3 - 2.0 * d, 0, 1) * ends * (FP[:, 2] < EZ + 0.03)
    FC = blend(FC, lin(27, 17, 12) * (0.8 + 0.5 * noise(FP * [3, 1, 1], 0.0025))[:, None], k * 0.95)

    # whiskers take their colour from the photo too
    for i, col in enumerate(head.c):
        pts = head.p[i]
        if len(pts) == 9 and abs(pts[:, 1].mean() - mouth_y - 0.012) < 0.012:
            c_, m_ = look(project(pts.mean(0, keepdims=True), cam))
            head.c[i] = np.broadcast_to(np.clip(c_[0] * gain * 0.3 + lin(72, 46, 30) * 0.55, 0, 1), col.shape).copy()

head.add(lower_lids(FP), FT, FC, FN)
print("face tris", len(FT))
N2 = np.where(np.isfinite(N2), N2, 0)

# curls
scalp_tris = T[scalp[T].all(1)]
a, b, c = P2[scalp_tris[:, 0]], P2[scalp_tris[:, 1]], P2[scalp_tris[:, 2]]
area = np.linalg.norm(np.cross(b - a, c - a), axis=1) / 2
centre_head = np.array([0, EY + 0.02, EZ + 0.085])

def roots(n):
    pick = rng.choice(len(scalp_tris), n, p=area / area.sum())
    r1, r2 = np.sqrt(rng.random(n)), rng.random(n)
    pts = a[pick] * (1 - r1)[:, None] + b[pick] * (r1 * (1 - r2))[:, None] + c[pick] * (r1 * r2)[:, None]
    nr = N2[scalp_tris[pick, 0]]
    return pts, nr

def keep_off(p, rad):
    """curls ride over the skull and face instead of through them"""
    d = face_pts - p
    i = (d * d).sum(1).argmin()
    h = (p - face_pts[i]) @ face_nrm[i]
    if h < rad:
        p = p + face_nrm[i] * (rad - h)
    return p

def curl(p, n, length, rad, lift, flow, turns, thick, col, seg=11):
    flow = unit(flow - n * (flow @ n) * 0.7)
    e1 = unit(np.cross(flow, n)); e2 = np.cross(flow, e1)
    ph, hand = rng.uniform(0, 6.28), rng.choice([-1, 1])
    pts = []
    for i in range(seg):
        t = i / (seg - 1)
        axis = p + n * (lift * np.sin(min(t * 1.4, 1) * np.pi / 2)) + flow * length * t + np.array([0, -length * 0.35 * t * t, 0])
        r = rad * min(1, t * 2.5)
        ang = ph + hand * turns * 2 * np.pi * t
        q = axis + r * (np.cos(ang) * e1 + np.sin(ang) * e2)
        pts.append(keep_off(q, 0.004) if i else q)
    head.strand(pts, thick, thick * 0.25, col)

def hair_col():
    k = rng.random() ** 2.2
    return HAIR_D * (1 - k) + HAIR_L * k

# clumps: a handful of hairs sharing one curl, so it reads as locks rather than fuzz
def bumps(q, s_):
    return (np.sin(q[:, 0] / s_ + 1.3 * np.sin(q[:, 2] / s_)) * np.sin(q[:, 1] / s_ + 2.1) * np.sin(q[:, 2] / s_ + np.sin(q[:, 0] / s_)))

# the mass of the hair: the scalp puffed out, lumpy, so no skin shows between curls
HT, HP, HN = scalp_tris, P2.copy(), N2.copy()
ids, loc = np.unique(HT, return_inverse=True)
HT, HP, HN = loc.reshape(-1, 3), HP[ids], HN[ids]
HT, HP, HN = linear_split(HT, HP, HN)
topn = np.clip((HP[:, 1] - (EY + 0.06)) / 0.05, 0, 1)
edge = np.clip((HP[:, 1] - hairline(HP[:, 2] - EZ)) / 0.02, 0, 1)
puff = edge * (0.007 + 0.013 * topn + 0.004 * topn * bumps(HP, 0.006) + 0.0012 * bumps(HP, 0.0028))
HP = HP + HN * puff[:, None]
tone = np.clip(0.5 + 0.6 * bumps(HP, 0.0045), 0, 1)
head.add(HP, HT, HAIR_D * 0.75 + (HAIR_L * 0.45) * tone[:, None])

def lock(p, n, length, rad, lift, flow, turns, tone, width, seg=13):
    """one curl: a ribbon wound into a loose spring"""
    flow = unit(flow - n * (flow @ n) * 0.6)
    e1 = unit(np.cross(flow, n)); e2 = np.cross(flow, e1)
    ph, hand = rng.uniform(0, 6.28), rng.choice([-1, 1])
    pts = []
    for i in range(seg):
        t = i / (seg - 1)
        axis = p + n * (lift * np.sin(min(t * 1.3, 1) * np.pi / 2)) + flow * length * t + np.array([0, -length * 0.3 * t * t, 0])
        r = rad * min(1, 0.3 + t * 2)
        ang = ph + hand * turns * 2 * np.pi * t
        q = axis + r * (np.cos(ang) * e1 + 0.8 * np.sin(ang) * e2)
        pts.append(keep_off(q, 0.0035) if i else q)
    head.ribbon(pts, unit(n * 2 + unit(p - centre_head)), width, tone)

def tone_():
    return rng.random() ** 1.8

# short and close over the sides and back
pts, nrm = roots(900)
for p, n in zip(pts, nrm):
    if p[1] < EY + 0.068:
        flow = np.array([rng.normal(0, 0.3), -1.0, rng.normal(0.2, 0.3)])
        lock(p, n, rng.uniform(0.014, 0.024), rng.uniform(0.0015, 0.003), rng.uniform(0.001, 0.005), flow, rng.uniform(0.5, 1.0), tone_() * 0.6, 0.0075, 7)
# the thick top
pts, nrm = roots(1500)
done = 0
for p, n in zip(pts, nrm):
    topness = np.clip((p[1] - (EY + 0.06)) / 0.045, 0, 1)
    if topness < 0.2 or done >= 340:
        continue
    done += 1
    p = p + n * (0.012 * topness * rng.uniform(0.6, 1.2))
    flow = np.array([rng.normal(0.15, 0.7), rng.normal(0.0, 0.4), -0.7 + rng.normal(0, 0.6)])
    if p[2] - EZ < 0.045:
        flow = np.array([rng.normal(0.35, 0.4), -0.8, -0.4])
    lock(p, n, rng.uniform(0.028, 0.044), rng.uniform(0.0075, 0.0115), rng.uniform(0.003, 0.013), flow, rng.uniform(0.9, 1.35), tone_(), rng.uniform(0.013, 0.018), 17)
# the fringe tumbling over the front hairline, further down on his right
for k in range(100):
    px_ = rng.uniform(-0.052, 0.062)
    m = scalp & (np.abs(x - px_) < 0.006) & (y < EY + 0.085) & (z < EZ + 0.04)
    if not m.any():
        continue
    i = rng.choice(np.where(m)[0])
    p, n = P2[i] + N2[i] * rng.uniform(0.008, 0.022), N2[i]
    drop = rng.uniform(0.014, 0.026) if px_ > -0.012 else rng.uniform(0.01, 0.018)
    lock(p + np.array([0, 0.004, 0]), n, drop, rng.uniform(0.007, 0.0105), rng.uniform(0.004, 0.015), np.array([rng.normal(0.5, 0.35), -0.8, -0.15]), rng.uniform(0.9, 1.3), tone_(), 0.014, 15)

# fine loose curls over the top of the mass, which soften its outline
pts, nrm = roots(900)
for p, n in zip(pts, nrm):
    if p[1] < EY + 0.072:
        continue
    flow = np.array([rng.normal(0.1, 0.8), rng.normal(0.0, 0.5), -0.5 + rng.normal(0, 0.8)])
    lock(p + n * rng.uniform(0.012, 0.022), n, rng.uniform(0.018, 0.034), rng.uniform(0.005, 0.01), rng.uniform(0.003, 0.012), flow, rng.uniform(0.8, 1.4), tone_(), 0.0045)

# Galaxy Buds: silver bud in the ear with its flat stem pointing down and forward
silver = lin(160, 148, 130)
for s in (-1, 1):
    m = is_head & (s * x > 0.05) & (np.abs(y - (EY - 0.022)) < 0.008) & (zr > 0.05) & (zr < 0.11)
    pt = P[m]
    out = (s * pt[:, 0]).max()
    ez_ = pt[pt[:, 2].argmin(), 2]
    bud = np.array([s * (out - 0.0095), EY - 0.022, ez_ + 0.018])
    head.ball(bud, [0.0048, 0.0055, 0.0065], silver, 10, 14)
    head.strand([bud + [s * 0.003, 0, -0.002], bud + [s * 0.0045, -0.01, -0.005], bud + [s * 0.0045, -0.019, -0.009]], 0.0025, 0.0022, silver, 6)

# the hoodie under the jacket: a thick fold round the back of the neck and down the back
chest = parts["chest"]
nk = REST[B["neck"]]
def ring_r(ang):
    """how far the neck/shoulder skin reaches in this direction at the collar"""
    d = np.array([np.sin(ang), np.cos(ang)])
    m = (np.abs(P2[:, 1] - (nk[1] + 0.005)) < 0.012) & ~arm
    q = P2[m][:, [0, 2]] - nk[[0, 2]]
    al = q @ d
    across = np.abs(q @ np.array([d[1], -d[0]]))
    sel = al[(across < 0.015) & (al > 0) & (al < 0.11)]
    return sel.max() if len(sel) else 0.065
rows = []
for ang in np.linspace(-2.55, 2.55, 36):  # 0 = straight back (+z)
    r = ring_r(ang) + 0.012
    back = max(np.cos(ang), 0)
    c0 = np.array([nk[0] + np.sin(ang) * r, nk[1] - 0.004 - 0.055 * (abs(ang) / 2.55) ** 3, nk[2] + np.cos(ang) * r])
    outw = np.array([np.sin(ang), 0, np.cos(ang)])
    w = 0.018 + 0.016 * back
    taper = min(1, (2.55 - abs(ang)) * 2 + 0.35)
    ring = [c0 + outw * np.cos(k) * w * taper + np.array([0, np.sin(k) * (0.026 + 0.008 * back) * taper, 0]) for k in np.linspace(0, 2 * np.pi, 14, endpoint=False)]
    rows.append(ring)
chest.grid(np.array(rows), HOOD)
# the hood itself lying on the back
chest.ball(np.array([0, nk[1] - 0.085, nk[2] + 0.105]), [0.115, 0.1, 0.04], HOOD, 14, 24)
# polo collar points and buttons
for s in (-1, 1):
    base_y = nk[1] - 0.045
    def surf(px, py):
        m = (np.abs(P2[:, 0] - px) < 0.012) & (np.abs(P2[:, 1] - py) < 0.012) & ~arm
        return np.array([px, py, P2[m, 2].min() - 0.005 if m.any() else nk[2] - 0.06])
    pts3 = np.array([surf(s * 0.008, base_y), surf(s * 0.05, base_y + 0.03), surf(s * 0.045, base_y - 0.025)])
    chest.add(pts3, [[0, 1, 2]], POLO * 1.5)
    chest.add(pts3, [[0, 2, 1]], POLO * 1.5)

# running shoes: black knit upper, off-white sole
for side in "LR":
    mesh = parts["foot" + side]
    ankle = REST[B["foot" + side]]
    m = foot & ((x < 0) == (side == "L"))
    f = P[m]
    z0, z1 = f[:, 2].min() - 0.012, f[:, 2].max() + 0.012  # toe (front, -z), heel
    xc = f[:, 0].mean()
    L = z1 - z0
    ts = np.linspace(0, 1, 22)  # 0 toe .. 1 heel
    width = np.interp(ts, [0, 0.04, 0.12, 0.3, 0.55, 0.75, 0.93, 1], [0.012, 0.033, 0.048, 0.056, 0.047, 0.046, 0.04, 0.015])
    height = np.interp(ts, [0, 0.04, 0.15, 0.35, 0.52, 0.66, 0.8, 0.93, 1], [0.022, 0.038, 0.052, 0.066, 0.102, 0.11, 0.102, 0.098, 0.05])
    def loft(y0f, y1f, wk, col):
        rows = []
        for t, w, h in zip(ts, width, height):
            ang = np.linspace(0, 2 * np.pi, 24, endpoint=False)
            cx_, cy_ = np.cos(ang), np.sin(ang)
            y0, y1 = y0f(t, h), y1f(t, h)
            ex = np.sign(cx_) * np.abs(cx_) ** 0.7 * w * wk
            ey = (y0 + y1) / 2 + np.sign(cy_) * np.abs(cy_) ** 0.7 * (y1 - y0) / 2
            rows.append(np.stack([xc + ex, ey, np.full(24, z0 + L * t)], 1))
        mesh.grid(np.array(rows), col)
        for end in (0, -1):  # close toe and heel
            r = rows[end]
            p = np.vstack([r, r.mean(0)])
            t = np.array([[i, (i + 1) % 24, 24] for i in range(24)])
            mesh.add(p, t, col)
            mesh.add(p, t[:, ::-1], col)
    lift = lambda t: 0.016 * max(0, (0.22 - t) / 0.22) ** 2
    loft(lambda t, h: -0.03 + lift(t), lambda t, h: 0.006 + lift(t) * 0.6, 1.08, SOLE)
    loft(lambda t, h: 0.0 + lift(t) * 0.5, lambda t, h: h, 1.0, SHOE)
    for k in range(5):  # laces
        t = 0.3 + 0.055 * k
        h = np.interp(t, ts, height)
        mesh.strand([[xc - 0.022, h - 0.012, z0 + L * t], [xc, h + 0.002, z0 + L * (t + 0.012)], [xc + 0.022, h - 0.012, z0 + L * t]], 0.0022, 0.0022, lin(70, 68, 68), 5)

# Galaxy S23 FE (15.8 x 7.6 x 0.8 cm) in a dark red case, lying in the right hand
hand = parts["handR"]
wrist, elbow = REST[B["handR"]], REST[B["foreR"]]
along = unit(wrist - elbow)
palm = unit(np.cross(along, np.array([0, 0, 1.0])))  # towards the body
if palm[0] > 0:
    palm = -palm
widthv = unit(np.cross(along, palm))
pc = wrist + along * 0.095 + palm * 0.043

def box(centre, ax, half, col):
    for k in range(3):
        for s in (-1, 1):
            n = ax[k] * s
            u, v = ax[(k + 1) % 3] * half[(k + 1) % 3], ax[(k + 2) % 3] * half[(k + 2) % 3]
            c = centre + n * half[k]
            p = np.array([c - u - v, c + u - v, c + u + v, c - u + v])
            t = np.array([[0, 1, 2], [0, 2, 3]])
            if np.cross(p[1] - p[0], p[2] - p[0]) @ n < 0:
                t = t[:, ::-1]
            hand.add(p, t, col, np.tile(n, (4, 1)))

ax = [along, widthv, palm]
box(pc, ax, [0.080, 0.039, 0.0048], lin(122, 24, 32))
box(pc + palm * 0.0051, ax, [0.074, 0.0345, 0.0004], lin(12, 14, 20))  # screen
for k in range(3):  # the three camera rings on the back
    c = pc - palm * 0.0055 + along * (-0.064 + 0.021 * k) + widthv * 0.022
    hand.ball(c, [0.0078] * 3, lin(40, 40, 44), 8, 12)
    hand.ball(c - palm * 0.005, [0.0048] * 3, lin(8, 8, 12), 8, 12)

# ---------------------------------------------------------------- write
def rgba(c):
    g = (np.clip(c, 0, 1) ** 0.5 * 255 + 0.5).astype(np.uint8)  # square-root coded
    return np.hstack([g, np.full((len(g), 1), 255, np.uint8)])

out = bytearray(b"THEO1\0\0\0")
out += struct.pack("<I", len(BONES)) + REST.astype("<f4").tobytes()

# compact the skin and keep the four strongest bones per vertex
# (vertices on the seam are doubled so a triangle never blends two materials)
def line_at(q):
    return neck_y + np.clip((q[:, 2] - REST[B["neck"], 2]) * 0.6, -0.045, 0.03) + np.abs(q[:, 0]) * 0.1
cen_ = P[T].mean(1)
above = (cen_[:, 1] > line_at(cen_)) & (np.abs(cen_[:, 1] - line_at(cen_)) < 0.03)
cloth = (jacket[T].sum(1) >= 1) & ~above
key = T * 2 + cloth[:, None]
keys, Tc = np.unique(key, return_inverse=True)
Tc = Tc.reshape(T.shape)
used, woven = keys // 2, keys % 2
Au = A[used]
top = np.argsort(-Au, axis=1)[:, :4]
tw = np.take_along_axis(Au, top, 1)
tw /= tw.sum(1, keepdims=True)
twi = np.round(tw * 255).astype(int)
twi[:, 0] += 255 - twi.sum(1)
rec = np.zeros(len(used), dtype=[("p", "<f4", 3), ("n", "i1", 4), ("c", "u1", 4), ("j", "u1", 4), ("w", "u1", 4)])
rec["p"] = P2[used]
rec["n"][:, :3] = np.round(N2[used] * 127)
ccol = C[used].copy()
ccol[(woven == 0) & jacket[used] & (P[used, 1] > line_at(P[used]) - 0.002)] = SKIN
poloish = np.zeros(len(used), bool)
rec["c"] = rgba(ccol)
rec["c"][:, 3] = np.where(woven, 0, 255)
rec["j"] = top
rec["w"] = twi
out += struct.pack("<II", len(used), Tc.size) + rec.tobytes() + Tc.astype("<u4").tobytes()

out += struct.pack("<I", len(parts))
for name, m in parts.items():
    p, n, c, t = np.vstack(m.p), np.vstack(m.n), np.vstack(m.c), np.vstack(m.t)
    r = np.zeros(len(p), dtype=[("p", "<f4", 3), ("n", "i1", 4), ("c", "u1", 4)])
    r["p"] = p
    n = np.nan_to_num(n)
    n[np.linalg.norm(n, axis=1) < 0.5] = [0, 1, 0]
    r["n"][:, :3] = np.round(n * 127)
    r["c"] = rgba(c)
    if name == "hair":
        r["c"][:, :3] = np.round(np.clip(c, 0, 1) * 255)
        r["c"][:, 3] = 1
    out += struct.pack("<III", B["head" if name == "hair" else name], len(p), t.size) + r.tobytes() + t.astype("<u4").tobytes()
    print(name, len(p), "verts", len(t), "tris")
print("skin", len(used), "verts", len(Tc), "tris;", len(out) / 1e6, "MB; height", P2[:, 1].max() + 0.03)
open(OUT, "wb").write(out)
