// The probe 7 sections of scripts/lab-energy-cpu-report.ts: the frames the gallery drew and the
// frames the compositor presented in each window, and the history of the gallery's threads.
import { existsSync, readFileSync, statSync } from "node:fs";
import {
  clustersOf,
  nameAt,
  parseSched,
  processThreads,
  threadHistories,
  threadUsage,
  type SchedTrace,
} from "./lab-energy-cpu.ts";
import {
  frameStats,
  latencyFrames,
  parseFrameLines,
  parseLatency,
  parseTimestats,
  type FrameLine,
} from "./lab-energy-frames.ts";
import { median, type Arm } from "./lab-energy-report.ts";
import type { ArmCpu } from "./lab-energy-cpu-report.ts";

const fixed = (value: number | null | undefined, digits = 1) => (value == null ? "-" : value.toFixed(digits));
const read = (path: string) => (existsSync(path) ? readFileSync(path, "utf8") : null);
const medianOf = (values: Array<number | null>) => {
  const numbers = values.filter((v): v is number => v !== null && Number.isFinite(v));
  return numbers.length === 0 ? null : median(numbers);
};

export type FrameRow = {
  arm: Arm;
  /** The gallery's own `frames=` lines in the window. */
  drawn: ReturnType<typeof frameStats> | null;
  /** SurfaceFlinger's frames for the gallery's layer in the window, and the frames it dropped. */
  presented: number | null;
  dropped: number | null;
  /** Frames a second over the layer's last 127 frames, and the median interval between them. */
  tailPerSecond: number | null;
  tailIntervalMs: number | null;
  windowS: number;
};

/** What the gallery logged and what SurfaceFlinger counted for one arm; a missing file gives nulls. */
export function frameRow(arm: Arm, logcat: FrameLine[] | null): FrameRow {
  const meta = arm.meta;
  const startEpoch = Number(meta["window_start_epoch_ms"]);
  const endEpoch = Number(meta["window_end_epoch_ms"]);
  const ownLog = read(`${arm.prefix}framebind-log.txt`);
  const lines = ownLog ? parseFrameLines(ownLog) : logcat;
  const timed = Number.isFinite(startEpoch) && Number.isFinite(endEpoch);
  const stats = read(`${arm.prefix}sf-timestats.txt`);
  const timestats = stats ? parseTimestats(stats, meta["package"] ?? "") : null;
  const latencyText = read(`${arm.prefix}sf-latency.txt`);
  const latency = latencyText ? parseLatency(latencyText) : null;
  const tail = latency ? latencyFrames(latency, Number(meta["window_start_mono_ns"]), Number(meta["window_end_mono_ns"])) : null;
  return {
    arm,
    drawn: lines && timed ? frameStats(lines, startEpoch, endEpoch) : null,
    presented: timestats ? timestats.totalFrames : null,
    dropped: timestats ? timestats.droppedFrames : null,
    tailPerSecond: tail ? tail.perSecond : null,
    tailIntervalMs: tail ? tail.medianIntervalMs : null,
    windowS: (endEpoch - startEpoch) / 1000,
  };
}

const cell = (text: string) => text.padStart(10);
const presentedPerSecond = (row: FrameRow) =>
  row.presented === null || row.windowS <= 0 ? null : row.presented / row.windowS;

