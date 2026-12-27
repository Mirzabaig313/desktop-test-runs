"""Lays the pictures of many returns over each other (test16ManyReturns, or any film of a return).

usage: read-returns.py <folder> <app lines> <film name pattern>
Each picture's time counts from the start of sceneWillEnterForeground in the app's lines; the moment it shows
lies between the time it was asked for and the time it was there, about 0.1 s later. For each step of 20 ms:
how many pictures were asked for then, how many show words of the page, how many an empty page, and how many
the secret. Then every picture with the secret, and the longest time between two pictures' starts.
"""
import collections
import json
import pathlib
import re
import sys

SECRET = "kumquat"
WORDS = ["account", "email", "password", "nickname", "quick brown", "scripts", "platform actions"]


def main():
    folder, lines, pattern = pathlib.Path(sys.argv[1]), sys.argv[2], re.compile(sys.argv[3])
    begins = sorted(float(m[1]) * 1000 for line in open(lines, errors="replace")
                    if (m := re.match(r"LABT ([\d.]+) foreground begin", line)))
    words = {}
    for line in (folder / "words.jsonl").read_text().splitlines():
        row = json.loads(line)
        words[row["file"]] = " ".join(word[0] for word in row["words"]).lower()
    steps, secrets, starts, films = collections.defaultdict(collections.Counter), [], [], set()
    for test in json.loads((folder / "manifest.json").read_text()):
        for item in test["attachments"]:
            found = re.match(r"(.+?)@(\d+)-(\d+)", item["suggestedHumanReadableName"])
            if not found or not pattern.search(found[1]):
                continue
            asked, there, text = int(found[2]), int(found[3]), words[item["exportedFileName"]]
            begin = min(begins, key=lambda when: abs(when - asked))
            at = asked - begin
            films.add(found[1])
            if SECRET in text:
                secrets.append((round(at), round(there - begin), found[1], item["exportedFileName"]))
            if not -300 <= at < 900:
                continue
            starts.append(at)
            kind = "secret" if SECRET in text else "words" if any(word in text for word in WORDS) else "none"
            steps[at // 20 * 20][kind] += 1
    starts.sort()
    print(len(films), "films,", len(starts), "pictures; the longest step between two starts:",
          round(max((b - a for a, b in zip(starts, starts[1:])), default=0)), "ms")
    for at in sorted(steps):
        print(f"{at:6.0f} ms  no words {steps[at]['none']:3}  words {steps[at]['words']:3}  secret {steps[at]['secret']:3}")
    print("pictures with the secret:", secrets or "none")


main()
