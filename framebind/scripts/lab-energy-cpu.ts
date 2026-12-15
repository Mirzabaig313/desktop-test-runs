// Parsers for probe 4 of scripts/lab-energy.sh: where the CPU power goes.
//
// Two sources per arm, both written by android/lab-energy/src/androidTest/assets/probe4-*.sh:
//  1. Raw /proc and /sys snapshots before and after the window (`arm-NN-cpu-before.txt` and
//     `-after.txt`): the uptime, the per-CPU totals of /proc/stat, the time in each frequency of
//     each cpufreq policy, and /proc/<pid>/task/*/stat of the app, surfaceflinger and system_server.
//  2. A Perfetto trace of sched_switch, cpu_frequency and cpu_idle (`arm-NN-sched.perfetto-trace`),
//     recorded into a ring buffer, so it holds the last part of the window.
//
// Perfetto field numbers, read from the published protos (github.com/google/perfetto,
// protos/perfetto/trace/trace_packet.proto, ftrace/ftrace_event_bundle.proto, ftrace/ftrace_event.proto,
// ftrace/sched.proto, ftrace/power.proto, ps/process_tree.proto) on 2026-11-30:
//   Trace.packet = 1.
//   TracePacket: ftrace_events = 1 (FtraceEventBundle), process_tree = 2 (ProcessTree).
//   FtraceEventBundle: cpu = 1, event = 2 (repeated FtraceEvent). With compact_sched on, sched_switch
//     moves into FtraceEventBundle.compact_sched (4); the probe turns it off, so it is not read here.
//   FtraceEvent: timestamp = 1 (ns), pid = 2, sched_switch = 4, cpu_frequency = 11, cpu_idle = 13,
//     task_newtask = 235, task_rename = 236.
//   TaskNewtaskFtraceEvent: pid = 1, comm = 2, clone_flags = 3 (the event's own pid, FtraceEvent.pid,
//     is the thread that made the new one). TaskRenameFtraceEvent: pid = 1, oldcomm = 2, newcomm = 3.
//   SchedSwitchFtraceEvent: prev_comm = 1, prev_pid = 2, prev_prio = 3, prev_state = 4, next_comm = 5,
//     next_pid = 6, next_prio = 7.
//   CpuFrequencyFtraceEvent and CpuIdleFtraceEvent: state = 1 (kHz for frequency), cpu_id = 2.
//   ProcessTree: processes = 1 (Process: pid = 1, ppid = 2, cmdline = 3, uid = 5), threads = 2
//     (Thread: tid = 1, name = 2, tgid = 3).
// The timestamps are the boot clock (the trace's FtraceEventBundle.ftrace_clock is omitted for it),
// the clock of SystemClock.elapsedRealtime that the meta file's window uses, here in nanoseconds.
import { firstNumber, firstText, readFields } from "./lab-energy-report.ts";

export type SchedEvent =
  | { kind: "switch"; ts: number; cpu: number; prevTid: number; nextTid: number; prevComm: string; nextComm: string }
  | { kind: "freq"; ts: number; cpu: number; khz: number }
  | { kind: "idle"; ts: number; cpu: number; state: number }
  // A thread was created: its tid and name, and the thread that created it (the event's own pid).
  | { kind: "newtask"; ts: number; cpu: number; creatorTid: number; tid: number; comm: string }
  | { kind: "rename"; ts: number; cpu: number; tid: number; oldComm: string; newComm: string };

export type SchedTrace = {
  events: SchedEvent[];
  /** The process (tgid) of each thread, from the process tree. */
  tgidOf: Map<number, number>;
  /** The command line (first word) of each process, from the process tree. */
  processName: Map<number, string>;
  firstTs: number;
  lastTs: number;
};

export function bytesOf(fields: ReturnType<typeof readFields>, field: number): Uint8Array | null {
  const found = fields.find((f) => f.field === field && typeof f.value !== "number");
  return found && typeof found.value !== "number" ? found.value : null;
}

