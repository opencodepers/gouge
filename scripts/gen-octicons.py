#!/usr/bin/env python3
"""Rasterize the committed GitHub Octicon 16px SVGs into white 64x64 RGBA PNGs.

Usage: python3 scripts/gen-octicons.py [--check]

The source SVGs in crates/gouge-app/assets/octicons/svg/ are unmodified files from
https://github.com/primer/octicons (MIT licence, see assets/octicons/LICENSE.txt).
This script has no third-party dependencies: it parses the single <path d="..."> of each
Octicon, flattens the curves, fills the outline with the nonzero winding rule and writes
antialiased PNGs with 4x4 supersampling. The editor tints the white icons at draw time.

--check regenerates into memory and compares with the files on disk (exit 1 on mismatch).
"""
import os
import re
import struct
import sys
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SVG_DIR = os.path.join(ROOT, "crates", "gouge-app", "assets", "octicons", "svg")
PNG_DIR = os.path.join(ROOT, "crates", "gouge-app", "assets", "octicons", "png")
SIZE = 64
SS = 4  # supersampling factor per axis => 16 subsamples per pixel
SCALE = SIZE * SS / 16.0  # SVG units (16x16 viewBox) to subsample pixels

NUM_RE = re.compile(r"[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?")


def tokenize(d):
    """Split a path 'd' attribute into (command, args) tokens, handling compact arc flags."""
    i = 0
    n = len(d)
    cmd = None
    out = []  # list of (cmd, [numbers...]) with one entry per segment
    while i < n:
        while i < n and d[i] in " \t\r\n,":
            i += 1
        if i >= n:
            break
        ch = d[i]
        if ch.isalpha():
            cmd = ch
            i += 1
            if cmd in "Zz":
                out.append((cmd, []))
                cmd = None
            continue
        if cmd is None:
            raise ValueError("number outside a command")
        upper = cmd.upper()
        count = {"M": 2, "L": 2, "H": 1, "V": 1, "C": 6, "S": 4, "Q": 4, "T": 2, "A": 7}[upper]
        args = []
        for k in range(count):
            while i < n and d[i] in " \t\r\n,":
                i += 1
            if upper == "A" and k in (3, 4):
                # Arc flags are single digits and may be written without separators.
                if i >= n or d[i] not in "01":
                    raise ValueError("bad arc flag")
                args.append(float(d[i]))
                i += 1
            else:
                m = NUM_RE.match(d, i)
                if not m:
                    raise ValueError("bad number at %d in %r" % (i, d[i : i + 20]))
                args.append(float(m.group(0)))
                i = m.end()
        out.append((cmd, args))
        if upper == "M":
            cmd = "L" if cmd == "M" else "l"
    return out


