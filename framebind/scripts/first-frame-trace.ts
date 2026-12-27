// Reader of a Perfetto trace recorded across `compare.sh run page:transition` (plan
// docs/plans/2026-12-08-first-frame-latency.md, M3): for each burst of each app, the first frames'
// presents chained to the vsync callback, the doFrame and the queued buffer that made them, the
// scheduling of the app's main and render threads, the CPU and GPU clocks, the input, and
// SurfaceFlinger's display-mode switch around the burst.
//
// Usage: bun scripts/first-frame-trace.ts <trace> <gallery frames.tsv> [<compose frames.tsv>]
//   The frames files are compare.sh's `<raw>-frames-<invocation>-<app>-run<N>.tsv`.
//
// The file is read one packet at a time through a fixed buffer (two passes: the first finds the
// apps' processes and threads, the second keeps only their events), so the trace is never held in
// memory whole.
//
// A gallery drawn from the NDK vsync callback (Android 13 and later, D-PERF-11) has almost no
// `Choreographer#doFrame` slices, so its frames have no vsync id, vsync time or expected present
// time. They are placed from the render thread's queue events and SurfaceFlinger's display frames
// alone, and SurfaceFlinger's `not current desiredPresentTime: <ns> expectedPresentTime: <ns>`
// slice, written each time it holds a buffer for its wanted present time, says whether and for how
// long it held each frame. Early presents are then not measurable and are printed as such.
//
// Android delivers a finger's moves in Java's choreographer, and the NDK callback is another
// choreographer's of the same thread, first or second in a vsync by chance. `moves` counts the
// vsyncs of a burst's drag that delivered a move and `drawn_in_vsync` those whose frame showed it: a
// frame that ran after the move and queued within a refresh. The others were drawn a vsync late.
//
// Perfetto field numbers (published protos, as in lab-energy-cpu.ts and lab-energy-sources.ts):
//   Trace.packet = 1. TracePacket: ftrace_events = 1, process_tree = 2, clock_snapshot = 6,
//     timestamp = 8, frame_timeline_event = 76.
//   ClockSnapshot.clocks = 1 (Clock: clock_id = 1, timestamp = 2); builtin clock ids MONOTONIC = 3,
//     BOOTTIME = 6. The ftrace timestamps are the boot clock; compare.sh's presents are monotonic.
//   FrameTimelineEvent: actual_display_frame_start = 2 (cookie = 1, present_type = 4), frame_end = 5
//     (cookie = 1); the end of an actual display frame is its present.
//   FtraceEvent: timestamp = 1, pid = 2 (the thread that wrote it), print = 3 (buf = 2),
//     sched_switch = 4, cpu_frequency = 11 (state kHz = 1, cpu_id = 2), sched_waking = 20 (comm = 1,
//     pid = 2, target_cpu = 5). gpu_frequency = 332 (gpu_id = 1, state kHz = 2): read from the
//     M3 trace, the only event of that shape, with power/gpu_frequency in its config.
//   An atrace print is `B|<tgid>|<name>`, `E|<tgid>`, `C|<tgid>|<name>|<value>` or `I|<tgid>|<name>`.
import { closeSync, fstatSync, openSync, readFileSync, readSync } from "node:fs";
import { bytesOf } from "./lab-energy-cpu.ts";
import { type Fields, firstNumber, firstText, readFields } from "./lab-energy-report.ts";

const MS = 1e6;
const CLOCK_MONOTONIC = 3;
const CLOCK_BOOTTIME = 6;
/** Comm names hold at most 15 bytes: a main thread is named by its package's last 15. */
const COMM_BYTES = 15;

export type AppSpec = { label: string; pkg: string; renderComm: string };
export const APPS: AppSpec[] = [
  { label: "gallery", pkg: "dev.framebind.gallery", renderComm: "framebind-rende" },
  { label: "compose", pkg: "dev.framebind.composetwin", renderComm: "RenderThread" },
];

export type Point = [number, number];
export type Slice = { start: number; end: number };
export type IdSlice = Slice & { id: number };
export type Run = { start: number; end: number; cpu: number };
export type Wake = { ts: number; targetCpu: number };
export type Input = { ts: number; action: "down" | "up" | "key" | "key-up" };

export type AppTrace = {
  label: string; pkg: string; pid: number; mainTid: number; renderTid: number | null;
  onVsync: IdSlice[]; doFrame: IdSlice[]; queues: Slice[];
  /** Starts of the NDK's vsync callbacks (`AChoreographer_vsyncCallback`) on the main thread. */
  ndkVsync: number[];
  /** Starts of the main thread's `dispatchInputEvent MotionEvent MOVE` slices. */
  moves: number[];
  /** HWUI's `DrawFrames <vsync id>` slices on the render thread (the twin's; the gallery writes none). */
  drawFrames: IdSlice[];
  /** The `RenderRate` counter the app's Choreographer writes with each vsync. */
  renderRate: Point[];
  /** Starts of `ViewRootImpl#setFrameRateCategory` slices. */
  hints: number[];
  inputs: Input[];
  wakes: Map<number, Wake[]>;
  runs: Map<number, Run[]>;
};

export type SfTimeline = {
  touchBoost: number[]; periodConfirmed: number[]; finalize: number[];
  renderRate: Point[]; activeModeFps: Point[];
  /** `schedule nextVsyncTime-app` prints: the app vsync SurfaceFlinger aims at, monotonic ns. */
  appSchedule: Array<{ ts: number; vsyncNs: number; wakeNs: number }>;
  /** Per vsync id, the expected presentation time its `postEvent` print names, monotonic ns. */
  expectedPresent: Map<number, number>;
  /**
   * `not current desiredPresentTime` slices: SurfaceFlinger held a buffer that wanted a later present
   * time than the composition's. `ts` is the boot clock, the two times are monotonic ns.
   */
  holds: Array<{ ts: number; wantedNs: number; expectedNs: number }>;
};

export type FrameTrace = {
  /** Boot clock minus monotonic clock, the median over the snapshots; null with none. */
  clockOffsetNs: number | null;
  clockSpreadNs: number;
  cpuKhz: Map<number, Point[]>;
  maxKhz: Map<number, number>;
  gpuKhz: Point[];
  sf: SfTimeline;
  displayPresents: Array<{ ts: number; presentType: number }>;
  apps: Map<string, AppTrace>;
};

// ---- packets ----

function varintAt(bytes: Uint8Array, start: number): [number, number] {
  let value = 0;
  let scale = 1;
  let at = start;
  for (;;) {
    const byte = bytes[at++];
    if (byte === undefined) throw new Error("trace ends inside a varint");
    value += (byte & 0x7f) * scale;
    if (byte < 0x80) return [value, at];
    scale *= 128;
  }
}

