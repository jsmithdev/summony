#!/usr/bin/env python3
"""Click at absolute screen coords via a virtual evdev UInput mouse.

Moves the real cursor from its current position (queried via
`hyprctl cursorpos`) using relative events, then left-clicks.

Usage: click.py <x> <y>
"""
import subprocess
import sys
import time

import evdev
from evdev import ecodes as e


def cursor_pos():
    out = subprocess.check_output(["hyprctl", "cursorpos"], text=True)
    x, y = out.strip().split(",")
    return int(x.strip()), int(y.strip())


def main():
    tx, ty = int(sys.argv[1]), int(sys.argv[2])
    dev = evdev.UInput(
        {e.EV_REL: [e.REL_X, e.REL_Y], e.EV_KEY: [e.BTN_LEFT]},
        name="summony-test-mouse",
        version=1,
    )
    cx, cy = cursor_pos()
    dx, dy = tx - cx, ty - cy
    while abs(dx) > 0 or abs(dy) > 0:
        sx = max(-100, min(100, dx))
        sy = max(-100, min(100, dy))
        dx -= sx
        dy -= sy
        if sx:
            dev.write(e.EV_REL, e.REL_X, sx)
        if sy:
            dev.write(e.EV_REL, e.REL_Y, sy)
        dev.syn()
        time.sleep(0.01)
    time.sleep(0.15)
    dev.write(e.EV_KEY, e.BTN_LEFT, 1)
    dev.syn()
    time.sleep(0.05)
    dev.write(e.EV_KEY, e.BTN_LEFT, 0)
    dev.syn()
    time.sleep(0.1)
    dev.close()
    print(f"clicked ({tx},{ty}) from ({cx},{cy})")


if __name__ == "__main__":
    main()
