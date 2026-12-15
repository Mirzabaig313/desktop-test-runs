// Prints the Live Updates measure of probe 12, per arm (the gallery and the Compose twin): for Start
// and for Advance, the median and the 90th percentile over the rounds of each reading of
// lab-energy-live.ts, with the number of rounds that gave a value (n) and the number that did not
// (missing, with the reasons counted). The 90th percentile interpolates between ranks. A line per tap
// says how many rounds took the tap's time from the marker, from the test's clock stamp (marker
// missing: only the stamp's tap-to-post time and the CPU and call readings then have a value), or
// from neither.
// Usage: bun scripts/lab-energy-live-report.ts <folder with arm-NN-meta.txt and arm-NN-rMM-task.perfetto-trace>
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { parseMeta } from "./lab-energy-report.ts";
import { readLiveRound, summarize, type Measure, type RoundReading, type UpdateReading } from "./lab-energy-live.ts";

type Kind = "start" | "advance";
type Row = { key: keyof UpdateReading; title: string; digits: number; byAnchor?: boolean };
const ROWS: Row[] = [
  { key: "latencyMs", title: "tap to post (ms)", digits: 1 },
  { key: "clockLatencyMs", title: "from the test's clock stamp (ms)", digits: 1 },
  // These three start their window at the tap's time; a round anchored on the stamp (no marker) has rows of its own.
  { key: "cpuMs", title: "CPU of the app's threads, tap to 1 s after the post (ms)", digits: 1, byAnchor: true },
  { key: "serviceCalls", title: "calls into the notification service in that window", digits: 1, byAnchor: true },
  { key: "enqueueCalls", title: "of them enqueueNotificationWithTag", digits: 1, byAnchor: true },
];
const KIND_NAME: Record<Kind, string> = { start: "Start", advance: "Advance" };

/** One round: its readings, or why the trace gave none. */
type RoundResult = { reading: RoundReading } | { unreadable: string };

function readAppPids(folder: string, round: string): number[] {
  const path = join(folder, `${round}-app-pid.txt`);
  if (!existsSync(path)) return [];
  return readFileSync(path, "utf8").split(/\s+/).filter((word) => /^\d+$/.test(word)).map(Number);
}

function readRound(folder: string, prefix: string, round: string, packageName: string, meta: Record<string, string>): RoundResult {
  const stamp = (kind: Kind) => {
    const text = meta[`${round.slice(prefix.length + 1)}_${kind}_ns`];
    return text !== undefined && /^\d+$/.test(text) ? Number(text) : undefined;
  };
  try {
    const trace = new Uint8Array(readFileSync(join(folder, `${round}-task.perfetto-trace`)));
    const tapNs = { start: stamp("start"), advance: stamp("advance") };
    return { reading: readLiveRound(trace, packageName, { appPids: readAppPids(folder, round), tapNs }) };
  } catch (error) {
    // A trace cut off inside a field is a lost round, not a failed report.
    const message = error instanceof Error ? error.message : String(error);
    return { unreadable: message.startsWith("trace ends inside") ? "trace cut off" : `trace unreadable (${message})` };
  }
}

function reasonsOf(measures: Measure[]): string {
  const counts = new Map<string, number>();
  for (const measure of measures) {
    if ("missing" in measure) counts.set(measure.missing, (counts.get(measure.missing) ?? 0) + 1);
  }
  return [...counts].map(([why, n]) => `${n} x ${why}`).join("; ");
}

function statLine(kind: Kind, row: Row, results: RoundResult[], suffix = ""): string[] {
  const measures: Measure[] = results.map((r) => ("reading" in r ? r.reading[kind][row.key] : { missing: r.unreadable }));
  const values = measures.flatMap((m) => ("value" in m ? [m.value] : []));
  const summary = summarize(values);
  const lost = measures.length - values.length;
  const head = `  ${KIND_NAME[kind]}, ${row.title}${suffix}: `;
  if (!summary) return [`${head}missing in all ${measures.length} rounds`, `      missing: ${reasonsOf(measures)}`];
  const fixed = (n: number) => n.toFixed(row.digits);
  const lines = [
    `${head}median ${fixed(summary.median)}, 90th percentile ${fixed(summary.p90)}, n=${summary.n}, missing ${lost}` +
      `  [${fixed(summary.min)} .. ${fixed(summary.max)}]`,
  ];
  if (lost > 0) lines.push(`      missing: ${reasonsOf(measures)}`);
  return lines;
}