/** The packets (Trace field 1) of a trace held in memory. */
export function* packetsOf(trace: Uint8Array): Generator<Uint8Array> {
  let at = 0;
  while (at < trace.length) {
    const [key, afterKey] = varintAt(trace, at);
    const wire = key % 8;
    if (wire === 0) {
      at = varintAt(trace, afterKey)[1];
      continue;
    }
    if (wire !== 2) throw new Error(`unsupported wire type ${wire} at the top of the trace`);
    const [length, start] = varintAt(trace, afterKey);
    if (start + length > trace.length) throw new Error("trace ends inside a packet");
    if (Math.floor(key / 8) === 1) yield trace.subarray(start, start + length);
    at = start + length;
  }
}

/**
 * The packets of a trace file, read through one buffer of [chunkBytes] (grown only for a packet
 * longer than it). Each packet is a copy, so it stays valid after the buffer moves on.
 */
export function* filePackets(path: string, chunkBytes = 16 << 20): Generator<Uint8Array> {
  const fd = openSync(path, "r");
  try {
    const size = fstatSync(fd).size;
    let buffer = new Uint8Array(chunkBytes);
    let bufferStart = 0;
    let bufferLength = 0;
    const load = (pos: number, need: number) => {
      if (pos + need > size) throw new Error("trace ends inside a packet");
      if (pos >= bufferStart && pos + need <= bufferStart + bufferLength) return;
      if (need > buffer.length) buffer = new Uint8Array(need);
      bufferStart = pos;
      bufferLength = 0;
      const want = Math.min(buffer.length, size - pos);
      while (bufferLength < want) {
        const read = readSync(fd, buffer, bufferLength, want - bufferLength, pos + bufferLength);
        if (read === 0) throw new Error("trace file shrank while read");
        bufferLength += read;
      }
    };
    let pos = 0;
    while (pos < size) {
      load(pos, Math.min(20, size - pos));
      const view = buffer.subarray(0, bufferLength);
      const [key, afterKey] = varintAt(view, pos - bufferStart);
      const wire = key % 8;
      if (wire === 0) {
        pos = bufferStart + varintAt(view, afterKey)[1];
        continue;
      }
      if (wire !== 2) throw new Error(`unsupported wire type ${wire} at the top of the trace`);
      const [length, start] = varintAt(view, afterKey);
      const dataPos = bufferStart + start;
      load(dataPos, length);
      if (Math.floor(key / 8) === 1) yield buffer.slice(dataPos - bufferStart, dataPos - bufferStart + length);
      pos = dataPos + length;
    }
  } finally {
    closeSync(fd);
  }
}

// ---- pass 1: the processes and threads ----

type Census = { cmdline: Map<number, string>; switchesOf: Map<number, number>; commOf: Map<number, string>; tgidOfWriter: Map<number, number> };

function* ftraceEvents(packet: Fields): Generator<{ cpu: number; event: Fields }> {
  const bundle = bytesOf(packet, 1);
  if (!bundle) return;
  const fields = readFields(bundle);
  const cpu = firstNumber(fields, 1);
  for (const entry of fields) {
    if (entry.field === 2 && typeof entry.value !== "number") yield { cpu, event: readFields(entry.value) };
  }
}

function printTgid(buf: string): number | null {
  const second = buf.indexOf("|", 2);
  const tgid = Number(buf.slice(2, second < 0 ? undefined : second).trim());
  return buf[1] === "|" && Number.isInteger(tgid) && tgid > 0 ? tgid : null;
}

function takeCensus(packets: Iterable<Uint8Array>): Census {
  const census: Census = { cmdline: new Map(), switchesOf: new Map(), commOf: new Map(), tgidOfWriter: new Map() };
  for (const bytes of packets) {
    const packet = readFields(bytes);
    const tree = bytesOf(packet, 2);
    if (tree) {
      for (const entry of readFields(tree)) {
        if (entry.field === 1 && typeof entry.value !== "number") {
          const f = readFields(entry.value);
          census.cmdline.set(firstNumber(f, 1), firstText(f, 3));
        }
      }
    }
    for (const { event } of ftraceEvents(packet)) {
      const sw = bytesOf(event, 4);
      if (sw) {
        const f = readFields(sw);
        const next = firstNumber(f, 6);
        census.switchesOf.set(next, (census.switchesOf.get(next) ?? 0) + 1);
        census.commOf.set(next, firstText(f, 5));
      }
      const print = bytesOf(event, 3);
      if (print) {
        const tgid = printTgid(firstText(readFields(print), 2));
        if (tgid !== null) census.tgidOfWriter.set(firstNumber(event, 2), tgid);
      }
    }
  }
  return census;
}

const mostSwitched = (census: Census, tids: number[]) =>
  tids.reduce<number | null>((best, tid) => (best === null || (census.switchesOf.get(tid) ?? 0) > (census.switchesOf.get(best) ?? 0) ? tid : best), null);

function findApp(census: Census, spec: AppSpec): { pid: number; renderTid: number | null } | null {
  const byCmdline = [...census.cmdline].filter(([, c]) => c === spec.pkg).map(([pid]) => pid);
  const tail = spec.pkg.slice(-COMM_BYTES);
  const byComm = [...census.commOf].filter(([tid, c]) => c === tail && census.tgidOfWriter.get(tid) === tid).map(([tid]) => tid);
  const pid = mostSwitched(census, [...new Set([...byCmdline, ...byComm])]);
  if (pid === null) return null;
  const renders = [...census.commOf].filter(([tid, c]) => c === spec.renderComm && census.tgidOfWriter.get(tid) === pid).map(([tid]) => tid);
  return { pid, renderTid: mostSwitched(census, renders) };
}

// ---- pass 2: the events ----

type RawPrint = { ts: number; tid: number; buf: string };
type Collected = {
  trace: FrameTrace;
  prints: Map<string, RawPrint[]>;
  switches: Map<string, Array<{ ts: number; cpu: number; prev: number; next: number }>>;
  offsets: number[];
  displayStarts: Map<number, number>;
};
type Targets = { apps: AppTrace[]; sfPid: number | null; serverPid: number | null };

function appOfTid(targets: Targets, tid: number): AppTrace | undefined {
  return targets.apps.find((a) => a.mainTid === tid || a.renderTid === tid);
}

function readClock(bytes: Uint8Array, offsets: number[]): void {
  let boot: number | null = null;
  let mono: number | null = null;
  for (const entry of readFields(bytes)) {
    if (entry.field !== 1 || typeof entry.value === "number") continue;
    const f = readFields(entry.value);
    if (firstNumber(f, 1) === CLOCK_BOOTTIME) boot = firstNumber(f, 2);
    if (firstNumber(f, 1) === CLOCK_MONOTONIC) mono = firstNumber(f, 2);
  }
  if (boot !== null && mono !== null) offsets.push(boot - mono);
}

