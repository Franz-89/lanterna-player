"""Draw the original equirectangular dusk panorama (mountain lake) behind the site's 360° demo.
Seamless in longitude: every function of longitude is a Fourier series with integer frequencies.
Usage: python3 make-view360.py ../../site/media/view360.jpg 4096   (needs numpy and opencv-python)"""
import numpy as np, cv2, sys

W = int(sys.argv[2]) if len(sys.argv) > 2 else 4096
H = W // 2
out = sys.argv[1]
rng = np.random.default_rng(7)

lon = (np.arange(W, dtype=np.float32) + 0.5) / W * 2 * np.pi - np.pi          # -pi..pi
lat = np.pi / 2 - (np.arange(H, dtype=np.float32) + 0.5) / H * np.pi          # +pi/2..-pi/2
LON, LAT = np.meshgrid(lon, lat)

def ridge(seed, base, amp, kmax, rough):
    r = np.random.default_rng(seed)
    h = np.full(W, base, np.float32)
    for k in range(1, kmax + 1):
        a = amp / k ** rough * r.uniform(0.4, 1.0)
        h += a * np.sin(k * lon + r.uniform(0, 2 * np.pi))
    return h

def lerp(a, b, t):
    t = np.clip(t, 0, 1)[..., None]
    return a * (1 - t) + b * t

C = lambda *v: np.array(v, np.float32) / 255

# --- sky -------------------------------------------------------------
SUN_LON, SUN_LAT = np.radians(28), np.radians(-2.5)     # just set
MOON_LON, MOON_LAT = np.radians(-142), np.radians(24)

def ang(lon0, lat0, LON_, LAT_):
    c = np.sin(LAT_) * np.sin(lat0) + np.cos(LAT_) * np.cos(lat0) * np.cos(LON_ - lon0)
    return np.arccos(np.clip(c, -1, 1))

def sky(LON_, LAT_):
    e = np.clip(LAT_, 0, None) / (np.pi / 2)                 # 0 horizon .. 1 zenith
    sun_d = ang(SUN_LON, SUN_LAT, LON_, LAT_)
    warm = np.exp(-(sun_d / 0.9) ** 2)                         # wide glow toward the sun
    hot = np.exp(-(sun_d / 0.22) ** 2)
    zen = C(9, 13, 32); mid = C(28, 44, 82); low_cool = C(88, 104, 140); low_warm = C(255, 170, 92)
    col = lerp(mid, zen, e ** 0.55)
    band = np.exp(-(e / 0.13) ** 2)                            # horizon band
    horizon = lerp(low_cool, low_warm, warm ** 0.8)
    col = lerp(col, horizon, band)
    col = col + (C(255, 196, 120) * (hot * np.exp(-(e / 0.08) ** 2) * 0.55)[..., None])
    col = col + (C(255, 140, 70) * (warm * band * 0.25)[..., None])
    md = ang(MOON_LON, MOON_LAT, LON_, LAT_)
    col = col + C(170, 190, 225) * (np.exp(-(md / 0.18) ** 2) * 0.10)[..., None]
    col = np.where((md < 0.018)[..., None], C(236, 236, 226), col)
    return col

img = sky(LON, LAT)

# stars: sparse points above ~12 degrees, fading toward the warm side
n = 2600
s_lon = rng.uniform(-np.pi, np.pi, n); s_lat = np.arcsin(rng.uniform(np.sin(np.radians(10)), 1, n))
s_b = rng.uniform(0.25, 1.0, n) ** 2
fade = 1 - np.exp(-(ang(SUN_LON, SUN_LAT, s_lon, s_lat) / 1.3) ** 2)
stars = np.zeros((H, W), np.float32)
xs = ((s_lon + np.pi) / (2 * np.pi) * W).astype(int) % W
ys = ((np.pi / 2 - s_lat) / np.pi * H).astype(int)
np.add.at(stars, (ys, xs), s_b * fade * np.clip((s_lat - 0.18) / 0.3, 0, 1))
stars = cv2.GaussianBlur(stars, (0, 0), 0.8) * 3.2
img += np.clip(stars, 0, 1)[..., None] * C(235, 240, 255)

