"""Small signed-distance-field toolkit: build soft product shapes from maths and
turn them into Blender meshes with exact normals."""
import bpy
import numpy as np


def rot(axis, deg):
    a = np.radians(deg)
    c, s = np.cos(a), np.sin(a)
    return {
        "x": np.array([[1, 0, 0], [0, c, -s], [0, s, c]]),
        "y": np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]]),
        "z": np.array([[c, -s, 0], [s, c, 0], [0, 0, 1]]),
    }[axis]


def look(direction):
    """Rotation that takes +Z to `direction`."""
    z = np.array(direction, float)
    z /= np.linalg.norm(z)
    up = np.array([0, 0, 1.0]) if abs(z[2]) < 0.95 else np.array([0, 1.0, 0])
    x = np.cross(up, z)
    x /= np.linalg.norm(x)
    return np.stack([x, np.cross(z, x), z], axis=1)


# Every shape is a function (N, 3) -> (N,), negative inside.

def at(shape, pos=(0, 0, 0), r=None):
    pos = np.array(pos, float)
    if r is None:
        return lambda p: shape(p - pos)
    return lambda p: shape((p - pos) @ r)


def ellipsoid(rx, ry, rz):
    r = np.array([rx, ry, rz], float)

    def f(p):
        k0 = np.linalg.norm(p / r, axis=1)
        k1 = np.linalg.norm(p / r**2, axis=1)
        return k0 * (k0 - 1) / np.maximum(k1, 1e-6)

    return f


def capsule(a, b, ra, rb=None):
    a, b = np.array(a, float), np.array(b, float)
    rb = ra if rb is None else rb

    def f(p):
        t = np.clip(((p - a) @ (b - a)) / ((b - a) @ (b - a)), 0, 1)
        return np.linalg.norm(p - a - t[:, None] * (b - a), axis=1) - (ra + (rb - ra) * t)

    return f


def box(x, y, z, r):
    """Half extents, all edges rounded by r."""
    b = np.array([x, y, z], float) - r

    def f(p):
        q = np.abs(p) - b
        return np.linalg.norm(np.maximum(q, 0), axis=1) + np.minimum(q.max(axis=1), 0) - r

    return f


def slab(x, z, y, corner, edge, power=2.6):
    """A pebble: superellipse corners seen from the front, soft edges in depth."""

    def f(p):
        q = np.maximum(np.abs(p[:, [0, 2]]) - np.array([x - corner, z - corner]), 0)
        inside = np.minimum((np.abs(p[:, [0, 2]]) - np.array([x - corner, z - corner])).max(axis=1), 0)
        d2 = (q**power).sum(axis=1) ** (1 / power) + inside - corner
        w = np.stack([d2 + edge, np.abs(p[:, 1]) - y + edge], axis=1)
        return np.linalg.norm(np.maximum(w, 0), axis=1) + np.minimum(w.max(axis=1), 0) - edge

    return f


def cylinder(radius, half, r=0.0):
    def f(p):
        q = np.stack([np.linalg.norm(p[:, :2], axis=1) - radius + r, np.abs(p[:, 2]) - half + r], axis=1)
        return np.linalg.norm(np.maximum(q, 0), axis=1) + np.minimum(q.max(axis=1), 0) - r

    return f


def torus(major, minor, squash=1.0):
    def f(p):
        q = np.linalg.norm(p[:, :2], axis=1) - major
        return np.hypot(q, p[:, 2] / squash) - minor

    return f


def tube(points, radius):
    """Round tube along a polyline. `radius` is a number or one value per point."""
    pts = [np.array(q, float) for q in points]
    rad = np.broadcast_to(np.array(radius, float), (len(pts),))
    parts = [capsule(a, b, ra, rb) for a, b, ra, rb in zip(pts, pts[1:], rad, rad[1:])]
    return lambda p: np.min([s(p) for s in parts], axis=0)


def strap(points, thick, width, edge):
    """Flat band that follows a polyline drawn in the XZ plane. `width` runs along Y."""
    line = tube([(x, 0, z) for x, z in points], thick)

    def f(p):
        w = np.stack([line(p * [1, 0, 1]) + edge, np.abs(p[:, 1]) - width + edge], axis=1)
        return np.linalg.norm(np.maximum(w, 0), axis=1) + np.minimum(w.max(axis=1), 0) - edge

    return f


