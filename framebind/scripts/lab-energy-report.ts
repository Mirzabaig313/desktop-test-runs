// Reads the files of a probe 3 run of scripts/lab-energy.sh (the folder Test Lab pulled from
// /sdcard/Download/framebind-probe3/): per arm a meta file and a Perfetto trace of the power
// rails. Prints, per arm, the average power in mW over the fling window for the GPU, CPU,
// memory, display and all rails; then per app the median and the spread over its arms, and the
// differences G against C, G against F and G0 against G.
//
// Usage: bun scripts/lab-energy-report.ts <folder>   (the folder is searched for arm-NN-meta.txt)
//
// The trace is read by hand (Bun has no protobuf reader here, and no dependency is added):
// Trace.packet = 1; TracePacket.power_rails = 40; PowerRails.rail_descriptor = 1 (index 1,
// rail_name 2, subsys_name 3) and PowerRails.energy_data = 2 (index 1, timestamp_ms 2, energy in
// microwatt-seconds 3, cumulative). timestamp_ms is milliseconds since boot, the clock of Android's
// SystemClock.elapsedRealtime, which the probe wrote into the meta file as the window's start and end.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";

export type Sample = { t: number; e: number };
export type Rail = { index: number; name: string; subsystem: string; samples: Sample[] };

export type Fields = Array<{ field: number; value: number | Uint8Array }>;

function readVarint(bytes: Uint8Array, start: number): [number, number] {
  let result = 0;
  let scale = 1;
  let at = start;
  for (;;) {
    const byte = bytes[at++];
    if (byte === undefined) throw new Error("trace ends inside a varint");
    result += (byte & 0x7f) * scale;
    if (byte < 0x80) return [result, at];
    scale *= 128;
  }
}

/** The fields of one protobuf message: varints as numbers, length-delimited as bytes. */
export function readFields(bytes: Uint8Array): Fields {
  const fields: Fields = [];
  let at = 0;
  while (at < bytes.length) {
    const [key, afterKey] = readVarint(bytes, at);
    const field = Math.floor(key / 8);
    const wire = key % 8;
    at = afterKey;
    if (wire === 0) {
      const [value, next] = readVarint(bytes, at);
      fields.push({ field, value });
      at = next;
    } else if (wire === 2) {
      const [length, next] = readVarint(bytes, at);
      if (next + length > bytes.length) throw new Error("trace ends inside a field");
      fields.push({ field, value: bytes.subarray(next, next + length) });
      at = next + length;
    } else if (wire === 1) {
      at += 8;
    } else if (wire === 5) {
      at += 4;
    } else {
      throw new Error(`unsupported protobuf wire type ${wire}`);
    }
  }
  return fields;
}

export function firstNumber(fields: Fields, field: number): number {
  const found = fields.find((f) => f.field === field && typeof f.value === "number");
  return typeof found?.value === "number" ? found.value : 0;
}

export function firstText(fields: Fields, field: number): string {
  const found = fields.find((f) => f.field === field && typeof f.value !== "number");
  return found && typeof found.value !== "number" ? new TextDecoder().decode(found.value).trim() : "";
}

/** The power rails of a trace, with their cumulative energy samples sorted by time. */
export function parseRails(trace: Uint8Array): Rail[] {
  const rails = new Map<number, Rail>();
  const railOf = (index: number): Rail => {
    let rail = rails.get(index);
    if (!rail) {
      rail = { index, name: "", subsystem: "", samples: [] };
      rails.set(index, rail);
    }
    return rail;
  };
  for (const packet of readFields(trace)) {
    if (packet.field !== 1 || typeof packet.value === "number") continue;
    for (const part of readFields(packet.value)) {
      if (part.field !== 40 || typeof part.value === "number") continue;
      for (const entry of readFields(part.value)) {
        if (typeof entry.value === "number") continue;
        const inner = readFields(entry.value);
        if (entry.field === 1) {
          const rail = railOf(firstNumber(inner, 1));
          rail.name = firstText(inner, 2);
          rail.subsystem = firstText(inner, 3);
        } else if (entry.field === 2) {
          railOf(firstNumber(inner, 1)).samples.push({ t: firstNumber(inner, 2), e: firstNumber(inner, 3) });
        }
      }
    }
  }
  const all = [...rails.values()].filter((rail) => rail.samples.length > 0);
  for (const rail of all) rail.samples.sort((a, b) => a.t - b.t);
  return all.sort((a, b) => a.index - b.index);
}

