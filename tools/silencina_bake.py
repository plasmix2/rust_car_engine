"""Bake the Sienna glb into the game's car mesh file (assets/models/silencina.bin).

    pip install numpy meshoptimizer moderngl      (moderngl needs EGL: libegl1 on Linux)
    python3 tools/silencina_bake.py "toyota sienna.glb" assets/models/silencina.bin

The glb is clean CAD: its winding and vertex normals are right, so both are kept as they are.
Simplification only collapses edges that move the surface less than ERROR, and triangles no
camera can see (inside the doors, under the carpet) are left out.

Output, little-endian: b'APXM', u32 version=4, f32 metres per unit, u32 n_meshes, then per mesh
  u8 layer, u8 class, u16 level of detail (0 = full; the windows only have that one), u32 n_verts, u32 n_tris, n_verts * (i16 x, h, d), n_verts * (i8 normal * 127),
  n_tris * 3 u32
Authoring space: x = metres right of the centreline, h = metres above the road, d = metres behind
the nose. Wheel meshes are about the hub, axle along x.
"""
import ctypes, json, re, struct, sys
import numpy as np
import meshoptimizer as mo
from meshoptimizer import simplifier

# the package forgets to declare this function's arguments, so floats are refused
_p, _z = ctypes.c_void_p, ctypes.c_size_t
simplifier.lib.meshopt_simplifyWithAttributes.argtypes = [_p, _p, _z, _p, _z, _z, _p, _z, _p, _z, _p, _z, ctypes.c_float, ctypes.c_uint, _p]
simplifier.lib.meshopt_simplifyWithAttributes.restype = _z

PAINT, HEAD, TAIL, CHROME, TRIM, DARK, LINER, DASH, RUBBER, RIM, PLATE, AMBER, MIRROR = range(13)
LEATHER, CARPET, PANEL, ACCENT, BELT, SCREEN, GAUGES = range(13, 20)
GLASS = 20  # + kind: 0 screen, 1 front side, 2 rear side, 3 rear, 4 lamp lens, 5 roof
BODY, WINDOWS, CABIN, WHEEL, STEERING, CABIN_SEEN = range(6)  # CABIN_SEEN: the part of CABIN that shows from outside
# largest distance (metres) simplification may move a surface, per layer
ERROR = {BODY: 0.0004, WINDOWS: 0.0004, CABIN: 0.0005, WHEEL: 0.0004, STEERING: 0.0003}


# and for the lighter copies: (metres, how far a normal may bend) for paint, the rest of the
# outside, the cabin through the windows and from the seat, and the steering wheel
COARSE = [dict(paint=(0.001, 0.007), outside=(0.0025, 0.1), seen=(0.004, 0.2), cabin=(0.0015, 0.05), steering=(0.0008, 0.05)),
          dict(paint=(0.002, 0.007), outside=(0.006, 0.2), seen=(0.010, 0.4), cabin=(0.003, 0.1), steering=(0.0015, 0.1))]


