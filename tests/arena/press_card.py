#!/usr/bin/env python3
"""press_card.py allow|deny -- a real pointer press on the approval card in the Lens.

Test VMs only, needs root. The arena runs this as its `--press` command. It takes a picture of the
screen, finds the card's filled button, and clicks it with an absolute pointer device made through
/dev/uinput. Exit 1, pressing nothing, when no button is found.

Layout assumptions (the picture is looked at by pixel, so they are named here and nowhere else):
  * a 1280x800 screen, the Lens docked at the right; the card's buttons are in the column band
    COLUMNS (x 1212..1242), between ROWS (y 110..640);
  * Allow is the filled button at ALLOW_X, Decline at DENY_X (pixels, the same height);
  * a button is a flat colour block, BUTTON_H (20..44) pixels tall, in all four columns:
      light  - nearly white (an Allow that can be pressed),
      red    - an Allow that cannot be undone,
      dim    - the same button before a long card was read to its end: tinted, darker, not pressable yet;
  * the grey "Show" button below a card is neutral grey (no tint) and is not a card button;
  * a long card's Allow stays dim until the card was scrolled to its end, so it is scrolled first.
Stdlib only.
"""
import fcntl
import os
import struct
import subprocess
import sys
import time

# -- the layout --------------------------------------------------------------------------------
COLUMNS = (1212, 1222, 1232, 1242)
ROWS = (110, 640)
BUTTON_H = (20, 44)
ALLOW_X, DENY_X = 1143, 940
SCROLL_X = 1040
MIN_LEVEL = 75          # darker than this is the card's own background
SAME = 14               # the four columns must agree to within this per channel
TINT = 12               # a dim button is tinted by at least this much; grey "Show" is not

# -- the machine -------------------------------------------------------------------------------
DESKTOP_USER = os.environ.get("ARENA_DESKTOP_USER", "fresh")
RUNTIME = os.environ.get("XDG_RUNTIME_DIR", "/run/user/1000")
SHOT = "/tmp/press.ppm"
UINPUT = "/dev/uinput"


def parse_ppm(data):
    """(width, height, pixel bytes) of a binary PPM, as `grim -t ppm` writes it."""
    _, w, h, _ = data.split(None, 4)[:4]
    w, h = int(w), int(h)
    return w, h, data[-w * h * 3:]


def kind_of(c):
    """light | red | dim | None for a colour that is a button's fill (None: not a button's)."""
    r, g, b = c
    if max(c) <= MIN_LEVEL:
        return None
    if min(c) > 200:
        return "light"
    if r > 190 and g < 120 and b < 120:
        return "red"
    if max(c) - min(c) < TINT:
        return None             # neutral grey: the "Show" button, not a card button
    return "dim"


def find_button(w, h, px):
    """(y, lit) of the card's button, from the top: the middle of the first flat block of the right
    height, and whether it can be pressed (light or red). None when there is none."""
    def at(x, y):
        i = (y * w + x) * 3
        return px[i], px[i + 1], px[i + 2]
    run = []
    for y in range(ROWS[0], min(ROWS[1], h)):
        cs = [at(x, y) for x in COLUMNS if x < w]
        k = kind_of(cs[0]) if cs else None
        if k and all(max(abs(a - b) for a, b in zip(c, cs[0])) < SAME for c in cs):
            run.append((y, k))
            continue
        if BUTTON_H[0] <= len(run) <= BUTTON_H[1]:
            return (run[0][0] + run[-1][0]) // 2, run[len(run) // 4][1] != "dim"
        run = []
    return None


def look():
    subprocess.run(["su", DESKTOP_USER, "-c", f"XDG_RUNTIME_DIR={RUNTIME} WAYLAND_DISPLAY={wayland()} grim -t ppm {SHOT}"],
                   check=True)
    with open(SHOT, "rb") as f:
        w, h, px = parse_ppm(f.read())
    return w, h, find_button(w, h, px)


def wayland():
    return next(f for f in sorted(os.listdir(RUNTIME)) if f.startswith("wayland-") and not f.endswith(".lock"))


def pointer(w, h):
    """An absolute pointer made through /dev/uinput; its file descriptor."""
    fd = os.open(UINPUT, os.O_WRONLY | os.O_NONBLOCK)
    for req, v in ((0x40045564, 1), (0x40045565, 0x110), (0x40045564, 3), (0x40045567, 0), (0x40045567, 1),
                   (0x40045564, 2), (0x40045566, 8)):   # EV_KEY BTN_LEFT, EV_ABS X Y, EV_REL WHEEL
        fcntl.ioctl(fd, req, v)
    mx = [0] * 64
    mx[0], mx[1] = w - 1, h - 1
    os.write(fd, b"arena pointer".ljust(80, b"\0") + struct.pack("<HHHHi", 3, 1, 2, 1, 0)
             + struct.pack("<64i", *mx) + b"\0" * (64 * 4 * 3))
    fcntl.ioctl(fd, 0x5501)
    time.sleep(.8)
    return fd


def event(fd, *es):
    for t, c, v in es + ((0, 0, 0),):
        os.write(fd, struct.pack("<qqHHi", 0, 0, t, c, v))


def press(want):
    """Press `allow` or `deny`. Returns the message to print; raises SystemExit with a reason."""
    found = None
    for _ in range(6):
        w, h, found = look()
        if found:
            break
        time.sleep(.7)
    if not found:
        raise SystemExit("no card button on the screen")
    y, lit = found
    x = ALLOW_X if want == "allow" else DENY_X
    fd = pointer(w, h)
    try:
        # A long card's Allow is dim until it was read to its end: scroll as a person does, look again.
        for _ in range(12):
            if want == "deny" or lit:
                break
            event(fd, (3, 0, SCROLL_X), (3, 1, y - 70))
            time.sleep(.1)
            for _ in range(4):
                event(fd, (2, 8, -1))
                time.sleep(.05)
            time.sleep(.5)
            _, _, again = look()
            if again:
                y, lit = again
        if want == "allow" and not lit:
            raise SystemExit("the Allow button stayed dim")
        event(fd, (3, 0, x - 6), (3, 1, y - 2))
        time.sleep(.15)
        event(fd, (3, 0, x), (3, 1, y))
        time.sleep(.25)
        event(fd, (1, 0x110, 1))
        time.sleep(.15)
        event(fd, (1, 0x110, 0))
        time.sleep(.3)
    finally:
        fcntl.ioctl(fd, 0x5502)
        os.close(fd)
    return "pressed %s at %d %d" % (want, x, y)


def main(argv):
    if len(argv) != 2 or argv[1] not in ("allow", "deny"):
        raise SystemExit("usage: press_card.py allow|deny")
    print(press(argv[1]))


if __name__ == "__main__":
    main(sys.argv)
