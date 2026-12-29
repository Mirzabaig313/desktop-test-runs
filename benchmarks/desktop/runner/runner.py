#!/usr/bin/env python3
"""Measures the finished apps of SPEC.md from outside.

    python3 runner.py quick <folder with the zips> <new folder for the results>
    python3 runner.py full  <folder with the zips> <new folder for the results>

README.md says more. Every app gets the same runs in the same way, and in each round another app
goes first.
"""

import argparse
import atexit
import hashlib
import json
import os
import queue
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from collections import namedtuple
from pathlib import Path

from results import COLUMNS, summary

HERE = Path(__file__).resolve().parent
MARKS = ["first-frame", "begin", "end"]
ARGUMENTS = ["--rows", "{rows}", "--run", "{run}", "--table", "{table}"]
WINDOW = (1200, 800)
SAMPLE_EVERY_S = 0.1
PAUSE_S = 1.0
# How long an app may take to end by itself after `end`, where SPEC.md says one second.
EXIT_LIMIT_S = 10.0
# Other programs that use this many cores on average while an app works disturb the run.
DISTURBED_CORES = 1.0
# A shorter moment behind another window can be a notification.
NOT_FRONT_S = 0.3
# The power sensor has a new value once a second, and shows new work in full after almost three.
SENSOR_LAG_S = 3.0

App = namedtuple("App", "name program bundle arguments first_frame version")
Case = namedtuple("Case", "rows table run")

# How long the work of each scenario takes, in seconds.
WORK_S = {"rest": 10, "scroll": 10, "sort": 5, "search": 5, "live": 10}
# The start, a second before and after the work, and the pause.
AROUND_S = 2.5 + PAUSE_S
WARM_UP = Case(1_000, "virtual", "sort")
QUICK = [Case(1_000, "virtual", run) for run in WORK_S]
FULL = (
    QUICK
    + [Case(100_000, "virtual", run) for run in WORK_S]
    + [Case(1_000, "all", run) for run in WORK_S]
    + [Case(1_000_000, "virtual", run) for run in ("rest", "scroll")]
)
MODES = {"quick": (QUICK, 1), "full": (FULL, 3)}


def expected_minutes(apps, cases, runs):
    each = sum(WORK_S[case.run] + AROUND_S for case in cases) * runs
    return apps * (each + WORK_S[WARM_UP.run] + AROUND_S) / 60


def read_checksums(path):
    """{zip: (checksum, version, program inside)} from lines of `checksum zip version program`."""
    found = {}
    for line in path.read_text().splitlines():
        words = line.replace("`", "").split()
        if not words or not re.fullmatch("[0-9a-f]{64}", words[0]):
            continue
        name = next((word for word in words[1:] if word.endswith(".zip")), None)
        if name is None or len(words) < 4:
            raise SystemExit(f"{path}: this line needs checksum, zip, version and program: {line}")
        rest = [word for word in words[1:] if word != name]
        # A zip that was built again has a newer line below.
        found[name] = words[0], " ".join(rest[:-1]).strip(" ,|"), rest[-1]
    return found


def unpack(entries, source, target):
    """Checks every zip against its checksum, unpacks it, and returns the apps."""
    checksums, apps = read_checksums(source / "SHA256.txt"), []
    for entry in entries:
        name = entry["zip"]
        if name not in checksums or not (source / name).is_file():
            raise SystemExit(f"{entry['name']}: {name} or its line in SHA256.txt is missing")
        checksum, version, program = checksums[name]
        if hashlib.sha256((source / name).read_bytes()).hexdigest() != checksum:
            raise SystemExit(f"{name} is not the file that SHA256.txt describes")
        folder = target / Path(name).stem
        subprocess.run(["ditto", "-x", "-k", source / name, folder], check=True)
        inside = folder / program
        if folder.resolve() not in inside.resolve().parents or not os.access(inside, os.X_OK):
            raise SystemExit(f"{name} holds no program {program}")
        bundles = [p for p in inside.parents if p.suffix == ".app" and folder in p.parents]
        bundle = bundles[-1] if bundles else inside
        arguments = entry.get("arguments", ARGUMENTS)
        apps.append(App(entry["name"], inside, bundle, arguments, entry["first_frame"], version))
    return apps


def bundle_bytes(bundle):
    """The bytes of all files in the finished app. A link counts as a link."""
    files = [bundle] if bundle.is_file() else [p for p in bundle.rglob("*") if not p.is_dir()]
    seen = {(f.lstat().st_dev, f.lstat().st_ino): f.lstat().st_size for f in files}
    return sum(seen.values())


