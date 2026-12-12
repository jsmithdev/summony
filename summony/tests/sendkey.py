#!/usr/bin/env python3
"""Send a key (or key combo) via a virtual evdev UInput keyboard.

Usage: sendkey.py <key> [modifier]
  key in: left right up down escape enter
  modifier in: ctrl  (optional)
"""
import sys
import time

import evdev
from evdev import ecodes as e

KEYS = {
    "left": e.KEY_LEFT,
    "right": e.KEY_RIGHT,
    "up": e.KEY_UP,
    "down": e.KEY_DOWN,
    "escape": e.KEY_ESC,
    "enter": e.KEY_ENTER,
}


def main():
    keyname = sys.argv[1]
    mod = sys.argv[2] if len(sys.argv) > 2 else None
    key = KEYS[keyname]
    dev = evdev.UInput(None, name="summony-test-kbd", version=1)
    if mod == "ctrl":
        dev.write(e.EV_KEY, e.KEY_LEFTCTRL, 1)
        dev.syn()
        time.sleep(0.03)
    dev.write(e.EV_KEY, key, 1)
    dev.syn()
    time.sleep(0.03)
    dev.write(e.EV_KEY, key, 0)
    dev.syn()
    time.sleep(0.03)
    if mod == "ctrl":
        dev.write(e.EV_KEY, e.KEY_LEFTCTRL, 0)
        dev.syn()
    time.sleep(0.05)
    dev.close()
    print(f"sent {mod + '+' if mod else ''}{keyname}")


if __name__ == "__main__":
    main()
