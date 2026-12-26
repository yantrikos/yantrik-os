"""A sketch of the trip as a night flight: one composition of 20,000 grains, processor only, in the river's colours.
The invented trip lives here only."""
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageFilter
W, H, N = 1280, 800, 20000
rng = np.random.default_rng(7)
BLUE, PALE, GOLD = np.array([92, 150, 214.]), np.array([190, 222, 246.]), np.array([255, 196, 116.])

# the ground plane: x across, z away from the eye; the camera looks down at it
CAM_H, PITCH, F = 3.0, 0.46, 860.0
def project(x, y, z):
    c, s = np.cos(PITCH), np.sin(PITCH)
    yy, zz = y - CAM_H, z + 1.2
    Y, Z = yy * c + zz * s, -yy * s + zz * c
    Z = np.maximum(Z, .05)
    return W / 2 + F * x / Z, H * .40 - F * Y / Z, Z

# places: (name, dates, ground x, z, days, warm)
PLACES = [("Home", "Sat 9 Jan", -2.05, 2.0, 1, .25), ("Lisbon", "9 to 13 Jan", -.35, 3.9, 5, .9),
          ("Sintra", "14 Jan", 1.75, 3.0, 1.6, .6), ("Porto", "15 to 17 Jan", 2.6, 5.6, 2.6, .5), ("Home again", "Mon 18 Jan", -1.5, 7.6, 1, .2)]
P = np.array([[p[2], p[3]] for p in PLACES])

def spline(P, n):
    Q = np.vstack([2 * P[0] - P[1], P, 2 * P[-1] - P[-2]]); out = []
    for i in range(1, len(Q) - 2):
        t = np.linspace(0, 1, n, endpoint=False)[:, None]; a, b, c, d = Q[i - 1], Q[i], Q[i + 1], Q[i + 2]
        out.append(.5 * ((2 * b) + (-a + c) * t + (2 * a - 5 * b + 4 * c - d) * t ** 2 + (-a + 3 * b - 3 * c + d) * t ** 3))
    return np.vstack(out + [P[-1:]])

path = spline(P, 400)
xs, ys, zs, cols, size, glow = [], [], [], [], [], []
def add(x, y, z, col, s, g):
    n = len(x); xs.append(x); ys.append(np.broadcast_to(y, n)); zs.append(z); cols.append(np.broadcast_to(col, (n, 3))); size.append(np.broadcast_to(s, n)); glow.append(np.broadcast_to(g, n))

# 1. the river of the days: runs along the path, wide where a day was full, with a bright thread
n = 5000
k = rng.integers(0, len(path) - 1, n); d = path[np.minimum(k + 1, len(path) - 1)] - path[k]; d /= np.linalg.norm(d, axis=1)[:, None] + 1e-9
wide = .055 + .05 * np.sin(k / 97.) ** 2
off = rng.normal(0, 1, n) * wide
pt = path[k] + np.c_[-d[:, 1], d[:, 0]] * off[:, None]
near = np.exp(-(off / wide) ** 2)[:, None]
add(pt[:, 0], rng.normal(0, .008, n), pt[:, 1], BLUE * (1 - near * .7) + PALE * near * .7, 1.0, .30 + .5 * near[:, 0])
# 2. each place a city seen from the air: a few streets that bend, blocks between, thinning outward
for (name, when, x, z, days, warm) in PLACES:
    m = int(620 + 800 * days ** .8); r = .17 + .20 * days ** .62; th = rng.uniform(0, np.pi)
    rad = np.abs(rng.normal(0, .55, m)) * r; ang = rng.uniform(0, 2 * np.pi, m)
    u, v = rad * np.cos(ang), rad * np.sin(ang)
    street = rng.random(m) < .74; g = r * .17
    which = rng.random(m) < .5
    u = np.where(street & which, np.round(u / g) * g + rng.normal(0, g * .05, m), u); v = np.where(street & ~which, np.round(v / g) * g + rng.normal(0, g * .05, m), v)
    main = rng.random(m) < .16; a = rng.integers(0, 5, m) * 2 * np.pi / 5 + .3
    L = np.abs(rng.normal(0, 1., m)) * r * .85
    u = np.where(main, L * np.cos(a), u); v = np.where(main, L * np.sin(a), v)
    u += .10 * v * v / r; X, Z = u * np.cos(th) - v * np.sin(th), u * np.sin(th) + v * np.cos(th)
    core = np.exp(-(np.hypot(u, v) / (r * .36)) ** 2)[:, None]; w = np.clip(warm * .75 + core[:, 0] * .5 + rng.normal(0, .22, m), 0, 1)[:, None]
    add(x + X, np.abs(rng.normal(0, .012, m)), z + Z * .95, PALE * (1 - w) + GOLD * w, .9, .40 + .42 * core[:, 0] + .42 * main)
