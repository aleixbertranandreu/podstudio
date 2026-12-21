"""Our own 3D models of each headphone family. Nothing here comes from Apple or
Beats: every shape is built from the primitives in sdf.py."""
import bpy
import numpy as np

from sdf import (at, both, box, capsule, cut, cylinder, ellipsoid, grow, half, join, look, mesh, rot, slab, strap, tube)


def material(name, color, rough=0.3, coat=0.0, metal=0.0, sss=0.0, emit=0.0):
    m = bpy.data.materials.get(name)
    if m:
        return m
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"].inputs
    b["Base Color"].default_value = (*color, 1)
    b["Roughness"].default_value = rough
    b["Metallic"].default_value = metal
    b["Coat Weight"].default_value = coat
    b["Coat Roughness"].default_value = 0.06
    if sss:
        b["Subsurface Weight"].default_value = sss
        b["Subsurface Radius"].default_value = (0.3, 0.28, 0.26)
    if emit:
        b["Emission Color"].default_value = (*color, 1)
        b["Emission Strength"].default_value = emit
    return m


def white():
    return material("white", (0.86, 0.865, 0.88), 0.22, coat=0.6, sss=0.08)


def silicone(dark=False):
    return material("silicone-d", (0.035, 0.036, 0.042), 0.55) if dark else material("silicone", (0.8, 0.805, 0.82), 0.5, sss=0.25)


def black():
    return material("black", (0.012, 0.012, 0.014), 0.45)


def graphite():
    return material("graphite", (0.032, 0.034, 0.041), 0.38, coat=0.25)


def steel():
    return material("steel", (0.75, 0.76, 0.78), 0.2, metal=1.0)


def silver():
    return material("silver", (0.70, 0.72, 0.76), 0.34, metal=0.85)


def green():
    return material("led", (0.05, 0.9, 0.18), 0.3, emit=2.2)


def on_surface(shape, start, direction, depth=0.0):
    """March from `start` along `direction` to the surface of `shape`."""
    p = np.array(start, float)
    d = np.array(direction, float)
    d /= np.linalg.norm(d)
    for _ in range(80):
        p = p + d * max(float(shape(p[None])[0]), 0) * 0.9
    return p + d * depth


def inlay(name, body, centre, r, size, mat, lo, hi, lift=0.004, step=0.012):
    """A flush insert (grille, contact) that follows the surface of `body`."""
    pill = at(box(size[0], size[1], 0.35, min(size) * 0.98), centre, r)
    ob = mesh(name, both(grow(body, lift), both(pill, lambda p: -grow(body, -0.05)(p))), lo, hi, mat, step)
    return ob, pill


# ── Earbuds. Built as the left one; the camera is at -Y. ──────────────

def ear_tip(centre, axis, dark=False, s=1.0):
    r = look(axis)
    dome = ellipsoid(0.68 * s, 0.68 * s, 0.62 * s)
    shell = both(at(dome, (0, 0, 0)), half("z", 0.40 * s), k=0.16)
    shell = cut(shell, at(ellipsoid(0.56 * s, 0.56 * s, 0.5 * s), (0, 0, -0.42 * s)), k=0.05)
    hole = at(ellipsoid(0.25 * s, 0.25 * s, 0.5 * s), (0, 0, 0.5 * s))
    shell = cut(shell, hole, k=0.14)
    c = np.array(centre, float)
    mesh("tip", at(shell, c, r), c - 0.85 * s, c + 0.85 * s, silicone(dark), 0.018)
    mesh("tip-mesh", at(cylinder(0.27 * s, 0.03), c + np.array(r[:, 2]) * 0.1 * s, r), c - 0.5, c + 0.5, black(), 0.02)


