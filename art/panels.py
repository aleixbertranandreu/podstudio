"""Make the pictures for the desktop panels from the app's: python3 art/panels.py

Every part of a family goes in the same square, at its own size and standing on the same line,
so that a panel only has to put them next to each other. PNG, which every desktop can open.
"""
from pathlib import Path

from PIL import Image, ImageChops, ImageFilter, ImageOps

root = Path(__file__).resolve().parent.parent
devices = root / "apps/desktop/src/assets/devices"
out = root / "panels/devices"
out.mkdir(parents=True, exist_ok=True)

# Heights of each bud and case next to each other, as in the app's DeviceArt.tsx.
PAIRED = {
    "airpods": (74, 66), "airpods_open": (70, 58), "airpods_pro": (72, 58),
    "beats_fit": (60, 58), "beats_buds": (54, 48), "powerbeats_pro": (70, 58),
}
SINGLE = ["airpods_max", "beats_studio", "beats_solo", "beats_wired"]
SCALE = 3


def lift(im):
    """Black ones a bit lighter, with a thin bright edge, to be seen over dark themes."""
    alpha = im.getchannel("A")
    light = im.convert("RGB").point(lambda v: round(255 * (v / 255) ** 0.72))
    inside = alpha.filter(ImageFilter.MinFilter(5)).filter(ImageFilter.GaussianBlur(2))
    edge = ImageChops.multiply(ImageChops.subtract(alpha, inside), alpha).point(lambda v: round(v * 0.45))
    light.paste((255, 255, 255), (0, 0), edge)
    light.putalpha(alpha)
    return light


def load(name):
    im = Image.open(devices / f"{name}.webp").convert("RGBA")
    return lift(im) if "beats" in name else im


def place(im, side, height):
    """Stands it in a square of `side`, with a soft shadow so that white shows over white."""
    box, foot = side * SCALE, 5 * SCALE
    h = min(height * SCALE, im.height * (box - 6) / im.width)
    im = im.resize((round(im.width * h / im.height), round(h)), Image.LANCZOS)
    at = ((box - im.width) // 2, box - foot - im.height)
    shade = Image.new("RGBA", (box, box))
    shade.paste((0, 0, 0, 90), (at[0], at[1] + 2 * SCALE), im.getchannel("A"))
    shade = shade.filter(ImageFilter.GaussianBlur(2 * SCALE))
    shade.alpha_composite(im, at)
    return shade


def save(im, name):
    im.save(out / f"{name}.png", optimize=True)


for family, (bud, case) in PAIRED.items():
    left = load(f"{family}-bud")
    fits = 56 / 74
    save(place(left, 64, bud * fits), f"{family}-left")
    save(place(ImageOps.mirror(left), 64, bud * fits), f"{family}-right")
    save(place(load(f"{family}-case"), 64, case * fits), f"{family}-case")
for family in SINGLE:
    save(place(load(f"{family}-single"), 96, 86), f"{family}-headphones")
