// Prints where the CPU power goes, from a probe 4 run of scripts/lab-energy.sh (the folder Test Lab
// pulled from /sdcard/Download/framebind-probe4/):
//   1. the rail tables of scripts/lab-energy-report.ts (per arm, per app, and the differences,
//      among them GF against GF0 and GF against G);
//   2. the floor (no app drawing), and each arm's CPU rails over the floor;
//   3. CPU time per thread of the app, surfaceflinger and system_server from the /proc snapshots;
//   4. the average frequency and busy share per core cluster from /proc and /sys;
//   5. when the Perfetto sched trace is there, each top thread's time per cluster and its
//      time-weighted average frequency.
//
// Probe 8's files add the compositor's work per presented frame of the app's own layer, and the
// composition type of its layers (lab-energy-compositor-report.ts). For transition arms (probes 9
// and 11) the GPU energy is read per presented frame there and per push-and-pop cycle in
// lab-energy-cycle-report.ts: per label, the gallery's against the Compose twin's as a ratio of
// the means with an approximate 95% interval, and a verdict.
//
// Usage: bun scripts/lab-energy-cpu-report.ts <folder> [--top N] [--logcat <file>] [--gpu-floor <mW>]
//   N threads per process, default 6; --gpu-floor is the GPU rail power to subtract from each arm's
//   GPU energy per presented frame and per push-and-pop cycle (probes 8, 9 and 11; without it the
//   floor arms' GPU power is used, and a run with no floor arm subtracts nothing); --logcat names
//   Test Lab's logcat file (probe 7), read when an arm has no framebind-log file of its own.
//
// Probe 7's files add: the gallery's own frame counts and SurfaceFlinger's (lab-energy-frames.ts),
// and the history of the gallery's threads from the trace that started before it did.
import { existsSync, readFileSync, statSync } from "node:fs";
import {
  clustersOf,
  cpuBusy,
  averageMhz,
  parseSched,
  parseSnapshot,
  pidsNamed,
  policyAverages,
  threadDeltas,
  threadUsage,
  type Snapshot,
  type ThreadDelta,
} from "./lab-energy-cpu.ts";
import { compositorLines } from "./lab-energy-compositor-report.ts";
import { cycleLines } from "./lab-energy-cycle-report.ts";
import { frameLines, threadHistoryLines } from "./lab-energy-frames-report.ts";
import { parseFrameLines, type FrameLine } from "./lab-energy-frames.ts";
import { formatReport, loadArms, median, spread, type Arm } from "./lab-energy-report.ts";

export type ArmCpu = {
  arm: Arm;
  before: Snapshot | null;
  after: Snapshot | null;
  /** Seconds between the two snapshots, from the uptime lines. */
  seconds: number;
  /** Thread deltas by process name: the app's package, surfaceflinger, system_server. */
  procs: Record<string, ThreadDelta[]>;
  /** Per process name and thread name: ns per cluster and the average MHz, from the sched trace. */
  sched: Map<string, { clusterMs: number[]; mhz: number | null }> | null;
  clusterNames: string[];
  schedSpanS: number;
  /** busy share per cluster from /proc/stat, 0 to 1, and the average MHz per cluster from time_in_state. */
  busy: number[];
  mhz: Array<number | null>;
};

const fixed = (value: number | null | undefined, digits = 1) => (value == null ? "-" : value.toFixed(digits));
const read = (path: string) => (existsSync(path) ? readFileSync(path, "utf8") : null);

function processNames(arm: Arm): string[] {
  return [arm.meta["package"] ?? "app", "surfaceflinger", "system_server"];
}