# ---------------------------------------------------------------- reading the glb
def load(path):
    types = {5120: 'i1', 5121: 'u1', 5122: '<i2', 5123: '<u2', 5125: '<u4', 5126: '<f4'}
    width = {'SCALAR': 1, 'VEC2': 2, 'VEC3': 3, 'VEC4': 4}
    d = open(path, 'rb').read()
    n = struct.unpack('<I', d[12:16])[0]
    j, blob = json.loads(d[20:20 + n]), d[28 + n:]

    def accessor(i):
        a = j['accessors'][i]
        view = j['bufferViews'][a['bufferView']]
        t, k = np.dtype(types[a['componentType']]), width[a['type']]
        start = view.get('byteOffset', 0) + a.get('byteOffset', 0)
        return np.ndarray((a['count'], k), t, blob, start, (view.get('byteStride') or t.itemsize * k, t.itemsize)).copy()

    def matrix(node):
        if 'matrix' in node:
            return np.array(node['matrix'], float).reshape(4, 4).T
        x, y, z, w = node.get('rotation', [0, 0, 0, 1])
        m = np.eye(4)
        m[:3, :3] = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                              [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                              [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]) * np.array(node.get('scale', [1, 1, 1]))
        m[:3, 3] = node.get('translation', [0, 0, 0])
        return m

    parts = []

    def walk(i, m, path):
        node = j['nodes'][i]
        m, path = m @ matrix(node), path + [node.get('name', '')]
        if 'mesh' in node:
            for p in j['meshes'][node['mesh']]['primitives']:
                v = accessor(p['attributes']['POSITION']).astype(float) @ m[:3, :3].T + m[:3, 3]
                nn = accessor(p['attributes']['NORMAL']).astype(float) @ np.linalg.inv(m[:3, :3])
                f = accessor(p['indices']).reshape(-1, 3).astype(np.int64)
                if np.linalg.det(m[:3, :3]) < 0:
                    f = f[:, [0, 2, 1]]
                parts.append((path[-1], path[-2] if len(path) > 2 else '', v, nn, f))
        for c in node.get('children', []):
            walk(c, m, path)

    for r in j['scenes'][0]['nodes']:
        walk(r, np.eye(4), [])
    return parts


# ---------------------------------------------------------------- what each part is
# (first match wins; tried against "group/name")
RULES = [(re.compile(p), layer, c) for p, layer, c in [
    # two parts are in the file twice, one frame lies upside down outside a window, the rest is a ground logo
    (r'^(houmeng|qianke)/|polySurface|对象002\.001', None, None),
    (r'^luntai1/Obj3d66', WHEEL, RUBBER), (r'^luntai1/', WHEEL, RIM),
    # glass and lamps
    (r'_56101_', WINDOWS, GLASS + 0), (r'_68101_', WINDOWS, GLASS + 1), (r'_68103_|_62730_', WINDOWS, GLASS + 2),
    (r'_68105_', WINDOWS, GLASS + 3), (r'_63210_|_63200_', WINDOWS, GLASS + 5),
    (r'^/_81110_08200_01_', WINDOWS, GLASS + 4),
    (r'_81110_08200_40_', BODY, CHROME),
    (r'^(qiandadeng|deng2)/(Object|_81110_08200_(14|11))', BODY, HEAD), (r'^(qiandadeng|deng2)/', BODY, TRIM),
    (r'_81210_02210_01', BODY, HEAD), (r'^buqiandeng/', BODY, TRIM),
    (r'^(houchedeng|houdeng-bu)/|_81580_|_81910_|_89348_|/Object026', BODY, TAIL),
    # outside
    (r'_90975_C2022_03_', BODY, TRIM),
    (r'_87940_08260_24_|_87810_', BODY, MIRROR), (r'_87940_08260_12_', BODY, AMBER), (r'_87915_', BODY, PAINT),
    (r'_87940_', BODY, TRIM), (r'_69210_|_69230_', BODY, PAINT), (r'_68171_|_63407_', BODY, CHROME),
    (r'_(75362|75445|75403|90975|67149|69478|74811|52751)_', BODY, CHROME), (r'chepai|对象002', BODY, PLATE),
    (r'waike|_67111_|_67113_|_67119_', BODY, PAINT),
    (r'/Object(018|047|016|045|011|046|014|025|037|049|050)|_67663_|_69477_|_60117_|_85292_', BODY, TRIM),
    (r'/Object019|_17430_', BODY, DARK),
    # inside
    (r'^/(ding|Object048)', CABIN, DASH), (r'^/Object041|^chejia/', CABIN, LINER),
    (r'_86100_08090_02_', CABIN, SCREEN), (r'_83800_08C30_03_', None, None), (r'_83800_08C30_01_', CABIN, DASH),
    (r'_79200_|_67610_08270_L117', CABIN, LEATHER), (r'_73360_', CABIN, LINER), (r'_73023_', CABIN, LINER),
    (r'_79100_08660_59_|Plane001', CABIN, CARPET), (r'_73580_|_791[01]0_|_74240_|_45286_', CABIN, ACCENT),
    (r'_58804_08090_(09|37)_|_33504_08130_01_', CABIN, ACCENT), (r'_67610_|_67680_|_55472_|_58804_', CABIN, DASH),
    (r'', CABIN, PANEL),
]]
MIDDLE = 0.01  # the van's centreline is at z = -MIDDLE
WHEEL_HUB = np.array([-0.74, 1.10, 0.405])  # the steering wheel, in the model's space