/** How many rounds each tap's time came from: its marker, the test's clock stamp, or neither. */
function anchorLine(kind: Kind, results: RoundResult[]): string {
  const anchors = results.map((r) => ("reading" in r ? r.reading[kind].anchor : null));
  const marker = anchors.filter((a) => a === "marker").length;
  const stamp = anchors.filter((a) => a === "clock stamp").length;
  const neither = anchors.length - marker - stamp;
  return `  ${KIND_NAME[kind]} anchored on the marker in ${marker} round${marker === 1 ? "" : "s"}, on the clock stamp in ${stamp}, on neither in ${neither}`;
}

/** One row's lines: the rows that depend on the anchor are split into the marker's rounds and the stamp's. */
function rowLines(kind: Kind, row: Row, results: RoundResult[]): string[] {
  if (!row.byAnchor) return statLine(kind, row, results);
  const anchorOf = (r: RoundResult) => ("reading" in r ? r.reading[kind].anchor : null);
  const stamped = results.filter((r) => anchorOf(r) === "clock stamp");
  const rest = results.filter((r) => anchorOf(r) !== "clock stamp");
  const lines = statLine(kind, row, rest, ", rounds anchored on the marker");
  return stamped.length === 0 ? lines : [...lines, ...statLine(kind, row, stamped, ", rounds anchored on the stamp")];
}

/** Whether Start and Advance were where the rehearsal found them after the rounds (the arm's meta file). */
function movedLine(meta: Record<string, string>): string {
  const keys = ["start_moved", "advance_moved"];
  if (!keys.every((key) => key in meta)) return "  buttons after the rounds: not checked";
  return `  buttons after the rounds: ${keys.map((key) => `${key}=${meta[key]}`).join(" ")}`;
}

function formatArm(folder: string, prefix: string): string[] {
  const meta = parseMeta(readFileSync(join(folder, `${prefix}-meta.txt`), "utf8"));
  const packageName = meta.package ?? "";
  const lines = [`${prefix} ${meta.label ?? "?"} ${packageName}`.trimEnd()];
  const others = Object.entries(meta).filter(([key]) => !["arm", "label", "package", "start_moved", "advance_moved"].includes(key) && !/^r\d+_/.test(key));
  if (others.length > 0) lines.push(`  probe: ${others.map(([key, value]) => `${key}=${value}`).join(" ")}`);
  lines.push(movedLine(meta));
  const rounds = readdirSync(folder)
    .flatMap((name) => new RegExp(`^(${prefix}-r\\d+)-task\\.perfetto-trace$`).exec(name)?.[1] ?? [])
    .sort();
  if (rounds.length === 0) return [...lines, "  no round traces (the arm wrote none)"];
  const results = rounds.map((round) => readRound(folder, prefix, round, packageName, meta));
  lines.push(`  rounds: ${rounds.length} traces`);
  for (const kind of ["start", "advance"] as Kind[]) {
    lines.push(anchorLine(kind, results));
    for (const row of ROWS) lines.push(...rowLines(kind, row, results));
  }
  return lines;
}

/** The report of one probe 12 folder: one block per `arm-NN-meta.txt`. */
export function formatLiveReport(folder: string): string {
  const prefixes = readdirSync(folder)
    .flatMap((name) => /^(arm-\d+)-meta\.txt$/.exec(name)?.[1] ?? [])
    .sort();
  if (prefixes.length === 0) return `no arm-NN-meta.txt in ${folder}`;
  return prefixes.flatMap((prefix) => formatArm(folder, prefix)).join("\n");
}

if (import.meta.main) {
  const folder = process.argv[2];
  if (!folder) {
    console.error("usage: bun scripts/lab-energy-live-report.ts <folder>");
    process.exit(2);
  }
  console.log(formatLiveReport(folder));
}