function parseEvent(bytes: Uint8Array, bundleCpu: number): SchedEvent | null {
  const fields = readFields(bytes);
  const ts = firstNumber(fields, 1);
  const sw = bytesOf(fields, 4);
  if (sw) {
    const f = readFields(sw);
    return {
      kind: "switch", ts, cpu: bundleCpu,
      prevTid: firstNumber(f, 2), nextTid: firstNumber(f, 6), prevComm: firstText(f, 1), nextComm: firstText(f, 5),
    };
  }
  const freq = bytesOf(fields, 11);
  if (freq) {
    const f = readFields(freq);
    return { kind: "freq", ts, cpu: firstNumber(f, 2), khz: firstNumber(f, 1) };
  }
  const idle = bytesOf(fields, 13);
  if (idle) {
    const f = readFields(idle);
    return { kind: "idle", ts, cpu: firstNumber(f, 2), state: firstNumber(f, 1) };
  }
  return parseTaskEvent(fields, ts, bundleCpu);
}

function parseTaskEvent(fields: ReturnType<typeof readFields>, ts: number, cpu: number): SchedEvent | null {
  const newtask = bytesOf(fields, 235);
  if (newtask) {
    const f = readFields(newtask);
    return { kind: "newtask", ts, cpu, creatorTid: firstNumber(fields, 2), tid: firstNumber(f, 1), comm: firstText(f, 2) };
  }
  const rename = bytesOf(fields, 236);
  if (rename) {
    const f = readFields(rename);
    return { kind: "rename", ts, cpu, tid: firstNumber(f, 1), oldComm: firstText(f, 2), newComm: firstText(f, 3) };
  }
  return null;
}

function readProcessTree(bytes: Uint8Array, trace: SchedTrace): void {
  for (const entry of readFields(bytes)) {
    if (typeof entry.value === "number") continue;
    const f = readFields(entry.value);
    if (entry.field === 1) {
      // The scan lists a process's main thread only here, not among its threads: its tid is the pid.
      const pid = firstNumber(f, 1);
      trace.processName.set(pid, firstText(f, 3));
      trace.tgidOf.set(pid, pid);
    } else if (entry.field === 2) {
      trace.tgidOf.set(firstNumber(f, 1), firstNumber(f, 3));
    }
  }
}

/** The scheduling, frequency and idle events of a trace, sorted by time, and its process tree. */
export function parseSched(trace: Uint8Array): SchedTrace {
  const result: SchedTrace = { events: [], tgidOf: new Map(), processName: new Map(), firstTs: Infinity, lastTs: 0 };
  for (const packet of readFields(trace)) {
    if (packet.field !== 1 || typeof packet.value === "number") continue;
    const fields = readFields(packet.value);
    const tree = bytesOf(fields, 2);
    if (tree) readProcessTree(tree, result);
    const bundle = bytesOf(fields, 1);
    if (!bundle) continue;
    const bundleFields = readFields(bundle);
    const cpu = firstNumber(bundleFields, 1);
    for (const entry of bundleFields) {
      if (entry.field !== 2 || typeof entry.value === "number") continue;
      const event = parseEvent(entry.value, cpu);
      if (!event) continue;
      result.events.push(event);
      result.firstTs = Math.min(result.firstTs, event.ts);
      result.lastTs = Math.max(result.lastTs, event.ts);
    }
  }
  result.events.sort((a, b) => a.ts - b.ts);
  return result;
}

export type ThreadUsage = {
  tid: number;
  comm: string;
  pid: number | null;
  /** CPU time inside the window, in ns. */
  ns: number;
  /** The same time split by cluster index. */
  clusterNs: number[];
  /** Sum of time times frequency (ns times kHz) and the time that had a known frequency. */
  freqWeighted: number;
  freqKnownNs: number;
};

