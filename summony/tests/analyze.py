#!/usr/bin/env python3
"""Analyze a summony window screenshot.

Crops the exact layer-surface region (from `hyprctl layers`) and reports:
- a coarse grid of average cell colors (a "fingerprint" of the view),
- the bounding box + fraction of pixels that differ from a reference image,
- the bbox of saturated (accent/colored) pixels, e.g. the BT switch or icons.

Usage: analyze.py shot.png [reference.png]
"""
import sys
from PIL import Image
import numpy as np

# Layer surface geometry from `hyprctl layers` (full-res screen coords).
WX, WY, WW, WH = 1580, 819, 680, 480


def crop(path):
    im = Image.open(path).convert("RGB")
    a = np.asarray(im, dtype=np.int16)
    return a[WY : WY + WH, WX : WX + WW]


def grid(a, cols=16, rows=12):
    h, w, _ = a.shape
    out = []
    for r in range(rows):
        row = []
        for c in range(cols):
            y0, y1 = int(r * h / rows), int((r + 1) * h / rows)
            x0, x1 = int(c * w / cols), int((c + 1) * w / cols)
            m = a[y0:y1, x0:x1].reshape(-1, 3).mean(axis=0)
            row.append("#%02x%02x%02x" % (int(m[0]), int(m[1]), int(m[2])))
        out.append(" ".join(row))
    return out


def diff(a, b):
    d = np.abs(a - b).max(axis=2)
    changed = d > 24
    if not changed.any():
        return None
    ys, xs = np.where(changed)
    return {
        "frac": float(changed.mean()),
        "bbox": (int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max())),
    }


def saturated_bbox(a):
    r, g, b = a[:, :, 0], a[:, :, 1], a[:, :, 2]
    mx = a.max(axis=2)
    mn = a.min(axis=2)
    sat = mx - mn
    mask = (sat > 40) & (mx > 80)
    if not mask.any():
        return None
    ys, xs = np.where(mask)
    return {
        "count": int(mask.sum()),
        "bbox": (int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max())),
    }


def main():
    a = crop(sys.argv[1])
    print(f"crop={WW}x{WH}  mean=#{int(a[:,:,0].mean()):02x}{int(a[:,:,1].mean()):02x}{int(a[:,:,2].mean()):02x}")
    for line in grid(a, cols=8, rows=6):
        print("  " + line)
    print("  -- fine grid (16x12) --")
    for line in grid(a):
        print("  " + line)
    sat = saturated_bbox(a)
    print("saturated:", sat)
    if len(sys.argv) > 2:
        b = crop(sys.argv[2])
        d = diff(a, b)
        print(f"diff vs {sys.argv[2]}:", d)


if __name__ == "__main__":
    main()
