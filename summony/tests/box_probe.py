"""Fast probe-box detector: bounding box + pixel count of a solid color.

Downscales to 1920x1080 first (multiply coords by 2 for full-res screen
coords). Thresholds are loose to survive resize/antialiasing and
compositor dimming of unfocused windows.

Usage: box_probe.py <magenta|red|cyan|yellow|all> <png> [png ...]
"""
import sys

import numpy as np
from PIL import Image

COLORS = {
    "magenta": lambda a: (a[..., 0] > 180) & (a[..., 1] < 60) & (a[..., 2] > 180),
    "red": lambda a: (a[..., 0] > 180) & (a[..., 1] < 60) & (a[..., 2] < 60),
    "cyan": lambda a: (a[..., 0] < 60) & (a[..., 1] > 180) & (a[..., 2] > 180),
    "yellow": lambda a: (a[..., 0] > 180) & (a[..., 1] > 180) & (a[..., 2] < 60),
}


def report(path, names):
    im = Image.open(path).convert("RGB").resize((1920, 1080))
    a = np.asarray(im, dtype=np.uint8)
    parts = []
    for name in names:
        m = COLORS[name](a)
        n = int(m.sum())
        if n == 0:
            parts.append(f"{name}: none")
            continue
        ys, xs = np.nonzero(m)
        parts.append(
            f"{name}: {n} px box=({xs.min()},{ys.min()})-({xs.max()},{ys.max()}) "
            f"w={xs.max() - xs.min()} h={ys.max() - ys.min()}"
        )
    print(f"{path}: " + " | ".join(parts))


def main():
    color = sys.argv[1]
    names = list(COLORS) if color == "all" else [color]
    for p in sys.argv[2:]:
        report(p, names)


if __name__ == "__main__":
    main()
