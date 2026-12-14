#!/usr/bin/env python3
"""Draws assets/AppIcon.icns: a ramp built from app tiles, launching one.

Needs only Python's standard library and macOS's own iconutil:

    ./scripts/app-icon.py [--png-dir DIR]    # DIR also keeps the PNG of each size

Shapes are signed distance functions (negative inside) on Apple's 1024 pt icon
grid, so every size is drawn from scratch instead of being scaled down.
"""

import argparse
import pathlib
import struct
import subprocess
import tempfile
import zlib
from dataclasses import dataclass
from math import cos, hypot, radians, sin

OUTPUT = pathlib.Path(__file__).resolve().parent.parent / "assets/AppIcon.icns"
CANVAS = 1024

BODY_TOP, BODY_BOTTOM = (0x4A, 0x80, 0xF5), (0x16, 0x22, 0x6B)
RAMP_TOP, RAMP_BOTTOM = (0xFF, 0xFF, 0xFF), (0xD3, 0xDE, 0xFB)
TILE_TOP, TILE_BOTTOM = (0xFF, 0xA2, 0x3D), (0xFA, 0x5F, 0x1E)
WHITE, SHADOW = (0xFF, 0xFF, 0xFF), (0x08, 0x0E, 0x38)


@dataclass(frozen=True)
class Design:
    """Positions in points. The defaults fall on whole pixels from 64 px up."""

    body: float = 412  # half the width of the rounded square
    left: float = 256
    bottom: float = 768
    tile: float = 160
    gap: float = 16
    low: float = 60  # height of the ramp at its left end
    sliced: bool = True
    flying: tuple[float, float, float] = (664, 292, 168)  # center x, y, size
    tilt: float = 17
    effects: bool = True


def design_for(pixels: int) -> Design:
    # Small sizes get their own drawing, aligned to their own pixels.
    if pixels <= 16:
        return Design(body=448, sliced=False, tile=160, low=64, flying=(672, 288, 192),
                      tilt=0, effects=False)
    if pixels <= 32:
        return Design(body=416, left=224, bottom=800, gap=32, low=64, flying=(672, 288, 192),
                      tilt=0, effects=False)
    return Design()


def rounded_box(x, y, cx, cy, half_w, half_h, radius, power=2.0):
    dx, dy = abs(x - cx) - half_w + radius, abs(y - cy) - half_h + radius
    if dx <= 0 or dy <= 0:
        return max(dx, dy) - radius
    if power == 2.0:
        return hypot(dx, dy) - radius
    return (dx**power + dy**power) ** (1 / power) - radius


def intersect(a, b, radius):
    """Intersection of two shapes with its corners rounded."""
    return min(max(a, b), -radius) + hypot(max(a + radius, 0), max(b + radius, 0))


def mix(a, b, t):
    t = min(1.0, max(0.0, t))
    return tuple(p + (q - p) * t for p, q in zip(a, b))