/** The cumulative energy at time t (ms), linear between the two samples around it; null outside the samples. */
export function energyAt(rail: Rail, t: number): number | null {
  const s = rail.samples;
  if (s.length === 0 || t < s[0].t || t > s[s.length - 1].t) return null;
  for (let i = 1; i < s.length; i++) {
    if (t <= s[i].t) {
      const span = s[i].t - s[i - 1].t;
      if (span === 0) return s[i].e;
      return s[i - 1].e + ((s[i].e - s[i - 1].e) * (t - s[i - 1].t)) / span;
    }
  }
  return s[s.length - 1].e;
}

/** Average power over [startMs, endMs] in mW: microwatt-seconds per millisecond is milliwatts. */
export function averagePowerMw(rail: Rail, startMs: number, endMs: number): number | null {
  const first = energyAt(rail, startMs);
  const last = energyAt(rail, endMs);
  if (first === null || last === null || endMs <= startMs) return null;
  return (last - first) / (endMs - startMs);
}

export const GROUPS: Array<{ name: string; includes: (rail: Rail) => boolean }> = [
  { name: "GPU", includes: (r) => r.subsystem === "GPU" },
  { name: "CPU", includes: (r) => r.subsystem.startsWith("CPU") },
  { name: "memory", includes: (r) => r.subsystem === "DDR" || r.subsystem === "MIF" },
  { name: "display", includes: (r) => r.subsystem === "Display" },
  { name: "all", includes: () => true },
];

/** The CPU rails by core cluster (the Pixel 8's subsystem names), for the probe 4 report. */
export const CPU_CLUSTER_GROUPS: Array<{ name: string; includes: (rail: Rail) => boolean }> = [
  { name: "CPU little", includes: (r) => r.subsystem === "CPU(LITTLE)" },
  { name: "CPU mid", includes: (r) => r.subsystem === "CPU(MID)" },
  { name: "CPU big", includes: (r) => r.subsystem === "CPU(BIG)" },
];

type RailGroup = { name: string; includes: (rail: Rail) => boolean };

/** The summed power of each rail group over the window; null when a rail of it has no sample around the window. */
export function groupPowerMw(
  rails: Rail[],
  startMs: number,
  endMs: number,
  groups: RailGroup[] = GROUPS,
): Record<string, number | null> {
  const result: Record<string, number | null> = {};
  for (const group of groups) {
    let sum: number | null = 0;
    for (const rail of rails.filter(group.includes)) {
      const power = averagePowerMw(rail, startMs, endMs);
      sum = power === null || sum === null ? null : sum + power;
    }
    result[group.name] = rails.some(group.includes) ? sum : null;
  }
  return result;
}