def schedule(apps, cases, runs):
    """(round, place, app, case) in the order they run. Round 0 is the warm-up."""
    for place, app in enumerate(apps, 1):
        yield 0, place, app, WARM_UP
    for number in range(1, runs + 1):
        for index, case in enumerate(cases):
            first = (number - 1 + index) % len(apps)
            for place, app in enumerate(apps[first:] + apps[:first], 1):
                yield number, place, app, case


class Meter:
    """Adds up what all the processes of one app use, also those that end on the way."""

    def __init__(self, counters, root):
        self.counters, self.root = counters, root
        self.cpu, self.energy, self.peaks, self.before = {}, {}, {}, {}
        self.watts = []
        self.footprint = self.peak = self.processes = 0
        self.frames, self.server, self.not_front = None, counters.window_server(), 0

    def sample(self):
        found, pids = {}, self.counters.processes_of(self.root)
        for pid in pids:
            usage = self.counters.usage(pid)
            if usage:
                # An id can be given again, so the start time belongs to the key.
                found[pid, usage.start] = usage
        for key, usage in found.items():
            self.cpu[key], self.energy[key] = usage.cpu_s, usage.energy_j
            self.peaks[key] = usage.peak
        self.footprint = sum(usage.footprint for usage in found.values())
        self.peak = max(self.peak, self.footprint)
        self.processes = max(self.processes, len(found))
        if self.frames:
            self.frames.look_for(pids)
            self.not_front += self.counters.front() != self.root
            power = self.power() if time.monotonic() - self.began > SENSOR_LAG_S else None
            if power is not None:
                self.watts.append(power)
        return pids

    def begin(self):
        from energy import watts
        from gpu import FrameCount

        frames = FrameCount(self.server)
        frames.start(self.sample())
        self.began, self.power = time.monotonic(), watts
        self.frames, self.before = frames, (dict(self.cpu), dict(self.energy))
        self.server_before = self._server_cpu_s()
        self.machine_before = self.counters.machine_cpu_s()

    def _server_cpu_s(self):
        return self.counters.cpu_of_another_user(self.server) if self.server else 0.0

    def end(self):
        """What the app used since `begin`, as columns of the raw table."""
        self.sample()
        if not self.footprint:
            raise Trouble("it was gone before its memory at end could be read")
        self.frames.stop()
        seconds = time.monotonic() - self.began
        machine = self.counters.machine_cpu_s() - self.machine_before
        cpu, energy = (
            sum(value - before.get(key, 0.0) for key, value in now.items())
            for now, before in zip((self.cpu, self.energy), self.before)
        )
        return dict(
            cpu_s=round(cpu, 4),
            gpu_s=round(self.frames.app.seconds(), 4),
            frames=self.frames.app.frames,
            screen_frames=self.frames.screen.frames,
            screen_cpu_s=round(self._server_cpu_s() - self.server_before, 2),
            energy_j=round(energy, 3),
            machine_w=round(statistics.mean(self.watts), 2) if self.watts else None,
            end_bytes=self.footprint,
            peak_bytes=self.peak,
            peak_bytes_each=sum(self.peaks.values()),
            processes=self.processes,
            others_cpu_s=round(max(0.0, machine - cpu), 2),
            not_front_s=round(min(seconds, self.not_front * SAMPLE_EVERY_S), 1),
        )

    def close(self):
        if self.frames:
            self.frames.stop()


class Trouble(Exception):
    """Why a run failed."""


def read_marks(pipe, marks):
    """Notes the time of every line as it comes. None says that the output has ended."""
    with os.fdopen(pipe, "rb", buffering=0) as output:
        rest = b""
        while chunk := output.read(4096):
            now = time.monotonic()
            *lines, rest = (rest + chunk).split(b"\n")
            for line in lines:
                word = line.decode(errors="replace").strip()
                # Frameworks may write lines of their own.
                if word in MARKS:
                    marks.put((word, now))
    marks.put((None, time.monotonic()))


def wait_for(mark, marks, meter, last):
    """The time of the mark. Samples the app while it waits, at most until `last`."""
    while True:
        left = last - time.monotonic()
        if left <= 0:
            raise Trouble(f"stopped: no {mark} within the time limit")
        try:
            word, when = marks.get(timeout=min(left, SAMPLE_EVERY_S))
        except queue.Empty:
            meter.sample()
            continue
        if word == mark:
            return when
        raise Trouble(f"{word} came instead of {mark}" if word else f"it ended before {mark}")