/** The time-weighted average frequency in MHz, or null when no time had a known frequency. */
export function averageMhz(usage: { freqWeighted: number; freqKnownNs: number }): number | null {
  return usage.freqKnownNs === 0 ? null : usage.freqWeighted / usage.freqKnownNs / 1000;
}

/**
 * CPU time of each thread inside [startNs, endNs], by cluster and by frequency. A CPU runs the
 * thread of its last sched_switch until the next one; pid 0 is idle. The frequency of a CPU is its
 * last cpu_frequency event (unknown until the first). Time is counted only from a CPU's first
 * event on, and not past the last event of the trace.
 */
export function threadUsage(
  trace: SchedTrace,
  startNs: number,
  endNs: number,
  clusterOf: (cpu: number) => number,
  clusterCount: number,
): Map<number, ThreadUsage> {
  const usage = new Map<number, ThreadUsage>();
  const running = new Map<number, { tid: number; comm: string } | null>();
  const accruedTo = new Map<number, number>();
  const khzOf = new Map<number, number>();

  const accrue = (cpu: number, ts: number) => {
    const known = accruedTo.get(cpu);
    const thread = running.get(cpu);
    accruedTo.set(cpu, ts);
    if (known === undefined || !thread) return;
    const from = Math.max(known, startNs);
    const to = Math.min(ts, endNs);
    if (to <= from) return;
    let entry = usage.get(thread.tid);
    if (!entry) {
      entry = { tid: thread.tid, comm: thread.comm, pid: trace.tgidOf.get(thread.tid) ?? null, ns: 0, clusterNs: new Array(clusterCount).fill(0), freqWeighted: 0, freqKnownNs: 0 };
      usage.set(thread.tid, entry);
    }
    entry.comm = thread.comm;
    entry.ns += to - from;
    entry.clusterNs[clusterOf(cpu)] += to - from;
    const khz = khzOf.get(cpu) ?? 0;
    if (khz > 0) {
      entry.freqWeighted += (to - from) * khz;
      entry.freqKnownNs += to - from;
    }
  };

  for (const event of trace.events) {
    if (event.ts > endNs) break;
    accrue(event.cpu, event.ts);
    if (event.kind === "switch") running.set(event.cpu, event.nextTid === 0 ? null : { tid: event.nextTid, comm: event.nextComm });
    else if (event.kind === "freq") khzOf.set(event.cpu, event.khz);
  }
  const coveredEnd = Math.min(endNs, trace.lastTs);
  for (const cpu of [...accruedTo.keys()]) accrue(cpu, coveredEnd);
  return usage;
}

export type NameEntry = { ts: number; name: string; how: "new" | "rename" | "seen"; from?: string };
export type ThreadHistory = {
  tid: number;
  /** The thread that created it, when the trace holds the creation. */
  creatorTid: number | null;
  createdTs: number | null;
  /** Its names over time: the name at creation, each rename (old to new), or its name when first seen. */
  names: NameEntry[];
};

/** The creation, the creator and every rename of each thread the trace saw, from the task events. */
export function threadHistories(trace: SchedTrace): Map<number, ThreadHistory> {
  const histories = new Map<number, ThreadHistory>();
  const historyOf = (tid: number): ThreadHistory => {
    let history = histories.get(tid);
    if (!history) {
      history = { tid, creatorTid: null, createdTs: null, names: [] };
      histories.set(tid, history);
    }
    return history;
  };
  for (const event of trace.events) {
    if (event.kind === "newtask") {
      const history = historyOf(event.tid);
      history.creatorTid = event.creatorTid;
      history.createdTs = event.ts;
      history.names.push({ ts: event.ts, name: event.comm, how: "new" });
    } else if (event.kind === "rename") {
      historyOf(event.tid).names.push({ ts: event.ts, name: event.newComm, how: "rename", from: event.oldComm });
    } else if (event.kind === "switch" && event.nextTid !== 0) {
      const history = historyOf(event.nextTid);
      if (history.names.length === 0) history.names.push({ ts: event.ts, name: event.nextComm, how: "seen" });
    }
  }
  return histories;
}

