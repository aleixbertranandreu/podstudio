"""blender -b -P art/render.py -- OUT_DIR [family/part ...] [--px 480] [--samples 96]"""
import math
import os
import sys

import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import models as M  # noqa: E402

# name: (builder, centre of the picture, width in model units, turn in degrees)
PARTS = {
    "airpods/bud": (M.classic_bud, (0.05, 0, -1.2), 4.9, 0),
    "airpods/case": (lambda: M.case(4.43, 5.35, 2.13, 1.35, 1.62, led=False), (0, 0, 0), 5.8, 0),
    "airpods_open/bud": (M.open_bud, (0.05, 0, -0.9), 4.3, 0),
    "airpods_open/case": (lambda: M.case(5.44, 4.64, 2.14, 1.8, 1.5, led=False), (0, 0, 0), 5.8, 0),
    "airpods_pro/bud": (M.pro_bud, (0.2, 0, -0.9), 4.3, 0),
    "airpods_pro/case": (lambda: M.case(6.06, 4.5, 2.17, 1.75, 1.55, led=False), (0, 0, 0), 6.4, 0),
    "beats_fit/bud": (M.fit_bud, (0.3, 0, 0.35), 3.8, 0),
    "beats_fit/case": (lambda: M.case(6.2, 4.8, 2.85, 2.2, 1.6, dark=True, led=False), (0, 0, 0), 6.6, 0),
    "beats_buds/bud": (M.stemless_bud, (0.3, 0, 0), 3.4, 0),
    "beats_buds/case": (lambda: M.case(7.2, 4.4, 2.6, 2.1, 1.5, dark=True, led=False), (0, 0, 0), 7.6, 0),
    "powerbeats_pro/bud": (M.hook_bud, (0.5, 0, 0.45), 4.7, 0),
    "powerbeats_pro/case": (lambda: M.case(7.2, 5.4, 3.2, 1.9, 2.3, dark=True, led=False), (0, 0, 0), 7.6, 0),
    "airpods_max/single": (M.max_headphones, (0, 0, -0.7), 19.5, -30),
    "beats_studio/single": (M.studio_headphones, (0, 0, -0.7), 19.5, -30),
    "beats_solo/single": (M.solo_headphones, (0, 0, -0.2), 19.5, -30),
    "beats_wired/single": (M.neckband, (0, 0, 0.35), 8.4, 0),
}


def area(name, loc, size, power, target=(0, 0, 0)):
    l = bpy.data.lights.new(name, "AREA")
    l.shape, l.size, l.size_y, l.energy = "RECTANGLE", size[0], size[1], power
    o = bpy.data.objects.new(name, l)
    o.location = loc
    o.rotation_euler = (Vector(target) - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
    bpy.context.scene.collection.objects.link(o)


def studio(opt, centre, span):
    s = bpy.context.scene
    s.render.engine = "CYCLES"
    s.render.threads_mode, s.render.threads = "FIXED", opt["--threads"] or max(1, (os.cpu_count() or 4) * 3 // 4)
    s.cycles.samples = opt["--samples"]
    s.cycles.use_denoising = True
    s.render.film_transparent = True
    s.render.resolution_x = s.render.resolution_y = opt["--px"]
    s.view_settings.view_transform = "Standard"
    s.world = bpy.data.worlds.new("w")
    s.world.use_nodes = True
    bg = s.world.node_tree.nodes["Background"].inputs
    bg[0].default_value, bg[1].default_value = (0.9, 0.93, 1, 1), 0.42
    # A big soft key above, two strips for the long highlights, a rim behind.
    area("key", (-3, -7, 8), (7, 5), 620)
    area("left", (-8, -3, 0.5), (1.6, 9), 210)
    area("right", (8, -3, 0.5), (1.6, 9), 210)
    area("rim", (0, 7, 5), (8, 2), 260)
    cam = bpy.data.cameras.new("c")
    cam.type, cam.ortho_scale = "ORTHO", span
    o = bpy.data.objects.new("c", cam)
    tilt = math.radians(4)
    o.location = (centre[0], centre[1] - 20 * math.cos(tilt), centre[2] + 20 * math.sin(tilt))
    o.rotation_euler = (math.radians(90) - tilt, 0, 0)
    s.collection.objects.link(o)
    s.camera = o


def main():
    args = sys.argv[sys.argv.index("--") + 1 :]
    opt = {"--px": 480, "--samples": 96, "--threads": 0}
    names = []
    out = args.pop(0)
    while args:
        a = args.pop(0)
        if a in opt:
            opt[a] = int(args.pop(0))
        else:
            names.append(a)
    for name in names or PARTS:
        bpy.ops.wm.read_factory_settings(use_empty=True)
        build, centre, span, turn = PARTS[name]
        build()
        # Model everything at the size of an earbud so the lights stay the same.
        k = 4.4 / span
        fit = Matrix.Scale(k, 4) @ Matrix.Rotation(math.radians(turn), 4, "Z")
        for ob in bpy.context.scene.objects:
            ob.matrix_world = fit
        centre, span = tuple(c * k for c in centre), 4.4
        studio(opt, centre, span)
        bpy.context.scene.render.filepath = os.path.join(out, name.replace("/", "-") + ".png")
        bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    main()
