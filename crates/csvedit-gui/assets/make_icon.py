#!/usr/bin/env python3
"""Rasterise design/logo/mark.svg geometry (rounded square, two wedges, green cell) to icon-1024.png with alpha. Pure stdlib."""
import zlib, struct, sys
N, SS = 1024, 3
def rrect(x, y, x0, y0, x1, y1, r):
    if x < x0 or x > x1 or y < y0 or y > y1: return False
    cx = min(max(x, x0 + r), x1 - r); cy = min(max(y, y0 + r), y1 - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r
def tri(x, y, a, b, c):
    def s(p, q, r): return (p[0]-r[0])*(q[1]-r[1]) - (q[0]-r[0])*(p[1]-r[1])
    p = (x, y); d1, d2, d3 = s(p, a, b), s(p, b, c), s(p, c, a)
    return not ((d1 < 0 or d2 < 0 or d3 < 0) and (d1 > 0 or d2 > 0 or d3 > 0))
def px(x, y):
    if not rrect(x, y, 100, 100, 924, 924, 185): return (0, 0, 0, 0)
    if rrect(x, y, 106, 106, 918, 918, 179) is False: return (0x6b, 0x76, 0x86, 255)
    if tri(x, y, (290, 270), (500, 270), (395, 640)) or tri(x, y, (530, 270), (740, 270), (635, 640)): return (0x8f, 0xa8, 0xff, 255)
    if 600 <= x <= 740 and 690 <= y <= 830: return (0x5f, 0xd4, 0xa0, 255)
    return (0x14, 0x16, 0x1a, 255)
rows = []
for j in range(N):
    row = bytearray([0])
    for i in range(N):
        acc = [0, 0, 0, 0]
        for a in range(SS):
            for b in range(SS):
                p = px(i + (a + .5) / SS, j + (b + .5) / SS)
                al = p[3]; acc[0] += p[0]*al; acc[1] += p[1]*al; acc[2] += p[2]*al; acc[3] += al
        n = SS * SS
        if acc[3]: row += bytes([acc[0]//acc[3], acc[1]//acc[3], acc[2]//acc[3], acc[3]//n])
        else: row += bytes(4)
    rows.append(bytes(row))
def chunk(t, d): c = struct.pack('>I', len(d)) + t + d; return c + struct.pack('>I', zlib.crc32(t + d))
open(sys.argv[1] if len(sys.argv) > 1 else 'icon-1024.png', 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', N, N, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(b''.join(rows), 6)) + chunk(b'IEND', b''))
