#!/usr/bin/env python3
"""Locate the summony window in a full-screen grim shot and report its bbox.

The window is a large solid-ish rounded rect (CSD) with a shadow, centered on
the screen over a busy desktop. We sample the screen center to get the window
bg color, then grow a box outward while border pixels stay window-like (close
to the bg color, or a desaturated darker shadow).
"""
import sys
from PIL import Image
import numpy as np


def main(path):
    im = Image.open(path).convert("RGB")
    a = np.asarray(im, dtype=np.int16)
    H, W, _ = a.shape
    cy, cx = H // 2, W // 2
    # Median of a patch: robust against text/icons under the center point.
    patch = a[cy - 16 : cy + 16, cx - 16 : cx + 16].reshape(-1, 3)
    bg = np.median(patch, axis=0)
    MAXGROW = 500  # window + shadow is well under this per direction

    def window_like(px):
        d = np.abs(px.astype(np.int16) - bg.astype(np.int16)).max()
        if d <= 24:
            return True
        mx, mn = px.max(), px.min()
        sat = mx - mn
        return px.max() < bg.max() and sat < 30

    top = cy
    while top > 0 and (cy - top) < MAXGROW and window_like(a[top, cx]):
        top -= 1
    bot = cy
    while bot < H - 1 and (bot - cy) < MAXGROW and window_like(a[bot, cx]):
        bot += 1
    left = cx
    while left > 0 and (cx - left) < MAXGROW and window_like(a[cy, left]):
        left -= 1
    right = cx
    while right < W - 1 and (right - cx) < MAXGROW and window_like(a[cy, right]):
        right += 1
    print(f"image={W}x{H}")
    print(f"center_bg={tuple(int(v) for v in bg)}")
    print(
        f"window_bbox_fullres=({left},{top})-({right},{bot})"
        f"  w={right - left} h={bot - top}"
    )
    print(
        f"window_bbox_1920=({left // 2},{top // 2})-({right // 2},{bot // 2})"
        f"  w={(right - left) // 2} h={(bot - top) // 2}"
    )


if __name__ == "__main__":
    main(sys.argv[1])
