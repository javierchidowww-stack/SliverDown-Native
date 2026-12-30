#!/usr/bin/env python3
"""Genera assets/icon.png (icono de SliverDown) sin dependencias externas."""
import math
import os
import struct
import zlib

SIZE = 512
SS = 2
PIX = 1.0 / (SIZE * SS)


def clamp(value, lo, hi):
    return max(lo, min(hi, value))


def lerp(a, b, t):
    return round(a + (b - a) * t)


def rounded_sdf(px, py, hw, hh, r):
    qx = abs(px) - hw + r
    qy = abs(py) - hh + r
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r


def cov(d):
    return clamp(0.5 - d / PIX, 0.0, 1.0)


def in_triangle(p):
    ax, ay = -0.17, -0.17
    bx, by = -0.17, 0.17
    cx, cy = 0.24, 0.0
    v0x, v0y = cx - ax, cy - ay
    v1x, v1y = bx - ax, by - ay
    v2x, v2y = p[0] - ax, p[1] - ay
    d00 = v0x * v0x + v0y * v0y
    d01 = v0x * v1x + v0y * v1y
    d02 = v0x * v2x + v0y * v2y
    d11 = v1x * v1x + v1y * v1y
    d12 = v1x * v2x + v1y * v2y
    inv = 1.0 / (d00 * d11 - d01 * d01)
    u = (d11 * d02 - d01 * d12) * inv
    v = (d00 * d12 - d01 * d02) * inv
    return u >= 0.0 and v >= 0.0 and u + v <= 1.0


def blend(r, g, b, a, color, coverage):
    r2, g2, b2 = color
    out_a = a + coverage * (1 - a)
    if out_a <= 0:
        return (0, 0, 0, 0)
    inv = 1.0 / out_a
    nr = (r * a + r2 * coverage * (1 - a)) * inv
    ng = (g * a + g2 * coverage * (1 - a)) * inv
    nb = (b * a + b2 * coverage * (1 - a)) * inv
    return (nr, ng, nb, out_a)


def sample(u, v):
    t = (v + 1.0) / 2.0
    bg = (lerp(0x0f, 0x23, t), lerp(0x11, 0x2e, t), lerp(0x17, 0x3d, t))
    tile_alpha = cov(rounded_sdf(u, v, 0.955, 0.955, 0.16))
    if tile_alpha <= 0:
        return (0, 0, 0, 0)
    r, g, b, a = bg[0], bg[1], bg[2], tile_alpha

    cdis = math.hypot(u, v + 0.02)
    ring_r = 0.365
    disc_alpha = cov(ring_r - cdis)
    ring_band = cov(-(abs(cdis - ring_r) - 0.06))
    if ring_band > 0:
        r, g, b, a = blend(r, g, b, a, (0x0d, 0x10, 0x18), ring_band)
    if disc_alpha > 0:
        r, g, b, a = blend(r, g, b, a, (0x3d, 0x9b, 0xff), disc_alpha)
    if in_triangle((u, v + 0.05)):
        r, g, b, a = blend(r, g, b, a, (0xff, 0xff, 0xff), 1.0)
    return (r, g, b, a)


def build_png():
    rows = []
    for y in range(SIZE):
        row = bytearray((0,))
        for x in range(SIZE):
            r_sum = g_sum = b_sum = a_sum = 0.0
            for sy in range(SS):
                for sx in range(SS):
                    u = (x + (sx + 0.5) / SS) / SIZE * 2.0 - 1.0
                    v = (y + (sy + 0.5) / SS) / SIZE * 2.0 - 1.0
                    cr, cg, cb, ca = sample(u, v)
                    r_sum += cr * ca
                    g_sum += cg * ca
                    b_sum += cb * ca
                    a_sum += ca
            samples = SS * SS
            if a_sum > 0:
                rr = r_sum / a_sum
                gg = g_sum / a_sum
                bb = b_sum / a_sum
            else:
                rr = gg = bb = 0
            aa = clamp(a_sum / samples, 0.0, 1.0)
            row.extend((int(round(rr)), int(round(gg)), int(round(bb)), int(round(aa * 255))))
        rows.append(bytes(row))
    return rows


def write_png(rows, path):
    def chunk(tag, data):
        body = struct.pack(">I", len(data)) + tag + data
        return body + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", ihdr)
    png += chunk(b"IDAT", zlib.compress(b"".join(rows), 9))
    png += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


def main():
    base = os.path.dirname(os.path.abspath(__file__))
    output = os.path.join(base, "..", "assets", "icon.png")
    os.makedirs(os.path.dirname(output), exist_ok=True)
    rows = build_png()
    write_png(rows, output)
    print("Icono generado en", os.path.normpath(output))


if __name__ == "__main__":
    main()
