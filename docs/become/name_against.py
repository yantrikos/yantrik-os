"""The sketch's 100 % still (name-in-light.png, bottom right) and ours, side by side at full size, 1280 x 800 each:
python docs/become/name_against.py <ours.ppm or .png> <out.png>"""
import sys
from PIL import Image
sk = Image.open(__file__.rsplit("/", 1)[0] + "/name-in-light.png").convert("RGB")
k = sk.width / (1280 * 2 + 12)
theirs = sk.crop((int((1280 + 12) * k), int((800 + 12) * k), int((1280 + 12 + 1280) * k), int((800 + 12 + 800) * k))).resize((1280, 800))
ours = Image.open(sys.argv[1]).convert("RGB")
page = Image.new("RGB", (2560 + 12, 800), "#2a2f3a")
page.paste(theirs, (0, 0)); page.paste(ours, (1292, 0))
page.save(sys.argv[2])
