"""Report the largest connected red region in probe screenshots.

The probe window paints a solid red box; wallpaper reds are sparse dots,
so the largest connected component identifies the box (and its absence).
"""
import sys

from PIL import Image


def largest_red_component(path):
    im = Image.open(path).convert("RGB").resize((1920, 1080))
    px = im.load()
    w, h = im.size
    mask = [[False] * w for _ in range(h)]
    for y in range(h):
        row = mask[y]
        for x in range(w):
            r, g, b = px[x, y]
            row[x] = r > 240 and g < 20 and b < 20
    best = None
    for y in range(h):
        for x in range(w):
            if not mask[y][x]:
                continue
            # BFS
            stack = [(x, y)]
            mask[y][x] = False
            comp = [(x, y)]
            while stack:
                cx, cy = stack.pop()
                for nx, ny in ((cx + 1, cy), (cx - 1, cy), (cx, cy + 1), (cx, cy - 1)):
                    if 0 <= nx < w and 0 <= ny < h and mask[ny][nx]:
                        mask[ny][nx] = False
                        stack.append((nx, ny))
                        comp.append((nx, ny))
            if best is None or len(comp) > best[0]:
                xs = [c[0] for c in comp]
                ys = [c[1] for c in comp]
                best = (len(comp), min(xs), min(ys), max(xs), max(ys))
    if best is None:
        print(f"{path}: no red")
    else:
        n, x0, y0, x1, y1 = best
        print(
            f"{path}: largest red component {n} px, "
            f"box=({x0},{y0})-({x1},{y1}) w={x1 - x0} h={y1 - y0}"
        )


for p in sys.argv[1:]:
    largest_red_component(p)
