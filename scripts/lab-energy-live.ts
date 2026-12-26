// Reader for probe 12 of scripts/lab-energy.sh, the Live Updates measure (design
// 2026-12-03-live-updates-plugin.md section 12), for one round: one trace holding one Start tap and
// one Advance tap of an app. Probe 10 showed what a user build's trace holds: binder transactions
// with the process list, the notification service's own AIDL slice in system_server, and
// scheduling; not input events, and not the app's own client-side AIDL slice. So each tap's time is
// a marker the test process writes right before it injects the tap, and the post's time is the
// start of system_server's `enqueueNotificationWithTag` server slice. Per update, five readings,
// each a value or the reason it is missing (never 0):
//  1. latencyMs: marker to the start of the app's post slice (the trace's clock, ns / 1e6);
//     clockLatencyMs is the same from the test's own `elapsedRealtimeNanos` stamp (`tapNs`, taken
//     just before the marker, on the clock the trace uses: refused when a bundle names another ftrace
//     clock), a separate reading; when the marker is
//     missing the stamp also starts the CPU and call windows (`anchor` says which one a reading
//     used) and latencyMs stays missing;
//  2. cpuMs: CPU time of the app's threads (sched_switch, with the process list and the
//     `task_newtask` events for threads made in the trace) from the marker to 1 s after the post;
//     missing when the trace holds no sched_switch event, lost events, none of the app's threads,
//     a CPU with no event before the window starts, or ends before the window does;
//  3. serviceCalls: the app's calls into the notification service in that window: calls to
//     system_server whose handling thread ran an `INotificationManager` server slice, so the
//     accessibility connection's and other services' traffic is left out; enqueueCalls is the part
//     that ran the `enqueueNotificationWithTag` slice.
// A call is tied to the app by the reply: the handling thread closes its slice and then writes a
// binder reply whose `to_proc` is the app's pid (seen in the Test Lab Pixel's trace of probe 10). A
// post answered to another process is not the app's. Perfetto field numbers as in
// lab-energy-sources.ts (FtraceEvent: timestamp 1, pid 2, print 3, binder_transaction 50,
// task_newtask 235).
import { bytesOf, clustersOf, parseSched, pidsNamed, threadUsage, type SchedTrace } from "./lab-energy-cpu.ts";
import { firstNumber, firstText, median, readFields } from "./lab-energy-report.ts";
import { tgidsWithNewTasks, type NewTask } from "./lab-energy-sources.ts";

/** The slice names the test writes right before it injects a tap (`ProbeTwelve.kt` has the same two). */
export const MARKER_START = "fb_tap_start";
export const MARKER_ADVANCE = "fb_tap_advance";

const SERVICE = "system_server";
const SERVICE_SLICES = "AIDL::java::INotificationManager::";
const POST_METHOD = "enqueueNotificationWithTag";
/** The window of CPU time and calls ends this long after the post. */
const AFTER_POST_NS = 1e9;
/** An Advance counts only when it is tapped at least this long after the last post (design section 12). */
const QUIET_BEFORE_ADVANCE_NS = 2e9;
const NS_PER_MS = 1e6;
/** FtraceEventBundle: cpu = 1, lost_events = 3, ftrace_clock = 5 (omitted for the boot clock, per lab-energy-cpu.ts). */
const BUNDLE_CPU_FIELD = 1;
const BUNDLE_LOST_EVENTS_FIELD = 3;
const BUNDLE_CLOCK_FIELD = 5;
/** TaskNewtaskFtraceEvent.clone_flags. */
const CLONE_FLAGS_FIELD = 3;

export type Measure = { value: number } | { missing: string };

/** What a tap's time came from: its marker in the trace, or the test's own clock stamp when the marker is missing. */
export type Anchor = "marker" | "clock stamp";

export type UpdateReading = {
  /** Null when neither the marker nor a stamp gave the tap's time. */
  anchor: Anchor | null;
  latencyMs: Measure;
  clockLatencyMs: Measure;
  cpuMs: Measure;
  serviceCalls: Measure;
  enqueueCalls: Measure;
};
export type RoundReading = { start: UpdateReading; advance: UpdateReading };
export type RoundOptions = {
  /** Pids the probe recorded for the app, besides the process list's. */
  appPids?: number[];
  /** The test's own `elapsedRealtimeNanos` just before each tap. */
  tapNs?: { start?: number; advance?: number };
};