def stem_bud(head, neck, stem, blend, vent, foot):
    """Head, neck and stem melted together, with a grille and a metal foot."""
    a, b, r0, r1 = stem
    body = join(join(head, neck, k=blend[0]), capsule(a, b, r0, r1), k=blend[1])
    c = on_surface(body, (vent[0], -3, vent[1]), (0, 1, 0))
    inlay("vent", body, c, look(vent[2]) @ rot("z", vent[3]), vent[4], black(), c - 0.6, c + 0.6, lift=0.005, step=0.01)
    lo, hi = (-1.5, -1.4, b[2] - 0.6), (1.7, 1.2, 1.3)
    band = both(half("z", foot + 0.05), half("z", foot - 0.05, "above"))
    mesh("foot", both(grow(body, 0.007), band), (b[0] - 0.5, b[1] - 0.5, foot - 0.1), (b[0] + 0.5, b[1] + 0.5, foot + 0.1), steel(), 0.008)
    mesh("bud", body, lo, hi, white(), 0.024)
    return body


def pro_bud():
    axis = np.array([0.80, -0.46, -0.40])
    stem_bud(
        at(ellipsoid(1.0, 0.86, 0.86), (0, 0, 0), rot("y", 34)),
        capsule((0.25, -0.1, -0.1), axis * 0.98, 0.62, 0.47),
        ((-0.42, 0.12, -0.35), (-0.42, 0.12, -2.55), 0.37, 0.325),
        (0.5, 0.42),
        (-0.45, 0.33, (-0.34, -0.86, 0.36), -32, (0.36, 0.115)),
        -2.72,
    )
    ear_tip(axis * 1.32, axis)


def hard_grille(body, start, axis, size):
    """Speaker opening moulded into the shell (no silicone tip)."""
    c = on_surface(body, start, -np.array(axis))
    inlay("speaker", body, c, look(axis) @ rot("z", 62), size, black(), c - 0.7, c + 0.7, lift=0.005, step=0.012)


def classic_bud():
    axis = np.array([0.78, -0.50, -0.38])
    body = stem_bud(
        at(ellipsoid(0.86, 0.78, 0.76), (0, 0, 0), rot("y", 30)),
        capsule((0.1, 0, 0), axis * 0.62, 0.6, 0.42),
        ((-0.40, 0.1, -0.2), (-0.40, 0.1, -3.05), 0.33, 0.29),
        (0.5, 0.34),
        (-0.38, 0.36, (-0.3, -0.86, 0.42), -28, (0.2, 0.085)),
        -3.16,
    )
    hard_grille(body, axis * 3, axis, (0.34, 0.2))


def open_bud():
    axis = np.array([0.80, -0.50, -0.34])
    body = stem_bud(
        at(ellipsoid(1.04, 0.9, 0.9), (0, 0, 0), rot("y", 32)),
        capsule((0.2, 0, 0), axis * 0.72, 0.68, 0.5),
        ((-0.46, 0.12, -0.3), (-0.46, 0.12, -2.4), 0.37, 0.32),
        (0.5, 0.42),
        (-0.46, 0.36, (-0.34, -0.86, 0.36), -30, (0.3, 0.1)),
        -2.56,
    )
    hard_grille(body, axis * 3, axis, (0.42, 0.24))


def ring(body, c, normal, rx, rz, width=0.014):
    """Thin seam around the button."""
    r = look(normal)

    def f(p):
        q = (p - c) @ r
        return np.maximum(np.abs(np.hypot(q[:, 0] / rx, q[:, 1] / rz) - 1) * min(rx, rz) - width, np.abs(q[:, 2]) - 0.5)

    e = max(rx, rz) + 0.1
    mesh("seam", both(both(grow(body, 0.004), lambda p: -grow(body, -0.04)(p)), f), c - [e, 0.35, e], c + [e, 0.45, e], black(), 0.011)


def button_bud(head, axis, face, button, tip=0.8):
    neck = capsule((0.2, 0, 0), axis * 1.0, 0.6, 0.42)
    body = join(head, neck, k=0.4)
    c = on_surface(body, np.array(face) * 4, -np.array(face))
    ring(body, c, face, *button)
    mesh("bud", body, (-1.7, -1.3, -2.2), (1.6, 1.3, 2.3), graphite(), 0.022)
    ear_tip(axis * 1.36, axis, dark=True, s=tip)


