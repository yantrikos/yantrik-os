"""The install's wait as light: 20,000 grains drift as a slow river of dust; as the copy goes on they come to rest, one after the
other, in the letters of the person's name, along the hand's own way (left to right). Stills at given shares. Processor only."""
import sys, numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageFilter
W, H, N = 1280, 800, 20000
rng = np.random.default_rng(11)
BLUE, PALE, GOLD, WARM = (np.array(c, float) for c in ((92, 150, 214), (190, 222, 246), (255, 196, 116), (255, 232, 196)))
F = "C:/Windows/Fonts/"
SCRIPT, TXT = sys.argv[2] if len(sys.argv) > 2 else F + "segoeuil.ttf", F + "segoeui.ttf"
NAME = sys.argv[1] if len(sys.argv) > 1 else "Maya"

def letters(name):
    """Points on the letters: most on the edge (a drawn line of light), some inside, with their place along the way."""
    size = 300
    while True:
        f = ImageFont.truetype(SCRIPT, size); b = f.getbbox(name)
        if b[2] - b[0] < W * .62 or size < 60: break
        size -= 10
    im = Image.new("L", (W * 2, H * 2)); d = ImageDraw.Draw(im); f2 = ImageFont.truetype(SCRIPT, size * 2); b = f2.getbbox(name)
    d.text((W - (b[0] + b[2]) / 2, H * .74 - (b[1] + b[3]) / 2), name, font=f2, fill=255)
    a = np.asarray(im, float) / 255; edge = np.hypot(*np.gradient(np.asarray(im.filter(ImageFilter.GaussianBlur(1.2)), float) / 255))
    p = (edge / edge.max()) ** 1.3 + a * .10; p /= p.sum()
    k = rng.choice(p.size, N, p=p.ravel()); y, x = np.divmod(k, W * 2)
    return (x + rng.random(N)) / 2, (y + rng.random(N)) / 2, size

tx, ty, size = letters(NAME)
x0, x1 = tx.min(), tx.max(); base = H * .37
# each grain's turn: along the name, softly spread, so that the writing has a front and a tail
turn = np.clip((tx - x0) / (x1 - x0) * .86 + rng.normal(0, .035, N) + .07 + rng.random(N) ** 6 * .12, .01, .985)
u = rng.random(N); lane = rng.normal(0, 1, N); ph = rng.uniform(0, 6.283, N); tone = rng.random(N)

def still(share, t):
    # where a grain travels before its turn: a wide band that flows and breathes, thinner as it is used up
    s = (u + t * .012) % 1; X = -60 + s * (W + 120)
    mid = base + 118 * np.sin(s * 5.2 + .7 + t * .05) * (.35 + .65 * np.abs(s - .5) * 2) + 30 * np.sin(s * 13 - t * .11)
    wide = 26 + 46 * (np.sin(s * 7.1 + 1.3) * .5 + .5); Y = mid + lane * wide + 5 * np.sin(ph + t * .6)
    front = np.clip((share - turn) / .075, 0, 1); e = front * front * (3 - 2 * front)
    if share >= 1: e[:] = 1
    # the way in: an arc, not a straight line
    bow = np.sin(np.pi * e) * (34 + 60 * tone) * np.where(lane > 0, 1, -1)
    x = X * (1 - e) + tx * e + bow * .5; y = Y * (1 - e) + ty * e + bow
    fresh = np.exp(-((share - turn - .05) / .05) ** 2) * (e > .2) * (share < 1)
    loose = BLUE * (1 - tone[:, None] * .55) + PALE * tone[:, None] * .55
    rest = WARM * (.55 + .45 * tone[:, None]) * .8 + GOLD * .2
    col = loose * (1 - e[:, None]) + rest * e[:, None] + GOLD * fresh[:, None] * .7
    amp = (.20 + .32 * tone) * (1 - e) + (.42 + .30 * tone) * e + fresh * .5; rad = .95 + .55 * tone * (1 - e) + .15 * e
    img = np.zeros((H, W, 3))
    def splat(x, y, rad, amp, col):
        ix, iy = np.floor(x).astype(int), np.floor(y).astype(int)
        for dy in range(-3, 4):
            for dx in range(-3, 4):
                px, py = ix + dx, iy + dy; a = amp * np.exp(-((px + .5 - x) ** 2 + (py + .5 - y) ** 2) / (2 * (rad * .62) ** 2))
                ok = (px >= 0) & (px < W) & (py >= 0) & (py < H) & (a > .003); np.add.at(img, (py[ok], px[ok]), a[ok, None] * col[ok])
    splat(x, y, rad, amp, col)
    # its reflection in still water, faint and broken
    wy = H * .60; dep = wy + (wy - y) * .42; sway = 3.2 * np.sin(dep * .21 + t); ok = dep < H - 6
    splat(x[ok] + sway[ok], dep[ok], rad[ok] * 1.25, amp[ok] * .15 * np.clip(1 - (dep[ok] - wy) / 150, 0, 1), col[ok])
    small = Image.fromarray(np.uint8(np.clip(img, 0, 255))).resize((W // 4, H // 4), Image.BILINEAR)
    bloom = sum(np.asarray(small.filter(ImageFilter.GaussianBlur(r)).resize((W, H), Image.BILINEAR), float) * k for r, k in ((2, .55), (7, .60), (20, .55)))
    yy = np.linspace(0, 1, H)[:, None, None]; g = np.array([7, 11, 19.]) * (1 - yy) + np.array([14, 20, 34.]) * yy
    line = np.exp(-np.abs(np.arange(H) - wy) / 1.6)[:, None, None] * np.array([18, 30, 50.]) * np.exp(-((np.arange(W) - W / 2) / 430) ** 2)[None, :, None]
    out = 255 * (1 - np.exp(-(g + line + img + bloom) / 176.)); out += rng.normal(0, .8, out.shape)
    im = Image.fromarray(np.uint8(np.clip(out, 0, 255))); dr = ImageDraw.Draw(im, "RGBA"); a, b = ImageFont.truetype(TXT, 19), ImageFont.truetype(TXT, 15)
    word = "Welcome. Your computer is ready." if share >= 1 else "Making this computer yours"; dr.text((W / 2, H - 92), word, font=a, fill=(240, 244, 250, 235), anchor="mm")
    if share < 1: dr.text((W / 2, H - 62), "%d %%  ·  about %s left" % (share * 100, "1 minute" if share < .6 else "half a minute"), font=b, fill=(170, 188, 212, 220), anchor="mm")
    return im

s = Image.new("RGB", (W * 2 + 12, H * 2 + 12), "#2a2f3a")
for k, (share, t) in enumerate(((.06, 3), (.38, 30), (.74, 62), (1, 90))): s.paste(still(share, t), (k % 2 * (W + 12), k // 2 * (H + 12)))
s.save("name.png"); print(size)
