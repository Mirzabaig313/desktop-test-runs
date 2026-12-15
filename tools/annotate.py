"""Turns a cargo log into GitHub annotations, which the run page and the API show without the log.

Usage: python tools/annotate.py <log>

Prints workflow commands for: the compile errors (each with its place), each failing test with the
panic it printed, and the result lines. GitHub keeps ten annotations per step, so each kind is
one annotation, cut at MAX_CHARS.
"""
import re
import sys

MAX_CHARS = 60_000


def command(level, title, lines):
    body = "\n".join(lines)
    if len(body) > MAX_CHARS:
        body = body[:MAX_CHARS] + "\n... (cut)"
    body = body.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    print(f"::{level} title={title}::{body}")


def compile_errors(lines):
    found = []
    for i, line in enumerate(lines):
        if re.match(r"error(\[E\d+\])?: ", line) and not line.startswith("error: test failed"):
            place = next((x.strip() for x in lines[i + 1 : i + 4] if x.lstrip().startswith("-->")), "")
            found.append(f"{line}  {place}".rstrip())
    return found


def failures(lines):
    names = [m.group(1) for x in lines if (m := re.match(r"test (.+?) \.\.\. FAILED", x))]
    panics = {}
    for i, line in enumerate(lines):
        m = re.match(r"thread '([^']+)' .*panicked at (.+):$", line)
        if m:
            panics.setdefault(m.group(1), f"{m.group(2)}: " + " / ".join(x.strip() for x in lines[i + 1 : i + 4]))
    return [f"{name}\n    {panics.get(name, '(no panic line)')[:600]}" for name in names]


def main():
    text = open(sys.argv[1], encoding="utf-8", errors="replace").read()
    lines = re.sub(r"\x1b\[[0-9;]*m", "", text).splitlines()
    errors = compile_errors(lines)
    failed = failures(lines)
    results = [x for x in lines if x.startswith("test result:")]
    hashes = [x for x in lines if re.match(r"\S+-\S+ \w+: 0x[0-9a-f]{16}$", x)]
    broken = [x for x in lines if x.startswith("error: test failed") or x.startswith("error: could not compile")]
    if errors:
        command("error", f"Compile errors ({len(errors)})", errors)
    if failed:
        command("error", f"Failing tests ({len(failed)})", failed)
    if broken:
        command("error", "Failed targets", broken)
    if hashes:
        command("notice", "Raster hashes of this target", hashes)
    passed = sum(int(m.group(1)) for x in results if (m := re.search(r"(\d+) passed", x)))
    command("notice", "Totals", [f"{len(results)} test binaries, {passed} tests passed, {len(failed)} failed"])


if __name__ == "__main__":
    main()
