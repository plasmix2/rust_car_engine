#!/usr/bin/env python3
"""Draws the Apex Rally emblem and writes every icon the game ships.

The same shapes are drawn in-game by `logo_mark` in src/render/hud/menus.rs; keep the two in step.
Coordinates are a unit box, -1..1, y down.

Needs rsvg-convert (librsvg2-bin) and ImageMagick's convert. Run from the repo root:
    python3 packaging/icon/make_icon.py
Writes packaging/icon/apex.svg, packaging/windows/apex.ico, packaging/linux/icon.png and
assets/icon.rgba (64x64 raw RGBA for the window icon).
"""
import math, os, subprocess, tempfile

HEX = [(0, -1), (0.87, -0.5), (0.87, 0.5), (0, 1), (-0.87, 0.5), (-0.87, -0.5)]
BORDER = 0.10  # inner hexagon is HEX scaled by (1 - BORDER)
PEAK = [(-0.60, 0.56), (0.0, -0.66), (0.60, 0.56)]
NOTCH = [(-0.25, 0.56), (0.0, 0.05), (0.25, 0.56)]
CAP_Y = -0.24  # the orange tip of the peak is everything above this
SWOOSH = [(-0.74, 0.40), (-0.05, -0.08), (0.74, 0.0)]  # quadratic bezier: the racing line
SWOOSH_W = (0.19, 0.0)  # width at its start and end


def bez(t):
    (x0, y0), (x1, y1), (x2, y2) = SWOOSH
    m = 1 - t
    return (m * m * x0 + 2 * m * t * x1 + t * t * x2, m * m * y0 + 2 * m * t * y1 + t * t * y2)


def swoosh_poly(extra=0.0, n=40):
    left, right = [], []
    for i in range(n + 1):
        t = i / n
        x, y = bez(t)
        xa, ya = bez(max(t - 0.01, 0))
        xb, yb = bez(min(t + 0.01, 1))
        dx, dy = xb - xa, yb - ya
        l = math.hypot(dx, dy)
        nx, ny = -dy / l, dx / l
        w = (SWOOSH_W[0] + (SWOOSH_W[1] - SWOOSH_W[0]) * t) * 0.5 + extra * (1 - 0.7 * t)
        left.append((x + nx * w, y + ny * w))
        right.append((x - nx * w, y - ny * w))
    return left + right[::-1]


def cap():
    (lx, ly), (ax, ay), (rx, ry) = PEAK
    f = (CAP_Y - ay) / (ly - ay)
    return [(ax + (lx - ax) * f, CAP_Y), (ax, ay), (ax + (rx - ax) * f, CAP_Y)]


def svg():
    def pts(p):
        return " ".join(f"{x * 100:.2f},{y * 100:.2f}" for x, y in p)
    inner = [(x * (1 - BORDER), y * (1 - BORDER)) for x, y in HEX]
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="-104 -104 208 208" width="512" height="512">
  <defs>
    <linearGradient id="rim" x1="0" y1="-1" x2="0" y2="1" gradientUnits="objectBoundingBox">
      <stop offset="0" stop-color="#ffc21a"/><stop offset="1" stop-color="#ff6a0d"/>
    </linearGradient>
    <linearGradient id="face" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#232a3d"/><stop offset="1" stop-color="#090b12"/>
    </linearGradient>
    <linearGradient id="peak" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#c9d1e0"/>
    </linearGradient>
    <linearGradient id="line" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0" stop-color="#ff6a0d"/><stop offset="1" stop-color="#ffc21a"/>
    </linearGradient>
  </defs>
  <polygon points="{pts(HEX)}" fill="url(#rim)" stroke="url(#rim)" stroke-width="6" stroke-linejoin="round"/>
  <polygon points="{pts(inner)}" fill="url(#face)" stroke="#090b12" stroke-width="2" stroke-linejoin="round"/>
  <polygon points="{pts(PEAK)}" fill="url(#peak)" stroke-linejoin="round"/>
  <polygon points="{pts(NOTCH)}" fill="#0d1019"/>
  <polygon points="{pts(cap())}" fill="#ffb21a"/>
  <polygon points="{pts(swoosh_poly(0.045))}" fill="#090b12"/>
  <polygon points="{pts(swoosh_poly())}" fill="url(#line)"/>
</svg>
"""


def main():
    root = os.getcwd()
    out_svg = os.path.join(root, "packaging/icon/apex.svg")
    with open(out_svg, "w") as f:
        f.write(svg())
    with tempfile.TemporaryDirectory() as tmp:
        sizes = [16, 24, 32, 48, 64, 128, 256]
        pngs = []
        for s in sizes:
            p = os.path.join(tmp, f"{s}.png")
            subprocess.run(["rsvg-convert", "-w", str(s), "-h", str(s), out_svg, "-o", p], check=True)
            pngs.append(p)
        os.makedirs(os.path.join(root, "packaging/windows"), exist_ok=True)
        subprocess.run(["convert", *pngs, os.path.join(root, "packaging/windows/apex.ico")], check=True)
        subprocess.run(["rsvg-convert", "-w", "256", "-h", "256", out_svg, "-o", os.path.join(root, "packaging/linux/icon.png")], check=True)
        subprocess.run(["convert", pngs[sizes.index(64)], "-depth", "8", f"rgba:{os.path.join(root, 'assets/icon.rgba')}"], check=True)


if __name__ == "__main__":
    main()
