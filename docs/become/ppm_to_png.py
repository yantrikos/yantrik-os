"""Turn the sheet the `name` example wrote (sheet.ppm) into a PNG with the share under each still:
python docs/become/ppm_to_png.py <folder> <out.png>"""
import sys
from PIL import Image, ImageDraw
folder, out = sys.argv[1], sys.argv[2]
sheet = Image.open(folder + "/sheet.ppm").convert("RGB")
d = ImageDraw.Draw(sheet)
tw, th = sheet.width // 4, sheet.height // 3
for k in range(12):
    d.text((k % 4 * tw + 8, k // 4 * th + 6), "%d %%" % round(k / 11 * 100), fill=(170, 188, 212))
sheet.save(out)