export function parseMeta(text: string): Record<string, string> {
  const meta: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const at = line.indexOf("=");
    if (at > 0) meta[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
  return meta;
}

export type Arm = {
  number: number;
  label: string;
  /** fling (probe 3's List flings, the default), feed, rest or floor (probe 4). */
  kind: string;
  round: number;
  power: Record<string, number | null>;
  /** The CPU rails by cluster. */
  clusters: Record<string, number | null>;
  batteryMah: number | null;
  warnings: string[];
  /** The path of the arm's files without the suffix, for example `.../arm-03-`. */
  prefix: string;
  meta: Record<string, string>;
};

const WINDOW_MS_EXPECTED = 60_000;

/** The estimate of Android's battery statistics for the app's uid, from the checkin lines the probe kept. */
function batteryMah(text: string, uid: string): number | null {
  const found = new RegExp(`^9,${/^\d+$/.test(uid) ? uid : "\\d+"},l,pwi,uid,([0-9.]+)`, "m").exec(text);
  return found ? Number(found[1]) : null;
}

/**
 * The estimate for the arm's app: from the probe's uid-filtered lines when they hold one, else
 * from the whole checkin (kept beside them) for the uid in the meta file.
 */
function armBatteryMah(prefix: string, uid: string): number | null {
  const filtered = `${prefix}bstats-uid.txt`;
  const whole = `${prefix}bstats-checkin.txt`;
  const fromFiltered = existsSync(filtered) ? batteryMah(readFileSync(filtered, "utf8"), uid) : null;
  if (fromFiltered !== null || !/^\d+$/.test(uid) || !existsSync(whole)) return fromFiltered;
  return batteryMah(readFileSync(whole, "utf8"), uid);
}

function armWarnings(meta: Record<string, string>, power: Record<string, number | null>, traceFound: boolean): string[] {
  const warnings: string[] = [];
  if (!traceFound) warnings.push("no trace file");
  else if (Object.values(power).some((p) => p === null)) warnings.push("window not covered by the trace samples");
  // A rest arm sends no input and a floor arm shows no list; a feed arm flings up and down, so
  // its first card may be the same at the end.
  const kind = meta["kind"] ?? "fling";
  const before = meta["first_row_before_text"] ?? "";
  const after = meta["first_row_after_text"] ?? "";
  if (kind !== "floor" && (before === "" || after === "")) warnings.push("first row not read");
  else if (kind === "fling" && before === after) warnings.push("list did not scroll");
  if (Number(meta["events_accepted"]) !== Number(meta["events_total"])) warnings.push("some input events refused");
  if (Number(meta["thermal_before"]) > 0) warnings.push(`thermal status ${meta["thermal_before"]} before`);
  // Probes 5 and 6 write the screen's end state: the sheet shown and no dialog, the feed shown, the
  // transition back on the feed.
  if (meta["end_state_ok"] === "0") warnings.push(`end state wrong (${meta["end_state_details"] ?? ""})`);
  const windowMs = Number(meta["window_end_ms"]) - Number(meta["window_start_ms"]);
  const expectedMs = Number(meta["arm_ms"]) > 0 ? Number(meta["arm_ms"]) : WINDOW_MS_EXPECTED;
  if (Math.abs(windowMs - expectedMs) > 2_000) warnings.push(`window ${windowMs} ms`);
  return warnings;
}

export function findMetaFiles(dir: string): string[] {
  const found: string[] = [];
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) found.push(...findMetaFiles(path));
    else if (/^arm-\d+-meta\.txt$/.test(name)) found.push(path);
  }
  return found;
}

/** Reads every arm of a run from [dir] (searched recursively). */
export function loadArms(dir: string): Arm[] {
  const arms: Arm[] = [];
  for (const metaPath of findMetaFiles(dir)) {
    const meta = parseMeta(readFileSync(metaPath, "utf8"));
    const prefix = metaPath.slice(0, -"meta.txt".length);
    const tracePath = `${prefix}rails.perfetto-trace`;
    const traceFound = existsSync(tracePath);
    const rails = traceFound ? parseRails(new Uint8Array(readFileSync(tracePath))) : [];
    const start = Number(meta["window_start_ms"]);
    const end = Number(meta["window_end_ms"]);
    const power = groupPowerMw(rails, start, end);
    arms.push({
      number: Number(meta["arm"]),
      label: meta["label"] ?? "?",
      kind: meta["kind"] ?? "fling",
      round: Number(meta["round"]),
      power,
      clusters: groupPowerMw(rails, start, end, CPU_CLUSTER_GROUPS),
      batteryMah: armBatteryMah(prefix, meta["uid"] ?? ""),
      warnings: armWarnings(meta, power, traceFound),
      prefix,
      meta,
    });
  }
  return arms.sort((a, b) => a.number - b.number);
}