function readFrameTimeline(bytes: Uint8Array, ts: number, c: Collected): void {
  for (const entry of readFields(bytes)) {
    if (typeof entry.value === "number") continue;
    const f = readFields(entry.value);
    if (entry.field === 2) c.displayStarts.set(firstNumber(f, 1), firstNumber(f, 4));
    if (entry.field === 5) {
      const presentType = c.displayStarts.get(firstNumber(f, 1));
      if (presentType === undefined) continue;
      c.trace.displayPresents.push({ ts, presentType });
      c.displayStarts.delete(firstNumber(f, 1));
    }
  }
}

function readSurfaceFlinger(ts: number, buf: string, sf: SfTimeline): void {
  const parts = buf.split("|");
  const name = parts.slice(2).join("|");
  if (parts[0] === "C" && parts[2]?.startsWith("ActiveModeFps")) sf.activeModeFps.push([ts, Number(parts[3])]);
  if (parts[0] !== "B" && parts[0] !== "I") return;
  if (name.endsWith("(Touch Boost)")) sf.touchBoost.push(ts);
  else if (name.endsWith(": period confirmed")) sf.periodConfirmed.push(ts);
  else if (name.startsWith("finalizeDisplayModeChange")) sf.finalize.push(ts);
  const rate = /^setRenderRate ([\d.]+) Hz/.exec(name);
  if (rate) sf.renderRate.push([ts, Number(rate[1])]);
  const schedule = /^schedule nextVsyncTime-app = (\d+) nextWakeupTime = (\d+)/.exec(name);
  if (schedule) sf.appSchedule.push({ ts, vsyncNs: Number(schedule[1]), wakeNs: Number(schedule[2]) });
  const posted = /^postEvent: event=VSync\{.*expectedPresentationTime=(\d+)\}, vsyncId=(\d+)/.exec(name);
  if (posted) sf.expectedPresent.set(Number(posted[2]), Number(posted[1]));
  const held = /^not current desiredPresentTime: (\d+) expectedPresentTime: (\d+)/.exec(name);
  if (held) sf.holds.push({ ts, wantedNs: Number(held[1]), expectedNs: Number(held[2]) });
}

