"""Puts the screenshot of a `picture` run together again.

Usage: python tools/picture.py <owner/repository> <run id> <out.png>
"""
import base64
import json
import sys
import urllib.request


def main():
    repository, run, out = sys.argv[1:]
    base = f"https://api.github.com/repos/{repository}"
    get = lambda url: json.load(urllib.request.urlopen(url))
    pieces = {}
    for job in get(f"{base}/actions/runs/{run}/jobs")["jobs"]:
        for note in get(f"{base}/check-runs/{job['id']}/annotations"):
            title = note.get("title") or ""
            if title.startswith("picture "):
                place, count = title.split(" ")[1].split("/")
                pieces[int(place)] = note["message"]
            else:
                print(note["annotation_level"], "|", title, "|", note["message"][:600])
    if not pieces:
        sys.exit("no picture in this run")
    if sorted(pieces) != list(range(1, int(count) + 1)):
        sys.exit(f"pieces {sorted(pieces)} of {count}")
    open(out, "wb").write(base64.b64decode("".join(pieces[i] for i in sorted(pieces)), validate=True))
    print("wrote", out)


if __name__ == "__main__":
    main()
