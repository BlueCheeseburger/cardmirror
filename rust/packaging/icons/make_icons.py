"""Build the Rust edition's red app icon from the desktop app's purple one.

The red icon is the desktop icon with only its colour changed: every pixel
stays where it is, so the folder's silhouette, size, padding and outline match
the desktop app exactly, and macOS draws the same rounded tile around both.

    python3 rust/packaging/icons/make_icons.py      (run from the repo root, on a Mac)

Inputs:  apps/desktop/build/icons/{16..1024}x{16..1024}.png  (the desktop icon)
Outputs (in this folder):
  32/128/256/512/1024x*.png  the bare red folder (Linux, the run-time window icon)
  icon.ico                   Windows
  icon.icns                  the macOS bundle icon (macOS adds its tile)
  macos-dock.png             the icon exactly as macOS draws it in the Dock
                             (tile included), for runs without an app bundle
                             (`cargo run`), where macOS adds no tile itself
  ../../logo.png, ../../logo-dark.png
                             the README logo: the red folder over the wordmark,
                             from the purple logo.png / logo-dark.png at the root
Needs Pillow; icon.icns needs `iconutil` and macos-dock.png needs `swiftc`.
"""
import math
import os
import shutil
import subprocess
import sys
import tempfile

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, '..', '..', '..'))
SRC = os.path.join(REPO, 'apps', 'desktop', 'build', 'icons')

# The colour change, done in CIELAB so the outline's sheen keeps how much
# lighter or darker it is than the folder body (an HSV boost darkened the light
# glints into pink spots and clipped the deep edge to neon red):
#   lightness: the target body lightness plus the source's offset from its body
#              (positive offsets a little stretched, so glints stay bright);
#   chroma:    the target body chroma plus the source's offset from its body,
#              held down on very light pixels (glints stay near-white, not
#              pink) and kept inside sRGB;
#   hue:       one warm red, with only a trace of the source's hue spread.
SRC_BODY = (124, 130, 197)      # the desktop folder's body colour
RED_BODY = (204, 68, 60)        # the Rust edition's body colour
LIGHT_STRETCH = 1.15            # for pixels lighter than the body
HUE_SPREAD = 0.08               # how much of the source's hue variation is kept
MAX_CHROMA = 72                 # the purple's deepest edge is ~73


def _lin(c):
    c /= 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def _gam(c):
    c = 12.92 * c if c <= 0.0031308 else 1.055 * c ** (1 / 2.4) - 0.055
    return c * 255.0


def _f(t):
    return t ** (1 / 3) if t > 0.008856 else 7.787 * t + 16 / 116


def _finv(t):
    return t ** 3 if t ** 3 > 0.008856 else (t - 16 / 116) / 7.787


def rgb_to_lch(rgb):
    r, g, b = (_lin(float(c)) for c in rgb)
    x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883
    fx, fy, fz = _f(x), _f(y), _f(z)
    L, A, B = 116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)
    return L, math.hypot(A, B), math.degrees(math.atan2(B, A)) % 360


def lch_to_rgb(L, C, H):
    """sRGB for an LCh colour, with chroma lowered until it fits the gamut."""
    for _ in range(40):
        A, B = C * math.cos(math.radians(H)), C * math.sin(math.radians(H))
        fy = (L + 16) / 116
        x, y, z = _finv(fy + A / 500) * 0.95047, _finv(fy), _finv(fy - B / 200) * 1.08883
        r = 3.2406 * x - 1.5372 * y - 0.4986 * z
        g = -0.9689 * x + 1.8758 * y + 0.0415 * z
        b = 0.0557 * x - 0.2040 * y + 1.0570 * z
        if min(r, g, b) >= -0.001 and max(r, g, b) <= 1.001:
            break
        C *= 0.92
    return tuple(max(0, min(255, int(round(_gam(max(0.0, min(1.0, c))))))) for c in (r, g, b))


