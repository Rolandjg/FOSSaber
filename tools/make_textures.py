#!/usr/bin/env python3
"""Generate the arena's tileable surface textures into assets/textures/.

    python3 tools/make_textures.py            (needs numpy + Pillow)

Everything is procedural and seeded, so the output is reproducible. All noise is made by
spectral synthesis (filtered white noise through an FFT), so every texture tiles seamlessly.

Outputs (all square, tileable):
  concrete_albedo.png   polished concrete slabs (sRGB). One tile = 4 m: 2 x 2 slabs of 2 m.
  concrete_normal.png   tangent-space normal (OpenGL convention: +X right, +Y up the image).
  concrete_orm.png      R = ambient occlusion, G = roughness, B = wetness (puddles).
  panel_albedo.png      painted metal wall panels (sRGB). One tile = 4 m: 2 columns x 4 rows.
  panel_normal.png      as above.
  panel_orm.png         R = ambient occlusion, G = roughness, B = metalness (worn edges).
  noise.png             R/G = soft fbm at two scales, B = fine grain, A = cellular; for haze.
"""

import os
import sys

import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "assets", "textures")


# ---------------------------------------------------------------------------------------------
# Tileable noise helpers


def spectral(rng, n, beta, lo=1.0, hi=None):
    """Tileable noise with a 1/f^beta spectrum between `lo` and `hi` cycles per tile, in -1..1."""
    hi = hi or n / 2
    fx = np.fft.fftfreq(n) * n
    f = np.sqrt(fx[None, :] ** 2 + fx[:, None] ** 2)
    amp = np.where((f >= lo) & (f <= hi), 1.0 / np.maximum(f, 1.0) ** beta, 0.0)
    phase = rng.uniform(0, 2 * np.pi, (n, n))
    spec = amp * np.exp(1j * phase)
    img = np.real(np.fft.ifft2(spec))
    img -= img.mean()
    return img / (np.abs(img).max() + 1e-9)


def blur(img, sigma_px):
    """Gaussian blur with wrap-around (FFT)."""
    n = img.shape[0]
    fx = np.fft.fftfreq(n)
    g = np.exp(-2 * (np.pi * sigma_px) ** 2 * (fx[None, :] ** 2 + fx[:, None] ** 2))
    return np.real(np.fft.ifft2(np.fft.fft2(img) * g))


def cellular(rng, n, cells):
    """Tileable Worley noise (distance to the nearest feature point), 0..1."""
    pts = rng.uniform(0, n, (cells, 2))
    yy, xx = np.mgrid[0:n, 0:n].astype(np.float32)
    best = np.full((n, n), 1e9, np.float32)
    for px, py in pts:
        dx = np.abs(xx - px)
        dy = np.abs(yy - py)
        dx = np.minimum(dx, n - dx)
        dy = np.minimum(dy, n - dy)
        best = np.minimum(best, np.sqrt(dx * dx + dy * dy))
    return best / best.max()


def stamp_lines(rng, n, count, length, width, wobble=0.0, step=0.5):
    """Thin wrapped line segments (scratches/cracks), 0..1 coverage."""
    out = np.zeros((n, n), np.float32)
    for _ in range(count):
        x, y = rng.uniform(0, n, 2)
        ang = rng.uniform(0, 2 * np.pi)
        ln = length * rng.uniform(0.4, 1.0)
        strength = rng.uniform(0.4, 1.0)
        t = 0.0
        while t < ln:
            ang += rng.normal(0, wobble)
            x += np.cos(ang) * step
            y += np.sin(ang) * step
            ix, iy = int(x) % n, int(y) % n
            out[iy, ix] = max(out[iy, ix], strength)
            t += step
    if width > 0:
        out = blur(out, width)
        out /= out.max() + 1e-9
    return np.clip(out, 0, 1)


def stamp_dots(rng, n, count, radius_px, soft=1.0):
    """Little round pits / bolt heads, wrapped. Returns a 0..1 dome height."""
    out = np.zeros((n, n), np.float32)
    yy, xx = np.mgrid[0:n, 0:n].astype(np.float32)
    for _ in range(count):
        cx, cy = rng.uniform(0, n, 2)
        r = radius_px * rng.uniform(0.5, 1.2)
        dx = np.abs(xx - cx)
        dy = np.abs(yy - cy)
        dx = np.minimum(dx, n - dx)
        dy = np.minimum(dy, n - dy)
        d = np.sqrt(dx * dx + dy * dy) / r
        out = np.maximum(out, np.clip(1 - d, 0, 1) ** soft)
    return out