def simplify(v, nn, f, error):
    """Weld identical vertices, then collapse whatever moves the surface less than `error` metres."""
    q = np.hstack([np.round(v * 2e4), np.round(nn * 100)]).astype(np.int64)
    _, first, inv = np.unique(q, axis=0, return_index=True, return_inverse=True)
    # (seam vertices must agree on the position to the last bit, or the simplifier opens a crack there)
    v, nn, f = (q[first, :3] / 2e4).astype('f4'), nn[first].astype('f4'), inv.reshape(-1)[f]
    f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 0] != f[:, 2])]
    if len(f) > 60:
        idx = np.ascontiguousarray(f.reshape(-1).astype('u4'))
        out = np.zeros_like(idx)
        size = float((v.max(0) - v.min(0)).max())
        w = np.full(3, 0.25 * error / size, 'f4')  # normals count a little, so highlights stay smooth
        # options=1 locks open edges: panels that only touch would pull apart otherwise
        k = mo.simplify_with_attributes(out, idx, np.ascontiguousarray(v), np.ascontiguousarray(nn), w, options=1, target_index_count=0, target_error=float(error / size))
        f = out[:k].reshape(-1, 3).astype(np.int64)
    used, inv = np.unique(f, return_inverse=True)
    return v[used], nn[used], inv.reshape(-1, 3)


def coarsen(v, nn, f, error, bend):
    """A light copy for weak machines and long distances. Only the shape counts here, so vertices
    are welded by position alone; each corner then takes the original normal that suits its face. A normal `bend` off counts as
    much as `error` metres, so highlights keep running smoothly over the panels."""
    q = np.round(v * 4e3).astype(np.int64)
    _, first, inv = np.unique(q, axis=0, return_index=True, return_inverse=True)
    inv = inv.reshape(-1)
    p, g = (q[first] / 4e3).astype('f4'), inv[f]
    g = g[(g[:, 0] != g[:, 1]) & (g[:, 1] != g[:, 2]) & (g[:, 0] != g[:, 2])]
    if len(g) < 60:
        return v, nn, f
    idx = np.ascontiguousarray(g.reshape(-1).astype('u4'))
    out = np.zeros_like(idx)
    size = float((p.max(0) - p.min(0)).max())
    mean = np.zeros((len(p), 3))
    np.add.at(mean, inv, nn)
    mean = (mean / np.maximum(np.linalg.norm(mean, axis=1, keepdims=True), 1e-9)).astype('f4')
    w = np.full(3, error / size / bend, 'f4')
    k = mo.simplify_with_attributes(out, idx, np.ascontiguousarray(p), mean, w, target_index_count=0, target_error=float(error / size), options=8)  # 8: drop specks
    g = out[:k].reshape(-1, 3).astype(np.int64)
    t = p[g]
    face = np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0])
    face /= np.maximum(np.linalg.norm(face, axis=1, keepdims=True), 1e-12)
    # the original vertices at each welded one: order[begin[i]:begin[i + 1]]
    order = np.argsort(inv, kind='stable')
    begin = np.concatenate([[0], np.cumsum(np.bincount(inv, minlength=len(p)))])
    corner, facing = g.reshape(-1), np.repeat(face, 3, axis=0)
    best, score = order[begin[corner]], np.full(len(corner), -2.0)
    for i in range(int(np.diff(begin).max())):
        has = begin[corner] + i < begin[corner + 1]
        cand = order[np.minimum(begin[corner] + i, len(order) - 1)]
        dot = np.where(has, (nn[cand] * facing).sum(1), -2.0)
        better = dot > score
        best, score = np.where(better, cand, best), np.where(better, dot, score)
    normal = np.where((score > 0.6)[:, None], nn[best], facing)
    key = np.hstack([corner[:, None], np.round(normal * 127).astype(np.int64)])
    _, used, new = np.unique(key, axis=0, return_index=True, return_inverse=True)
    return p[corner[used]], normal[used], new.reshape(-1, 3)


