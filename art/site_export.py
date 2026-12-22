"""Save the website's frames as WebP: python3 art/site_export.py RENDERS_DIR"""
import sys
from pathlib import Path

from PIL import Image

out = Path(__file__).resolve().parent.parent / "site/case"
out.mkdir(parents=True, exist_ok=True)
for f in sorted(Path(sys.argv[1]).glob("s*.png")):
    Image.open(f).convert("RGBA").save(out / (f.stem + ".webp"), quality=82, alpha_quality=85, method=6)
print(sum(f.stat().st_size for f in out.iterdir()) // 1024, "KB")