# 3. what the person has for it: notes and files as lanterns over the day they belong to
LAMPS = [(.17, "Flight", 0), (.30, "Packing list", 1), (.42, "Notes", 1), (.60, "Palace tickets", 1), (.90, "Train home", 0)]
lamp_at = []
for (t, name, note) in LAMPS:
    q = path[int(t * (len(path) - 1))]; m = 210; hgt = .30 + .10 * np.sin(t * 40)
    add(q[0] + rng.normal(0, .016, m), hgt + rng.normal(0, .016, m), q[1] + rng.normal(0, .016, m), GOLD if note else PALE, 1.15, .95)
    s = 60; add(q[0] + rng.normal(0, .002, s), np.linspace(.02, hgt - .03, s), q[1] + rng.normal(0, .002, s), BLUE * 1.1, .7, .20)
    lamp_at.append((name, q[0], hgt, q[1]))
# 4. the dark land: faint villages, so that the ground is there
m = N - sum(len(a) for a in xs)
gx, gz = rng.uniform(-6, 6, m), 1.2 + rng.gamma(2.2, 2.6, m); f = (np.sin(gx * 2.1) * np.cos(gz * 1.3) + rng.normal(0, .5, m)) > .1
add(gx, np.zeros(m), gz, BLUE * .8 + GOLD * .12, .8, np.where(f, .10, .035))

x, y, z = map(np.concatenate, (xs, ys, zs)); col = np.concatenate(cols); s = np.concatenate(size); g = np.concatenate(glow)
sx, sy, depth = project(x, y, z); air = np.exp(-np.maximum(depth - 3, 0) * .13)
img = np.zeros((H, W, 3))
def splat(sx, sy, rad, amp, col):
    R = int(np.ceil(rad.max() * 2.2)); ix, iy = np.floor(sx).astype(int), np.floor(sy).astype(int)
    for dy in range(-R, R + 1):
        for dx in range(-R, R + 1):
            px, py = ix + dx, iy + dy; r2 = (px + .5 - sx) ** 2 + (py + .5 - sy) ** 2
            a = amp * np.exp(-r2 / (2 * (rad * .62) ** 2)); ok = (px >= 0) & (px < W) & (py >= 0) & (py < H) & (a > .002)
            np.add.at(img, (py[ok], px[ok]), a[ok, None] * col[ok])
rad = np.clip(s * 4.6 / depth, .75, 2.6)
splat(sx, sy, rad, g * air * .92, col)
# soft light around, once, from a small copy: cheap on a processor
small = Image.fromarray(np.uint8(np.clip(img, 0, 255))).resize((W // 4, H // 4), Image.BILINEAR)
bloom = sum(np.asarray(small.filter(ImageFilter.GaussianBlur(r)).resize((W, H), Image.BILINEAR), float) * k for r, k in ((2, .50), (7, .62), (18, .55)))
yy = np.linspace(0, 1, H)[:, None, None]; ground = np.array([7, 11, 19.]) * (1 - yy) + np.array([14, 20, 34.]) * yy
hy = np.arange(H) - H * .115; horizon = (np.where(hy < 0, np.exp(-(hy / 70.) ** 2), np.exp(-(hy / 16.) ** 2)) * .8 + np.exp(-np.abs(hy) / 2.2) * .5)[:, None, None] * np.array([13, 24, 44.]) * (1 - .55 * ((np.arange(W) - W * .42) / (W * .6)) ** 2)[None, :, None]
stars = np.zeros((H, W, 3)); q = rng.integers(0, W, 150), (rng.random(150) ** 1.5 * H * .11).astype(int); stars[q[1], q[0]] = rng.uniform(30, 130, 150)[:, None]
out = ground + horizon + stars + img + bloom
out = 255 * (1 - np.exp(-out / 178.))
im = Image.fromarray(np.uint8(np.clip(out, 0, 255))); dr = ImageDraw.Draw(im, "RGBA")
import glob, os
fonts = glob.glob(os.environ["WINDIR"] + "/Fonts/segoeuil.ttf") + glob.glob(os.environ["WINDIR"] + "/Fonts/segoeui.ttf")
big, name, small_f = ImageFont.truetype(fonts[0], 62), ImageFont.truetype(fonts[-1], 17), ImageFont.truetype(fonts[-1], 13)
for (n_, when, X, Z, days, warm) in PLACES:
    a, b, dd = project(np.array([X]), np.array([0.]), np.array([Z])); r = (.17 + .20 * days ** .62) * F / dd[0]
    f = np.exp(-max(dd[0] - 3, 0) * .10); px, py = a[0], b[0] + r * .40 + 10
    dr.text((px, py), n_, font=name, fill=(240, 244, 250, int(245 * f)), anchor="mt"); dr.text((px, py + 22), when, font=small_f, fill=(255, 208, 140, int(225 * f)), anchor="mt")
for (n_, X, Y, Z) in lamp_at:
    a, b, dd = project(np.array([X]), np.array([Y]), np.array([Z])); dr.text((a[0] + 11, b[0] - 9), n_, font=small_f, fill=(214, 226, 240, int(225 * np.exp(-max(dd[0] - 3, 0) * .10))))
dr.text((24, H - 98), "Lisbon", font=big, fill=(255, 208, 140, 240)); dr.text((300, H - 47), "Ten days, three places. Nothing is booked for Porto yet.", font=name, fill=(240, 244, 250, 235))
im.save("night-repo.png"); print(len(x), "grains")