def arc_points(x1, y1, rx, ry, phi_deg, large, sweep, x2, y2):
    """Flatten an SVG elliptical arc into line segments (endpoint parameterization)."""
    if rx == 0 or ry == 0:
        return [(x2, y2)]
    rx, ry = abs(rx), abs(ry)
    phi = phi_deg * 3.141592653589793 / 180.0
    cp, sp = __import__("math").cos(phi), __import__("math").sin(phi)
    dx, dy = (x1 - x2) / 2.0, (y1 - y2) / 2.0
    x1p = cp * dx + sp * dy
    y1p = -sp * dx + cp * dy
    lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry)
    if lam > 1.0:
        s = __import__("math").sqrt(lam)
        rx *= s
        ry *= s
    num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p
    den = rx * rx * y1p * y1p + ry * ry * x1p * x1p
    if den == 0:
        return [(x2, y2)]
    coef = __import__("math").sqrt(max(0.0, num / den))
    if bool(large) == bool(sweep):
        coef = -coef
    cxp = coef * rx * y1p / ry
    cyp = -coef * ry * x1p / rx
    cx = cp * cxp - sp * cyp + (x1 + x2) / 2.0
    cy = sp * cxp + cp * cyp + (y1 + y2) / 2.0

    def ang(ux, uy, vx, vy):
        dot = ux * vx + uy * vy
        det = ux * vy - uy * vx
        return __import__("math").atan2(det, dot)

    t1 = ang(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry)
    dt = ang((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry)
    if not sweep and dt > 0:
        dt -= 2 * 3.141592653589793
    elif sweep and dt < 0:
        dt += 2 * 3.141592653589793
    steps = max(2, int(abs(dt) * 24 / 3.141592653589793) + 1)
    pts = []
    for s in range(1, steps + 1):
        t = t1 + dt * s / steps
        ex = rx * __import__("math").cos(t)
        ey = ry * __import__("math").sin(t)
        pts.append((cp * ex - sp * ey + cx, sp * ex + cp * ey + cy))
    pts[-1] = (x2, y2)
    return pts


def flatten_path(d):
    """Return a list of closed subpaths, each a list of (x, y) points in subsample space."""
    subpaths = []
    cur = []
    x = y = 0.0
    sx = sy = 0.0
    last_ctrl = None
    last_cmd = ""
    for cmd, a in tokenize(d):
        rel = cmd.islower()
        u = cmd.upper()
        ox, oy = (x, y) if rel else (0.0, 0.0)
        if u == "M":
            if len(cur) >= 2:
                subpaths.append(cur)
            x, y = a[0] + ox, a[1] + oy
            sx, sy = x, y
            cur = [(x, y)]
            last_ctrl = None
        elif u == "L":
            x, y = a[0] + ox, a[1] + oy
            cur.append((x, y))
            last_ctrl = None
        elif u == "H":
            x = a[0] + (x if rel else 0.0)
            cur.append((x, y))
            last_ctrl = None
        elif u == "V":
            y = a[0] + (y if rel else 0.0)
            cur.append((x, y))
            last_ctrl = None
        elif u == "C":
            x1, y1, x2, y2, x3, y3 = (
                a[0] + ox,
                a[1] + oy,
                a[2] + ox,
                a[3] + oy,
                a[4] + ox,
                a[5] + oy,
            )
            steps = 24
            for s in range(1, steps + 1):
                t = s / steps
                mt = 1 - t
                px = mt**3 * x + 3 * mt * mt * t * x1 + 3 * mt * t * t * x2 + t**3 * x3
                py = mt**3 * y + 3 * mt * mt * t * y1 + 3 * mt * t * t * y2 + t**3 * y3
                cur.append((px, py))
            last_ctrl = (x2, y2)
            x, y = x3, y3
        elif u == "S":
            if last_cmd in ("C", "S") and last_ctrl is not None:
                x1, y1 = 2 * x - last_ctrl[0], 2 * y - last_ctrl[1]
            else:
                x1, y1 = x, y
            x2, y2, x3, y3 = a[0] + ox, a[1] + oy, a[2] + ox, a[3] + oy
            steps = 24
            for s in range(1, steps + 1):
                t = s / steps
                mt = 1 - t
                px = mt**3 * x + 3 * mt * mt * t * x1 + 3 * mt * t * t * x2 + t**3 * x3
                py = mt**3 * y + 3 * mt * mt * t * y1 + 3 * mt * t * t * y2 + t**3 * y3
                cur.append((px, py))
            last_ctrl = (x2, y2)
            x, y = x3, y3
        elif u == "Q":
            x1, y1, x2, y2 = a[0] + ox, a[1] + oy, a[2] + ox, a[3] + oy
            steps = 20
            for s in range(1, steps + 1):
                t = s / steps
                mt = 1 - t
                px = mt * mt * x + 2 * mt * t * x1 + t * t * x2
                py = mt * mt * y + 2 * mt * t * y1 + t * t * y2
                cur.append((px, py))
            last_ctrl = (x1, y1)
            x, y = x2, y2
        elif u == "T":
            if last_cmd in ("Q", "T") and last_ctrl is not None:
                x1, y1 = 2 * x - last_ctrl[0], 2 * y - last_ctrl[1]
            else:
                x1, y1 = x, y
            x2, y2 = a[0] + ox, a[1] + oy
            steps = 20
            for s in range(1, steps + 1):
                t = s / steps
                mt = 1 - t
                px = mt * mt * x + 2 * mt * t * x1 + t * t * x2
                py = mt * mt * y + 2 * mt * t * y1 + t * t * y2
                cur.append((px, py))
            last_ctrl = (x1, y1)
            x, y = x2, y2
        elif u == "A":
            nx, ny = a[5] + ox, a[6] + oy
            cur.extend(arc_points(x, y, a[0], a[1], a[2], a[3], a[4], nx, ny))
            x, y = nx, ny
            last_ctrl = None
        elif u == "Z":
            cur.append((sx, sy))
            x, y = sx, sy
            last_ctrl = None
        last_cmd = u
    if len(cur) >= 2:
        subpaths.append(cur)
    scaled = []
    for sp in subpaths:
        pts = [(px * SCALE, py * SCALE) for px, py in sp]
        # Drop duplicate consecutive points so degenerate edges do not confuse crossings.
        clean = [pts[0]]
        for p in pts[1:]:
            if abs(p[0] - clean[-1][0]) > 1e-7 or abs(p[1] - clean[-1][1]) > 1e-7:
                clean.append(p)
        if len(clean) >= 3:
            scaled.append(clean)
    return scaled


def rasterize(subpaths, size, ss):
    """Fill closed subpaths with the nonzero winding rule. Returns (alpha rows, coverage)."""
    dim = size * ss
    edges = []
    for pts in subpaths:
        for i in range(len(pts)):
            x0, y0 = pts[i]
            x1, y1 = pts[(i + 1) % len(pts)]
            if y0 == y1:
                continue
            if y0 < y1:
                edges.append((y0, y1, x0, (x1 - x0) / (y1 - y0), 1))
            else:
                edges.append((y1, y0, x1, (x0 - x1) / (y0 - y1), -1))
    # subsample coverage per pixel row; accumulate per pixel alpha
    alpha = [0.0] * (size * size)
    for sy in range(dim):
        yc = sy + 0.5
        xs = []
        for y0, y1, x0, slope, direction in edges:
            if y0 <= yc < y1:
                xs.append((x0 + (yc - y0) * slope, direction))
        if len(xs) < 2:
            continue
        xs.sort(key=lambda t: t[0])
        winding = 0
        covered = []
        for i in range(len(xs) - 1):
            winding += xs[i][1]
            if winding != 0:
                xa = xs[i][0]
                xb = xs[i + 1][0]
                if xb > xa:
                    covered.append((xa, xb))
        if not covered:
            continue
        py = sy // ss
        row = py * size
        for xa, xb in covered:
            xa = max(0.0, xa)
            xb = min(float(dim), xb)
            if xb <= xa:
                continue
            # Charge each subsample column that the span covers (center sampling).
            c0 = int(xa)
            c1 = min(dim - 1, int(xb))
            for cx in range(c0, c1 + 1):
                center = cx + 0.5
                if xa <= center < xb:
                    alpha[row + (cx // ss)] += 1.0 / (ss * ss)
    covered_px = 0
    out = []
    for i, a in enumerate(alpha):
        v = int(round(min(1.0, a) * 255.0))
        if v > 0:
            covered_px += 1
        out.append(v)
    return out, covered_px / float(size * size)


def encode_png_rgba(size, alpha):
    raw = bytearray()
    for y in range(size):
        raw.append(0)  # filter: none
        for x in range(size):
            a = alpha[y * size + x]
            raw.extend((255, 255, 255, a))

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def render(svg_text, size=SIZE):
    m = re.search(r'<path[^>]*\sd="([^"]+)"', svg_text)
    if not m:
        raise ValueError("no <path d=...> found")
    if 'viewBox="0 0 16 16"' not in svg_text:
        raise ValueError("unexpected viewBox")
    subpaths = flatten_path(m.group(1))
    if not subpaths:
        raise ValueError("path has no filled area")
    alpha, coverage = rasterize(subpaths, size, SS)
    return encode_png_rgba(size, alpha), coverage


def main():
    check = "--check" in sys.argv[1:]
    os.makedirs(PNG_DIR, exist_ok=True)
    names = sorted(f[:-4] for f in os.listdir(SVG_DIR) if f.endswith(".svg"))
    failures = []
    total = 0
    worst = []
    for name in names:
        with open(os.path.join(SVG_DIR, name + ".svg"), "r", encoding="utf-8") as f:
            svg = f.read()
        try:
            png, cov = render(svg)
        except Exception as e:  # noqa: BLE001 - report every icon and keep going
            failures.append((name, str(e)))
            continue
        worst.append((cov, name))
        path = os.path.join(PNG_DIR, name + ".png")
        if check:
            if not os.path.exists(path) or open(path, "rb").read() != png:
                failures.append((name, "PNG on disk differs from regenerated output"))
        else:
            with open(path, "wb") as f:
                f.write(png)
        total += len(png)
        if not (0.03 <= cov <= 0.80):
            failures.append((name, "suspicious coverage %.3f" % cov))
    worst.sort()
    print("icons: %d, total PNG bytes: %d" % (len(names), total))
    print("lowest coverage:", ", ".join("%s=%.2f" % (n, c) for c, n in worst[:5]))
    print("highest coverage:", ", ".join("%s=%.2f" % (n, c) for c, n in worst[-5:]))
    if failures:
        for name, msg in failures:
            print("FAIL %s: %s" % (name, msg))
        return 1
    print("ok" + (" (check)" if check else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