type Print = { ts: number; tid: number; buf: string };
type Reply = { ts: number; tid: number; toProc: number };
/** What the ftrace bundles say about the trace: the CPUs they cover, lost events, and a clock other than boot. */
type Bundles = { cpus: Set<number>; lostEvents: boolean; nonBootClock: boolean };
type Collected = { prints: Print[]; replies: Reply[]; newTasks: NewTask[]; bundles: Bundles };
/** An app call into system_server that a handling thread answered: its slice's name and begin. */
type AppCall = { ts: number; name: string };
type Markers = { start: number | null; advance: number | null };

function collectFtrace(trace: Uint8Array): Collected {
  const bundles: Bundles = { cpus: new Set(), lostEvents: false, nonBootClock: false };
  const collected: Collected = { prints: [], replies: [], newTasks: [], bundles };
  for (const packet of readFields(trace)) {
    if (packet.field !== 1 || typeof packet.value === "number") continue;
    const bundle = bytesOf(readFields(packet.value), 1);
    if (!bundle) continue;
    const bundleFields = readFields(bundle);
    bundles.cpus.add(firstNumber(bundleFields, BUNDLE_CPU_FIELD));
    if (firstNumber(bundleFields, BUNDLE_LOST_EVENTS_FIELD) !== 0) bundles.lostEvents = true;
    if (firstNumber(bundleFields, BUNDLE_CLOCK_FIELD) !== 0) bundles.nonBootClock = true;
    for (const entry of bundleFields) {
      if (entry.field !== 2 || typeof entry.value === "number") continue;
      const event = readFields(entry.value);
      const ts = firstNumber(event, 1);
      const tid = firstNumber(event, 2);
      const print = bytesOf(event, 3);
      const binder = bytesOf(event, 50);
      const newTask = bytesOf(event, 235);
      if (print) collected.prints.push({ ts, tid, buf: firstText(readFields(print), 2) });
      if (binder) {
        const fields = readFields(binder);
        if (firstNumber(fields, 5) !== 0) collected.replies.push({ ts, tid, toProc: firstNumber(fields, 3) });
      }
      if (newTask) {
        const fields = readFields(newTask);
        collected.newTasks.push({ ts, creator: tid, tid: firstNumber(fields, 1), flags: firstNumber(fields, CLONE_FLAGS_FIELD) });
      }
    }
  }
  return collected;
}

type OpenSlice = { name: string; ts: number; tgid: number };

/**
 * Walks the slices and replies in time order. Returns the markers (the first of each name) and the
 * app's calls into system_server: a reply to the app that follows a top-level slice the same thread
 * closed in system_server, once per slice.
 */
function walkTimeline(collected: Collected, appPids: Set<number>, servicePids: Set<number>): { markers: Markers; calls: AppCall[] } {
  const markers: Markers = { start: null, advance: null };
  const calls: AppCall[] = [];
  const stacks = new Map<number, OpenSlice[]>();
  const closed = new Map<number, OpenSlice>();
  type Item = { ts: number; tid: number; print?: Print; reply?: Reply };
  const items: Item[] = [
    ...collected.prints.map((print): Item => ({ ts: print.ts, tid: print.tid, print })),
    ...collected.replies.map((reply): Item => ({ ts: reply.ts, tid: reply.tid, reply })),
  ].sort((a, b) => a.ts - b.ts);
  for (const item of items) {
    if (item.reply) {
      const slice = closed.get(item.tid);
      closed.delete(item.tid);
      if (slice && servicePids.has(slice.tgid) && appPids.has(item.reply.toProc)) calls.push({ ts: slice.ts, name: slice.name });
      continue;
    }
    const parts = (item.print?.buf ?? "").trim().split("|");
    const stack = stacks.get(item.tid) ?? [];
    stacks.set(item.tid, stack);
    if (parts[0] === "B") {
      const name = parts.slice(2).join("|");
      if (name === MARKER_START && markers.start === null) markers.start = item.ts;
      if (name === MARKER_ADVANCE && markers.advance === null) markers.advance = item.ts;
      stack.push({ name, ts: item.ts, tgid: Number(parts[1]) });
    } else if (parts[0] === "E") {
      const slice = stack.pop();
      if (slice && stack.length === 0) closed.set(item.tid, slice);
    }
  }
  return { markers, calls };
}

