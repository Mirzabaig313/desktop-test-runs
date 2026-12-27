"""Prints the lower right corner of a screen picture as notices, in the pieces tools/picture.py joins.

Usage: python tools/notice-picture.py <file.bmp> <name>

GitHub keeps 4,096 characters a notice and ten notices a step, and shows them without a sign-in.
The input is the probe's own bitmap: 32 bits a pixel, first line at the top.
"""
import base64
import struct
import sys
import zlib

WIDTH, HEIGHT = 560, 420
PIECE = 3_900
MOST_PIECES = 10
STEPS = (0, 51, 102, 153, 204, 255)


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png(rows):
    """A PNG with the palette of 216 colours, one byte a pixel."""
    palette = bytes(v for r in STEPS for g in STEPS for b in STEPS for v in (r, g, b))
    header = struct.pack(">IIBBBBB", len(rows[0]), len(rows), 8, 3, 0, 0, 0)
    body = zlib.compress(b"".join(b"\0" + row for row in rows), 9)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"PLTE", palette) + chunk(b"IDAT", body) + chunk(b"IEND", b"")


def corner(data, step):
    """The corner's rows as palette numbers, every `step`-th pixel."""
    start = struct.unpack_from("<I", data, 10)[0]
    width, height = struct.unpack_from("<ii", data, 18)
    height = -height
    near = [(v + 25) // 51 for v in range(256)]
    rows = []
    for y in range(max(0, height - HEIGHT), height, step):
        row = bytearray()
        for x in range(max(0, width - WIDTH), width, step):
            at = start + (y * width + x) * 4
            b, g, r = data[at : at + 3]
            row.append(near[r] * 36 + near[g] * 6 + near[b])
        rows.append(bytes(row))
    return rows


def main():
    path, name = sys.argv[1:]
    data = open(path, "rb").read()
    for step in (1, 2, 3, 4):
        text = base64.b64encode(png(corner(data, step))).decode()
        pieces = [text[i : i + PIECE] for i in range(0, len(text), PIECE)]
        if len(pieces) <= MOST_PIECES:
            break
    else:
        print(f"::error title=The picture is too big::{name}, {len(pieces)} pieces")
        return
    for i, piece in enumerate(pieces, 1):
        print(f"::notice title=picture {name} {i}/{len(pieces)}::{piece}")


if __name__ == "__main__":
    main()