function loadSched(arm: Arm, names: string[], before: Snapshot | null): Pick<ArmCpu, "sched" | "schedSpanS" | "clusterNames"> {
  const path = `${arm.prefix}sched.perfetto-trace`;
  const { clusterOf, names: clusterNames } = clustersOf(before?.policies ?? []);
  if (!existsSync(path) || statSync(path).size === 0) return { sched: null, schedSpanS: 0, clusterNames };
  const trace = parseSched(new Uint8Array(readFileSync(path)));
  const startNs = Number(arm.meta["window_start_ms"]) * 1e6;
  const endNs = Number(arm.meta["window_end_ms"]) * 1e6;
  const usage = threadUsage(trace, startNs, endNs, clusterOf, clusterNames.length);
  const result = new Map<string, { clusterMs: number[]; mhz: number | null }>();
  for (const name of names) {
    const pids = pidsNamed(trace, name);
    const byThread = new Map<string, { clusterMs: number[]; weighted: number; known: number }>();
    for (const u of usage.values()) {
      if (u.pid === null || !pids.has(u.pid)) continue;
      const entry = byThread.get(u.comm) ?? { clusterMs: new Array(clusterNames.length).fill(0), weighted: 0, known: 0 };
      u.clusterNs.forEach((ns, i) => (entry.clusterMs[i] += ns / 1e6));
      entry.weighted += u.freqWeighted;
      entry.known += u.freqKnownNs;
      byThread.set(u.comm, entry);
    }
    for (const [comm, entry] of byThread) {
      result.set(`${name}\t${comm}`, { clusterMs: entry.clusterMs, mhz: averageMhz({ freqWeighted: entry.weighted, freqKnownNs: entry.known }) });
    }
  }
  const span = Math.max(0, Math.min(endNs, trace.lastTs) - Math.max(startNs, trace.firstTs));
  return { sched: result, schedSpanS: span / 1e9, clusterNames };
}

/** Reads the snapshots and the sched trace of each arm. */
export function loadCpuArms(arms: Arm[]): ArmCpu[] {
  return arms.map((arm) => {
    const beforeText = read(`${arm.prefix}cpu-before.txt`);
    const afterText = read(`${arm.prefix}cpu-after.txt`);
    const before = beforeText ? parseSnapshot(beforeText) : null;
    const after = afterText ? parseSnapshot(afterText) : null;
    const names = processNames(arm);
    const procs: Record<string, ThreadDelta[]> = {};
    if (before && after) for (const name of names) procs[name] = threadDeltas(before, after, name);
    const policies = before && after ? policyAverages(before, after) : [];
    const { clusterOf, names: clusterNames } = clustersOf(before?.policies ?? []);
    const busyByCpu = before && after ? cpuBusy(before, after) : new Map<number, number>();
    const busy = clusterNames.map((_, cluster) => {
      const shares = [...busyByCpu].filter(([cpu]) => clusterOf(cpu) === cluster).map(([, share]) => share);
      return shares.length === 0 ? NaN : shares.reduce((a, b) => a + b, 0) / shares.length;
    });
    const mhz = clusterNames.map((_, cluster) => {
      const found = policies.find((p) => p.cpus.length > 0 && clusterOf(p.cpus[0]) === cluster);
      return found?.mhz ?? null;
    });
    return {
      arm, before, after, procs, busy, mhz,
      seconds: before && after ? after.uptimeS - before.uptimeS : 0,
      ...loadSched(arm, names, before),
    };
  });
}

const median0 = (values: number[]) => (values.length === 0 ? null : median(values));

/** The rail power of the floor arms: median and spread per group. */
function floorLines(arms: Arm[]): string[] {
  const floor = arms.filter((arm) => arm.kind === "floor");
  const lines = ["", `Floor: the lab app's empty activity in front, no input (${floor.length} arms), rail power in mW`];
  if (floor.length === 0) return [...lines, "  no floor arm"];
  const groups = ["GPU", "CPU", "memory", "display", "all"];
  const parts = groups.map((g) => `${g} ${fixed(median0(floor.map((a) => a.power[g]).filter((v): v is number => v !== null)))}`);
  const clusters = ["CPU little", "CPU mid", "CPU big"].map((g) => `${g.slice(4)} ${fixed(median0(floor.map((a) => a.clusters[g]).filter((v): v is number => v !== null)))}`);
  lines.push(`  ${parts.join("   ")}`, `  CPU by cluster: ${clusters.join("   ")}   (spread of CPU: ${fixed(spread(floor.map((a) => a.power["CPU"] ?? 0)))})`);
  return lines;
}

function floorCpu(arms: Arm[]): number | null {
  return median0(arms.filter((a) => a.kind === "floor").map((a) => a.power["CPU"]).filter((v): v is number => v !== null));
}

