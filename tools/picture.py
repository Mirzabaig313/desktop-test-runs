"""Puts the pictures of a `picture` run together again, one file for each name.

Usage: python tools/picture.py <owner/repository> <run id> <folder>
"""
import base64
import json
import os
import sys
import urllib.request


def main():
    repository, run, folder = sys.argv[1:]
    base = f"https://api.github.com/repos/{repository}"
    get = lambda url: json.load(urllib.request.urlopen(url))
    pictures = {}
    for job in get(f"{base}/actions/runs/{run}/jobs")["jobs"]:
        for note in get(f"{base}/check-runs/{job['id']}/annotations"):
            title = note.get("title") or ""
            if title.startswith("picture "):
                _, name, place = title.split(" ")
                index, count = (int(v) for v in place.split("/"))
                pictures.setdefault(name, (count, {}))[1][index] = note["message"]
            else:
                print(note["annotation_level"], "|", title, "|", note["message"][:900])
    for name, (count, pieces) in pictures.items():
        if sorted(pieces) != list(range(1, count + 1)):
            print(f"{name}: pieces {sorted(pieces)} of {count}")
            continue
        out = os.path.join(folder, f"{name}.png")
        open(out, "wb").write(base64.b64decode("".join(pieces[i] for i in sorted(pieces)), validate=True))
        print("wrote", out)


if __name__ == "__main__":
    main()