def components(v, f):
    """Label of the connected piece each face belongs to (vertices joined by position)."""
    _, key = np.unique(np.round(v * 1e4).astype(np.int64), axis=0, return_inverse=True)
    g = key.reshape(-1)[f]
    lab = np.arange(g.max() + 1)
    while True:
        m = lab[g].min(1)
        new = lab.copy()
        for k in range(3):
            np.minimum.at(new, g[:, k], m)
        new = new[new]
        if (new == lab).all():
            return lab[g[:, 0]]
        lab = new


CELL = 0.01


def footprint(v, f):
    """Side view of a pane as {(cell, side): distance from the centreline}."""
    pts = []
    for t in v[f]:
        n = int(np.ceil(np.abs(t - np.roll(t, 1, 0)).max() / CELL * 1.5)) + 1
        w = np.array([(a, b, n - a - b) for a in range(n + 1) for b in range(n + 1 - a)]) / n
        pts.append(w @ t)
    p = np.vstack(pts)
    k = np.floor(p[:, :2] / CELL).astype(int)
    return {(a, b, z > 0): abs(z) for a, b, z in zip(k[:, 0], k[:, 1], p[:, 2])}


def behind(pane, mid, slack=0.012):
    """Which points lie within the pane's outline and no further out than it (plus `slack`)."""
    k = np.floor(mid[:, :2] / CELL).astype(int)
    return np.array([abs(z) < pane.get((a, b, z > 0), -1.0) + slack for a, b, z in zip(k[:, 0], k[:, 1], mid[:, 2])], bool)


def cameras():
    """(eye, target, field of view, outside?): all round the van at walking distance, right up to
    the windows, and all over the cabin."""
    out = []
    for ring, fov in ((0.7, 95), (2.2, 70)):
        for h in (0.2, 0.7, 1.2, 1.7, 2.6):
            for a in np.linspace(0, 2 * np.pi, 28, endpoint=False):
                eye = np.array([(1.0 + ring) * np.sin(a), h, 2.6 - (2.6 + ring) * np.cos(a)])
                out.append((eye, [eye[0] * 0.2, 0.9, 2.6 + (eye[2] - 2.6) * 0.55], fov, True))
    for d in np.arange(1.4, 4.9, 0.35):
        for x in (-1.25, 1.25):
            for h in (1.2, 1.5):
                for dd in (-1.2, 0.0, 1.2):
                    for th in (0.4, 1.1):
                        out.append((np.array([x, h, d]), [0.0, th, d + dd], 95, True))
    for x in (-0.5, -0.2):  # over the nose, for the lamps, the grille and the wipers
        for s in (-1, 1):
            out += [(np.array([x * s, h, -0.5]), [x * s * 1.6, 0.6, 0.3], 90, True) for h in (0.3, 0.8, 1.3)]
    for x in (-0.55, -0.41, 0.0, 0.45):
        for h in (0.85, 1.15, 1.35, 1.5):
            for d in (1.95, 2.3, 2.9, 3.4, 4.1):
                for t in ([1, 0, 0], [-1, 0, 0], [0, 1, 0.01], [0, -1, 0.01], [0, 0, 1], [0, 0, -1]):
                    out.append((np.array([x, h, d]), np.array([x, h, d]) + t, 100, False))
    return out