def fit_bud():
    axis = np.array([0.84, -0.42, -0.18])
    button_bud(ellipsoid(1.08, 0.78, 1.02), axis, (-0.25, -0.95, 0.05), (0.52, 0.52), 0.84)
    a = np.radians(np.linspace(196, -20, 22))
    wing = [(-0.12 + 0.62 * np.cos(t), 0.12, 1.02 + 0.72 * np.sin(t)) for t in a]
    mesh("wing", tube(wing, np.linspace(0.27, 0.15, 22)), (-1.4, -0.4, 0.2), (1, 0.6, 2.2), silicone(True), 0.02)


def stemless_bud():
    axis = np.array([0.84, -0.42, -0.12])
    button_bud(at(ellipsoid(1.0, 0.74, 1.14), (0, 0, 0), rot("y", 8)), axis, (-0.25, -0.95, 0.05), (0.5, 0.68), 0.82)


def hook_bud():
    axis = np.array([0.84, -0.42, 0.05])
    button_bud(at(box(0.82, 0.62, 1.12, 0.6), (0, 0, -0.35), rot("y", 8)), axis, (-0.25, -0.95, 0.05), (0.42, 0.6), 0.78)
    a = np.radians(np.linspace(188, -42, 34))
    hook = [(0.52 + 1.12 * np.cos(t), 0.25, 1.05 + 1.28 * np.sin(t)) for t in a] + [(1.2, 0.3, -0.35), (0.98, 0.32, -0.85)]
    hook = [(-0.5, 0.15, 0.1)] + hook
    mesh("hook", tube(hook, np.concatenate([[0.3], np.linspace(0.24, 0.15, len(hook) - 3), [0.17, 0.2]])), (-1.2, -0.4, -1.3), (2.1, 0.8, 2.8), graphite(), 0.024)


def pebble(w, h, d, corner):
    return slab(w / 2, h / 2, d / 2, corner, d / 2 * 0.86)


def case(w, h, d, corner, seam, dark=False, led=True):
    """Closed case, in centimetres. Returns the outer shape."""
    outer = pebble(w, h, d, corner)
    mat = graphite() if dark else white()
    lo, hi = (-w / 2 - 0.1, -d / 2 - 0.1, -h / 2 - 0.1), (w / 2 + 0.1, d / 2 + 0.1, h / 2 + 0.1)
    z = h / 2 - seam
    groove = lambda p: np.abs(p[:, 2] - z) - 0.014
    shell = cut(outer, both(groove, lambda p: -grow(outer, -0.09)(p)), k=0.03)
    lip = both(at(capsule((-0.62, -d / 2, 0), (0.62, -d / 2, 0), 0.075), (0, 0, z + 0.05)), half("z", z + 0.03, "above"))
    shell = cut(shell, lip, k=0.06)
    c = on_surface(outer, (0, -4, z - 0.85), (0, 1, 0))
    pin = at(cylinder(0.05, 0.2), c, rot("x", 90))
    mesh("case", cut(shell, pin, k=0.015), lo, hi, mat, 0.026)
    mesh("led", both(at(cylinder(0.05, 0.2), c, rot("x", 90)), grow(outer, -0.006)), c - 0.1, c + 0.1, green() if led else black(), 0.008)


# ── One-piece headphones, in centimetres. ─────────────────────────────

def arch(rx, rz, z0, n=64, span=180):
    a = np.radians(np.linspace(90 + span / 2, 90 - span / 2, n))
    return [(rx * np.cos(t), z0 + rz * np.sin(t)) for t in a]


def sided(name, build, lo, hi, mat, step):
    """The same part on both sides of the head."""
    lo, hi = np.array(lo, float), np.array(hi, float)
    mesh(name + "-r", build, lo, hi, mat, step)
    mesh(name + "-l", lambda p: build(p * [-1, 1, 1]), lo * [0, 1, 1] - hi * [1, 0, 0], hi * [0, 1, 1] - lo * [1, 0, 0], mat, step)