/** Per app: the CPU rails over the floor, and per cluster. */
function overFloorLines(arms: Arm[]): string[] {
  const floor = floorCpu(arms);
  const lines = ["", "CPU rails over the floor (mW), median over the app's arms: total, then little, mid, big"];
  if (floor === null) return [...lines, "  no floor arm"];
  const floorByCluster = ["CPU little", "CPU mid", "CPU big"].map((g) =>
    median0(arms.filter((a) => a.kind === "floor").map((a) => a.clusters[g]).filter((v): v is number => v !== null)));
  for (const label of new Set(arms.filter((a) => a.kind !== "floor").map((a) => a.label))) {
    const mine = arms.filter((a) => a.label === label);
    const total = median0(mine.map((a) => a.power["CPU"]).filter((v): v is number => v !== null));
    const parts = ["CPU little", "CPU mid", "CPU big"].map((g, i) => {
      const value = median0(mine.map((a) => a.clusters[g]).filter((v): v is number => v !== null));
      return value === null || floorByCluster[i] === null ? "-" : fixed(value - floorByCluster[i]!);
    });
    lines.push(`  ${label.padEnd(5)} n=${mine.length}  ${total === null ? "-" : fixed(total - floor)}   [${parts.join(", ")}]`);
  }
  return lines;
}

/** Per app: CPU ms per thread, as a share of one core over the snapshots' span. */
function threadLines(cpuArms: ArmCpu[], top: number): string[] {
  const lines = ["", `CPU time per thread from /proc (median over the app's arms; % of one core over the window; top ${top})`];
  for (const label of new Set(cpuArms.map((c) => c.arm.label))) {
    const mine = cpuArms.filter((c) => c.arm.label === label && c.seconds > 0);
    if (mine.length === 0) continue;
    lines.push(`  ${label} (n=${mine.length}, ${fixed(median(mine.map((c) => c.seconds)))} s)`);
    for (const [index, name] of processNames(mine[0].arm).entries()) {
      const perArm = mine.map((c) => ({ c, deltas: c.procs[name] ?? [] }));
      const totals = perArm.map(({ deltas }) => deltas.reduce((a, d) => a + d.ms, 0));
      const seconds = median(mine.map((c) => c.seconds));
      lines.push(`    ${index === 0 ? "app process" : name}: ${fixed(median(totals), 0)} ms (${fixed((median(totals) / (seconds * 1000)) * 100)}%)`);
      lines.push(...topThreads(perArm.map(({ deltas }) => deltas), seconds, top));
    }
  }
  return lines;
}

/** Threads by name (a name that several threads share is summed per arm); the median over arms of each. */
function topThreads(perArm: ThreadDelta[][], seconds: number, top: number): string[] {
  const byName = new Map<string, number[]>();
  for (const deltas of perArm) {
    const sums = new Map<string, number>();
    for (const d of deltas) sums.set(d.comm, (sums.get(d.comm) ?? 0) + d.ms);
    for (const [name, ms] of sums) byName.set(name, [...(byName.get(name) ?? []), ms]);
  }
  const rows = [...byName].map(([name, values]) => ({ name, ms: median([...values, ...new Array(perArm.length - values.length).fill(0)]) }));
  return rows.sort((a, b) => b.ms - a.ms).slice(0, top).filter((r) => r.ms > 0)
    .map((r) => `      ${r.name.padEnd(16)} ${fixed(r.ms, 0).padStart(7)} ms  ${fixed((r.ms / (seconds * 1000)) * 100).padStart(6)}%`);
}

/** Per app: the average frequency and the busy share of each core cluster. */
function clusterLines(cpuArms: ArmCpu[]): string[] {
  const lines = ["", "Core clusters from /proc/stat and time_in_state (median over the app's arms): busy share, average MHz"];
  for (const label of new Set(cpuArms.map((c) => c.arm.label))) {
    const mine = cpuArms.filter((c) => c.arm.label === label && c.seconds > 0);
    if (mine.length === 0) continue;
    const parts = mine[0].clusterNames.map((name, i) => {
      const busy = median0(mine.map((c) => c.busy[i]).filter((v) => Number.isFinite(v)));
      const mhz = median0(mine.map((c) => c.mhz[i]).filter((v): v is number => v !== null));
      return `${name} ${busy === null ? "-" : fixed(busy * 100)}% ${fixed(mhz, 0)} MHz`;
    });
    lines.push(`  ${label.padEnd(5)} ${parts.join("   ")}`);
  }
  return lines;
}