export function median(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

export function spread(values: number[]): number {
  return Math.max(...values) - Math.min(...values);
}

export type Summary = { n: number; median: number; min: number; max: number; spread: number };

/** The median and spread (largest minus smallest) of one rail group over the arms of one app. */
export function summarizeApp(arms: Arm[], label: string, group: string): Summary | null {
  const values = arms
    .filter((arm) => arm.label === label)
    .map((arm) => arm.power[group])
    .filter((value): value is number => typeof value === "number");
  if (values.length === 0) return null;
  return {
    n: values.length,
    median: median(values),
    min: Math.min(...values),
    max: Math.max(...values),
    spread: spread(values),
  };
}

/** Pairs of apps to compare (first minus second); a pair with an app that has no arm is skipped. */
export const COMPARISONS: Array<[string, string]> = [
  ["G", "C"],
  ["G", "F"],
  ["G0", "G"],
  ["GF", "GF0"],
  ["GF", "G"],
  // Probe 5: the gallery against each twin on each heavy screen.
  ["Gfeed", "Cfeed"],
  ["Gfeed", "Ffeed"],
  ["Gsheets", "Csheets"],
  ["Gsheets", "Fsheets"],
  ["Gisland", "Cisland"],
  ["Gtransition", "Ctransition"],
  ["Gtransition", "Ftransition"],
  // Probe 9: what the blended dim and the opaque path add to the gallery's transition.
  // GtransitionNoDepth is no longer in the probe's arm list; its pair stays so files of earlier
  // runs read.
  ["GtransitionNoDepth", "Gtransition"],
  ["GtransitionNoOpaque", "Gtransition"],
  ["GtransitionBlend", "Gtransition"],
  // Probe 6: a spinning screen over a still one, and what stage 3 saves on it.
  ["S6", "rest"],
  ["S6r", "S6"],
  ["S6p", "S6r"],
];

export type Difference = { diffMw: number; percent: number; inside: boolean };

/** First minus second, in mW and percent of the second; "inside" when it is no larger than the larger spread. */
export function compareApps(first: Summary, second: Summary): Difference {
  const diffMw = first.median - second.median;
  return {
    diffMw,
    percent: second.median === 0 ? 0 : (diffMw / second.median) * 100,
    inside: Math.abs(diffMw) <= Math.max(first.spread, second.spread),
  };
}

const fixed = (value: number | null, digits = 1) => (value === null ? "-" : value.toFixed(digits));

const cell = (text: string) => text.padStart(11);
const GROUP_NAMES = GROUPS.map((group) => group.name);

function armLines(arms: Arm[]): string[] {
  // The app column widens for a long label (probe 9's `GtransitionNoDepth`), so it never runs into the arm number.
  const appWidth = Math.max(11, ...arms.map((arm) => arm.label.length + 1));
  const row = (cells: string[]) => cells.map((text, i) => (i === 1 ? text.padStart(appWidth) : cell(text))).join("");
  const lines = ["Per arm: average power over the fling window (mW)"];
  lines.push(row(["arm", "app", "round", ...GROUP_NAMES, "bstats mAh"]));
  for (const arm of arms) {
    const cells = [String(arm.number), arm.label, String(arm.round)];
    cells.push(...GROUP_NAMES.map((name) => fixed(arm.power[name])), fixed(arm.batteryMah, 4));
    const warnings = arm.warnings.length > 0 ? `  ! ${arm.warnings.join("; ")}` : "";
    lines.push(row(cells) + warnings);
  }
  return lines;
}

function appLines(arms: Arm[]): string[] {
  const lines = ["", "Per app: median, then [smallest .. largest] over its arms (mW)"];
  for (const label of new Set(arms.map((arm) => arm.label))) {
    const count = arms.filter((arm) => arm.label === label).length;
    const parts = GROUP_NAMES.map((name) => {
      const s = summarizeApp(arms, label, name);
      return s ? `${name} ${fixed(s.median)} [${fixed(s.min)} .. ${fixed(s.max)}]` : `${name} -`;
    });
    lines.push(`${label.padEnd(3)} n=${count}  ${parts.join("   ")}`);
  }
  return lines;
}

/** One line per rail group for first against second: the difference of the medians, or "inside the spread". */
function comparisonLines(arms: Arm[]): string[] {
  const lines = ["", "Differences: first minus second, medians (mW and percent of the second)"];
  for (const [first, second] of COMPARISONS) {
    if (!arms.some((arm) => arm.label === first) || !arms.some((arm) => arm.label === second)) continue;
    lines.push(`${first} against ${second}`);
    for (const name of GROUP_NAMES) {
      const a = summarizeApp(arms, first, name);
      const b = summarizeApp(arms, second, name);
      if (!a || !b) {
        lines.push(`  ${name.padEnd(8)} no data`);
        continue;
      }
      const d = compareApps(a, b);
      const sign = d.diffMw >= 0 ? "+" : "";
      const verdict = d.inside ? "inside the spread" : d.diffMw < 0 ? "lower, beyond the spread" : "higher, beyond the spread";
      lines.push(`  ${name.padEnd(8)} ${sign}${d.diffMw.toFixed(1)} mW (${sign}${d.percent.toFixed(1)}%)  ${verdict}`);
    }
  }
  return lines;
}

/**
 * The animation scales the probe found on the phone (`00-animation-scales.txt`, next to the arms'
 * files), as the report's first lines. A run from before the probes recorded them says so.
 */
export function animationScaleLines(arms: Arm[]): string[] {
  const folders = [...new Set(arms.map((arm) => dirname(arm.prefix)))];
  const path = folders.map((folder) => join(folder, "00-animation-scales.txt")).find((file) => existsSync(file));
  if (!path) return ["animation scales: not recorded in this run", ""];
  const meta = parseMeta(readFileSync(path, "utf8"));
  const scale = (key: string) => (meta[key] === undefined || meta[key] === "" ? NaN : Number(meta[key]) / 100);
  const found = [scale("window_x100"), scale("transition_x100"), scale("animator_x100")];
  const keep = meta["mode"] === "keep";
  const lines = [
    `animation scales found on the phone: window ${found[0]}, transition ${found[1]}, animator ${found[2]}` +
      (keep ? "; kept as they were for the run" : "; set to 1 for the run"),
  ];
  if (keep && found.some((value) => value === 0)) {
    lines.push("! a scale was 0 and was kept: apps that follow it ran without animations");
  }
  return [...lines, ""];
}

/**
 * The warm-up the probe ran before its first arm (`00-warmup.txt`, next to the arms' files): an
 * unmeasured arm that runs the first arm's workload, so the run's start (which reads high for every
 * app) is not charged to the first measured arm. It is no arm: no meta file, no row, no average.
 */
export function warmUpLines(arms: Arm[]): string[] {
  const folders = [...new Set(arms.map((arm) => dirname(arm.prefix)))];
  const path = folders.map((folder) => join(folder, "00-warmup.txt")).find((file) => existsSync(file));
  const meta = path ? parseMeta(readFileSync(path, "utf8")) : {};
  if (!meta["label"] || !/^\d+$/.test(meta["requested_ms"] ?? "")) {
    return ["warm-up: not recorded in this run", ""];
  }
  if (meta["skipped"] === "1") return [`! warm-up skipped (${meta["label"]}): the first arm can read high`, ""];
  return [`warm-up before the first arm: ${meta["label"]}, ${Number(meta["requested_ms"]) / 1000} s, not measured`, ""];
}

/**
 * The compile the probe ran before the warm-up (`00-compile.txt`, next to the arms' files): one
 * `<package>=<status>` line per app, from `cmd package compile -m speed -f` as `compare.sh run`
 * does. Test Lab installs the APKs and never compiled them, so the first arm of a JVM app read high.
 * A status other than 0 is a failed compile; the run went on, and the line says so.
 */
export function compileLines(arms: Arm[]): string[] {
  const folders = [...new Set(arms.map((arm) => dirname(arm.prefix)))];
  const path = folders.map((folder) => join(folder, "00-compile.txt")).find((file) => existsSync(file));
  const apps = Object.entries(path ? parseMeta(readFileSync(path, "utf8")) : {}).filter(([, status]) =>
    /^\d+$/.test(status),
  );
  if (apps.length === 0) return ["compile before the run: not recorded in this run", ""];
  const lines = [
    "compile before the run (speed, forced): " + apps.map(([name, status]) => `${name} exit ${status}`).join(", "),
  ];
  for (const [name, status] of apps) {
    if (status !== "0") lines.push(`! compile failed (${name}, exit ${status}): its first arm can read high`);
  }
  return [...lines, ""];
}

export function formatReport(arms: Arm[]): string {
  return [
    ...animationScaleLines(arms),
    ...compileLines(arms),
    ...warmUpLines(arms),
    ...armLines(arms),
    ...appLines(arms),
    ...comparisonLines(arms),
  ].join("\n");
}

if (import.meta.main) {
  const dir = process.argv[2];
  if (!dir || !existsSync(dir)) {
    console.error("usage: bun scripts/lab-energy-report.ts <folder with arm-NN-meta.txt files>");
    process.exit(2);
  }
  const arms = loadArms(dir);
  if (arms.length === 0) {
    console.error(`no arm-NN-meta.txt file under ${dir}`);
    process.exit(1);
  }
  console.log(formatReport(arms));
}