def only_visible(merged):
    """Drop what no camera sees, copy what shows from outside to CABIN_SEEN, and turn paint that is
    tucked away (the walls of the gaps round doors and bonnet) black, as it looks on a real car."""
    import moderngl
    keys = [k for k in merged if k[0] in (BODY, CABIN, STEERING)]
    v = np.vstack([merged[k][0] for k in keys]).astype('f4')
    base = np.cumsum([0] + [len(merged[k][0]) for k in keys])
    f = np.vstack([merged[k][2] + b for k, b in zip(keys, base)])
    start = np.cumsum([0] + [len(merged[k][2]) for k in keys])
    size = 1400
    gl = moderngl.create_context(standalone=True, backend='egl')
    prog = gl.program("""#version 330
uniform mat4 m; in vec3 p; void main() { gl_Position = m * vec4(p, 1.0); }""", """#version 330
out uint id; void main() { id = uint(gl_PrimitiveID) + 1u; }""")
    fbo = gl.framebuffer([gl.renderbuffer((size, size), 1, dtype='u4')], gl.depth_renderbuffer((size, size)))
    vao = gl.vertex_array(prog, [(gl.buffer(v.tobytes()), '3f', 'p')], gl.buffer(f.astype('u4').tobytes()))
    gl.enable(moderngl.DEPTH_TEST | moderngl.CULL_FACE)
    fbo.use()
    seen = np.zeros((2, len(f) + 1), bool)
    paint = np.concatenate([np.arange(start[i], start[i + 1]) for i, k in enumerate(keys) if k == (BODY, PAINT)])
    t = v[f[paint]].astype(float)
    normal, mid = np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]) / 2, t.mean(1)
    chances, hits = np.zeros(len(paint)), np.zeros(len(paint))
    for eye, target, fov, outside in cameras():
        z = eye - np.asarray(target, float)
        z /= np.linalg.norm(z)
        x = np.cross([0, 1, 0], z)
        x /= np.linalg.norm(x)
        view = np.eye(4)
        view[:3, :3] = [x, np.cross(z, x), z]
        view[:3, 3] = -view[:3, :3] @ eye
        k, near, far = 1 / np.tan(np.radians(fov) / 2), 0.02, 15.0
        proj = np.array([[k, 0, 0, 0], [0, k, 0, 0], [0, 0, -(far + near) / (far - near), -2 * far * near / (far - near)], [0, 0, -1, 0]])
        fbo.clear()
        prog['m'].write((proj @ view).T.astype('f4').tobytes())
        vao.render()
        now = np.zeros(len(f) + 1, bool)
        now[np.frombuffer(fbo.read(components=1, dtype='u4'), '<u4')] = True
        seen[int(outside)] |= now
        if outside:
            # was each painted triangle seen, out of the times it faced the camera and was big enough to be?
            to = (mid - eye) @ view[:3, :3].T
            depth = np.maximum(-to[:, 2], 1e-3)
            pixels = ((eye - mid) * normal).sum(1) / depth ** 3 * (k * size / 2) ** 2
            fair = (pixels > 4) & (np.abs(to[:, :2]).max(1) * k < depth)
            chances += fair
            hits += fair & now[1:][paint]
    # slivers can fall between pixels, so whatever shares an edge with a visible triangle stays too
    _, key = np.unique(np.round(v * 1e4).astype(np.int64), axis=0, return_inverse=True)
    corner = key.reshape(-1)[f]

    tucked = np.zeros(len(f), bool)
    tucked[paint] = (chances >= 5) & (hits < 0.3 * chances)

    def grow(s):
        for _ in range(2):
            touched = np.zeros(corner.max() + 1, bool)
            touched[corner[s]] = True
            s = s | (touched[corner].sum(1) >= 2)
        return s

    def keep(k, s):
        v, nn, f = merged[k]
        f = f[s]
        used, inv = np.unique(f, return_inverse=True)
        return v[used], nn[used], inv.reshape(-1, 3)

    from_outside = grow(seen[1][1:])
    anywhere = grow(seen[0][1:] | seen[1][1:])
    out = {k: m for k, m in merged.items() if k not in keys}
    for i, k in enumerate(keys):
        s = slice(start[i], start[i + 1])
        if k == (BODY, PAINT):
            gaps = keep(k, anywhere[s] & tucked[s])
            out[k] = keep(k, anywhere[s] & ~tucked[s])
            continue
        out[k] = merged[k] if k[0] == STEERING else keep(k, anywhere[s])
        if k[0] == CABIN:
            out[(CABIN_SEEN, k[1])] = keep(k, from_outside[s])
    dark = out[(BODY, DARK)]
    out[(BODY, DARK)] = tuple(np.vstack([a, b]) for a, b in zip(dark, (gaps[0], gaps[1], gaps[2] + len(dark[0]))))
    return out