const missing = (why: string): Measure => ({ missing: why });
const value = (n: number): Measure => ({ value: n });
const allMissing = (why: string): UpdateReading => ({
  anchor: null, latencyMs: missing(why), clockLatencyMs: missing(why), cpuMs: missing(why), serviceCalls: missing(why), enqueueCalls: missing(why),
});

type Round = {
  markers: Markers;
  calls: AppCall[];
  servicePids: Set<number>;
  /** The app's CPU time inside a window in ms, or why it is unknown. */
  cpuOfApp: (startNs: number, endNs: number) => Measure;
  /** Why the test's clock stamp cannot be compared with the trace's times; null when it can. */
  stampRefusal: string | null;
};

/** The first post by the app at or after `from` and before `before`, or null. */
function postIn(round: Round, from: number, before: number): AppCall | null {
  return round.calls.find((c) => c.name.includes(POST_METHOD) && c.ts >= from && c.ts < before) ?? null;
}

/** Why the Advance cannot count: it was tapped under 2 s after the app's last post. Null when it can. */
function tooSoonAfterPost(round: Round, advanceAt: number): string | null {
  const earlier = round.calls.filter((c) => c.name.includes(POST_METHOD) && c.ts < advanceAt);
  if (earlier.length === 0) return null;
  const gap = advanceAt - Math.max(...earlier.map((c) => c.ts));
  return gap < QUIET_BEFORE_ADVANCE_NS ? `Advance tapped ${Math.round(gap / NS_PER_MS)} ms after the last post, under 2 s` : null;
}

function windowReadings(round: Round, from: number, post: AppCall): Pick<UpdateReading, "cpuMs" | "serviceCalls" | "enqueueCalls"> {
  const end = post.ts + AFTER_POST_NS;
  const inWindow = round.calls.filter((c) => c.ts >= from && c.ts <= end && c.name.startsWith(SERVICE_SLICES));
  const calls = {
    serviceCalls: value(inWindow.length),
    enqueueCalls: value(inWindow.filter((c) => c.name.includes(POST_METHOD)).length),
  };
  return { ...calls, cpuMs: round.cpuOfApp(from, end) };
}

/**
 * One update. `markerAt` is the marker's time in the trace, `tapNs` the test's clock stamp (the same
 * clock). The marker gives `latencyMs`; when it is missing the stamp gives `clockLatencyMs` and
 * starts the CPU and call windows, so a run whose markers did not arrive still reads measures 3 and 4.
 */
function readUpdate(round: Round, markerAt: number | null, before: number, tapNs: number | undefined, quiet: string | null): UpdateReading {
  if (round.servicePids.size === 0) return allMissing(`${SERVICE} is not in the process list`);
  const stamp = round.stampRefusal === null ? tapNs : undefined;
  const anchor: Anchor | null = markerAt !== null ? "marker" : stamp !== undefined ? "clock stamp" : null;
  const from = markerAt ?? stamp;
  if (anchor === null || from === undefined) {
    return allMissing(round.stampRefusal !== null && tapNs !== undefined ? `marker missing, and the stamp is refused: ${round.stampRefusal}` : "marker missing");
  }
  if (quiet !== null) return allMissing(quiet);
  const post = postIn(round, from, before);
  if (!post) return allMissing(`no ${POST_METHOD} slice in ${SERVICE} answered to the app after the tap`);
  return {
    anchor,
    latencyMs: markerAt === null ? missing("marker missing") : value((post.ts - markerAt) / NS_PER_MS),
    clockLatencyMs: stamp !== undefined ? value((post.ts - stamp) / NS_PER_MS) : missing(round.stampRefusal ?? "no clock stamp"),
    ...windowReadings(round, from, post),
  };
}

/** The first sched_switch time of each CPU, from the trace's events. */
function firstSwitchOfEachCpu(sched: SchedTrace): Map<number, number> {
  const first = new Map<number, number>();
  for (const event of sched.events) {
    if (event.kind === "switch" && !first.has(event.cpu)) first.set(event.cpu, event.ts);
  }
  return first;
}

