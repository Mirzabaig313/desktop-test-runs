"""Reads what CoverLab.swift recorded: which pictures show something of the page.

usage: read-cover.py <folder>
The folder holds the pictures and manifest.json (`xcresulttool export attachments`), words.jsonl
(`ocr *.png`), and activities.txt with the test's LAB lines. For each picture it prints the page's words
found, the share of coloured pixels, and, inside the app's card where the test recorded one, the share of
pixels that differ from the card's own middle colour. Run it with
`uv run --with numpy --with pillow python -I read-cover.py <folder>`.
"""
import json
import pathlib
import re
import sys

import numpy as np
from PIL import Image

# Words of the pages the test opens; none is a word of the home screen, the switcher or Control Centre.
PAGE_WORDS = ["account", "email", "password", "kumquat", "continue", "nickname", "read only", "disabled",
              "quick brown", "scripts", "latin", "japanese", "wraps between", "fox jumps",
              "platform actions", "host requests", "long press", "shared from", "threshold"]
# Points across, by the picture's width in pixels.
SCALE = {750: 2, 1206: 3, 2622: 3, 1334: 2}


def named(folder):
    """[(name, asked, there, file)], in the order they were taken."""
    out = []
    for test in json.loads((folder / "manifest.json").read_text()):
        for item in test["attachments"]:
            found = re.match(r"(.+?)@(\d+)-(\d+)", item["suggestedHumanReadableName"])
            if found:
                out.append((found[1], int(found[2]), int(found[3]), item["exportedFileName"]))
    return sorted(out, key=lambda row: row[1])


def cards(folder):
    """{step: (x, y, w, h)} in points."""
    out = {}
    for line in (folder / "activities.txt").read_text().splitlines():
        found = re.search(r"LAB [\d.]+ card (\S+)=\(([-\d., ]+)\)", line)
        if found:
            out[found[1].replace(".", "_")] = [float(n) for n in found[2].split(",")]
    return out


def differs(pixels):
    """The share of pixels more than 8 levels from the middle colour, and that colour."""
    middle = np.median(pixels.reshape(-1, 3), axis=0)
    return float((np.abs(pixels - middle).max(axis=2) > 8).mean()), [int(v) for v in middle]


def main():
    folder = pathlib.Path(sys.argv[1])
    words = {}
    for line in (folder / "words.jsonl").read_text().splitlines():
        row = json.loads(line)
        words[row["file"]] = " | ".join(word[0] for word in row["words"]).lower()
    boxes = cards(folder)
    first = {}
    for name, asked, there, file in named(folder):
        pixels = np.asarray(Image.open(folder / file).convert("RGB")).astype(int)
        hit = [word for word in PAGE_WORDS if word in words[file]]
        spread = pixels.max(axis=2) - pixels.min(axis=2)
        start = first.setdefault(name, asked)
        row = f"{name:32} +{asked - start:5} ms ({there - asked:3}) colour {float((spread > 60).mean()):.3f}"
        whole, middle = differs(pixels)
        row += f" page {whole:.3f} {middle}"
        box = next((boxes[key] for key in boxes if name.startswith(key + "-")), None)
        if box and "switcher-card" in name:
            scale = SCALE[pixels.shape[1]]
            # 14 points in: the card's round corners and its edge's shadow are the system's.
            x, y, w, h = box
            left, top = max(int((x + 14) * scale), 0), int((y + 14) * scale)
            cut = pixels[top:int((y + h - 14) * scale), left:int((x + w - 14) * scale)]
            share, middle = differs(cut)
            row += f" CARD {share:.4f} {middle}"
        print(f"{row} WORDS {','.join(hit) or '-'} {file}")


main()
