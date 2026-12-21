"""The README film: the case opens, the earbuds fly out, turn and go back in.

blender -b -P art/film.py -- OUT_DIR [--px 1200] [--samples 40] [--from 0] [--step 1] [--threads 0]
"""
import math
import os
import sys

import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import models as M  # noqa: E402
import render as R  # noqa: E402

FRAMES = 132  # 5.5 s at 24 fps


def ease(t, a, b):
    """0 before a, 1 after b, smooth (and a little eager) in between."""
    x = min(max((t - a) / (b - a), 0), 1)
    return x * x * x * (x * (6 * x - 15) + 10)


def bump(t, a, b, c, d):
    return ease(t, a, b) * (1 - ease(t, c, d))


def main():
    args = sys.argv[sys.argv.index("--") + 1 :]
    opt = {"--px": 1200, "--samples": 40, "--threads": 0, "--from": 0, "--step": 1}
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
    s.render.resolution_y = round(opt["--px"] * 0.6)
    s.render.use_persistent_data = True
    cam = s.camera
    cam.data.type, cam.data.lens, cam.data.sensor_width = "PERSP", 85, 36
    cam.data.shift_y = 0.075  # room above for the name

    for f in range(opt["--from"], FRAMES, opt["--step"]):
        path = os.path.join(out, f"f{f:03d}.png")
        if os.path.exists(path):  # so an interrupted render can go on
            continue
        t = f / FRAMES
        opened = bump(t, 0.03, 0.20, 0.80, 0.95)
        lid.rotation_euler = (math.radians(-104 * opened), 0, 0)
        for ob, m, lag in ((left, -1, 0.0), (right, 1, 0.025)):
            up = bump(t, 0.13 + lag, 0.30 + lag, 0.70 - lag, 0.87 - lag)
            away = bump(t, 0.20 + lag, 0.42 + lag, 0.62 - lag, 0.80 - lag)
            spin = ease(t, 0.17 + lag, 0.48 + lag) - ease(t, 0.56 - lag, 0.83 - lag)
            float_ = math.sin((t * 2 + lag * 5) * 2 * math.pi) * 0.07 * away
            seat = Vector((m * 1.42, 0.1, seam - 0.05))
            spot = Vector((m * 4.5, -1.6, 1.6))
            pos = Vector((
                seat.x + (spot.x - seat.x) * away,
                seat.y + (spot.y - seat.y) * away,
                seat.z + (2.6 * up * (1 - away)) + (spot.z - seat.z) * away + float_,
            ))
            size = M.SEAT + (1.02 - M.SEAT) * away
            turn = Matrix.Rotation(math.radians(-m * (360 * spin + 14 * math.sin(t * 4 * math.pi) * away)), 4, "Z") @ Matrix.Rotation(math.radians(m * 9 * away), 4, "Y")
            flip = Matrix.Diagonal((-m, 1, 1, 1))
            ob.matrix_world = Matrix.Translation(pos) @ turn @ Matrix.Scale(size, 4) @ flip
        push = away
        tilt = math.radians(9)
        dist = 30.5 - 0.5 * push
        cam.location = (0, -dist * math.cos(tilt), 0.55 + dist * math.sin(tilt))
        cam.rotation_euler = (math.radians(90) - tilt, 0, 0)
        s.cycles.seed = 1
        s.render.filepath = path
        bpy.ops.render.render(write_still=True)


main()