/** The name of a thread at time [ts]: the last name entry at or before it, else the first. */
export function nameAt(history: ThreadHistory | undefined, ts: number): string {
  if (!history || history.names.length === 0) return "?";
  let name = history.names[0].name;
  for (const entry of history.names) {
    if (entry.ts <= ts) name = entry.name;
  }
  return name;
}

/**
 * The threads of one process: the threads [known] (the tids the /proc snapshot lists), and every
 * thread that a thread of the process created, found from the creation events, including threads that
 * ended before the snapshot.
 */
export function processThreads(trace: SchedTrace, known: Iterable<number>): Set<number> {
  const tids = new Set(known);
  let grew = true;
  while (grew) {
    grew = false;
    for (const event of trace.events) {
      if (event.kind === "newtask" && tids.has(event.creatorTid) && !tids.has(event.tid)) {
        tids.add(event.tid);
        grew = true;
      }
    }
  }
  return tids;
}

/** The pids whose command line is [name] or ends with "/name". */
export function pidsNamed(trace: SchedTrace, name: string): Set<number> {
  const pids = new Set<number>();
  for (const [pid, command] of trace.processName) {
    if (command === name || command.endsWith(`/${name}`)) pids.add(pid);
  }
  return pids;
}

// ---- /proc and /sys snapshots ----

export type ProcessSnapshot = { name: string; pid: number; threads: Map<number, { comm: string; ticks: number }> };
export type PolicySnapshot = { name: string; cpus: number[]; timeInState: Map<number, number> };
export type Snapshot = {
  uptimeS: number;
  /** Per CPU: busy and total ticks of /proc/stat. */
  cpuTicks: Map<number, { busy: number; total: number }>;
  policies: PolicySnapshot[];
  processes: ProcessSnapshot[];
};

/** Clock ticks of /proc are 10 ms (USER_HZ is 100 on Android). */
export const TICK_MS = 10;

function parseThreadStat(line: string): { tid: number; comm: string; ticks: number } | null {
  const found = /^(\d+) \((.*)\) (.*)$/.exec(line);
  if (!found) return null;
  // After the name: state, ppid, pgrp, session, tty_nr, tpgid, flags, minflt, cminflt, majflt, cmajflt, utime, stime.
  const rest = found[3].split(" ");
  const utime = Number(rest[11]);
  const stime = Number(rest[12]);
  if (!Number.isFinite(utime) || !Number.isFinite(stime)) return null;
  return { tid: Number(found[1]), comm: found[2], ticks: utime + stime };
}

/** Reads a `arm-NN-cpu-before.txt` or `-after.txt` file. Lines that do not parse are skipped. */
export function parseSnapshot(text: string): Snapshot {
  const snapshot: Snapshot = { uptimeS: 0, cpuTicks: new Map(), policies: [], processes: [] };
  let section = "";
  for (const line of text.split("\n")) {
    if (line.startsWith("## ")) {
      section = line.slice(3).split(" ")[0];
      const words = line.slice(3).split(" ");
      if (section === "policy") {
        const related = /related=(.*)$/.exec(line)?.[1] ?? "";
        snapshot.policies.push({ name: words[1], cpus: related.split(" ").filter(Boolean).map(Number), timeInState: new Map() });
      } else if (section === "proc") {
        snapshot.processes.push({ name: words[1], pid: Number(words[2]), threads: new Map() });
      }
      continue;
    }
    if (section === "uptime" && snapshot.uptimeS === 0) snapshot.uptimeS = Number(line.split(" ")[0]) || 0;
    else if (section === "stat") addStatLine(snapshot, line);
    else if (section === "policy") addTimeInState(snapshot, line);
    else if (section === "proc") addThread(snapshot, line);
  }
  return snapshot;
}

