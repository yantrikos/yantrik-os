#!/usr/bin/env python3
"""Render the First light valley plates, crates/yantrik-ui-slint/ui/wallpapers/first-light/*.png.

The valley is painted by the concept's own code: `paint()` in
design/first-light-2026-12-13/concept.html (sky, rings, ridges, shore, water reflections and the
near layer, seeded, so it draws the same picture every time). This script does not reimplement it.
It lifts `paint()` out of the concept, runs it unchanged in headless Chromium on three 2560x1600
canvases (the concept's own backing size: 1280x800 logical at 2x), lays the canvases over each
other the way the unlocked desk does, and cuts the plates out. Nothing is painted at run time:
the shell blits one of these pictures, and the lock screen shows the same one.

Registration. One scene, three plates. The horizon is the concept's y=540 of 800 and the sun its
x=480.5 of 1280 (sun = 60 + 1160 * 8.7 / 24); each plate is the scene scaled uniformly (never
squeezed) to the plate's width and cut vertically so that the horizon lands at exactly
HORIZON of the plate's height, 0.675. The sun is at the same fraction of the width in every plate.
On the 16:10 plate nothing is cut; on the 16:9 plates the sky above and the shore below lose a
little (108 of 1600 scene rows at the top, 52 at the bottom), never the horizon and never the sun.

    plate               scene scale   cut (scene rows)
    first-light-1280x800    0.5       0 .. 1600
    first-light-1920x1080   0.75      108 .. 1548
    first-light-2560x1440   1.0       108 .. 1548

Also written: previews/first-light.png, the 320x200 Settings card and the source of the lock
screen's blurred fallback, taken from the 1280x800 plate.

Usage:  python3 scripts/render-first-light.py [--concept PATH] [--chromium PATH]
Needs:  Pillow, and a Chromium or Chrome binary (found on PATH, or in /opt/pw-browsers).
The concept lives on branch design/first-light until its pull request merges:
    git show origin/design/first-light:design/first-light-2026-12-13/concept.html > /tmp/concept.html
    python3 scripts/render-first-light.py --concept /tmp/concept.html
"""
import argparse
import base64
import glob
import io
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "crates/yantrik-ui-slint/ui/wallpapers"
CONCEPT = ROOT / "design/first-light-2026-12-13/concept.html"

SCENE_W, SCENE_H = 2560, 1600   # the concept's canvases
HORIZON_SCENE = 1080            # y=540 logical, the waterline
HORIZON = 0.675                 # 540 / 800: where the horizon sits in every plate
PLATES = [(1280, 800), (1920, 1080), (2560, 1440)]

PAGE = """<!doctype html><meta charset=utf-8><body style="margin:0;background:#000">
<canvas id=sky></canvas><canvas id=land></canvas><canvas id=near></canvas><pre id=out></pre>
<script>
'use strict';
const $=s=>document.querySelector(s);
%(painter)s
paint();
const out=[];
for(const [W,H] of %(plates)s){
  const s=W/%(sw)d, top=%(hs)d-%(hz)s*H/s;
  const c=document.createElement('canvas');c.width=W;c.height=H;
  const g=c.getContext('2d');g.fillStyle='#000';g.fillRect(0,0,W,H);
  g.imageSmoothingEnabled=true;g.imageSmoothingQuality='high';
  for(const id of ['#sky','#land','#near'])g.drawImage($(id),0,top,%(sw)d,H/s,0,0,W,H);
  out.push(W+'x'+H+' '+c.toDataURL('image/png'));
}
$('#out').textContent=out.join('\\n');
</script>"""


def find_chromium(given):
    if given:
        return given
    for name in ("chromium", "chromium-browser", "google-chrome", "chrome"):
        if shutil.which(name):
            return shutil.which(name)
    for pattern in ("/opt/pw-browsers/chromium-*/chrome-linux*/chrome", "/opt/pw-browsers/chromium/chrome"):
        hits = sorted(glob.glob(pattern))
        if hits:
            return hits[0]
    sys.exit("no Chromium found: pass --chromium PATH")


def painter(concept):
    """`paint()` and the two constants it reads, exactly as the concept has them."""
    text = concept.read_text()
    start = text.index("const now=8+42/60")
    end = text.index("\npaint();", start)
    code = text[start:end]
    if not re.search(r"function paint\(\)\{", code):
        sys.exit("paint() not found in " + str(concept))
    return code


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--concept", type=Path, default=CONCEPT)
    ap.add_argument("--chromium")
    args = ap.parse_args()
    if not args.concept.is_file():
        sys.exit(f"{args.concept} is not there yet (it is on branch design/first-light); see --help")
    page = PAGE % dict(
        painter=painter(args.concept),
        plates="[" + ",".join(f"[{w},{h}]" for w, h in PLATES) + "]",
        sw=SCENE_W, hs=HORIZON_SCENE, hz=HORIZON,
    )
    with tempfile.TemporaryDirectory() as tmp:
        html = Path(tmp) / "plates.html"
        html.write_text(page)
        run = subprocess.run(
            [find_chromium(args.chromium), "--headless", "--no-sandbox", "--disable-gpu",
             "--force-device-scale-factor=1", "--virtual-time-budget=120000", "--dump-dom", html.as_uri()],
            capture_output=True, text=True, timeout=300,
        )
    m = re.search(r'<pre id="out">(.*?)</pre>', run.stdout, re.S)
    if run.returncode or not m or not m.group(1).strip():
        sys.exit("Chromium did not paint the plates:\n" + run.stderr[-2000:])
    (OUT / "first-light").mkdir(parents=True, exist_ok=True)
    for line in m.group(1).strip().splitlines():
        size, url = line.split(" ", 1)
        im = Image.open(io.BytesIO(base64.b64decode(url.split(",", 1)[1]))).convert("RGB")
        path = OUT / "first-light" / f"first-light-{size}.png"
        im.save(path, optimize=True)
        print(f"{path.relative_to(ROOT)}: {im.size[0]}x{im.size[1]}, {path.stat().st_size / 1e6:.2f} MB")
        if size == "1280x800":
            card = im.copy()
            card.thumbnail((320, 200), Image.Resampling.LANCZOS)
            preview = OUT / "previews/first-light.png"
            card.save(preview, optimize=True)
            print(f"{preview.relative_to(ROOT)}: {card.size[0]}x{card.size[1]}, {preview.stat().st_size / 1e3:.0f} KB")


if __name__ == "__main__":
    main()