def main(src, dst):
    meshes = []
    parts = load(src)
    quarter = {}
    for name, _, v, _, f in parts:
        if name.startswith('_62730_'):
            quarter |= footprint(v, f)
    for name, group, v, nn, f in parts:
        if group == 'RootNode' or group.startswith('RootNode.'):
            group = ''
        layer, c = next((l, c) for r, l, c in RULES if r.search(f'{group}/{name}'))
        if layer is None:
            continue
        nn /= np.maximum(np.linalg.norm(nn, axis=1, keepdims=True), 1e-12)
        if v[:, 1].max() < 0.1 and layer != WHEEL:  # the right sliding door is stored upside down
            v, nn = v * [-1, -1, 1], nn * [-1, -1, 1]
        mid = v[f].mean(1)
        take = np.ones(len(f), bool)
        if layer == WINDOWS and c != GLASS + 4:
            # panes are solid slabs: keep the outer skin only
            t = v[f]
            n = np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0])
            n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
            out = mid - [0.3, 0.6, 0.0]
            take = (n * out / np.linalg.norm(out, axis=1, keepdims=True)).sum(1) > 0.25
        if group == 'neishi':
            # the pieces of the steering wheel turn with it
            lab = components(v, f)
            for l in np.unique(lab):
                s = lab == l
                p = v[f[s]].reshape(-1, 3) - WHEEL_HUB
                if np.abs(p[:, 2]).max() < 0.215 and np.abs(p[:, 1]).max() < 0.215 and np.abs(p[:, 0]).max() < 0.15:
                    meshes.append((STEERING, c, v, nn, f[s]))
                    take &= ~s
        if group == 'chejia' and c == LINER:
            # the same part holds the rear bumper's lower half
            bumper = (mid[:, 0] > 2.2) & (mid[:, 1] < 0.72)
            meshes.append((BODY, TRIM, v, nn, f[bumper]))
            # and the front wheel arches
            arch = (mid[:, 1] < 0.95) & ((mid[:, 0] < -1.25) | (mid[:, 0] < -0.95) & (mid[:, 1] < 0.75) & (np.abs(mid[:, 2]) > 0.70))
            meshes.append((BODY, DARK, v, nn, f[arch]))
            # its sill at the quarter glass stands proud of the shell
            sill = behind(quarter, mid) & ~behind(quarter, mid, -0.006) | (mid[:, 0] > 1.1) & (mid[:, 1] > 0.98) & (mid[:, 1] < 1.24) & (np.abs(mid[:, 2]) > 0.80)
            low = (mid[:, 1] < 0.62) & ~(bumper | arch)  # scuff plates and lower trim are darker
            meshes.append((CABIN, PANEL, v, nn, f[low]))
            take &= ~(bumper | arch | sill | low)
        if '_83800_08C30_01_' in name:  # the back of the instrument hood is the display
            t = v[f]
            n = np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0])
            dial = (n[:, 0] > 0.8 * np.linalg.norm(n, axis=1)) & (mid[:, 0] < -0.975)
            meshes.append((CABIN, GAUGES, v, nn, f[dial]))
            take &= ~dial
        if name == 'waike':
            # the shell carries on as a flange behind the rear quarter glass: black there, as is
            # whatever reaches into the wheel arches
            hidden = behind(quarter, mid) | ((np.abs(mid[:, 2]) < 0.85) & (mid[:, 1] < 0.72) & (np.abs(mid[:, 0]) < 2.0))
            meshes.append((BODY, TRIM, v, nn, f[hidden]))
            take &= ~hidden
            # the shell has no such flange, nor the sill below the glass, on the left: mirror the right one's
            near = (mid[:, 0] > 1.0) & (mid[:, 0] < 2.1) & (mid[:, 2] < -0.6)
            sill = near & ~hidden & (mid[:, 1] > 1.19) & (mid[:, 1] < 1.26)
            v2, n2 = v * [1, 1, -1] - [0, 0, 2 * MIDDLE], nn * [1, 1, -1]
            meshes.append((BODY, TRIM, v2, n2, f[near & hidden][:, ::-1]))
            meshes.append((BODY, PAINT, v2, n2, f[sill][:, ::-1]))
        if '_75445_' in name:  # the Chinese dealer's badge
            take &= (mid[:, 2] < 0.1) | (mid[:, 1] > 0.85)
        meshes.append((layer, c, v, nn, f[take]))

    nose = min(v[f].reshape(-1, 3)[:, 0].min() for l, _, v, _, f in meshes if l == BODY and len(f))
    # one mesh per layer and class, simplified part by part
    merged = {}
    for layer, c, v, nn, f in meshes:
        if not len(f):
            continue
        v, nn, f = simplify(v, nn, f, ERROR[layer])
        if layer == WHEEL:  # axle z -> x
            v, nn = v[:, [2, 1, 0]] * [1, 1, -1], nn[:, [2, 1, 0]] * [1, 1, -1]
        else:  # model: x back, y up, z left
            v, nn = np.stack([-v[:, 2], v[:, 1], v[:, 0] - nose], 1), np.stack([-nn[:, 2], nn[:, 1], nn[:, 0]], 1)
        merged.setdefault((layer, c), []).append((v, nn, f))
    merged = {k: (np.vstack([p[0] for p in ps]), np.vstack([p[1] for p in ps]),
                  np.vstack([p[2] + b for p, b in zip(ps, np.cumsum([0] + [len(p[0]) for p in ps[:-1]]))]))
              for k, ps in sorted(merged.items())}
    lods = [only_visible(merged)]
    for e in COARSE:
        ms = {}
        for (l, c), (v, nn, f) in lods[0].items():
            what = {CABIN: 'cabin', CABIN_SEEN: 'seen', STEERING: 'steering'}.get(l, 'paint' if c == PAINT else 'outside')
            if c in (SCREEN, GAUGES):  # stay flat, and clear of a bezel that moves a little
                ms[l, c] = v + nn * e[what][0] * 1.5, nn, f
            elif l != WINDOWS:
                ms[l, c] = coarsen(v, nn, f, *e[what])
        lods.append(ms)
    out = [(lod, l, c, m) for lod, ms in enumerate(lods) for (l, c), m in sorted(ms.items()) if len(m[2])]
    unit = 1 / 6000
    with open(dst, 'wb') as o:
        o.write(b'APXM' + struct.pack('<IfI', 4, unit, len(out)))
        for lod, layer, c, (v, nn, f) in out:
            o.write(struct.pack('<BBHII', layer, c, lod, len(v), len(f)))
            o.write(np.round(v / unit).astype('<i2').tobytes() + np.round(nn * 127).astype('i1').tobytes() + f.astype('<u4').tobytes())
            print('lod', lod, 'layer', layer, 'class', c, 'verts', len(v), 'tris', len(f))
    print('nose at', nose)


if __name__ == '__main__':
    main(*sys.argv[1:3])
