"""Önizleme renderlarından tek bir bakış sayfası: python3 tools/sheet.py out.jpg zx6r mt25 ..."""
import sys
from PIL import Image
out, ids = sys.argv[1], sys.argv[2:]
shots = ["34", "yan", "viraj", "wheelie"]
W = Image.new("RGB", (480 * len(shots), 300 * len(ids)))
for r, b in enumerate(ids):
    for c, s in enumerate(shots):
        W.paste(Image.open(f"renders/{b}_{s}.png").resize((480, 300)), (c * 480, r * 300))
W.save(out, quality=85)
