"""Put the name behind the film frames: python3 art/hero.py FRAMES_DIR"""
import io
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
INTER = ROOT / "apps/desktop/node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2"
FPS = 24

font = instantiateVariableFont(TTFont(INTER), {"wght": 680})
font.flavor = None
buf = io.BytesIO()
font.save(buf)

frames = [Image.open(f).convert("RGBA") for f in sorted(Path(sys.argv[1]).glob("f*.png"))]
w, h = frames[0].size


def word(color):
    """The name, tightly spaced, across the picture."""
    s = 2
    f = ImageFont.truetype(io.BytesIO(buf.getvalue()), 212 * s)
    track = -9 * s
    text = "PodStudio"
    total = sum(f.getlength(ch) + track for ch in text) - track
    layer = Image.new("RGBA", (w * s, h * s), color + (0,))
    d = ImageDraw.Draw(layer)
    x = (w * s - total) / 2
    for ch in text:
        d.text((x, 214 * s), ch, font=f, fill=color + (255,), anchor="ls")
        x += f.getlength(ch) + track
    return layer.resize((w, h), Image.LANCZOS)


for theme, color in (("dark", (240, 240, 242)), ("light", (25, 25, 27))):
    back = word(color)
    done = [Image.alpha_composite(back, f) for f in frames]
    # Nothing moves right before the loop: hold the closed case for a moment.
    times = [round((i + 1) * 1000 / FPS) - round(i * 1000 / FPS) for i in range(len(done))]
    times[-1] += 500
    out = ROOT / f"docs/readme/hero-{theme}.webp"
    done[0].save(out, save_all=True, append_images=done[1:], duration=times, loop=0, quality=72, alpha_quality=80, method=4, minimize_size=False)
    done[len(done) // 2].save(ROOT / f"docs/readme/hero-{theme}.png", optimize=True)
    print(out.name, len(done), "frames", out.stat().st_size // 1024, "KB")