/**
 * The CPU time of the app's threads inside a window, in ms. It is unknown, not 0, when the trace
 * holds no sched_switch event, lost events, none of the app's threads (the process list does not
 * name them), a CPU with no event before the window starts (what it ran then is not known), or
 * ends before the window does. A thread whose tid is an app pid is the app's main thread.
 */
function appCpu(trace: Uint8Array, collected: Collected, appPids: Set<number>): (startNs: number, endNs: number) => Measure {
  const sched = parseSched(trace);
  const tgidOf = tgidsWithNewTasks(sched.tgidOf, collected.newTasks);
  const appOf = (tid: number) => tgidOf.get(tid) ?? (appPids.has(tid) ? tid : -1);
  const firstSwitch = firstSwitchOfEachCpu(sched);
  const { clusterOf } = clustersOf([]);
  const known = [...tgidOf.values()].some((tgid) => appPids.has(tgid));
  return (startNs, endNs) => {
    if (firstSwitch.size === 0) return missing("the trace holds no sched_switch event");
    if (collected.bundles.lostEvents) return missing("the trace lost events (the kernel's ftrace buffer overran)");
    if (!known) return missing("the app's threads are not in the process list");
    const blind = [...collected.bundles.cpus].filter((cpu) => (firstSwitch.get(cpu) ?? Infinity) > startNs).sort((a, b) => a - b);
    if (blind.length > 0) return missing(`CPU ${blind[0]} has no scheduling event before the window starts`);
    if (sched.lastTs < endNs) return missing("the trace ends before the window (1 s after the post) does");
    let ns = 0;
    for (const usage of threadUsage(sched, startNs, endNs, clusterOf, 3).values()) {
      if (appPids.has(appOf(usage.tid))) ns += usage.ns;
    }
    return value(ns / NS_PER_MS);
  };
}

/** The readings of one round's trace for the app `appName` (its process is found by command line). */
export function readLiveRound(trace: Uint8Array, appName: string, options: RoundOptions = {}): RoundReading {
  const sched = parseSched(trace);
  const appPids = new Set([...pidsNamed(sched, appName), ...(options.appPids ?? [])]);
  const servicePids = pidsNamed(sched, SERVICE);
  const collected = collectFtrace(trace);
  const { markers, calls } = walkTimeline(collected, appPids, servicePids);
  const stampRefusal = collected.bundles.nonBootClock ? "the trace's ftrace clock is not the boot clock" : null;
  const round: Round = { markers, calls, servicePids, cpuOfApp: appCpu(trace, collected, appPids), stampRefusal };
  const stamps = stampRefusal === null ? options.tapNs : undefined;
  const startAt = markers.start ?? stamps?.start ?? null;
  const advanceAt = markers.advance ?? stamps?.advance ?? null;
  const startBefore = advanceAt !== null && startAt !== null && advanceAt > startAt ? advanceAt : Infinity;
  const quiet = advanceAt === null ? null : tooSoonAfterPost(round, advanceAt);
  return {
    start: readUpdate(round, markers.start, startBefore, options.tapNs?.start, null),
    advance: readUpdate(round, markers.advance, Infinity, options.tapNs?.advance, quiet),
  };
}

/**
 * The p-th percentile (0 to 1) of ascending values, interpolated between the two nearest ranks at
 * position p * (n - 1) (the method NumPy calls linear), so the median of 4 values is the mean of the middle two.
 */
export function percentile(ascending: number[], p: number): number {
  const at = p * (ascending.length - 1);
  const low = Math.floor(at);
  const high = Math.ceil(at);
  return ascending[low] + (ascending[high] - ascending[low]) * (at - low);
}

export type Summary = { n: number; median: number; p90: number; min: number; max: number };

/** The median, the 90th percentile and the range of the values; null when there are none. */
export function summarize(values: number[]): Summary | null {
  if (values.length === 0) return null;
  const ascending = [...values].sort((a, b) => a - b);
  return { n: values.length, median: median(values), p90: percentile(ascending, 0.9), min: ascending[0], max: ascending[ascending.length - 1] };
}
