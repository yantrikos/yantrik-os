"""Turn the sheet the `name` example wrote (sheet.ppm) into a PNG with the share under each still:
python docs/become/ppm_to_png.py <folder> <out.png>
The `install` example (yantrik-install-light) also writes labels.txt, one line a still: "time, percentage, written": then
those are the labels."""
import sys
from PIL import Image, ImageDraw
folder, out = sys.argv[1], sys.argv[2]
sheet = Image.open(folder + "/sheet.ppm").convert("RGB")
d = ImageDraw.Draw(sheet)
tw, th = sheet.width // 4, sheet.height // 3
import os
labels = open(folder + "/labels.txt").read().split("\n") if os.path.exists(folder + "/labels.txt") else None
for k in range(12):
    text = ("  ".join(labels[k].split("  ")[:3]) if labels and k < len(labels) else "%d %%" % round(k / 11 * 100))
    d.text((k % 4 * tw + 8, k // 4 * th + 6), text, fill=(170, 188, 212))
sheet.save(out)