# --- mountains (far to near) ------------------------------------------
layers = [
    (11, 0.150, 0.110, 48, 1.10, C(74, 88, 126), 0.60),
    (23, 0.105, 0.110, 56, 1.15, C(46, 57, 88), 0.38),
    (37, 0.060, 0.090, 64, 1.25, C(27, 33, 56), 0.20),
    (51, 0.020, 0.050, 80, 1.20, C(13, 16, 28), 0.06),
]
row_lat = lat[:, None]
mount_mask = np.zeros((H, W), bool)
for seed, base, amp, kmax, rough, col, haze in layers:
    h = ridge(seed, base, amp, kmax, rough)
    h = np.maximum(h, 0.004)
    px = np.pi / H
    cov = np.clip((h[None, :] - row_lat) / px + 0.5, 0, 1) * (row_lat >= 0)
    # warm rim toward the sun and vertical haze
    sun_side = np.exp(-((((lon - SUN_LON + np.pi) % (2 * np.pi)) - np.pi) / 0.9) ** 2)
    depth = np.clip(row_lat / np.maximum(h[None, :], 1e-3), 0, 1)
    c = col[None, None, :] * (0.85 + 0.25 * depth[..., None])
    c = c + C(255, 150, 80) * (haze * 0.35 * sun_side[None, :] * depth)[..., None]
    img = img * (1 - cov[..., None]) + c * cov[..., None]

# tiny cabin lights on the near shore
lights = np.zeros((H, W), np.float32)
for L in rng.uniform(-np.pi, np.pi, 34):
    x = int((L + np.pi) / (2 * np.pi) * W) % W
    y = int((np.pi / 2 - rng.uniform(0.003, 0.010)) / np.pi * H)
    lights[y, x] += rng.uniform(0.6, 1.0)
glow_small = cv2.GaussianBlur(lights, (0, 0), 1.2) * 9
glow_big = cv2.GaussianBlur(lights, (0, 0), 7) * 22
img += (np.clip(glow_small, 0, 1)[..., None] * C(255, 214, 150)
        + np.clip(glow_big, 0, 0.6)[..., None] * C(255, 150, 70))

# --- lake: mirror of everything above, rippled -----------------------------
hy = H // 2
above = img[:hy][::-1]                                   # row hy+i mirrors hy-1-i
yy = np.arange(H - hy, dtype=np.float32)[:, None]
xx = np.arange(W, dtype=np.float32)[None, :]
depth = yy / (H - hy)                                    # 0 at horizon .. 1 at nadir
ripple = (np.sin(xx / W * 2 * np.pi * 220 + yy * 0.9) * 0.6 + np.sin(xx / W * 2 * np.pi * 97 - yy * 0.43)) \
         * (0.5 + 5 * depth)
map_x = (xx + ripple * 0.6) % W
map_y = np.clip(yy + ripple * 0.12 * (0.3 + depth), 0, hy - 1)
refl = cv2.remap(above.astype(np.float32), map_x.astype(np.float32), map_y.astype(np.float32),
                 cv2.INTER_LINEAR, borderMode=cv2.BORDER_WRAP)
refl = cv2.GaussianBlur(refl, (0, 0), 1.6)
water = C(8, 12, 22)
k = (0.8 * np.exp(-depth * 2.2))[..., None]
lake = refl * k + water * (1 - k)
# sun glitter path
gl = np.exp(-((((lon - SUN_LON + np.pi) % (2 * np.pi)) - np.pi)[None, :] / (0.05 + 0.5 * depth)) ** 2) \
     * np.exp(-depth * 5) * (0.35 + 0.65 * np.sin(yy * 0.55 + 2.5 * np.sin(xx * 0.045 + yy * 0.02)) ** 6)
lake += gl[..., None] * C(255, 170, 90) * 0.6
img[hy:] = lake

img = np.clip(img, 0, 1)
# soften the poles a little so the zenith and nadir don't pinch
out_img = (img[..., ::-1] * 255).astype(np.uint8)
cv2.imwrite(out, out_img, [cv2.IMWRITE_JPEG_QUALITY, 82, cv2.IMWRITE_JPEG_PROGRESSIVE, 1])
print(out, out_img.shape)