def normal_map(height, strength):
    """Tangent-space normal from a wrapped height field (height in 'pixels of depth'), in the
    OpenGL (Y+) convention Godot expects: green points up the image (toward smaller v)."""
    du = (np.roll(height, -1, axis=1) - np.roll(height, 1, axis=1)) * 0.5
    dv = (np.roll(height, -1, axis=0) - np.roll(height, 1, axis=0)) * 0.5
    nx, ny, nz = -du * strength, dv * strength, np.ones_like(height)
    l = np.sqrt(nx * nx + ny * ny + nz * nz)
    return np.stack([nx / l, ny / l, nz / l], axis=-1)


def save_rgb(path, rgb):
    """Write a float 0..1 RGB array as an 8-bit PNG."""
    img = np.clip(rgb * 255 + 0.5, 0, 255).astype(np.uint8)
    Image.fromarray(img, "RGB").save(path, optimize=True)
    print("wrote", os.path.relpath(path, ROOT))


def save_rgba(path, rgba):
    """Write a float 0..1 RGBA array as an 8-bit PNG."""
    img = np.clip(rgba * 255 + 0.5, 0, 255).astype(np.uint8)
    Image.fromarray(img, "RGBA").save(path, optimize=True)
    print("wrote", os.path.relpath(path, ROOT))


def save_normal(path, n):
    """Write unit normals, packed from -1..1 to 0..1."""
    save_rgb(path, n * 0.5 + 0.5)


def linear_to_srgb(c):
    """Standard sRGB transfer curve (piecewise: linear toe, 2.4 power)."""
    c = np.clip(c, 0, 1)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * np.power(c, 1 / 2.4) - 0.055)


# ---------------------------------------------------------------------------------------------
# Polished concrete


