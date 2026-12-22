"""The website's opening picture: the case opens and the earbuds come out.

blender -b -P art/site.py -- OUT_DIR [--px 1280] [--samples 24] [--from 0] [--step 1] [--threads 0]
Then: python3 art/site_export.py OUT_DIR
"""
import math
import os
import sys

import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import models as M  # noqa: E402
import render as R  # noqa: E402

FRAMES = 24


def ease(t, a, b):
    x = min(max((t - a) / (b - a), 0), 1)
    return x * x * x * (x * (6 * x - 15) + 10)


def main():
    args = sys.argv[sys.argv.index("--") + 1 :]
    opt = {"--px": 1280, "--samples": 24, "--threads": 0, "--from": 0, "--step": 1}
    out = args.pop(0)
    while args:
        key = args.pop(0)
        opt[key] = int(args.pop(0))

    bpy.ops.wm.read_factory_settings(use_empty=True)
    lid, seam = M.open_case()
    left, _ = M.group("left", M.pro_bud)
    right, _ = M.group("right", M.pro_bud)
    R.studio(opt, (0, 0, 0), 12.4)
    s = bpy.context.scene
    s.render.resolution_y = round(opt["--px"] * 0.68)
    s.render.use_persistent_data = True
    # The page behind it is this colour: let the plastic pick it up.
    s.world.node_tree.nodes["Background"].inputs[0].default_value = (1.0, 0.74, 0.64, 1)
    s.world.node_tree.nodes["Background"].inputs[1].default_value = 0.44
    bpy.ops.mesh.primitive_plane_add(size=60, location=(0, 0, -2.25))
    bpy.context.object.is_shadow_catcher = True
    cam = s.camera
    cam.data.type, cam.data.lens, cam.data.sensor_width = "PERSP", 85, 36
    cam.data.shift_y = 0.045
    tilt = math.radians(12)
    dist = 33
    cam.location = (0, -dist * math.cos(tilt), 0.55 + dist * math.sin(tilt))
    cam.rotation_euler = (math.radians(90) - tilt, 0, 0)

    for f in range(opt["--from"], FRAMES, opt["--step"]):
        path = os.path.join(out, f"s{f:02d}.png")
        if os.path.exists(path):
            continue
        t = f / (FRAMES - 1)
        lid.rotation_euler = (math.radians(-104 * ease(t, 0, 0.5)), 0, 0)
        for ob, m, lag in ((left, -1, 0.0), (right, 1, 0.05)):
            up = ease(t, 0.26 + lag, 0.72 + lag)
            away = ease(t, 0.42 + lag, 0.95 + lag)
            seat = Vector((m * 1.42, 0.1, seam - 0.05))
            spot = Vector((m * 4.95, -1.4, 1.75 if m < 0 else 1.15))
            pos = Vector((
                seat.x + (spot.x - seat.x) * away,
                seat.y + (spot.y - seat.y) * away,
                seat.z + 2.7 * up * (1 - away) + (spot.z - seat.z) * away,
            ))
            size = M.SEAT + (1.12 - M.SEAT) * away
            turn = Matrix.Rotation(math.radians(-m * 360 * ease(t, 0.3 + lag, 0.95 + lag)), 4, "Z") @ Matrix.Rotation(math.radians(m * (16 if m < 0 else 11) * away), 4, "Y")
            ob.matrix_world = Matrix.Translation(pos) @ turn @ Matrix.Scale(size, 4) @ Matrix.Diagonal((-m, 1, 1, 1))
        s.cycles.seed = 1
        s.render.filepath = path
        bpy.ops.render.render(write_still=True)


main()