def wait_for_exit(pid, limit):
    """The exit code, negative for a signal. None when the app still runs."""
    end = time.monotonic() + limit
    while True:
        done, status = os.waitpid(pid, os.WNOHANG)
        if done:
            return os.waitstatus_to_exitcode(status)
        if time.monotonic() >= end:
            return None
        time.sleep(0.02)


def stop(counters, pid):
    """Ends the app and its helpers. `pid` was not waited for, so it is still the app's."""
    processes = counters.processes_of(pid) - {os.getpid()}
    for which in (signal.SIGTERM, signal.SIGKILL):
        for one in processes:
            try:
                os.kill(one, which)
            except ProcessLookupError:
                pass
        code = wait_for_exit(pid, 3.0)
        if code is not None:
            return code
    raise SystemExit(f"process {pid} cannot be stopped")


def disturbance(row):
    """What made the run unfair, or nothing."""
    notes = []
    if row["others_cpu_s"] > DISTURBED_CORES * row["work_s"]:
        notes.append(f"other programs used {row['others_cpu_s']:.1f} s of the processor")
    if row["not_front_s"] > NOT_FRONT_S:
        notes.append(f"not in front for {row['not_front_s']:.1f} s")
    return " and ".join(notes)


def measure(counters, app, case, limit, errors):
    """One run, as a row of the raw table without its place in the schedule."""
    values = case._asdict()
    arguments = [word.format(**values) for word in app.arguments]
    row = dict(values, app=app.name, status="ok", note="")
    marks = queue.Queue()
    pipe, output = os.pipe()
    started = time.monotonic()
    folder = app.program.parent
    try:
        pid = counters.start(str(app.program), arguments, folder, output, errors.fileno())
    except OSError as problem:
        os.close(pipe)
        return dict(row, status="failed", note=f"it did not start: {problem.strerror}")
    finally:
        os.close(output)
    meter, code, last = None, None, started + limit
    try:
        threading.Thread(target=read_marks, args=(pipe, marks), daemon=True).start()
        meter = Meter(counters, pid)
        row["start_ms"] = round((wait_for("first-frame", marks, meter, last) - started) * 1000, 1)
        counters.to_front(pid)
        begin = wait_for("begin", marks, meter, last)
        meter.begin()
        row["work_s"] = round(wait_for("end", marks, meter, last) - begin, 3)
        row.update(meter.end())
        code = wait_for_exit(pid, EXIT_LIMIT_S)
        if code is None:
            raise Trouble(f"stopped: it still ran {EXIT_LIMIT_S:g} s after end")
        if code != 0:
            raise Trouble(f"it ended with code {code}")
        if note := disturbance(row):
            row.update(status="disturbed", note=note)
    except Trouble as trouble:
        row.update(status="failed", note=str(trouble))
    finally:
        # Also after Ctrl-C.
        if meter:
            meter.close()
        if code is None:
            # An app that has just ended by itself says more with its own code.
            code = wait_for_exit(pid, 0.5 if row["note"].startswith("it ended") else 0)
            code = stop(counters, pid) if code is None else code
    return dict(row, exit_code=code)


def about_machine(counters):
    """What the numbers depend on: the Mac, its graphics and its screen."""
    from energy import watts

    def ask(*command):
        return subprocess.run(command, capture_output=True, text=True).stdout.strip()

    model, chip, cores, memory = (
        ask("sysctl", "-n", name)
        for name in ("hw.model", "machdep.cpu.brand_string", "hw.ncpu", "hw.memsize")
    )
    displays = ask("system_profiler", "SPDisplaysDataType").splitlines()
    wanted = ("Chipset Model", "Metal", "Resolution", "UI Looks like")
    graphics = [line.strip() for line in displays if line.strip().startswith(wanted)]
    power = ask("pmset", "-g", "batt").splitlines()[:1]
    before, readings = counters.machine_cpu_s(), []
    for _ in range(50):
        time.sleep(0.1)
        readings.append(watts())
    at_rest = (counters.machine_cpu_s() - before) / 5
    drew = f"{statistics.mean(readings):.2f} W" if None not in readings else "power unknown"
    version = ask("sw_vers", "-productVersion")
    return [
        f"{model}, {chip}, {cores} cores, {int(memory) / 2**30:.0f} GB, macOS {version}",
        "Graphics: " + ("; ".join(graphics) or "none found"),
        *power,
        f"Before the first run, the machine used {at_rest:.2f} cores ({drew}).",
    ]