class Icon:
    def __init__(self, pixels: int):
        self.pixels = pixels
        self.scale = CANVAS / pixels
        self.d = d = design_for(pixels)
        self.width = 3 * d.tile + 2 * d.gap
        self.height = 2 * d.tile + d.gap
        # The circle that rises from the low end to the top right corner.
        rise = self.height - d.low
        self.radius = (self.width**2 + rise**2) / (2 * rise)
        self.center_y = d.bottom - d.low - self.radius
        self.sin, self.cos = sin(radians(d.tilt)), cos(radians(d.tilt))

    def coverage(self, distance):
        return min(1.0, max(0.0, 0.5 - distance / self.scale))

    def ramp(self, x, y):
        d = self.d
        right, top = d.left + self.width, d.bottom - self.height
        if not (d.left - 40 < x < right + 40 and top - 40 < y < d.bottom + 60):
            return 1e9
        above = self.radius - hypot(x - d.left, y - self.center_y)
        if not d.sliced:
            box = rounded_box(x, y, (d.left + right) / 2, (top + d.bottom) / 2,
                              self.width / 2, self.height / 2, 16)
            return max(box, above)
        half, pitch = d.tile / 2, d.tile + d.gap
        column = min(2, max(0, int((x - d.left + d.gap / 2) // pitch)))
        row = min(1, max(0, int((d.bottom - y + d.gap / 2) // pitch)))
        # Below and left of the curve's corner there is nothing but a sliver.
        if row == 1 and column < 2:
            return 1e9
        corner = 36 if d.effects else 24
        box = rounded_box(x, y, d.left + half + column * pitch,
                          d.bottom - half - row * pitch, half, half, corner)
        return intersect(box, above, 12 if d.effects else 1)

    def slot(self, x, y):
        """The 3 by 3 app grid that the ramp is part of."""
        d = self.d
        pitch = d.tile + d.gap
        column = min(2, max(0, int((x - d.left + d.gap / 2) // pitch)))
        row = min(2, max(0, int((d.bottom - y + d.gap / 2) // pitch)))
        return rounded_box(x, y, d.left + d.tile / 2 + column * pitch,
                           d.bottom - d.tile / 2 - row * pitch, d.tile / 2, d.tile / 2, 36)

    def flying(self, x, y):
        cx, cy, size = self.d.flying
        dx, dy = x - cx, y - cy
        x, y = dx * self.cos - dy * self.sin, dx * self.sin + dy * self.cos
        return rounded_box(x, y, 0, 0, size / 2, size / 2, size * 0.23), y / size + 0.5

    def pixel(self, x, y):
        d = self.d
        center = CANVAS / 2
        body = rounded_box(x, y, center, center, d.body, d.body, d.body * 0.54, 2.6)
        alpha = self.coverage(body)
        if alpha == 0:
            return 0, 0, 0, 0
        color = mix(BODY_TOP, BODY_BOTTOM, (y - center + d.body) / (2 * d.body))
        ramp = self.ramp(x, y)
        flying, along = self.flying(x, y)
        if d.effects:
            # A thin light edge, stronger at the top.
            edge = max(0.0, 1 + body / 7) * (0.34 - 0.26 * y / CANVAS)
            color = mix(color, WHITE, edge)
            color = mix(color, WHITE, 0.11 * self.coverage(self.slot(x, y)))
            for distance, reach in ((self.ramp(x, y - 14), 26), (self.flying(x, y - 20)[0], 44)):
                depth = min(1.0, max(0.0, 0.5 - distance / (2 * reach)))
                color = mix(color, SHADOW, 0.38 * depth * depth * (3 - 2 * depth))
        shade = (y - d.bottom + self.height) / self.height
        color = mix(color, mix(RAMP_TOP, RAMP_BOTTOM, shade), self.coverage(ramp))
        color = mix(color, mix(TILE_TOP, TILE_BOTTOM, along), self.coverage(flying))
        return *(round(c) for c in color), round(alpha * 255)

    def png(self) -> bytes:
        rows = bytearray()
        for j in range(self.pixels):
            rows.append(0)  # no PNG filter
            for i in range(self.pixels):
                rows.extend(self.pixel((i + 0.5) * self.scale, (j + 0.5) * self.scale))
        header = struct.pack(">IIBBBBB", self.pixels, self.pixels, 8, 6, 0, 0, 0)
        chunks = ((b"IHDR", header), (b"sRGB", b"\0"), (b"IDAT", zlib.compress(rows, 9)),
                  (b"IEND", b""))
        return b"\x89PNG\r\n\x1a\n" + b"".join(
            struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
            for kind, data in chunks
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--png-dir", type=pathlib.Path, help="also keep the PNG of each size here")
    args = parser.parse_args()

    images = {size: Icon(size).png() for size in (16, 32, 64, 128, 256, 512, 1024)}
    if args.png_dir:
        args.png_dir.mkdir(parents=True, exist_ok=True)
        for size, data in images.items():
            (args.png_dir / f"{size}.png").write_bytes(data)
    with tempfile.TemporaryDirectory() as tmp:
        iconset = pathlib.Path(tmp) / "AppIcon.iconset"
        iconset.mkdir()
        for points in (16, 32, 128, 256, 512):
            (iconset / f"icon_{points}x{points}.png").write_bytes(images[points])
            (iconset / f"icon_{points}x{points}@2x.png").write_bytes(images[points * 2])
        subprocess.run(["iconutil", "-c", "icns", "-o", OUTPUT, iconset], check=True)
    print(f"Wrote {OUTPUT}")


if __name__ == "__main__":
    main()
