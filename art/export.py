"""Trim the renders and save them for the app: python3 art/export.py RENDERS_DIR"""
import sys
from pathlib import Path

from PIL import Image

out = Path(__file__).resolve().parent.parent / "apps/desktop/src/assets/devices"
out.mkdir(parents=True, exist_ok=True)
for f in sorted(Path(sys.argv[1]).glob("*-*.png")):
    im = Image.open(f).convert("RGBA")
    im = im.crop(im.getchannel("A").point(lambda a: 255 if a > 8 else 0).getbbox())
    # Three times the largest size on screen.
    im.thumbnail((400, 290), Image.LANCZOS)
    im.save(out / (f.stem + ".webp"), quality=88, method=6)
    print(f.stem, im.size, (out / (f.stem + ".webp")).stat().st_size)