def run_all(counters, apps, cases, runs, limit, folder, about, pause=PAUSE_S):
    """Runs everything and writes the results, also when somebody stops it on the way."""
    sizes = {app.name: bundle_bytes(app.bundle) for app in apps}
    steps = list(schedule(apps, cases, runs))
    rows, began, ending = [], time.monotonic(), ""
    with open(folder / "raw.tsv", "w") as raw, open(folder / "stderr.txt", "w") as errors:
        print(*COLUMNS, sep="\t", file=raw, flush=True)
        try:
            for done, (number, place, app, case) in enumerate(steps, 1):
                print(f"== {app.name} {case} round {number}", file=errors, flush=True)
                row = dict(measure(counters, app, case, limit, errors), round=number, place=place)
                rows.append(row)
                values = ("" if row.get(name) is None else row[name] for name in COLUMNS)
                print(*values, sep="\t", file=raw, flush=True)
                print(
                    f"{done} of {len(steps)}, {(time.monotonic() - began) / 60:.1f} min: {app.name}, "
                    f"{case.run}, {case.rows:,} rows, {case.table}: {row['status']} {row['note']}",
                    file=sys.stderr,
                )
                if number == 0 and row["status"] == "failed":
                    ending = f"Stopped at the warm-up of {app.name}: {row['note']}."
                    break
                time.sleep(pause)
        except KeyboardInterrupt:
            ending = "Stopped by hand."
    took = f"{len(rows)} of {len(steps)} runs took {(time.monotonic() - began) / 60:.1f} minutes."
    about = [*([f"**{ending}**"] if ending else []), *about, took]
    (folder / "summary.md").write_text(summary(apps, sizes, rows, about))
    return rows, ending


def read_options():
    parser = argparse.ArgumentParser(description="Measures the finished apps of SPEC.md.")
    parser.add_argument("mode", choices=MODES)
    parser.add_argument("zips", type=Path, help="the folder with the zips and SHA256.txt")
    parser.add_argument("results", type=Path, help="a new folder for raw.tsv and summary.md")
    parser.add_argument("--runs", type=int, help="runs of each case, instead of the mode's own")
    parser.add_argument("--limit", type=float, default=40, help="seconds from a start to `end`")
    parser.add_argument("--apps", help="only these, by name, joined by commas")
    parser.add_argument("--anyway", action="store_true", help="run although windows are hidden")
    options = parser.parse_args()
    if options.runs is not None and options.runs < 1:
        parser.error("--runs is 1 or more")
    if options.results.exists():
        parser.error(f"{options.results} is there already")
    return options


def interrupted(*_):
    # A second Ctrl-C must not cut off the cleaning up.
    for one in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(one, signal.SIG_IGN)
    raise KeyboardInterrupt


def main():
    options = read_options()
    cases, runs = MODES[options.mode]
    runs = options.runs or runs
    entries = json.loads((HERE / "apps.json").read_text())
    if options.apps:
        wanted = options.apps.split(",")
        entries = [entry for entry in entries if entry["name"] in wanted]
    if not entries:
        raise SystemExit("There is no app to run.")
    import counters

    for one in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(one, interrupted)
    # Keeps the screen on, or apps would stop drawing. A sleeping screen takes a moment to wake.
    awake = subprocess.Popen(["caffeinate", "-d", "-i", "-u", "-t", str(24 * 3600)])
    atexit.register(awake.terminate)
    folder = Path(tempfile.mkdtemp(prefix="dashboard-runner-"))
    atexit.register(shutil.rmtree, folder, ignore_errors=True)
    try:
        time.sleep(2)
        problems = counters.screen_problems(*WINDOW)
        if problems and not options.anyway:
            raise SystemExit(f"Nothing was run: {', '.join(problems)}. --anyway runs all the same.")
        apps = unpack(entries, options.zips.resolve(), folder)
        minutes = expected_minutes(len(apps), cases, runs)
        print(
            f"{options.mode}: {len(apps)} apps, {len(cases)} cases, runs of each: {runs}. This takes "
            f"about {minutes:.0f} minutes. Do not use the Mac until then: the windows come to the "
            "front. Ctrl-C stops and keeps what is there.",
            flush=True,
        )
        about = [f"**These numbers do not count: {problem}.**" for problem in problems]
        about += about_machine(counters)
        options.results.mkdir(parents=True)
        rows, ending = run_all(
            counters, apps, cases, runs, options.limit, options.results, about
        )
    except KeyboardInterrupt:
        raise SystemExit("Stopped before the first run.") from None
    print(f"\n{ending} The results are in {options.results}.".strip())
    return int(bool(ending) or any(row["status"] == "failed" for row in rows))


if __name__ == "__main__":
    sys.exit(main())
