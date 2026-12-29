"""The summary: medians with the spread, and every run that was not as it should be."""

import statistics

COLUMNS = (
    "round place app rows table run status note start_ms cpu_s gpu_s frames screen_frames "
    "screen_cpu_s energy_j machine_w end_bytes peak_bytes peak_bytes_each work_s processes "
    "others_cpu_s not_front_s exit_code"
).split()

ABOUT_NUMBERS = """\
Every number is a median, with the smallest and the largest value in brackets. Failed runs have no \
part in it. Disturbed runs do, and both are listed at the end.

- **Start** is the time from the start of the process to `first-frame`. The frameworks offer \
different moments for that mark, so small differences say nothing.
- **Processor** and **Memory** are the sum over all processes of an app.
- **GPU** is the graphics chip's time for the app.
- **Frames** counts from outside how often the app gave the graphics chip work, at most once in 5 ms. \
An app that draws fewer frames uses less processor time and is not better for it. An app that lets \
the system draw shows few or none here.
- **On screen** counts the same for the window server, which puts every app's window on the screen, \
together with anything else that changes there. **Window server** is its processor time, which is in \
no app's number.
- **Whole Mac** is the average power of the whole machine during the work, from its own sensor: \
processor, graphics chip, memory, screen, and whatever else runs. It is what empties a battery. The \
first moments do not count, since the sensor follows late. **Processor J** is the energy of the \
app's own processor work, as the system counts it."""


def middle(rows, column, scale=1.0, digits=0):
    """The median with the smallest and the largest value."""
    values = [row[column] / scale for row in rows if row.get(column) is not None]
    if not values:
        return "-"
    found = min(values), statistics.median(values), max(values)
    low, mid, high = (f"{value:,.{digits}f}" for value in found)
    return f"{mid} ({low} to {high})"


def table(head, lines):
    rule = ["---"] + ["---:"] * (len(head) - 1)
    return ["| " + " | ".join(map(str, line)) + " |" for line in [head, rule, *lines]]


HEAD = (
    "App,Runs,Start ms,Processor s,GPU s,Frames,On screen,Window server s,Processor J,Whole Mac W,"
    "Memory MB,Peak MB,Work s"
).split(",")


def _line(name, rows):
    good = [row for row in rows if row["status"] != "failed"]
    return [
        name,
        f"{len(good)} of {len(rows)}",
        middle(good, "start_ms"),
        middle(good, "cpu_s", digits=2),
        middle(good, "gpu_s", digits=2),
        middle(good, "frames"),
        middle(good, "screen_frames"),
        middle(good, "screen_cpu_s", digits=2),
        middle(good, "energy_j", digits=2),
        middle(good, "machine_w", digits=2),
        middle(good, "end_bytes", 1e6, 1),
        middle(good, "peak_bytes", 1e6, 1),
        middle(good, "work_s", digits=2),
    ]


def summary(apps, sizes, rows, about):
    text = ["# Results", "", *(f"- {line}" for line in about), "", ABOUT_NUMBERS, ""]
    text += ["## What `first-frame` stands for", ""]
    text += [f"- **{app.name}:** {app.first_frame}" for app in apps]
    text += ["", "## Size", ""]
    text += table(
        ["App", "MB", "Version"],
        [[app.name, f"{sizes[app.name] / 1e6:,.2f}", app.version] for app in apps],
    )
    counted = [row for row in rows if row["round"] > 0]
    for case in dict.fromkeys((row["run"], row["rows"], row["table"]) for row in counted):
        run, count, kind = case
        mine = [row for row in counted if (row["run"], row["rows"], row["table"]) == case]
        text += ["", f"## {run}, {count:,} rows, {kind}", ""]
        text += table(HEAD, [_line(a.name, [r for r in mine if r["app"] == a.name]) for a in apps])
    text += ["", "## Runs that failed or were disturbed", ""]
    text += [
        f"- {row['app']}, {row['run']}, {row['rows']:,} rows, {row['table']}, "
        f"{'round ' + str(row['round']) if row['round'] else 'warm-up'}: "
        f"{row['status']}, {row['note']}"
        for row in rows
        if row["status"] != "ok"
    ] or ["None."]
    return "\n".join(text) + "\n"