function readInput(ts: number, buf: string, apps: AppTrace[]): void {
  const found = /publish(Motion|Key)Event\(inputChannel=[^ ]+ ([^/]+)\/.*action=(DOWN|UP)/.exec(buf);
  if (!found) return;
  const app = apps.find((a) => a.pkg === found[2]);
  if (!app) return;
  const key = found[1] === "Key";
  const action = key ? (found[3] === "DOWN" ? "key" : "key-up") : found[3] === "DOWN" ? "down" : "up";
  app.inputs.push({ ts, action });
}

function readEvent(cpu: number, event: Fields, targets: Targets, c: Collected): void {
  const ts = firstNumber(event, 1);
  const writer = firstNumber(event, 2);
  const sw = bytesOf(event, 4);
  if (sw) {
    const f = readFields(sw);
    const prev = firstNumber(f, 2);
    const next = firstNumber(f, 6);
    for (const app of [appOfTid(targets, prev), appOfTid(targets, next)]) {
      if (app) c.switches.get(app.label)?.push({ ts, cpu, prev, next });
    }
    return;
  }
  const waking = bytesOf(event, 20);
  if (waking) {
    const f = readFields(waking);
    const tid = firstNumber(f, 2);
    appOfTid(targets, tid)?.wakes.get(tid)?.push({ ts, targetCpu: firstNumber(f, 5) });
    return;
  }
  const frequency = bytesOf(event, 11);
  if (frequency) {
    const f = readFields(frequency);
    const at = firstNumber(f, 2);
    const khz = firstNumber(f, 1);
    if (!c.trace.cpuKhz.has(at)) c.trace.cpuKhz.set(at, []);
    c.trace.cpuKhz.get(at)?.push([ts, khz]);
    c.trace.maxKhz.set(at, Math.max(c.trace.maxKhz.get(at) ?? 0, khz));
    return;
  }
  const gpu = bytesOf(event, 332);
  if (gpu) {
    c.trace.gpuKhz.push([ts, firstNumber(readFields(gpu), 2)]);
    return;
  }
  const print = bytesOf(event, 3);
  if (!print) return;
  const buf = firstText(readFields(print), 2);
  const tgid = printTgid(buf);
  const app = appOfTid(targets, writer);
  if (app && tgid === app.pid) c.prints.get(app.label)?.push({ ts, tid: writer, buf });
  else if (tgid !== null && tgid === targets.sfPid) readSurfaceFlinger(ts, buf, c.trace.sf);
  else if (tgid !== null && tgid === targets.serverPid) readInput(ts, buf, targets.apps);
}

function emptyTrace(): FrameTrace {
  return {
    clockOffsetNs: null, clockSpreadNs: 0, cpuKhz: new Map(), maxKhz: new Map(), gpuKhz: [],
    sf: { touchBoost: [], periodConfirmed: [], finalize: [], renderRate: [], activeModeFps: [], appSchedule: [], expectedPresent: new Map(), holds: [] },
    displayPresents: [], apps: new Map(),
  };
}

function pidNamed(census: Census, test: (cmdline: string) => boolean): number | null {
  return [...census.cmdline].find(([, c]) => test(c))?.[0] ?? null;
}

/** Reads a trace in two passes over [packets]: a census of processes and threads, then their events. */
export function readFrameTrace(packets: () => Iterable<Uint8Array>, specs: AppSpec[]): FrameTrace {
  const census = takeCensus(packets());
  const c: Collected = { trace: emptyTrace(), prints: new Map(), switches: new Map(), offsets: [], displayStarts: new Map() };
  const targets: Targets = {
    apps: [],
    sfPid: pidNamed(census, (cmd) => cmd === "surfaceflinger" || cmd.endsWith("/surfaceflinger")),
    serverPid: pidNamed(census, (cmd) => cmd === "system_server"),
  };
  for (const spec of specs) {
    const found = findApp(census, spec);
    if (!found) continue;
    const app: AppTrace = {
      label: spec.label, pkg: spec.pkg, pid: found.pid, mainTid: found.pid, renderTid: found.renderTid,
      onVsync: [], doFrame: [], queues: [], ndkVsync: [], moves: [], drawFrames: [], renderRate: [], hints: [], inputs: [], wakes: new Map(), runs: new Map(),
    };
    for (const tid of [app.mainTid, app.renderTid]) if (tid !== null) app.wakes.set(tid, []);
    targets.apps.push(app);
    c.trace.apps.set(spec.label, app);
    c.prints.set(spec.label, []);
    c.switches.set(spec.label, []);
  }
  for (const bytes of packets()) {
    const packet = readFields(bytes);
    const clock = bytesOf(packet, 6);
    if (clock) readClock(clock, c.offsets);
    const timeline = bytesOf(packet, 76);
    if (timeline) readFrameTimeline(timeline, firstNumber(packet, 8), c);
    for (const { cpu, event } of ftraceEvents(packet)) readEvent(cpu, event, targets, c);
  }
  finish(c, targets);
  return c.trace;
}

// ---- after the read: sort, pair slice ends, build runs ----

const byTs = <T extends { ts: number }>(a: T, b: T) => a.ts - b.ts;
const byFirst = (a: Point, b: Point) => a[0] - b[0];

function buildSlices(app: AppTrace, prints: RawPrint[]): void {
  const stacks = new Map<number, Array<{ name: string; ts: number }>>();
  for (const { ts, tid, buf } of [...prints].sort(byTs)) {
    const parts = buf.split("|");
    const stack = stacks.get(tid) ?? [];
    stacks.set(tid, stack);
    if (parts[0] === "C" && parts[2] === "RenderRate" && tid === app.mainTid) app.renderRate.push([ts, Number(parts[3])]);
    if (parts[0] === "B") {
      const name = parts.slice(2).join("|");
      stack.push({ name, ts });
      if (name.startsWith("ViewRootImpl#setFrameRateCategory")) app.hints.push(ts);
      if (name.startsWith("AChoreographer_vsyncCallback")) app.ndkVsync.push(ts);
      if (name.startsWith("dispatchInputEvent MotionEvent MOVE")) app.moves.push(ts);
    }
    if (parts[0] !== "E") continue;
    const open = stack.pop();
    if (!open) continue;
    const id = Number(open.name.split(" ")[1]);
    if (open.name.startsWith("Choreographer#onVsync ")) app.onVsync.push({ start: open.ts, end: ts, id });
    else if (open.name.startsWith("Choreographer#doFrame ")) app.doFrame.push({ start: open.ts, end: ts, id });
    else if (open.name.startsWith("DrawFrames ") && tid === app.renderTid) app.drawFrames.push({ start: open.ts, end: ts, id });
    else if (open.name === "queueBuffer" && tid === app.renderTid && !stack.some((s) => s.name === "queueBuffer")) {
      app.queues.push({ start: open.ts, end: ts });
    }
  }
  for (const list of [app.onVsync, app.doFrame, app.queues, app.drawFrames]) list.sort((a, b) => a.start - b.start);
}

function buildRuns(app: AppTrace, switches: Array<{ ts: number; cpu: number; prev: number; next: number }>): void {
  const open = new Map<number, { start: number; cpu: number }>();
  for (const tid of [app.mainTid, app.renderTid]) if (tid !== null) app.runs.set(tid, []);
  for (const s of [...switches].sort(byTs)) {
    const ending = open.get(s.prev);
    if (ending) {
      app.runs.get(s.prev)?.push({ start: ending.start, end: s.ts, cpu: ending.cpu });
      open.delete(s.prev);
    }
    if (app.runs.has(s.next)) open.set(s.next, { start: s.ts, cpu: s.cpu });
  }
  for (const [tid, run] of open) app.runs.get(tid)?.push({ start: run.start, end: Number.POSITIVE_INFINITY, cpu: run.cpu });
  for (const runs of app.runs.values()) runs.sort((a, b) => a.start - b.start);
}

function finish(c: Collected, targets: Targets): void {
  const sorted = [...c.offsets].sort((a, b) => a - b);
  c.trace.clockOffsetNs = sorted.length === 0 ? null : sorted[Math.floor((sorted.length - 1) / 2)];
  c.trace.clockSpreadNs = sorted.length === 0 ? 0 : sorted[sorted.length - 1] - sorted[0];
  for (const points of c.trace.cpuKhz.values()) points.sort(byFirst);
  c.trace.gpuKhz.sort(byFirst);
  c.trace.displayPresents.sort(byTs);
  const sf = c.trace.sf;
  for (const list of [sf.touchBoost, sf.periodConfirmed, sf.finalize]) list.sort((a, b) => a - b);
  for (const list of [sf.renderRate, sf.activeModeFps]) list.sort(byFirst);
  sf.appSchedule.sort(byTs);
  sf.holds.sort(byTs);
  for (const app of targets.apps) {
    buildSlices(app, c.prints.get(app.label) ?? []);
    buildRuns(app, c.switches.get(app.label) ?? []);
    for (const wakes of app.wakes.values()) wakes.sort(byTs);
    app.inputs.sort(byTs);
    app.hints.sort((a, b) => a - b);
    app.renderRate.sort(byFirst);
  }
}

// ---- the frames file and the analysis ----

export type TsvFrame = { burst: number; phase: string; frame: number; presentNs: number; periodNs: number };

/** compare.sh's per-frame file: burst, phase, frame, present_ns, interval_ns, period_ns, long, slow_start. */
export function parseFramesTsv(text: string): TsvFrame[] {
  return text.split("\n").slice(1).filter((line) => line.trim() !== "").map((line) => {
    const [burst, phase, frame, present, , period] = line.split("\t");
    return { burst: Number(burst), phase, frame: Number(frame), presentNs: Number(present), periodNs: Number(period) };
  });
}

export type ThreadRun = { wakeNs: number | null; runNs: number; cpu: number; khz: number | null; clusterMhz: number; runTimeNs: number };
/** One `not current desiredPresentTime` slice that is a frame's: boot clock. The hold is wanted minus expected. */
export type Hold = { atNs: number; wantedNs: number; expectedNs: number };
export type FrameReading = {
  frame: number; presentNs: number;
  /** The expected presentation time of the frame's vsync, boot clock; null when the trace has no such print. */
  expectedPresentNs: number | null;
  intervalNs: number | null; vsyncId: number | null;
  /** The vsync callback's start; null for a frame no `Choreographer#doFrame` slice chains to (the NDK callback's). */
  onVsyncNs: number | null;
  renderRate: number | null; queueEndNs: number; latencyNs: number; main: ThreadRun | null; render: ThreadRun | null; gpuKhz: number | null;
  /** The present minus the nearest display frame's present; null when none lies within half a period. */
  displayDeltaNs?: number | null;
  /** The times SurfaceFlinger held the frame for its wanted present time; null when the trace has no such slice. */
  holds?: Hold[] | null;
};
export type Cause = "vsync gap" | "app late" | "early present ended" | "present step" | "other";
export type DragReading = { moves: number; drawnInVsync: number };
export type BurstReading = {
  burst: number; phase: string; p1Ns: number; inputs: Input[]; activeModeFps: number | null;
  sf: { touchBoost: number | null; periodConfirmed: number | null; finalize: number | null; renderRate120: number | null };
  /** How far SurfaceFlinger moved the app's pending vsync when the period was confirmed (positive: later). */
  resnapNs: number | null;
  /** Vsync callbacks after the first input before the one that made the first present. */
  p1VsyncIndex: number | null;
  longestGapBeforeP1Ns: number | null;
  longestGapAfterP1Ns: number | null;
  /** The vsyncs of the drag that delivered a move, and those that also drew it. */
  drag: DragReading;
  frames: FrameReading[];
  long: Array<{ frame: number; intervalNs: number; cause: Cause }>;
  unchained: number;
};
export type AppReading = {
  alignment: { matchedBursts: number; restGapDiffMaxNs: number; presentsOnDisplayFrames: number; presents: number } | null;
  bursts: BurstReading[];
};

/** The last point at or before [ts], by binary search, or null. */
function valueAt(points: Point[], ts: number): number | null {
  let lo = 0;
  let hi = points.length - 1;
  let found: number | null = null;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (points[mid][0] <= ts) {
      found = points[mid][1];
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return found;
}

const lastAtOrBefore = <T>(items: T[], ts: number, at: (item: T) => number): T | null => {
  let found: T | null = null;
  for (const item of items) {
    if (at(item) > ts) break;
    found = item;
  }
  return found;
};

function splitBursts(queues: Slice[], restNs: number): Slice[][] {
  const bursts: Slice[][] = [];
  for (const q of queues) {
    const last = bursts[bursts.length - 1];
    if (last && q.start - last[last.length - 1].start < restNs) last.push(q);
    else bursts.push([q]);
  }
  return bursts;
}

const REST_NS = 1e9;
/** Under a compare.sh stall (G = 250 ms): a rest between bursts is never shorter. */
const MIN_REST_NS = 300 * MS;
const GAP_TOLERANCE_NS = 50 * MS;
/** The wanted present time of a held frame lies within this of the present it makes. */
const HOLD_SLACK_NS = 0.5 * MS;
const MAX_LATENCY_NS = 100 * MS;
const FRAMES = 8;

/**
 * The gap in queue starts that ends a burst. The frames file ends a burst at any rest an input
 * explains, and the gallery's rests can be under a second (878 ms in the F7 run), so one second
 * merged bursts the frames file keeps apart. The limit is the frames file's shortest rest less the
 * gap tolerance, a second at most: a frames file whose rests are all over 1.05 s splits at one
 * second, as it always did.
 */
function restLimitNs(tsv: TsvFrame[][]): number {
  const rests = tsv.slice(1).map((frames, i) => frames[0].presentNs - tsv[i][tsv[i].length - 1].presentNs);
  return Math.max(MIN_REST_NS, Math.min(REST_NS, ...rests.map((rest) => rest - GAP_TOLERANCE_NS)));
}

/** The trace burst that matches each frames-file burst: same rest gaps, and the first queue before the first present. */
function matchBursts(tsv: TsvFrame[][], trace: Slice[][], offset: number): { shift: number; diffMax: number } | null {
  let best: { shift: number; diffMax: number } | null = null;
  for (let shift = 0; shift + tsv.length <= trace.length; shift++) {
    let diffMax = 0;
    let fits = true;
    tsv.forEach((frames, i) => {
      const lead = frames[0].presentNs + offset - trace[shift + i][0].start;
      if (lead <= 0 || lead > MAX_LATENCY_NS) fits = false;
      if (i === 0) return;
      const tsvGap = frames[0].presentNs - tsv[i - 1][tsv[i - 1].length - 1].presentNs;
      const prev = trace[shift + i - 1];
      const traceGap = trace[shift + i][0].start - prev[prev.length - 1].start;
      diffMax = Math.max(diffMax, Math.abs(tsvGap - traceGap));
    });
    if (fits && diffMax <= GAP_TOLERANCE_NS && (!best || diffMax < best.diffMax)) best = { shift, diffMax };
  }
  return best;
}

function cpuTime(runs: Run[], from: number, to: number): number {
  let total = 0;
  for (const r of runs) {
    if (r.start >= to) break;
    total += Math.max(0, Math.min(r.end, to) - Math.max(r.start, from));
  }
  return total;
}

/**
 * The thread's wake in [from, to] and the run after it (else the run holding [to]), with that run's
 * clock and the thread's CPU time from [count] (else the wake, else [from]) to [until].
 */
type Window = { from: number; to: number; count?: number; until: number };
function threadRun(trace: FrameTrace, app: AppTrace, tid: number | null, { from, to, count, until }: Window): ThreadRun | null {
  if (tid === null) return null;
  const runs = app.runs.get(tid) ?? [];
  const wake = lastAtOrBefore(app.wakes.get(tid) ?? [], to, (w) => w.ts);
  const wakeNs = wake && wake.ts >= from ? wake.ts : null;
  const run = wakeNs !== null ? runs.find((r) => r.start >= wakeNs) : runs.find((r) => r.end > to && r.start <= to);
  if (!run) return null;
  const khz = valueAt(trace.cpuKhz.get(run.cpu) ?? [], run.start);
  return {
    wakeNs, runNs: run.start, cpu: run.cpu, khz, clusterMhz: (trace.maxKhz.get(run.cpu) ?? 0) / 1000,
    runTimeNs: cpuTime(runs, count ?? wakeNs ?? from, until),
  };
}

/** The display frame's present nearest [ts] within [within], by binary search over the sorted presents. */
function nearestDisplayPresent(presents: FrameTrace["displayPresents"], ts: number, within: number): number | null {
  let lo = 0;
  let hi = presents.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (presents[mid].ts < ts) lo = mid + 1;
    else hi = mid;
  }
  const near = [presents[lo - 1], presents[lo]].filter((p) => p !== undefined && Math.abs(p.ts - ts) <= within);
  return near.length === 0 ? null : near.reduce((a, b) => (Math.abs(a.ts - ts) <= Math.abs(b.ts - ts) ? a : b)).ts;
}

type FrameInput = { queue: Slice; row: TsvFrame; offset: number; prevPresent: number | null; periodNs: number };

/**
 * The holds that made this frame's present: slices written after its queue began whose wanted time
 * lies after the previous frame's present (else within two periods before this one) and not after
 * this present. A hold's wanted time is half a period before the present it makes. Null when the
 * trace has no such slice at all.
 */
function holdsOf(sf: SfTimeline, { queue, row, offset, prevPresent, periodNs }: FrameInput): Hold[] | null {
  if (sf.holds.length === 0) return null;
  const present = row.presentNs + offset;
  const after = (prevPresent ?? present - 2 * periodNs) + HOLD_SLACK_NS;
  return sf.holds
    .map((h) => ({ atNs: h.ts, wantedNs: h.wantedNs + offset, expectedNs: h.expectedNs + offset }))
    .filter((h) => h.atNs >= queue.start && h.wantedNs > after && h.wantedNs <= present + HOLD_SLACK_NS);
}

/** True when a render-thread queue began after [from] and before [before]: the doFrame at [from] drew that one. */
const queuedBetween = (queues: Slice[], from: number, before: number) => queues.some((q) => q.start > from && q.start < before);

function readFrame(trace: FrameTrace, app: AppTrace, input: FrameInput): FrameReading {
  const { queue, row, offset, prevPresent, periodNs } = input;
  const presentNs = row.presentNs + offset;
  // A render thread that names the frame's vsync id around its queue (HWUI's DrawFrames) decides
  // the frame; otherwise it is the latest doFrame that started before the queue.
  const draw = lastAtOrBefore(app.drawFrames, queue.start, (s) => s.start);
  const drawId = draw && draw.end >= queue.end ? draw.id : null;
  const candidates = drawId === null ? app.doFrame : app.doFrame.filter((d) => d.id === drawId);
  const doFrame = lastAtOrBefore(candidates, queue.start, (s) => s.start);
  // Without a DrawFrames slice a doFrame that an earlier queue already followed is not this frame's:
  // the NDK callback's frames have none of their own.
  const fresh = doFrame !== null && (drawId !== null || !queuedBetween(app.queues, doFrame.start, queue.start));
  const frame = doFrame && fresh && queue.start - doFrame.start < 50 * MS ? doFrame : null;
  const vsyncId = drawId ?? frame?.id ?? null;
  const onVsync = vsyncId === null ? null : lastAtOrBefore(app.onVsync.filter((v) => v.id === vsyncId), queue.start, (s) => s.start);
  const vsyncKnown = onVsync?.start ?? frame?.start ?? null;
  const vsyncStart = vsyncKnown ?? queue.start;
  const display = nearestDisplayPresent(trace.displayPresents, presentNs, periodNs / 2);
  const expected = vsyncId === null ? undefined : trace.sf.expectedPresent.get(vsyncId);
  return {
    frame: row.frame, presentNs, expectedPresentNs: expected === undefined ? null : expected + offset, intervalNs: prevPresent === null ? null : presentNs - prevPresent,
    vsyncId, onVsyncNs: vsyncKnown, renderRate: vsyncId === null ? null : valueAt(app.renderRate, vsyncStart),
    queueEndNs: queue.end, latencyNs: presentNs - queue.end,
    main: threadRun(trace, app, app.mainTid, { from: vsyncStart - 20 * MS, to: vsyncStart, count: vsyncKnown ?? undefined, until: frame?.end ?? queue.start }),
    render: threadRun(trace, app, app.renderTid, { from: frame?.start ?? queue.start - 20 * MS, to: queue.start, until: queue.end }),
    gpuKhz: valueAt(trace.gpuKhz, queue.end),
    displayDeltaNs: display === null ? null : presentNs - display,
    holds: holdsOf(trace.sf, input),
  };
}

/**
 * Why a long interval is long: the app's vsync callback came late, its frame queued late, the frame
 * before it was shown a refresh or more before its expected time and this one was not, or the
 * wait to present grew.
 */
export function classifyInterval(prev: FrameReading, cur: FrameReading, periodNs: number): Cause {
  if (cur.onVsyncNs !== null && prev.onVsyncNs !== null && cur.onVsyncNs - prev.onVsyncNs > 1.5 * periodNs) return "vsync gap";
  if (cur.onVsyncNs !== null && cur.queueEndNs - cur.onVsyncNs > periodNs) return "app late";
  const early = (f: FrameReading) => f.expectedPresentNs !== null && f.expectedPresentNs - f.presentNs > 0.5 * periodNs;
  if (early(prev) && cur.expectedPresentNs !== null && !early(cur)) return "early present ended";
  if (cur.latencyNs - prev.latencyNs > 0.5 * periodNs) return "present step";
  return "other";
}

/**
 * The vsyncs in [from, to] that delivered a move, and how many of them drew it: the render thread
 * queued a buffer after the move and within a period of the vsync's start, and the NDK callback had
 * not run in that vsync before the move, which would have drawn the state before it.
 */
export function readDrag(app: AppTrace, from: number, to: number, periodNs: number): DragReading {
  const reading = { moves: 0, drawnInVsync: 0 };
  for (const frame of app.doFrame.filter((d) => d.start >= from && d.start <= to)) {
    const move = app.moves.find((ts) => ts >= frame.start && ts <= frame.end);
    if (move === undefined) continue;
    reading.moves++;
    const ndkFirst = app.ndkVsync.some((ts) => ts > frame.start - periodNs / 2 && ts < move);
    if (!ndkFirst && queuedBetween(app.queues, move, frame.start + periodNs)) reading.drawnInVsync++;
  }
  return reading;
}

const firstIn = (list: number[], from: number, to: number) => list.find((ts) => ts >= from && ts <= to) ?? null;
const longestGap = (times: number[]) => (times.length < 2 ? null : Math.max(...times.slice(1).map((ts, i) => ts - times[i])));
/** The longest gap between neighbouring times that are both known. */
const longestKnownGap = (times: Array<number | null>) => {
  const gaps = times.slice(1).flatMap((ts, i) => {
    const before = times[i];
    return ts === null || before === null ? [] : [ts - before];
  });
  return gaps.length === 0 ? null : Math.max(...gaps);
};

function resnapAt(sf: SfTimeline, confirmed: number | null): number | null {
  if (confirmed === null) return null;
  const before = lastAtOrBefore(sf.appSchedule, confirmed, (s) => s.ts);
  const after = sf.appSchedule.find((s) => s.ts >= confirmed && s.ts - confirmed < 2 * MS);
  return before && after ? after.vsyncNs - before.vsyncNs : null;
}

function readBurst(trace: FrameTrace, app: AppTrace, rows: TsvFrame[], queues: Slice[], offset: number): BurstReading {
  const p1 = rows[0].presentNs + offset;
  const frames: FrameReading[] = [];
  let unchained = 0;
  for (const [k, row] of rows.slice(0, FRAMES).entries()) {
    const queue = queues[k];
    if (!queue) break;
    const reading = readFrame(trace, app, { queue, row, offset, prevPresent: k === 0 ? null : frames[k - 1].presentNs, periodNs: rows[0].periodNs });
    if (reading.latencyNs <= 0 || reading.latencyNs > MAX_LATENCY_NS) unchained++;
    frames.push(reading);
  }
  const inputs = app.inputs.filter((i) => i.ts >= p1 - 150 * MS && i.ts <= p1);
  const from = inputs[0]?.ts ?? p1 - 150 * MS;
  const sf = trace.sf;
  const confirmed = firstIn(sf.periodConfirmed, from - 10 * MS, p1 + 60 * MS);
  const vsyncs = app.onVsync.map((v) => v.start).filter((ts) => ts >= from && ts <= (frames[0]?.onVsyncNs ?? p1));
  const period = rows[0].periodNs;
  const long = frames.slice(1).flatMap((f, i) =>
    f.intervalNs !== null && f.intervalNs > 1.5 * period ? [{ frame: f.frame, intervalNs: f.intervalNs, cause: classifyInterval(frames[i], f, period) }] : []);
  return {
    burst: rows[0].burst, phase: rows[0].phase, p1Ns: p1, inputs, activeModeFps: valueAt(sf.activeModeFps, from),
    sf: {
      touchBoost: firstIn(sf.touchBoost, from - 10 * MS, p1 + 60 * MS), periodConfirmed: confirmed,
      finalize: firstIn(sf.finalize, from - 10 * MS, p1 + 60 * MS),
      renderRate120: sf.renderRate.find(([ts, hz]) => hz >= 100 && ts >= from - 10 * MS && ts <= p1 + 60 * MS)?.[0] ?? null,
    },
    resnapNs: resnapAt(sf, confirmed),
    p1VsyncIndex: vsyncs.length === 0 ? null : vsyncs.length - 1,
    longestGapBeforeP1Ns: longestGap(vsyncs),
    longestGapAfterP1Ns: longestKnownGap(frames.map((f) => f.onVsyncNs)),
    drag: readDrag(app, from, app.inputs.find((i) => i.action === "up" && i.ts >= from)?.ts ?? from, period),
    frames, long, unchained,
  };
}

/** Aligns the frames file with the app's queue bursts and reads each burst's first frames. */
export function analyseApp(trace: FrameTrace, app: AppTrace, rows: TsvFrame[]): AppReading {
  const offset = trace.clockOffsetNs;
  const byBurst = new Map<number, TsvFrame[]>();
  for (const row of rows) byBurst.set(row.burst, [...(byBurst.get(row.burst) ?? []), row]);
  const tsv = [...byBurst.values()].map((frames) => frames.sort((a, b) => a.frame - b.frame));
  const traceBursts = splitBursts(app.queues, restLimitNs(tsv));
  const match = offset === null || tsv.length === 0 ? null : matchBursts(tsv, traceBursts, offset);
  if (offset === null || match === null) return { alignment: null, bursts: [] };
  const near = (ns: number) => trace.displayPresents.some((p) => Math.abs(p.ts - ns) <= 0.5 * MS);
  return {
    alignment: {
      matchedBursts: tsv.length, restGapDiffMaxNs: match.diffMax,
      presentsOnDisplayFrames: rows.filter((r) => near(r.presentNs + offset)).length, presents: rows.length,
    },
    bursts: tsv.map((frames, i) => readBurst(trace, app, frames, traceBursts[match.shift + i], offset)),
  };
}

// ---- printing ----

const f2 = (ns: number | null | undefined) => (ns === null || ns === undefined ? "-" : (ns / MS).toFixed(2));
const rel = (ns: number | null | undefined, p1: number) => (ns === null || ns === undefined ? "-" : `${ns >= p1 ? "+" : ""}${f2(ns - p1)}`);

function threadText(run: ThreadRun | null, p1: number): string {
  if (!run) return "-";
  const mhz = run.khz === null ? "?" : String(Math.round(run.khz / 1000));
  const lag = run.wakeNs === null ? "-" : f2(run.runNs - run.wakeNs);
  return `wake@${rel(run.wakeNs, p1)} lag=${lag} cpu${run.cpu}(max${run.clusterMhz}) ${mhz}MHz run=${f2(run.runTimeNs)}`;
}

/** What a frame with no vsync slice still shows: its present against the display frames and SurfaceFlinger's hold. */
function unchainedText(f: FrameReading): string {
  if (f.vsyncId !== null) return "";
  const held = f.holds === null || f.holds === undefined ? "held=n/a" : `held=${f.holds.length}${f.holds.length === 0 ? "" : ` hold=${f.holds.map((h) => f2(h.wantedNs - h.expectedNs)).join(",")}`}`;
  return ` display=${f2(f.displayDeltaNs).replace("-0.00", "0.00")} ${held}`;
}

function burstLines(label: string, b: BurstReading): string[] {
  const p1 = b.p1Ns;
  const inputs = b.inputs.map((i) => `${i.action}@${rel(i.ts, p1)}`).join(",") || "-";
  const long = b.long.map((l) => `${l.frame}:${l.cause}`).join(",") || "-";
  const head = `${label} burst ${b.burst} ${b.phase} mode=${b.activeModeFps ?? "-"} inputs=${inputs}` +
    ` boost=${rel(b.sf.touchBoost, p1)} confirmed=${rel(b.sf.periodConfirmed, p1)} finalize=${rel(b.sf.finalize, p1)}` +
    ` rate120=${rel(b.sf.renderRate120, p1)} resnap=${b.resnapNs === null ? "-" : `${b.resnapNs >= 0 ? "+" : ""}${f2(b.resnapNs)}`}` +
    ` p1_vsync=${b.p1VsyncIndex ?? "-"} gap_before_p1=${f2(b.longestGapBeforeP1Ns)} gap_after_p1=${f2(b.longestGapAfterP1Ns)}` +
    ` moves=${b.drag.moves} drawn_in_vsync=${b.drag.drawnInVsync}` +
    ` long=${long} unchained=${b.unchained}`;
  return [head, ...b.frames.map((f, i) =>
    `   f${f.frame} at=${rel(f.presentNs, p1)} interval=${f2(f.intervalNs)} vsync=${rel(f.onVsyncNs, p1)}` +
    ` vsync_gap=${i === 0 || f.onVsyncNs === null || b.frames[i - 1].onVsyncNs === null ? "-" : f2(f.onVsyncNs - (b.frames[i - 1].onVsyncNs ?? 0))} rate=${f.renderRate ?? "-"}` +
    ` vs_expected=${f.expectedPresentNs === null ? "-" : f2(f.presentNs - f.expectedPresentNs)}` +
    ` queue=${rel(f.queueEndNs, p1)} latency=${f2(f.latencyNs)} gpu=${f.gpuKhz === null ? "-" : Math.round(f.gpuKhz / 1000)}MHz` +
    ` main[${threadText(f.main, p1)}] render[${threadText(f.render, p1)}]${unchainedText(f)}`)];
}

/** A line for the alignment, then per burst a line and a line per frame. */
export function formatReading(label: string, reading: AppReading): string[] {
  const a = reading.alignment;
  if (!a) return [`${label} not aligned: no run of queue bursts has the frames file's rest gaps`];
  return [
    `${label} aligned bursts=${a.matchedBursts} rest_gap_diff_max_ms=${f2(a.restGapDiffMaxNs)} presents_on_display_frames=${a.presentsOnDisplayFrames}/${a.presents}`,
    ...reading.bursts.flatMap((b) => burstLines(label, b)),
  ];
}

const median = (values: number[]) => {
  if (values.length === 0) return null;
  const s = [...values].sort((x, y) => x - y);
  return s[Math.floor((s.length - 1) / 2)];
};

function threadSummary(name: string, runs: ThreadRun[]): string {
  const lags = runs.flatMap((r) => (r.wakeNs === null ? [] : [r.runNs - r.wakeNs]));
  const mhz = runs.flatMap((r) => (r.khz === null ? [] : [r.khz / 1000]));
  const clusters = new Map<number, number>();
  for (const r of runs) clusters.set(r.clusterMhz, (clusters.get(r.clusterMhz) ?? 0) + 1);
  const split = [...clusters].sort((x, y) => x[0] - y[0]).map(([max, n]) => `max${max}:${n}`).join(",");
  return `${name} n=${runs.length} lag_p50=${f2(median(lags))} run_p50=${f2(median(runs.map((r) => r.runTimeNs)))} mhz_p50=${median(mhz)?.toFixed(0) ?? "-"} cpus=${split}`;
}

const unchained = (bursts: BurstReading[]) => bursts.flatMap((b) => b.frames).filter((f) => f.vsyncId === null).length;

/**
 * Frames placed with no vsync slice: how many SurfaceFlinger held and for how long (wanted minus
 * expected). A frame's early present needs the expected time of its vsync, which the trace has
 * only where a doFrame slice names the vsync, so it is not measurable for these.
 */
function unchainedSummary(label: string, phase: string, bursts: BurstReading[]): string {
  const frames = bursts.flatMap((b) => b.frames);
  const known = frames.filter((f) => f.holds !== null && f.holds !== undefined);
  const held = known.filter((f) => (f.holds?.length ?? 0) > 0).length;
  const lengths = known.flatMap((f) => (f.holds ?? []).map((h) => h.wantedNs - h.expectedNs));
  const range = lengths.length === 0 ? "-" : [Math.min(...lengths), median(lengths) ?? 0, Math.max(...lengths)].map(f2).join("/");
  return `${label} ${phase} placed_frames=${frames.length} no_vsync=${unchained(bursts)} held=${known.length === 0 ? "n/a" : held} hold_ms=${range}` +
    ` early_present_of_no_vsync_frames=not_measurable`;
}

/** Per phase: the long intervals by cause, where the vsync gaps fall, and the threads in slow and normal bursts. */
export function summaryLines(label: string, reading: AppReading): string[] {
  const lines: string[] = [];
  for (const phase of ["push", "pop"]) {
    const bursts = reading.bursts.filter((b) => b.phase === phase);
    if (bursts.length === 0) continue;
    const causes = new Map<string, number>();
    for (const l of bursts.flatMap((b) => b.long)) causes.set(l.cause, (causes.get(l.cause) ?? 0) + 1);
    const period = 8.333 * MS;
    const gapBefore = bursts.filter((b) => (b.longestGapBeforeP1Ns ?? 0) > 1.5 * period).length;
    const gapAfter = bursts.filter((b) => (b.longestGapAfterP1Ns ?? 0) > 1.5 * period).length;
    // With no vsync slice for any frame the gaps are not measurable, which is not the same as none.
    const gapsKnown = unchained(bursts) === 0 || unchained(bursts) < bursts.flatMap((b) => b.frames).length;
    const switched = bursts.filter((b) => b.activeModeFps !== null && b.activeModeFps < 100).length;
    // A frame that shares its vsync id with another frame of the burst (a render-thread frame with
    // no doFrame of its own) is chained to that doFrame's vsync, so its expected time is not its own.
    const all = bursts.flatMap((b) => b.frames.filter((f) => b.frames.filter((o) => o.vsyncId === f.vsyncId).length === 1))
      .filter((f) => f.expectedPresentNs !== null);
    const early = all.filter((f) => (f.expectedPresentNs ?? 0) - f.presentNs > 0.5 * period).length;
    lines.push(`${label} ${phase} bursts=${bursts.length} started_at_60hz=${switched} slow=${bursts.filter((b) => b.long.length > 0).length}` +
      ` long=${[...causes].map(([c, n]) => `${c}:${n}`).join(",") || "-"} vsync_gap_before_p1=${gapsKnown ? gapBefore : "n/a"} vsync_gap_after_p1=${gapsKnown ? gapAfter : "n/a"}` +
      ` early_frames=${all.length === 0 && unchained(bursts) > 0 ? "not_measurable" : `${early}/${all.length}`}`);
    if (unchained(bursts) > 0) lines.push(unchainedSummary(label, phase, bursts));
    for (const slow of [true, false]) {
      const frames = bursts.filter((b) => (b.long.length > 0) === slow).flatMap((b) => b.frames);
      const tag = `${label} ${phase} ${slow ? "slow" : "normal"} frames=${frames.length}`;
      lines.push(`${tag} ${threadSummary("main", frames.flatMap((f) => (f.main ? [f.main] : [])))}`);
      lines.push(`${tag} ${threadSummary("render", frames.flatMap((f) => (f.render ? [f.render] : [])))}`);
    }
  }
  return lines;
}

function main(args: string[]): void {
  const [tracePath, ...tsvPaths] = args;
  if (!tracePath || tsvPaths.length === 0) {
    console.error("usage: bun scripts/first-frame-trace.ts <trace> <gallery frames.tsv> [<compose frames.tsv>]");
    process.exit(64);
  }
  const started = performance.now();
  const trace = readFrameTrace(() => filePackets(tracePath), APPS);
  console.log(`clock_offset_ns=${trace.clockOffsetNs ?? "-"} spread_ns=${trace.clockSpreadNs} display_presents=${trace.displayPresents.length}` +
    ` gpu_points=${trace.gpuKhz.length} mode_points=${trace.sf.activeModeFps.map(([, f]) => f).join(",")}`);
  APPS.forEach((spec, i) => {
    const app = trace.apps.get(spec.label);
    if (!tsvPaths[i]) return;
    if (!app) {
      console.log(`${spec.label} not in the trace`);
      return;
    }
    console.log(`${spec.label} pid=${app.pid} render_tid=${app.renderTid ?? "-"} queues=${app.queues.length} vsyncs=${app.onVsync.length}`);
    const reading = analyseApp(trace, app, parseFramesTsv(readFileSync(tsvPaths[i], "utf8")));
    for (const line of [...formatReading(spec.label, reading), ...summaryLines(spec.label, reading)]) console.log(line);
  });
  const usage = process.resourceUsage();
  console.log(`read_s=${((performance.now() - started) / 1000).toFixed(1)} max_rss_mb=${(usage.maxRSS / 1024).toFixed(0)}`);
}

if (import.meta.main) main(process.argv.slice(2));