def cushion(shape, hole, x):
    """Ear cushion: a soft ring with an opening for the ear."""
    turn = rot("z", 90)
    return cut(at(shape, (x, 0, -5), turn), at(hole, (x, 0, -5), turn), k=0.8)


def max_headphones():
    turn = rot("z", 90)
    fabric = material("fabric", (0.50, 0.52, 0.56), 0.85)
    cup = at(slab(3.35, 4.3, 1.15, 2.7, 1.0), (7.6, 0, -5), turn)
    sided("cup", cup, (6, -3.6, -9.5), (9, 3.6, -0.5), silver(), 0.07)
    sided("cushion", cushion(slab(3.15, 4.1, 1.05, 2.6, 0.95), slab(1.7, 2.6, 3, 1.6, 0.2), 5.6), (4.3, -3.5, -9.4), (6.9, 3.5, -0.6), fabric, 0.07)
    sided("arm", capsule((7.6, 0, -1.2), (7.35, 0, 2.6), 0.33), (6.9, -0.5, -1.4), (8.1, 0.5, 3), steel(), 0.04)
    for y in (-1.55, 1.55):
        mesh("rail", tube([(7.35 * np.cos(t), y * min(1, np.sin(t) * 2.2), 2.4 + 5.4 * np.sin(t)) for t in np.radians(np.linspace(180, 0, 40))], 0.3), (-7.8, -2, 2), (7.8, 2, 8.3), steel(), 0.06)
    mesh("canopy", strap(arch(6.95, 4.9, 2.6, span=136), 0.12, 1.5, 0.1), (-7.4, -1.7, 2), (7.4, 1.7, 8), fabric, 0.05)
    mesh("crown", at(cylinder(0.42, 0.42, 0.12), (7.7, -1.5, -0.62)), (7.1, -2.1, -1.2), (8.3, -0.9, 0), steel(), 0.03)


def over_ear(cup, pad, hole, band, ring):
    turn = rot("z", 90)
    outer = at(ellipsoid(*cup), (7.3, 0, -5), turn)
    outer = both(outer, half("x", 7.0, "above"), k=0.5)

    def disc(p):
        return np.abs(np.hypot(p[:, 1], p[:, 2] + 5) - ring) - 0.05

    sided("cup", cut(outer, both(disc, lambda p: -grow(outer, -0.09)(p)), k=0.05), (6.2, -4.2, -9.6), (9.6, 4.2, -0.4), graphite(), 0.065)
    sided("cushion", cushion(at(ellipsoid(*pad), (0, 0, 0)), ellipsoid(*hole), 6.2), (4.4, -4, -9.4), (7.4, 4, -0.6), silicone(True), 0.07)
    rx, rz, thick, width = band
    sided("arm", strap([(7.75, -3.4), (7.7, -0.5), (rx, 2.6)], thick * 0.8, width * 0.8, 0.18), (6.4, -1.6, -4), (8.6, 1.6, 3.2), graphite(), 0.05)
    mesh("band", strap(arch(rx, rz, 1.4), thick, width, 0.26), (-8.3, -2, 0.6), (8.3, 2, 9), graphite(), 0.065)


def studio_headphones():
    over_ear((3.6, 1.9, 4.2), (3.4, 1.35, 4.0), (1.7, 3, 2.3), (7.3, 6.4, 0.42, 1.5), 1.6)


def solo_headphones():
    over_ear((3.0, 1.6, 3.3), (2.8, 1.25, 3.1), (1.0, 3, 1.2), (7.2, 6.6, 0.34, 1.15), 1.35)