def half(axis, value, keep="below"):
    i = "xyz".index(axis)
    sign = 1 if keep == "below" else -1
    return lambda p: sign * (p[:, i] - value)


def join(*shapes, k=0.0):
    def f(p):
        d = shapes[0](p)
        for s in shapes[1:]:
            e = s(p)
            if k:
                h = np.maximum(k - np.abs(d - e), 0) / k
                d = np.minimum(d, e) - h**3 * k / 6
            else:
                d = np.minimum(d, e)
        return d

    return f


def cut(a, b, k=0.0):
    def f(p):
        d, e = a(p), -b(p)
        h = np.maximum(k - np.abs(d - e), 0) / k if k else 0
        return np.maximum(d, e) + h**3 * k / 6

    return f


def both(a, b, k=0.0):
    return cut(a, lambda p: -b(p), k)


def grow(a, d):
    return lambda p: a(p) - d


def surface_nets(vol):
    """One vertex per cell the surface crosses, one quad per crossed grid edge."""
    inside = vol < 0
    corners = np.array([[i, j, k] for i in (0, 1) for j in (0, 1) for k in (0, 1)])
    a, b, c = (m - 1 for m in vol.shape)
    count = sum(inside[i : i + a, j : j + b, k : k + c].astype(np.int8) for i, j, k in corners)
    cells = np.argwhere((count > 0) & (count < 8))
    index = np.full((a, b, c), -1, np.int64)
    index[tuple(cells.T)] = np.arange(len(cells))
    v = np.stack([vol[tuple((cells + o).T)] for o in corners], axis=1).astype(float)
    total, weight = np.zeros((len(cells), 3)), np.zeros(len(cells))
    for m, o in enumerate(corners):
        for n, q in enumerate(corners):
            if n > m and np.abs(o - q).sum() == 1:
                hit = (v[:, m] < 0) != (v[:, n] < 0)
                t = v[hit, m] / (v[hit, m] - v[hit, n])
                total[hit] += o + t[:, None] * (q - o)
                weight[hit] += 1
    pts = cells + total / weight[:, None]
    quads = []
    for ax in range(3):
        u, w = np.eye(3, dtype=int)[[(ax + 1) % 3, (ax + 2) % 3]]
        n = np.eye(3, dtype=int)[ax]
        s0 = inside[tuple(slice(0, m - d) for m, d in zip(vol.shape, n))]
        s1 = inside[tuple(slice(d, m) for m, d in zip(vol.shape, n))]
        e = np.argwhere(s0 != s1)
        e = e[(e @ u > 0) & (e @ w > 0) & (e @ u < [a, b, c] @ u) & (e @ w < [a, b, c] @ w)]
        q = np.stack([index[tuple((e - d).T)] for d in (u + w, w, 0 * u, u)], axis=1)
        flip = ~s0[tuple(e.T)]
        q[flip] = q[flip][:, ::-1]
        quads.append(q)
    return pts, np.concatenate(quads)


def mesh(name, shape, lo, hi, material, step=0.03):
    """Add `shape`, sampled inside the box lo..hi, to the scene."""
    lo, hi = np.array(lo, float), np.array(hi, float)
    n = np.ceil((hi - lo) / step).astype(int) + 1
    gx, gy, gz = (lo[i] + step * np.arange(n[i]) for i in range(3))
    vol = np.empty(n, np.float32)
    yz = np.stack(np.meshgrid(gy, gz, indexing="ij"), -1).reshape(-1, 2)
    for i, x in enumerate(gx):
        vol[i] = shape(np.column_stack([np.full(len(yz), x), yz])).reshape(n[1], n[2])
    pts, quads = surface_nets(vol)
    pts = pts * step + lo
    # Settle vertices on the true surface, then take normals from the field.
    e = step * 0.2

    def grad(p):
        g = np.stack([shape(p + d) - shape(p - d) for d in np.eye(3) * e], axis=1)
        return g / np.maximum(np.linalg.norm(g, axis=1, keepdims=True), 1e-9)

    for _ in range(2):
        pts -= grad(pts) * np.clip(shape(pts), -step, step)[:, None]
    me = bpy.data.meshes.new(name)
    me.from_pydata(pts.tolist(), [], quads.tolist())
    me.update()
    me.shade_smooth()
    me.normals_split_custom_set_from_vertices(grad(pts).tolist())
    ob = bpy.data.objects.new(name, me)
    me.materials.append(material)
    bpy.context.scene.collection.objects.link(ob)
    return ob