/** Per app and thread: time per cluster and average frequency from the sched trace. */
function schedLines(cpuArms: ArmCpu[], top: number): string[] {
  const withTrace = cpuArms.filter((c) => c.sched !== null);
  const lines = ["", "Threads by core cluster and average frequency from the sched trace (median over the app's arms; ms inside the traced part of the window)"];
  if (withTrace.length === 0) return [...lines, "  no sched trace in this run"];
  for (const label of new Set(withTrace.map((c) => c.arm.label))) {
    const mine = withTrace.filter((c) => c.arm.label === label);
    const names = mine[0].clusterNames;
    lines.push(`  ${label} (n=${mine.length}, traced ${fixed(median(mine.map((c) => c.schedSpanS)))} s of the window; clusters ${names.join(", ")})`);
    const keys = new Set(mine.flatMap((c) => [...(c.sched?.keys() ?? [])]));
    const rows = [...keys].map((key) => {
      const entries = mine.map((c) => c.sched?.get(key)).filter((e) => e !== undefined);
      const clusterMs = names.map((_, i) => median(mine.map((c) => c.sched?.get(key)?.clusterMs[i] ?? 0)));
      const mhz = median0(entries.map((e) => e!.mhz).filter((v): v is number => v !== null));
      return { key, clusterMs, total: clusterMs.reduce((a, b) => a + b, 0), mhz };
    });
    for (const row of rows.sort((a, b) => b.total - a.total).slice(0, top * 3)) {
      const [process, thread] = row.key.split("\t");
      lines.push(`    ${(process === (mine[0].arm.meta["package"] ?? "") ? "app" : process).padEnd(13)} ${thread.padEnd(16)} ${row.clusterMs.map((ms) => fixed(ms, 0).padStart(6)).join(" ")} ms  ${fixed(row.mhz, 0).padStart(5)} MHz`);
    }
  }
  return lines;
}

export function formatCpuReport(
  arms: Arm[],
  cpuArms: ArmCpu[],
  top = 6,
  logcat: FrameLine[] | null = null,
  gpuFloorMw: number | null = null,
): string {
  return [
    formatReport(arms),
    ...floorLines(arms),
    ...overFloorLines(arms),
    ...threadLines(cpuArms, top),
    ...clusterLines(cpuArms),
    ...schedLines(cpuArms, top),
    ...frameLines(arms, logcat),
    ...threadHistoryLines(cpuArms, top),
    ...compositorLines(arms, cpuArms, gpuFloorMw),
    ...cycleLines(arms, gpuFloorMw),
  ].join("\n");
}

if (import.meta.main) {
  const dir = process.argv[2];
  const topIndex = process.argv.indexOf("--top");
  const top = topIndex > 0 ? Number(process.argv[topIndex + 1]) || 6 : 6;
  if (!dir || !existsSync(dir)) {
    console.error("usage: bun scripts/lab-energy-cpu-report.ts <folder with arm-NN-meta.txt files> [--top N]");
    process.exit(2);
  }
  const floorIndex = process.argv.indexOf("--gpu-floor");
  const gpuFloorMw = floorIndex > 0 ? Number(process.argv[floorIndex + 1]) : null;
  if (gpuFloorMw !== null && !(Number.isFinite(gpuFloorMw) && gpuFloorMw >= 0)) {
    console.error("--gpu-floor takes a power in mW, a number of 0 or more");
    process.exit(2);
  }
  const arms = loadArms(dir);
  if (arms.length === 0) {
    console.error(`no arm-NN-meta.txt file under ${dir}`);
    process.exit(1);
  }
  // Test Lab's own logcat file, for a run whose per-arm log is missing: its lines have no year or zone,
  // so the first arm's wall-clock date and zone (from the meta file) are used.
  const logcatIndex = process.argv.indexOf("--logcat");
  let logcat: FrameLine[] | null = null;
  if (logcatIndex > 0 && process.argv[logcatIndex + 1] && existsSync(process.argv[logcatIndex + 1])) {
    const first = arms[0].meta;
    const year = new Date(Number(first["window_start_epoch_ms"]) || Date.now()).getUTCFullYear();
    logcat = parseFrameLines(readFileSync(process.argv[logcatIndex + 1], "utf8"), {
      year,
      utcOffsetMin: Number(first["utc_offset_min"]) || 0,
    });
  }
  console.log(formatCpuReport(arms, loadCpuArms(arms), top, logcat, gpuFloorMw));
}