def neckband():
    a = np.radians(np.linspace(180, 360, 30))
    cable = [(-2.2, 0, 0.6)] + [(2.2 * np.cos(t), 0, -0.6 + 2.6 * np.sin(t)) for t in a] + [(2.2, 0, 0.6)]
    mesh("cable", tube(cable, 0.16), (-2.6, -0.4, -3.6), (2.6, 0.4, 0.9), silicone(True), 0.024)
    axis = np.array([0.8, -0.5, -0.1])
    for m in (1, -1):
        x = 2.2 * m
        wire = [(x, 0, 0.6), (x * 1.03, 0, 1.6), (x * 0.99, 0, 2.6), (x, 0, 3.3)]
        mesh("wire", tube(wire, 0.075), (x - 0.4, -0.3, 0.4), (x + 0.4, 0.3, 3.5), silicone(True), 0.018)
        mesh("pod", at(box(0.36, 0.3, 0.95, 0.27), (x, 0, 0.1)), (x - 0.5, -0.5, -1), (x + 0.5, 0.5, 1.2), graphite(), 0.022)
        ax = axis * [-m, 1, 1]
        head = join(at(ellipsoid(0.62, 0.5, 0.56), (x, 0, 3.4)), capsule((x, 0, 3.4), np.array([x, 0, 3.4]) + ax * 0.55, 0.36, 0.26), k=0.2)
        mesh("bud", head, (x - 1, -0.8, 2.6), (x + 1, 0.8, 4.2), graphite(), 0.018)
        ear_tip(np.array([x, 0, 3.4]) + ax * 0.82, ax, dark=True, s=0.5)


# ── Open case, for the README film. ───────────────────────────────────

SEAT = 0.68  # earbuds are drawn a little larger than life once they're out


def group(name, build):
    """Build something under one empty, so it can be moved as a piece."""
    before = set(bpy.context.scene.objects)
    result = build()
    empty = bpy.data.objects.new(name, None)
    bpy.context.scene.collection.objects.link(empty)
    for ob in set(bpy.context.scene.objects) - before - {empty}:
        ob.parent = empty
    return empty, result


def open_case(w=6.06, h=4.5, d=2.17, corner=1.75, seam=1.55, seat=(1.42, 0.1, -0.05)):
    """Returns the lid's empty (at the hinge) and where the seam is."""
    z = h / 2 - seam
    outer = pebble(w, h, d, corner)
    lo, hi = np.array([-w / 2 - 0.1, -d / 2 - 0.1, -h / 2 - 0.1]), np.array([w / 2 + 0.1, d / 2 + 0.1, h / 2 + 0.1])

    def wells(p):
        q = (np.column_stack([np.abs(p[:, 0]), p[:, 1:]]) - np.array([seat[0], seat[1], z + seat[2]])) / SEAT
        head = ellipsoid(1.12, 1.06, 1.0)(q)
        stem = capsule((0.42, 0.12, 0), (0.42, 0.12, -2.8), 0.46)(q)
        tip = ellipsoid(0.86, 0.86, 0.8)(q - np.array([-1.0, -0.42, -0.42]))
        return join(lambda _: head, lambda _: stem, lambda _: tip, k=0.2)(q) * SEAT

    base = cut(both(outer, half("z", z - 0.012), k=0.05), wells, k=0.07)
    mesh("base", base, lo, [hi[0], hi[1], z + 0.05], white(), 0.024)
    c = on_surface(outer, (0, -4, z - 0.85), (0, 1, 0))
    mesh("led", both(at(cylinder(0.05, 0.2), c, rot("x", 90)), grow(outer, 0.004)), c - 0.1, c + 0.1, green(), 0.008)
    hinge = np.array([0, d / 2 - 0.12, z])

    def lid():
        top = cut(both(outer, half("z", z + 0.012, "above"), k=0.05), grow(outer, -0.17), k=0.05)
        mesh("lid", lambda p: top(p + hinge), [lo[0], lo[1] - hinge[1], -0.05], [hi[0], hi[1] - hinge[1] + 0.05, hi[2] - z], white(), 0.024)
        mesh("hinge", at(capsule((-0.75, 0, 0), (0.75, 0, 0), 0.1), (0, 0.02, 0)), (-0.9, -0.2, -0.2), (0.9, 0.2, 0.2), steel(), 0.02)

    empty, _ = group("lid", lid)
    empty.location = hinge
    return empty, z
