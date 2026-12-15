"""Compares the golden lines of two targets in scene-set.txt and prints the result as annotations.

Usage: python tools/golden-diff.py <scene-set.txt> <target> <reference target>

A line is `kind target | key ... | values`. Prints, for each kind, how many keys hold the same
values on both targets, and then the keys whose values differ, with both values.
"""
import sys
from collections import Counter

from annotate import command


def read(path, target):
    found = {}
    for line in open(path, encoding="utf-8"):
        if line.startswith("#") or not line.strip():
            continue
        head, *key, values = [part.strip() for part in line.split("|")]
        kind, triple = head.split()
        if triple == target:
            found[(kind, " | ".join(key))] = values
    return found


def changed(a, b):
    """Only the fields that differ, as `name=a/b`."""
    left = dict(x.split("=", 1) for x in a.split())
    right = dict(x.split("=", 1) for x in b.split())
    return " ".join(f"{k}={left.get(k)}/{right.get(k)}" for k in left | right if left.get(k) != right.get(k))


def main():
    path, target, reference = sys.argv[1:]
    ours, theirs = read(path, target), read(path, reference)
    same, differ, lines = Counter(), Counter(), []
    for key in sorted(ours.keys() | theirs.keys()):
        a, b = ours.get(key), theirs.get(key)
        if a == b:
            same[key[0]] += 1
        else:
            differ[key[0]] += 1
            lines.append(f"{key[0]} | {key[1]} | {changed(a, b) if a and b else 'on one target only'}")
    kinds = sorted(same.keys() | differ.keys())
    command("notice", f"Golden lines, {target} against {reference}",
            [f"{k}: {same[k]} the same, {differ[k]} differ" for k in kinds] or ["no lines"])
    if lines:
        command("notice", "Golden lines that differ", lines)


if __name__ == "__main__":
    main()