def concrete(n=1024):
    """Polished concrete albedo, normal and ORM (+wetness) maps, n px = 4 m."""
    rng = np.random.default_rng(7)
    px_per_m = n / 4.0
    yy, xx = np.mgrid[0:n, 0:n].astype(np.float32)

    # Saw-cut joints every 2 m: a 1 cm groove with a soft chamfer.
    def joint(coord):
        """Groove depth 0..1 along one axis: 1 on a joint line, 0 beyond 1.2 cm from it."""
        d = np.abs(((coord / px_per_m) + 1.0) % 2.0 - 1.0)  # metres from the nearest joint, 0..1
        # Double flip is a no-op apart from float rounding; kept so the output stays byte-identical.
        d = 1.0 - d
        dist_m = (1.0 - d)
        return np.clip(1.0 - dist_m / 0.012, 0, 1) ** 1.5

    gx = joint(xx)
    gy = joint(yy)
    groove = np.maximum(gx, gy)

    # Each slab poured a little differently: tone per slab, plus mottling.
    slab = ((xx // (2 * px_per_m)) + 2 * (yy // (2 * px_per_m))).astype(int)
    slab_tone = rng.uniform(-0.06, 0.06, 4)[slab]
    mottle = spectral(rng, n, 1.6, 2, 40)
    cloud = spectral(rng, n, 2.0, 1, 12)
    grain = spectral(rng, n, 0.3, 120, n / 2)
    # Exposed aggregate: little stones polished flat, lighter and darker specks.
    agg = cellular(rng, n, 2600)
    stones = np.clip(1.0 - agg * 9.0, 0, 1)
    stone_tone = spectral(rng, n, 0.0, 200, n / 2)
    pores = stamp_dots(rng, n, 900, 1.6, 0.8)
    cracks = stamp_lines(rng, n, 7, 380, 0.6, wobble=0.35)
    scratches = stamp_lines(rng, n, 160, 120, 0.35, wobble=0.02)
    scuffs = np.clip(blur(stamp_lines(rng, n, 60, 60, 0.0, wobble=0.08), 3.0) * 3.0, 0, 1)

    # Stains: big soft blotches (oil, water marks) and darker rings.
    stain_field = spectral(rng, n, 2.2, 1, 10)
    stains = np.clip((stain_field - 0.25) * 3.0, 0, 1)
    rings = np.clip(1.0 - np.abs(stain_field - 0.2) * 25.0, 0, 1) * 0.6

    # Wet patches (puddles from fog machines, spilled drinks...): low spots of the slab.
    wet_field = spectral(rng, n, 1.7, 3, 28) + 0.2 * cloud
    wet = np.clip((wet_field - 0.38) * 7.0, 0, 1)
    wet = blur(wet, 2.0)
    wet = np.clip(wet + groove * 0.6, 0, 1)

    base = 0.105 + 0.03 * mottle + 0.02 * cloud + slab_tone * 0.5 + 0.012 * grain
    base += stones * stone_tone * 0.05
    base *= 1.0 - 0.35 * stains - 0.25 * rings
    base *= 1.0 - 0.55 * pores - 0.5 * cracks
    base += scratches * 0.02
    base *= 1.0 - 0.6 * groove
    base *= 1.0 - 0.25 * wet  # wet concrete is darker
    base = np.clip(base, 0.01, 0.5)
    tint = np.stack([base * 0.98, base * 1.0, base * 1.04], axis=-1)
    save_rgb(os.path.join(OUT, "concrete_albedo.png"), linear_to_srgb(tint))

    height = (
        0.15 * grain
        + 0.25 * mottle
        - 2.5 * pores
        - 3.0 * cracks
        - 0.8 * scratches
        + 0.4 * stones * stone_tone
        - 6.0 * blur(groove, 1.0)
    )
    height *= 1.0 - 0.8 * wet  # water fills the dips and smooths the surface
    save_normal(os.path.join(OUT, "concrete_normal.png"), normal_map(height, 0.9))

    ao = 1.0 - 0.6 * blur(groove, 2.0) - 0.4 * pores - 0.3 * cracks
    rough = 0.34 + 0.12 * mottle + 0.08 * cloud + 0.25 * scuffs + 0.22 * scratches + 0.25 * stains * 0.5
    rough += 0.3 * groove + 0.2 * pores
    rough = rough * (1.0 - wet) + (0.04 + 0.04 * grain) * wet
    orm = np.stack([np.clip(ao, 0, 1), np.clip(rough, 0.03, 1), wet], axis=-1)
    save_rgb(os.path.join(OUT, "concrete_orm.png"), orm)


# ---------------------------------------------------------------------------------------------
# Painted metal wall panels


def panels(n=1024):
    """Painted metal wall panel albedo, normal and ORM maps, n px = 4 m."""
    rng = np.random.default_rng(11)
    px_per_m = n / 4.0
    yy, xx = np.mgrid[0:n, 0:n].astype(np.float32)
    pw, ph = 2.0 * px_per_m, 1.0 * px_per_m  # panels 2 m wide, 1 m tall

    lx = (xx % pw)
    ly = (yy % ph)
    ex = np.minimum(lx, pw - lx)  # pixels to the panel's vertical edge
    ey = np.minimum(ly, ph - ly)
    edge = np.minimum(ex, ey)
    seam = np.clip(1.0 - edge / 3.0, 0, 1)  # the gap between panels
    bevel = np.clip(1.0 - edge / 10.0, 0, 1)  # the panel's rolled rim
    # A pressed stiffener rib across the middle of each panel.
    rib_d = np.abs(ly - ph * 0.5)
    rib = np.clip(1.0 - rib_d / 9.0, 0, 1) ** 2 * (ex > 30)

    # Bolts: four per panel, 6 cm in from each corner.
    bolt = np.zeros((n, n), np.float32)
    inset = 0.06 * px_per_m
    for cx in (inset, pw - inset):
        for cy in (inset, ph - inset):
            dx = lx - cx
            dy = ly - cy
            d = np.sqrt(dx * dx + dy * dy) / 7.0
            bolt = np.maximum(bolt, np.clip(1 - d, 0, 1) ** 0.6)

    panel_id = (xx // pw) + 7 * (yy // ph)
    tone = (np.sin(panel_id * 12.9898) * 43758.5453) % 1.0  # a per-panel paint tone
    mottle = spectral(rng, n, 1.8, 2, 40)
    grain = spectral(rng, n, 0.2, 150, n / 2)
    scratches = stamp_lines(rng, n, 50, 70, 0.35, wobble=0.03)

    # Grime runs down from the seams, bolts and rib (rows go down the image).
    sources = np.clip(seam * 0.8 + bolt * 0.8 + rib * 0.5, 0, 1)
    streak_noise = np.clip(spectral(rng, n, 0.8, 30, 260) * 0.5 + 0.5, 0, 1)
    drip = np.zeros_like(sources)
    acc = np.zeros(n, np.float32)
    # Per column, a running max that decays 1.5% per row: grime fades as it runs down.
    for row in range(2 * n):  # twice round, so streaks wrap across the tile edge
        r = row % n
        acc = np.maximum(acc * 0.985, sources[r] * streak_noise[r])
        if row >= n:
            drip[r] = acc
    drip = np.clip(blur(drip, 1.2) * (0.6 + 0.4 * streak_noise) * 1.6, 0, 1)

    # Paint worn off on the rims and bolts: bare metal shows through.
    wear_noise = spectral(rng, n, 1.0, 20, 200)
    wear = np.clip((bevel * 0.9 + bolt * 0.7 + 0.25 * wear_noise - 0.55) * 4.0, 0, 1)
    wear = np.maximum(wear, scratches * 0.3)

    paint = np.array([0.15, 0.16, 0.18]) * (0.85 + 0.3 * tone[..., None]) * (1 + 0.15 * mottle[..., None])
    metal = np.array([0.55, 0.56, 0.58]) * (0.8 + 0.2 * grain[..., None])
    col = paint * (1 - wear[..., None]) + metal * wear[..., None]
    col *= 1.0 - 0.55 * drip[..., None]
    col *= 1.0 - 0.7 * seam[..., None]
    save_rgb(os.path.join(OUT, "panel_albedo.png"), linear_to_srgb(col))

    height = -6.0 * blur(seam, 0.8) - 2.0 * bevel + 3.0 * rib + 4.0 * bolt + 0.1 * grain - 0.4 * scratches
    height -= 0.4 * wear
    save_normal(os.path.join(OUT, "panel_normal.png"), normal_map(height, 0.8))

    ao = 1.0 - 0.6 * blur(seam, 2.5) - 0.2 * drip
    rough = 0.62 + 0.1 * mottle + 0.15 * drip
    rough = rough * (1 - wear) + (0.28 + 0.1 * grain) * wear
    metalness = wear
    orm = np.stack([np.clip(ao, 0, 1), np.clip(rough, 0.05, 1), metalness], axis=-1)
    save_rgb(os.path.join(OUT, "panel_orm.png"), orm)


# ---------------------------------------------------------------------------------------------
# Haze noise


def noise(n=256):
    """RGBA haze noise: two fbm scales, fine grain, inverted cellular."""
    rng = np.random.default_rng(3)
    a = spectral(rng, n, 1.8, 1, 16) * 0.5 + 0.5
    b = spectral(rng, n, 1.5, 4, 48) * 0.5 + 0.5
    c = spectral(rng, n, 0.5, 30, n / 2) * 0.5 + 0.5
    d = 1.0 - cellular(rng, n, 40)
    save_rgba(os.path.join(OUT, "noise.png"), np.stack([a, b, c, d], axis=-1))


IMPORT_TEMPLATE = """[remap]

importer="texture"
type="CompressedTexture2D"

[params]

compress/mode=2
compress/high_quality=false
compress/lossy_quality=0.7
compress/uastc_level=0
compress/rdo_quality_loss=0.0
compress/hdr_compression=1
compress/normal_map={normal}
compress/channel_pack=0
mipmaps/generate=true
mipmaps/limit=-1
roughness/mode=0
roughness/src_normal=""
process/channel_remap/red=0
process/channel_remap/green=1
process/channel_remap/blue=2
process/channel_remap/alpha=3
process/fix_alpha_border=false
process/premult_alpha=false
process/normal_map_invert_y=false
process/hdr_as_srgb=false
process/hdr_clamp_exposure=false
process/size_limit=0
detect_3d/compress_to=0
"""


def write_import(name):
    """VRAM-compressed with mipmaps; normal maps flagged so they compress as two channels.
    Only written once: Godot adds its own bookkeeping (uid, paths) on import."""
    path = os.path.join(OUT, name + ".import")
    if os.path.exists(path):
        return
    with open(path, "w") as f:
        f.write(IMPORT_TEMPLATE.format(normal=1 if "normal" in name else 2))


def main():
    """Generate all textures, or only those named on the command line (concrete, panel, noise)."""
    os.makedirs(OUT, exist_ok=True)
    only = set(sys.argv[1:])
    for name, fn in (("concrete", concrete), ("panel", panels), ("noise", noise)):
        if not only or name in only:
            fn()
    for f in sorted(os.listdir(OUT)):
        if f.endswith(".png"):
            write_import(f)


if __name__ == "__main__":
    main()