function addStatLine(snapshot: Snapshot, line: string): void {
  const found = /^cpu(\d+) (.*)$/.exec(line);
  if (!found) return;
  // user nice system idle iowait irq softirq steal
  const fields = found[2].split(/\s+/).map(Number);
  const total = fields.slice(0, 8).reduce((a, b) => a + (b || 0), 0);
  const idle = (fields[3] || 0) + (fields[4] || 0);
  snapshot.cpuTicks.set(Number(found[1]), { busy: total - idle, total });
}

function addTimeInState(snapshot: Snapshot, line: string): void {
  const found = /^(\d+) (\d+)$/.exec(line.trim());
  const policy = snapshot.policies[snapshot.policies.length - 1];
  if (found && policy) policy.timeInState.set(Number(found[1]), Number(found[2]));
}

function addThread(snapshot: Snapshot, line: string): void {
  const parsed = parseThreadStat(line);
  const process = snapshot.processes[snapshot.processes.length - 1];
  if (parsed && process) process.threads.set(parsed.tid, { comm: parsed.comm, ticks: parsed.ticks });
}

export type ThreadDelta = { tid: number; comm: string; ms: number };

/** CPU time in ms of each thread of the processes named [name] between two snapshots, largest first. */
export function threadDeltas(before: Snapshot, after: Snapshot, name: string): ThreadDelta[] {
  const earlier = new Map<number, number>();
  for (const process of before.processes.filter((p) => p.name === name)) {
    for (const [tid, thread] of process.threads) earlier.set(tid, thread.ticks);
  }
  const deltas: ThreadDelta[] = [];
  for (const process of after.processes.filter((p) => p.name === name)) {
    for (const [tid, thread] of process.threads) {
      deltas.push({ tid, comm: thread.comm, ms: Math.max(0, thread.ticks - (earlier.get(tid) ?? 0)) * TICK_MS });
    }
  }
  return deltas.sort((a, b) => b.ms - a.ms);
}

/** The share of ticks each CPU was busy between two snapshots, 0 to 1. */
export function cpuBusy(before: Snapshot, after: Snapshot): Map<number, number> {
  const busy = new Map<number, number>();
  for (const [cpu, now] of after.cpuTicks) {
    const then = before.cpuTicks.get(cpu);
    if (!then || now.total === then.total) continue;
    busy.set(cpu, (now.busy - then.busy) / (now.total - then.total));
  }
  return busy;
}

/** Per policy: the time-weighted average frequency in MHz between two snapshots, and the cpus of the policy. */
export function policyAverages(before: Snapshot, after: Snapshot): Array<{ name: string; cpus: number[]; mhz: number | null }> {
  return after.policies.map((policy) => {
    const earlier = before.policies.find((p) => p.name === policy.name)?.timeInState;
    let weighted = 0;
    let time = 0;
    for (const [khz, ticks] of policy.timeInState) {
      const delta = Math.max(0, ticks - (earlier?.get(khz) ?? 0));
      weighted += delta * khz;
      time += delta;
    }
    return { name: policy.name, cpus: policy.cpus, mhz: time === 0 ? null : weighted / time / 1000 };
  });
}

/** The cluster index of each CPU and the cluster names, from the policies' `related_cpus`; ordered by first CPU. */
export function clustersOf(policies: PolicySnapshot[]): { clusterOf: (cpu: number) => number; names: string[] } {
  const sorted = [...policies].filter((p) => p.cpus.length > 0).sort((a, b) => Math.min(...a.cpus) - Math.min(...b.cpus));
  if (sorted.length === 0) {
    // The Pixel 8: CPUs 0 to 3 little, 4 to 7 mid, 8 big.
    return { clusterOf: (cpu) => (cpu < 4 ? 0 : cpu < 8 ? 1 : 2), names: ["little", "mid", "big"] };
  }
  const names = sorted.length === 3 ? ["little", "mid", "big"] : sorted.map((_, i) => `cluster${i}`);
  return { clusterOf: (cpu) => Math.max(0, sorted.findIndex((p) => p.cpus.includes(cpu))), names };
}