/** Per arm and per app: frames a second drawn (the gallery's count) and presented (SurfaceFlinger's), and the time per frame. */
export function frameLines(arms: Arm[], logcat: FrameLine[] | null): string[] {
  const rows = arms.filter((arm) => arm.meta["window_start_epoch_ms"] !== undefined).map((arm) => frameRow(arm, logcat));
  if (rows.length === 0) return [];
  const lines = ["", "Frames in the window: drawn (the gallery's own count), presented (SurfaceFlinger's timestats), and the layer's last 127 frames"];
  lines.push(["arm", "app", "kind", "drawn/s", "ui us", "render us", "pres/s", "dropped", "tail/s", "gap ms"].map(cell).join(""));
  for (const row of rows) {
    lines.push([
      String(row.arm.number), row.arm.label, row.arm.kind,
      fixed(row.drawn?.perSecond), fixed(row.drawn?.uiAvgUs, 0), fixed(row.drawn?.renderAvgUs, 0),
      fixed(presentedPerSecond(row)), row.dropped === null ? "-" : String(row.dropped),
      fixed(row.tailPerSecond), fixed(row.tailIntervalMs, 2),
    ].map(cell).join(""));
  }
  lines.push("", "Per app (median over its arms): drawn/s, presented/s, ui us, render us");
  for (const label of new Set(rows.map((r) => r.arm.label))) {
    const mine = rows.filter((r) => r.arm.label === label);
    lines.push(
      `  ${label.padEnd(5)} n=${mine.length}  drawn ${fixed(medianOf(mine.map((r) => r.drawn?.perSecond ?? null)))}/s` +
        `  presented ${fixed(medianOf(mine.map(presentedPerSecond)))}/s` +
        `  ui ${fixed(medianOf(mine.map((r) => r.drawn?.uiAvgUs ?? null)), 0)} us` +
        `  render ${fixed(medianOf(mine.map((r) => r.drawn?.renderAvgUs ?? null)), 0)} us`,
    );
  }
  return lines;
}

function loadTask(arm: Arm): SchedTrace | null {
  const path = `${arm.prefix}task.perfetto-trace`;
  if (!existsSync(path) || statSync(path).size === 0) return null;
  try {
    return parseSched(new Uint8Array(readFileSync(path)));
  } catch {
    return null;
  }
}

const seconds = (ns: number, originNs: number) => `${((ns - originNs) / 1e9).toFixed(2)} s`;

/**
 * Per arm that has a thread-history trace: each thread of the gallery's process (the threads of the
 * /proc snapshot at the window's end and the threads they created), with its CPU time in the window,
 * when and by which thread it was created, and every rename. Times are relative to the window's start.
 */
export function threadHistoryLines(cpuArms: ArmCpu[], top: number): string[] {
  const lines: string[] = [];
  for (const cpu of cpuArms) {
    const trace = loadTask(cpu.arm);
    if (!trace || !cpu.after) continue;
    const pkg = cpu.arm.meta["package"] ?? "";
    const known = cpu.after.processes.filter((p) => p.name === pkg).flatMap((p) => [...p.threads.keys()]);
    const { clusterOf, names } = clustersOf(cpu.before?.policies ?? []);
    const startNs = Number(cpu.arm.meta["window_start_ms"]) * 1e6;
    const endNs = Number(cpu.arm.meta["window_end_ms"]) * 1e6;
    const usage = threadUsage(trace, startNs, endNs, clusterOf, names.length);
    const histories = threadHistories(trace);
    const rows = [...processThreads(trace, known)].map((tid) => ({
      tid,
      ms: (usage.get(tid)?.ns ?? 0) / 1e6,
      history: histories.get(tid),
    }));
    // The busiest threads, and every thread that was ever called Thread-<n>.
    const everThread = (r: (typeof rows)[number]) => (r.history?.names ?? []).some((n) => /^Thread-\d+$/.test(n.name));
    const shown = new Set([...[...rows].sort((a, b) => b.ms - a.ms).slice(0, top), ...rows.filter(everThread)]);
    lines.push("", `Threads of ${pkg} in arm ${cpu.arm.number} (${cpu.arm.label}); window start = 0 s; ${trace.events.length} events`);
    for (const row of [...shown].sort((a, b) => b.ms - a.ms)) {
      const history = row.history;
      const creator = history?.creatorTid != null
        ? `created ${seconds(history.createdTs ?? 0, startNs)} by ${history.creatorTid} "${nameAt(histories.get(history.creatorTid), history.createdTs ?? 0)}"`
        : "creation not in the trace";
      const changes = (history?.names ?? []).map((n) =>
        n.how === "rename"
          ? `rename "${n.from}" -> "${n.name}" at ${seconds(n.ts, startNs)}`
          : `${n.how} "${n.name}" at ${seconds(n.ts, startNs)}`);
      lines.push(`  ${String(row.tid).padStart(6)} ${fixed(row.ms, 0).padStart(7)} ms  ${creator}; ${changes.join("; ")}`);
    }
  }
  return lines;
}
