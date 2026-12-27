"""Reads GlassTurnsLab.swift's pictures: which side, light or dark, each glass and its label take.

usage: read-turns.py <folder>    (the folder read-cover.py reads; no words are needed)
A row for each theme and scene. For each mark: the glass's luma (the middle of the label's box), and the
label's colour: `dark` when the box's darkest pixels lie further from the glass than its brightest, else
`light`, with the contrast of the two (WCAG 2). The app's own word, the colour scheme SwiftUI gives the label,
stands after the slash. A dark label in the dark theme, or a light one in the light theme, has turned.
"""
import json
import pathlib
import re
import sys

import numpy as np
from PIL import Image

MARKS = ["tab.Vault", "regular", "clear", "button", "toolbar"]


def luminance(level):
    value = level / 255
    return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4


def contrast(one, other):
    high, low = sorted((luminance(one), luminance(other)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def side(pixels):
    luma = pixels @ np.array([0.2126, 0.7152, 0.0722])
    low, glass, high = np.percentile(luma, [1, 50, 99])
    name, ink = ("dark", low) if glass - low > high - glass else ("light", high)
    return f"{int(glass):3} {name:5} {contrast(ink, glass):4.1f}"


def main():
    folder = pathlib.Path(sys.argv[1])
    places, words, theme = {}, {}, None
    for line in (folder / "activities.txt").read_text().splitlines():
        if found := re.search(r"place (\S+)=\(([-\d., ]+)\)", line):
            places.setdefault(found[1], [float(n) for n in found[2].split(",")])
        elif found := re.search(r"sides (\S+)=(\S+)", line):
            words[found[1].replace(".", "_")] = dict(part.split(":") for part in found[2].split(","))
    print("theme_scene".ljust(28), *(mark.ljust(20) for mark in MARKS), sep=" | ")
    for test in json.loads((folder / "manifest.json").read_text()):
        rows = []
        for item in test["attachments"]:
            found = re.match(r"turns_(.+?)@(\d+)-", item["suggestedHumanReadableName"])
            if found:
                rows.append((int(found[2]), found[1], item["exportedFileName"]))
        for _, name, file in sorted(rows):
            if "scroll" in name:
                continue
            pixels = np.asarray(Image.open(folder / file).convert("RGB")).astype(float)
            scale = round(pixels.shape[1] / 375)
            cells = []
            for mark in MARKS:
                x, y, w, h = places[mark]
                if mark.startswith("tab."):
                    # The icon and its word, in the middle of the button.
                    x, y, w, h = x + w * 0.3, y + h * 0.15, w * 0.4, h * 0.7
                cut = pixels[int(y * scale):int((y + h) * scale), int(x * scale):int((x + w) * scale)]
                cells.append(f"{side(cut)}/{words.get(name, {}).get(mark, '-')}".ljust(20))
            print(name.ljust(28), *cells, sep=" | ")


main()