def recolor(img):
    sL, sC, sH = rgb_to_lch(SRC_BODY)
    tL, tC, tH = rgb_to_lch(RED_BODY)
    img = img.convert('RGBA')
    cache = {}
    px = list(img.getdata())
    out = []
    for r, g, b, a in px:
        if a == 0:
            out.append((0, 0, 0, 0))
            continue
        key = (r, g, b)
        m = cache.get(key)
        if m is None:
            L, C, H = rgb_to_lch(key)
            dL = L - sL
            nL = max(0.0, min(100.0, tL + dL * (LIGHT_STRETCH if dL > 0 else 1.0)))
            nC = max(0.0, tC + (C - sC))
            # very light pixels are glints: keep them close to white
            cap = MAX_CHROMA if nL <= 60 else max(10.0, MAX_CHROMA - (nL - 60) * 2.0)
            nC = min(nC, cap)
            dH = ((H - sH + 180) % 360) - 180
            nH = (tH + dH * HUE_SPREAD) % 360
            m = lch_to_rgb(nL, nC, nH)
            cache[key] = m
        out.append(m + (a,))
    res = Image.new('RGBA', img.size)
    res.putdata(out)
    return res


# The README logo is the folder above the "CardMirror" wordmark; rows from here
# down are the wordmark, which stays black (or white in the dark one).
WORDMARK_TOP = 0.72


def readme_logos():
    for name in ('logo.png', 'logo-dark.png'):
        img = Image.open(os.path.join(REPO, name)).convert('RGBA')
        w, h = img.size
        cut = round(h * WORDMARK_TOP)
        img.paste(recolor(img.crop((0, 0, w, cut))), (0, 0))
        img.save(os.path.join(REPO, 'rust', name), optimize=True)


def src(n):
    return Image.open(os.path.join(SRC, f'{n}x{n}.png'))


def main():
    readme_logos()
    red = {n: recolor(src(n)) for n in (16, 24, 32, 48, 64, 96, 128, 256, 512, 1024)}
    for n in (32, 128, 256, 512, 1024):
        red[n].save(os.path.join(HERE, f'{n}x{n}.png'))
    red[256].save(os.path.join(HERE, 'icon.ico'), sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])

    if shutil.which('iconutil'):
        with tempfile.TemporaryDirectory() as tmp:
            iconset = os.path.join(tmp, 'icon.iconset')
            os.makedirs(iconset)
            for n in (16, 32, 128, 256, 512):
                red[n].save(os.path.join(iconset, f'icon_{n}x{n}.png'))
                red[n * 2].save(os.path.join(iconset, f'icon_{n}x{n}@2x.png'))
            subprocess.run(['iconutil', '-c', 'icns', iconset, '-o', os.path.join(HERE, 'icon.icns')], check=True)
            if shutil.which('swiftc'):
                dock_png(tmp)
    else:
        print('iconutil not found: icon.icns and macos-dock.png left as they are', file=sys.stderr)


def dock_png(tmp):
    """Let macOS draw the bundle icon (its tile, rim and shadow included) and
    keep that picture, so a run without a bundle shows the same icon."""
    app = os.path.join(tmp, 'Red.app')
    os.makedirs(os.path.join(app, 'Contents', 'MacOS'))
    os.makedirs(os.path.join(app, 'Contents', 'Resources'))
    shutil.copy(os.path.join(HERE, 'icon.icns'), os.path.join(app, 'Contents', 'Resources', 'icon.icns'))
    # A bundle without an executable gets macOS's "can't be opened" badge.
    exe_path = os.path.join(app, 'Contents', 'MacOS', 'red')
    with open(exe_path, 'w') as f:
        f.write('#!/bin/sh\n')
    os.chmod(exe_path, 0o755)
    with open(os.path.join(app, 'Contents', 'Info.plist'), 'w') as f:
        f.write('<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" '
                '"http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict>'
                '<key>CFBundleIdentifier</key><string>com.cardmirror.native.iconrender</string>'
                '<key>CFBundleExecutable</key><string>red</string>'
                '<key>CFBundleIconFile</key><string>icon</string>'
                '<key>CFBundlePackageType</key><string>APPL</string></dict></plist>')
    exe = os.path.join(tmp, 'render')
    subprocess.run(['swiftc', '-O', os.path.join(HERE, 'render_icon.swift'), '-o', exe], check=True,
                   stderr=subprocess.DEVNULL)
    subprocess.run([exe, app, os.path.join(HERE, 'macos-dock.png'), '1024', 'dark'], check=True)


if __name__ == '__main__':
    main()
