"""How long Apple's glass takes to turn, from testTurnTime's pictures.

usage: read-turn-time.py <folder>    (as read-turns.py)
For each change of the page: the time from the first picture of the new page to the first one from which the
glass, of the tab bar and of the regular capsule, keeps its level. Two pictures lie about 0.1 s apart and
each change is caught at another moment, so the mean is good to a few hundredths and one value is not. The
places are those of an iPhone SE's screen.
"""
import collections
import json
import pathlib
import re
import sys

import numpy as np
from PIL import Image

# Shares of the screen: x and y from, to. The bar between two buttons, the capsule left of its word.
GLASS = {"tab bar": (0.44, 0.47, 0.885, 0.96), "capsule": (0.33, 0.36, 0.31, 0.335)}


def main():
    folder, films, times = pathlib.Path(sys.argv[1]), collections.defaultdict(list), collections.defaultdict(list)
    for test in json.loads((folder / "manifest.json").read_text()):
        for item in test["attachments"]:
            if found := re.match(r"time_(light|dark)_(\d+)@(\d+)-", item["suggestedHumanReadableName"]):
                films[found[1], int(found[2])].append((int(found[3]), item["exportedFileName"]))
    for (theme, _), shots in sorted(films.items()):
        rows = []
        for at, file in sorted(shots):
            grey = np.asarray(Image.open(folder / file).convert("L")).astype(float)
            tall, wide = grey.shape
            levels = {name: np.median(grey[int(y1 * tall):int(y2 * tall), int(x1 * wide):int(x2 * wide)])
                      for name, (x1, x2, y1, y2) in GLASS.items()}
            rows.append((at, grey[int(0.42 * tall), int(0.03 * wide)], levels))
        new = next((i for i, row in enumerate(rows) if abs(row[1] - rows[0][1]) > 120), None)
        if new is None:
            continue
        page = "white" if rows[new][1] > 128 else "black"
        for name in GLASS:
            last = rows[-1][2][name]
            kept = next(i for i in range(new, len(rows)) if all(abs(row[2][name] - last) <= 4 for row in rows[i:]))
            times[theme, page, name].append(rows[kept][0] - rows[new][0])
    for (theme, page, name), found in sorted(times.items()):
        print(f"{theme} theme, page to {page}, {name}: mean {np.mean(found):.0f} ms, {min(found)} to {max(found)}, "
              f"{len(found)} changes")


main()
