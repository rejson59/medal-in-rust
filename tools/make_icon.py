#!/usr/bin/env python3
"""Generuje assets/medal.ico — wielorozmiarowa ikona (16/32/48/256).

Zero zależności: PNG pisany ręcznie (zlib z biblioteki standardowej), ICO
składane z tych PNG-ów. Kształty rysowane analitycznie z 4x supersamplingiem,
więc krawędzie są gładkie bez żadnej biblioteki graficznej.

Styl: neutralny grafitowy kafl z cienką obwódką i jednym stonowanym akcentem
(stalowoniebieski trójkąt „clip”). Bez neonów i gradientów.
"""

import math
import struct
import zlib
from pathlib import Path

SS = 4  # supersampling

BG = (20, 22, 26)          # #14161A — tło kafla
BORDER = (43, 48, 55)      # #2B3037 — cienka obwódka
ACCENT = (143, 167, 181)   # #8FA7B5 — jeden stonowany akcent
ACCENT_DIM = (108, 132, 146)


def rounded_rect(x, y, w, h, r):
    """Zwraca funkcję testu przynależności punktu do zaokrąglonego prostokąta."""
    def inside(px, py):
        if px < x or py < y or px > x + w or py > y + h:
            return False
        # narożniki
        cx = min(max(px, x + r), x + w - r)
        cy = min(max(py, y + r), y + h - r)
        dx = px - cx
        dy = py - cy
        return dx * dx + dy * dy <= r * r
    return inside


def triangle(x0, y0, size):
    """Trójkąt „play” skierowany w prawo, wpisany w kwadrat size."""
    h = size * 0.86
    w = size * 0.72
    ax, ay = x0 + (size - w) / 2, y0 + (size - h) / 2
    def inside(px, py):
        if px < ax or px > ax + w:
            return False
        t = (px - ax) / w  # 0..1 od lewej do prawej
        half = (h / 2) * (1.0 - t)
        mid = ay + h / 2
        return mid - half <= py <= mid + half
    return inside


def render(size):
    """Rysuje ikonę w danym rozmiarze: lista wierszy RGBA."""
    pad = max(1.0, size * 0.055)
    radius = size * 0.22
    border = max(1.0, size * 0.012)
    outer = rounded_rect(pad, pad, size - 2 * pad, size - 2 * pad, radius)
    inner = rounded_rect(
        pad + border, pad + border, size - 2 * pad - 2 * border,
        size - 2 * pad - 2 * border, max(0.0, radius - border),
    )
    glyph_size = (size - 2 * pad) * 0.46
    glyph_x = (size - glyph_size) / 2
    glyph_y = (size - glyph_size) / 2
    tri = triangle(glyph_x, glyph_y, glyph_size)

    rows = []
    for y in range(size):
        row = bytearray()
        for x in range(size):
            # 4x4 próbek na piksel
            acc_bg = acc_border = acc_glyph = 0.0
            for sy in range(SS):
                for sx in range(SS):
                    px = x + (sx + 0.5) / SS
                    py = y + (sy + 0.5) / SS
                    if not outer(px, py):
                        continue
                    acc_bg += 1.0
                    if not inner(px, py):
                        acc_border += 1.0
                    elif tri(px, py):
                        acc_glyph += 1.0
            total = SS * SS
            alpha = acc_bg / total
            if alpha <= 0.0:
                row += bytes((0, 0, 0, 0))
                continue
            border_share = acc_border / max(acc_bg, 1e-6)
            glyph_share = acc_glyph / max(acc_bg, 1e-6)
            colour = mix(BG, BORDER, border_share)
            colour = mix(colour, ACCENT, min(1.0, glyph_share))
            row += bytes((colour[0], colour[1], colour[2], int(round(alpha * 255))))
        rows.append(bytes(row))
    return rows


def mix(a, b, t):
    t = max(0.0, min(1.0, t))
    return tuple(int(round(a[i] + (b[i] - a[i]) * t)) for i in range(3))


def png(size, rows):
    raw = bytearray()
    for row in rows:
        raw.append(0)  # filtr 0
        raw += row

    def chunk(tag, payload):
        data = struct.pack(">I", len(payload)) + tag + payload
        return data + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)  # 8-bit RGBA
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def main():
    out = Path(__file__).resolve().parent.parent / "assets" / "medal.ico"
    out.parent.mkdir(parents=True, exist_ok=True)
    sizes = [16, 32, 48, 256]
    images = [(size, png(size, render(size))) for size in sizes]
    header = struct.pack("<HHH", 0, 1, len(images))
    entries = b""
    offset = 6 + 16 * len(images)
    for size, blob in images:
        # 256 zapisujemy jako 0 — tak wymaga format ICO
        dim = 0 if size >= 256 else size
        entries += struct.pack(
            "<BBBBHHII", dim, dim, 0, 0, 1, 32, len(blob), offset
        )
        offset += len(blob)
    out.write_bytes(header + entries + b"".join(blob for _, blob in images))
    print(f"zapisano {out} ({out.stat().st_size} B, rozmiary: {sizes})")


if __name__ == "__main__":
    main()
