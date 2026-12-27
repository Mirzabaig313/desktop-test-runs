"""Times each way out and each return from the app's lines (LabSceneDelegate.swift).

usage: read-times.py <app lines> <test lines>
Away: how long sceneDidEnterBackground took. Return, in ms from the start of sceneWillEnterForeground: that
method's end, the first drawable asked for, the first frame on the screen, the cover off
(sceneDidBecomeActive's end); how many frames were handed out and how many of them were shown before the app
rested or left; `zero` counts frames whose time on the screen reads 0 (never shown).
"""
import re
import sys

apps, tests = ([line.rstrip("\n") for line in open(path, errors="replace")] for path in sys.argv[1:3])
marks = []
for line in tests:
    if found := re.search(r"LAB ([\d.]+) (start|film) (.*)", line):
        marks.append((float(found[1]), found[3] if found[2] == "film" else "start " + found[3]))
marks.sort()
events = []
for line in apps:
    if found := re.match(r"LABT ([\d.]+) (.*)", line):
        events.append((float(found[1]), found[2]))
events.sort()


def step(at):
    names = [name for when, name in marks if when <= at]
    return re.sub(r"=.*", "", names[-1]) if names else "-"


away = {}
for index, (at, what) in enumerate(events):
    rest = events[index + 1:]
    if what == "background begin":
        end = next((when for when, name in rest if name.startswith("background end")), None)
        if end:
            print(f"away   {(end - at) * 1000:6.1f} ms                                    {step(at)}")
    if what == "foreground begin":
        stop = next((when for when, name in rest if name in ("background begin", "connect begin")), 1e12)
        span = [(when, name) for when, name in rest if when < stop]
        first = {}
        for when, name in span:
            kind = " ".join(name.split()[:2]) if name.startswith(("foreground", "active")) else name.split()[0]
            first.setdefault(kind, when)
        layer = next((re.search(r"layer=(\S+)", name)[1] for _, name in span if name.startswith("drawable")), None)
        shown = [float(re.search(r"at=([\d.]+)", name)[1]) for _, name in span
                 if name.startswith("shown") and f"layer={layer}" in name]
        real = [when for when in shown if when > 0]

        def ms(when):
            return f"{(when - at) * 1000:6.1f}" if when else "     -"

        asked = sum(name.startswith("drawable") for _, name in span)
        print(f"return end {ms(first.get('foreground end'))} asked {ms(first.get('drawable'))} "
              f"shown {ms(min(real, default=None))} active {ms(first.get('active end'))} "
              f"frames {asked} shown {len(real)} zero {len(shown) - len(real)} {step(at)}")
