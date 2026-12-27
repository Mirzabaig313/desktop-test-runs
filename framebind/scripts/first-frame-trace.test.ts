// Tests of scripts/first-frame-trace.ts on a small trace built here with known numbers: a gallery
// with a slow burst (its second vsync callback comes 22 ms after the first, while SurfaceFlinger
// switches the panel from 60 to 120 Hz) and a normal one, SurfaceFlinger's mode-switch prints, the
// input dispatcher's events, clock snapshots, frequencies and a frame timeline.
// Run: bun test scripts/first-frame-trace.test.ts
import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  type AppSpec,
  analyseApp,
  classifyInterval,
  type FrameReading,
  filePackets,
  formatReading,
  packetsOf,
  summaryLines,
  parseFramesTsv,
  readDrag,
  readFrameTrace,
} from "./first-frame-trace.ts";
import { bytesField, numberField, textField } from "./lab-energy-test-support.ts";

// ---- builders of the few message shapes the reader needs ----

const BASE_MS = 10_000;
const OFFSET_NS = 4e9; // boot time minus monotonic time
const t = (ms: number) => Math.round((BASE_MS + ms) * 1e6);
const mono = (ms: number) => t(ms) - OFFSET_NS;
const packet = (fields: number[]) => bytesField(1, fields);
const event = (ts: number, pid: number, body: number[]) => bytesField(2, [...numberField(1, ts), ...numberField(2, pid), ...body]);
const print = (ms: number, tid: number, buf: string) => event(t(ms), tid, bytesField(3, textField(2, buf)));
const sw = (ms: number, prev: [number, string], next: [number, string]) =>
  event(t(ms), prev[0], bytesField(4, [...textField(1, prev[1]), ...numberField(2, prev[0]), ...textField(5, next[1]), ...numberField(6, next[0])]));
const waking = (ms: number, by: number, tid: number, comm: string, targetCpu: number) =>
  event(t(ms), by, bytesField(20, [...textField(1, comm), ...numberField(2, tid), ...numberField(5, targetCpu)]));
const freq = (ms: number, cpu: number, khz: number) => event(t(ms), 0, bytesField(11, [...numberField(1, khz), ...numberField(2, cpu)]));
const gpu = (ms: number, khz: number) => event(t(ms), 0, bytesField(332, [...numberField(1, 0), ...numberField(2, khz)]));
const bundle = (cpu: number, events: number[][]) => packet(bytesField(1, [...numberField(1, cpu), ...events.flat()]));
const clock = (bootNs: number, monoNs: number) =>
  packet(bytesField(6, [...bytesField(1, [...numberField(1, 6), ...numberField(2, bootNs)]), ...bytesField(1, [...numberField(1, 3), ...numberField(2, monoNs)])]));
const tree = (procs: Array<[number, string]>) =>
  packet(bytesField(2, procs.flatMap(([pid, cmd]) => bytesField(1, [...numberField(1, pid), ...textField(3, cmd)]))));
const displayFrame = (startMs: number, endMs: number, cookie: number, presentType: number) => [
  packet([...numberField(8, t(startMs)), ...bytesField(76, bytesField(2, [...numberField(1, cookie), ...numberField(2, cookie + 9), ...numberField(3, SF), ...numberField(4, presentType)]))]),
  packet([...numberField(8, t(endMs)), ...bytesField(76, bytesField(5, numberField(1, cookie)))]),
];

const G = 100; // the gallery's pid and main thread
const GR = 101; // its render thread
const SF = 200;
const SFT = 201; // a SurfaceFlinger thread
const SS = 300;
const ID = 301; // system_server's InputDispatcher
const OTHER = 400; // another app, whose RenderThread must not count
const MAIN: [number, string] = [G, "amebind.gallery"];
const RENDER: [number, string] = [GR, "framebind-rende"];
const IDLE: [number, string] = [0, "swapper"];
const CHANNEL = "ab dev.framebind.gallery/dev.framebind.gallery.MainActivity";
const GALLERY: AppSpec = { label: "gallery", pkg: "dev.framebind.gallery", renderComm: "framebind-rende" };
const COMPOSE: AppSpec = { label: "compose", pkg: "dev.framebind.composetwin", renderComm: "RenderThread" };

type Frame = { vsync: number; id: number; rate?: number; renderCpu: number; queue: number };

/** One frame's events, per CPU: the main thread wakes, runs onVsync and doFrame, wakes the render thread, which queues. */
function frameEvents(f: Frame): Map<number, number[][]> {
  const v = f.vsync;
  const cpu4 = [
    waking(v - 0.2, SFT, G, MAIN[1], 4), sw(v - 0.15, IDLE, MAIN),
    ...(f.rate ? [print(v - 0.1, G, `C|${G}|RenderRate|${f.rate}`)] : []),
    print(v, G, `B|${G}|Choreographer#onVsync ${f.id}`), print(v + 0.1, G, `E|${G}`),
    print(v + 0.1, G, `B|${G}|Choreographer#doFrame ${f.id}`), waking(v + 0.5, G, GR, RENDER[1], f.renderCpu),
    print(v + 1.0, G, `E|${G}`), sw(v + 1.1, MAIN, IDLE),
  ];
  const render = [
    sw(v + 0.6, IDLE, RENDER), print(f.queue, GR, `B|${G}|queueBuffer`), print(f.queue + 0.05, GR, `B|${G}|queueBuffer`),
    print(f.queue + 0.1, GR, `E|${G}`),
  ];
  // The outer queueBuffer ends in a later bundle of another CPU: the reader must sort by time.
  const late = [print(f.queue + 0.2, GR, `E|${G}`), sw(f.queue + 0.3, RENDER, IDLE)];
  return new Map([[4, cpu4], [f.renderCpu, render], [9, late]]);
}

// Burst 1, slow: vsyncs at 1026 (render rate 60) and 1048 (120), a 22 ms gap; then 1056.33.
// Burst 2, normal: vsyncs every 8.333 ms from 2526, the panel already at 120 Hz.
const slow: Frame[] = [
  { vsync: 1026, id: 11, rate: 60, renderCpu: 6, queue: 1027.8 },
  { vsync: 1048, id: 12, rate: 120, renderCpu: 7, queue: 1049.5 },
  { vsync: 1056.333, id: 13, renderCpu: 7, queue: 1057.8 },
];
const normal: Frame[] = [0, 1, 2].map((k) => ({ vsync: 2526 + 8.333 * k, id: 21 + k, renderCpu: 6, queue: 2527.5 + 8.333 * k }));
const presents = [1046, 1070.7, 1079.033, 2546, 2554.333, 2562.666];
// The third frame of burst 2 is drawn by the render thread under `DrawFrames 22`: it chains to
// vsync 22, not to the later doFrame 23.
const drawFrames = [print(2543.5, GR, `B|${G}|DrawFrames 22`), print(2545, GR, `E|${G}`)];

function buildTrace(): Uint8Array {
  const perCpu = new Map<number, number[][]>();
  const add = (cpu: number, events: number[][]) => perCpu.set(cpu, [...(perCpu.get(cpu) ?? []), ...events]);
  for (const f of [...slow, ...normal]) for (const [cpu, events] of frameEvents(f)) add(cpu, events);
  add(6, drawFrames);
  add(0, [
    freq(500, 4, 1_200_000), freq(500, 6, 2_000_000), freq(500, 7, 3_000_000), freq(1049, 7, 1_000_000),
    gpu(1020, 260_000), gpu(1049, 26_000),
    print(500, SFT, `C|${SF}|ActiveModeFps 46|60`),
    print(1000, ID, `B|${SS}|publishMotionEvent(inputChannel=${CHANNEL}, action=DOWN)`),
    print(1001, G, `B|${G}|ViewRootImpl#setFrameRateCategory high hint, reason touch, -`), print(1001.3, G, `E|${G}`),
    print(1003, SFT, `I|${SF}|120.00 Hz (Touch Boost)`),
    print(1008, ID, `B|${SS}|publishMotionEvent(inputChannel=${CHANNEL}, action=UP)`),
    print(1026.5, SFT, `I|${SF}|schedule nextVsyncTime-app = ${mono(1066.7)} nextWakeupTime = ${mono(1042.8)} distance =  1`),
    print(1025.7, SFT, `B|${SF}|postEvent: event=VSync{displayId=46, count=5, expectedPresentationTime=${mono(1054.333)}}, vsyncId=11, ownerId=1`),
    print(1047.7, SFT, `B|${SF}|postEvent: event=VSync{displayId=46, count=6, expectedPresentationTime=${mono(1070.7)}}, vsyncId=12, ownerId=1`),
    print(1030, SFT, `B|${SF}|VSR 46: period confirmed`),
    print(1030.05, SFT, `I|${SF}|schedule nextVsyncTime-app = ${mono(1071.96)} nextWakeupTime = ${mono(1048.06)} distance =  1`),
    print(1038, SFT, `B|${SF}|finalizeDisplayModeChange 46`), print(1038.1, SFT, `C|${SF}|ActiveModeFps 46|120`),
    print(1040, SFT, `B|${SF}|setRenderRate 120.00 Hz`),
    print(1500, OTHER + 1, `B|${OTHER}|queueBuffer`), print(1500.2, OTHER + 1, `E|${OTHER}`),
    sw(1499, IDLE, [OTHER + 1, "RenderThread"]),
    print(2500, ID, `B|${SS}|publishKeyEvent(inputChannel=${CHANNEL}, action=DOWN, keyCode=BACK)`),
  ]);
  const bytes: number[] = [
    ...clock(t(0), t(0) - OFFSET_NS),
    ...tree([[G, GALLERY.pkg], [SF, "/system/bin/surfaceflinger"], [SS, "system_server"], [OTHER, "com.example.other"]]),
  ];
  // The late bundle (CPU 9) goes first in the file, before the events it ends.
  for (const cpu of [9, ...[...perCpu.keys()].filter((c) => c !== 9)]) bytes.push(...bundle(cpu, perCpu.get(cpu) ?? []));
  bytes.push(...displayFrame(1040, 1046, 1, 1).flat(), ...displayFrame(1065, 1070.7, 2, 3).flat());
  bytes.push(...clock(t(3000), t(3000) - OFFSET_NS - 100));
  return new Uint8Array(bytes);
}

function tsvOf(rows: Array<[number, string, number, number]>): string {
  const lines = ["burst\tphase\tframe\tpresent_ns\tinterval_ns\tperiod_ns\tlong\tslow_start"];
  rows.forEach(([burst, phase, frame, ms], i) => {
    const interval = frame === 1 ? "NA" : String(Math.round((ms - rows[i - 1][3]) * 1e6));
    lines.push(`${burst}\t${phase}\t${frame}\t${mono(ms)}\t${interval}\t8333333\t0\t0`);
  });
  return lines.join("\n") + "\n";
}

const tsvRows: Array<[number, string, number, number]> = presents.map((ms, i) => [i < 3 ? 1 : 2, i < 3 ? "push" : "pop", (i % 3) + 1, ms]);
const traceBytes = buildTrace();
const trace = readFrameTrace(() => packetsOf(traceBytes), [GALLERY, COMPOSE]);
const gallery = trace.apps.get("gallery");
const reading = gallery ? analyseApp(trace, gallery, parseFramesTsv(tsvOf(tsvRows))) : null;
const ms = (ns: number | null | undefined) => (ns === null || ns === undefined ? null : Math.round(ns / 1e4) / 100);
const at = (ns: number | null | undefined) => (ns === null || ns === undefined ? null : ms(ns - t(0)));

const dir = mkdtempSync(join(tmpdir(), "first-frame-trace-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

describe("reading packets", () => {
  test("a file read in small chunks gives the same packets as the bytes", () => {
    const path = join(dir, "trace.perfetto-trace");
    writeFileSync(path, traceBytes);
    const fromBytes = [...packetsOf(traceBytes)].map((p) => [...p].join(","));
    // 64-byte chunks: most packets straddle a chunk boundary.
    const fromFile = [...filePackets(path, 64)].map((p) => [...p].join(","));
    expect(fromFile.length).toBeGreaterThan(5);
    expect(fromFile).toEqual(fromBytes);
  });

  test("a trace cut inside a packet is an error, not a short read", () => {
    const path = join(dir, "cut.perfetto-trace");
    writeFileSync(path, traceBytes.subarray(0, traceBytes.length - 3));
    expect(() => [...filePackets(path, 64)]).toThrow();
    expect(() => [...packetsOf(traceBytes.subarray(0, traceBytes.length - 3))]).toThrow();
  });
});

describe("the trace", () => {
  test("takes the boot-to-monotonic offset from the clock snapshots", () => {
    expect(Math.abs((trace.clockOffsetNs ?? 0) - OFFSET_NS)).toBeLessThanOrEqual(100);
    expect(trace.clockSpreadNs).toBe(100);
  });

  test("finds the gallery's threads and skips an app the trace does not hold", () => {
    expect(gallery?.pid).toBe(G);
    expect(gallery?.mainTid).toBe(G);
    // Another process's RenderThread queues too; the render thread is the gallery's own.
    expect(gallery?.renderTid).toBe(GR);
    expect(trace.apps.get("compose")).toBeUndefined();
  });

  test("keeps the app's slices with their ends, a nested queueBuffer once", () => {
    expect(gallery?.onVsync.map((s) => s.id)).toEqual([11, 12, 13, 21, 22, 23]);
    expect(gallery?.doFrame.length).toBe(6);
    expect(gallery?.queues.length).toBe(6);
    expect(at(gallery?.queues[0].start)).toBe(1027.8);
    // Its end is in a bundle written before the one that holds its start.
    expect(at(gallery?.queues[0].end)).toBe(1028);
    expect(at(gallery?.doFrame[0].end)).toBe(1027);
    expect(gallery?.renderRate.map(([, v]) => v)).toEqual([60, 120]);
    expect(gallery?.hints.map(at)).toEqual([1001]);
    expect(gallery?.inputs.map((i) => [i.action, at(i.ts)])).toEqual([["down", 1000], ["up", 1008], ["key", 2500]]);
  });

  test("keeps the wakes and runs of the app's two threads only", () => {
    expect(gallery?.wakes.get(G)?.length).toBe(6);
    expect(gallery?.runs.get(GR)?.map((r) => r.cpu)).toEqual([6, 7, 7, 6, 6, 6]);
    expect(at(gallery?.runs.get(GR)?.[0].start)).toBe(1026.6);
    expect(at(gallery?.runs.get(GR)?.[0].end)).toBe(1028.1);
    expect(gallery?.runs.has(OTHER + 1)).toBe(false);
  });

  test("reads SurfaceFlinger's mode switch, the display frames and the clocks", () => {
    expect(trace.sf.touchBoost.map(at)).toEqual([1003]);
    expect(trace.sf.periodConfirmed.map(at)).toEqual([1030]);
    expect(trace.sf.finalize.map(at)).toEqual([1038]);
    expect(trace.sf.renderRate.map(([ts, hz]) => [at(ts), hz])).toEqual([[1040, 120]]);
    expect(trace.sf.activeModeFps.map(([ts, fps]) => [at(ts), fps])).toEqual([[500, 60], [1038.1, 120]]);
    expect(trace.sf.appSchedule.map((s) => ms(s.vsyncNs - mono(1066.7)))).toEqual([0, 5.26]);
    expect(trace.displayPresents.map((p) => [at(p.ts), p.presentType])).toEqual([[1046, 1], [1070.7, 3]]);
    expect(trace.maxKhz.get(7)).toBe(3_000_000);
    expect(trace.gpuKhz.map(([, khz]) => khz)).toEqual([260_000, 26_000]);
  });
});

describe("the bursts", () => {
  test("align with the frame file by their rest gaps", () => {
    expect(reading?.alignment?.matchedBursts).toBe(2);
    // Rest gap from the presents 1,466.97 ms, from the queues 1,469.70 ms.
    expect(ms(reading?.alignment?.restGapDiffMaxNs)).toBe(2.73);
    expect(reading?.alignment?.presentsOnDisplayFrames).toBe(2);
  });

  test("do not align when the rest gaps differ", () => {
    const shifted = tsvRows.map(([b, p, f, when]): [number, string, number, number] => [b, p, f, b === 2 ? when + 900 : when]);
    const other = gallery ? analyseApp(trace, gallery, parseFramesTsv(tsvOf(shifted))) : null;
    expect(other?.alignment).toBeNull();
    expect(other?.bursts).toEqual([]);
  });

  test("chain each present to its vsync, queue and threads", () => {
    const [first, second, third] = reading?.bursts[0].frames ?? [];
    expect(first.vsyncId).toBe(11);
    expect(first.renderRate).toBe(60);
    expect(ms(first.latencyNs)).toBe(18);
    expect(first.main && [at(first.main.wakeNs), at(first.main.runNs), first.main.cpu, first.main.khz]).toEqual([1025.8, 1025.85, 4, 1_200_000]);
    // On CPU from 1025.85 to 1027.1; counted inside onVsync's start to doFrame's end, 1026.0 to 1027.0.
    expect(ms(first.main?.runTimeNs)).toBe(1);
    expect(first.render && [at(first.render.wakeNs), at(first.render.runNs), first.render.cpu, first.render.khz]).toEqual([1026.5, 1026.6, 6, 2_000_000]);
    expect(ms(first.render?.runTimeNs)).toBe(1.4);
    expect(first.gpuKhz).toBe(260_000);
    // SurfaceFlinger showed frame 1 a refresh before the time its vsync event named; frame 2 on it.
    expect(ms((first.expectedPresentNs ?? 0) - first.presentNs)).toBe(8.33);
    expect(ms((second.expectedPresentNs ?? 0) - second.presentNs)).toBe(0);
    expect(third.expectedPresentNs).toBeNull();
    expect(ms(second.intervalNs)).toBe(24.7);
    expect([second.vsyncId, second.renderRate, second.render?.cpu, second.render?.khz, second.gpuKhz]).toEqual([12, 120, 7, 3_000_000, 26_000]);
    expect(third.render?.khz).toBe(1_000_000);
    expect(third.render?.clusterMhz).toBe(3000);
  });

  test("name the long interval's cause and the mode switch around the burst", () => {
    const [b1, b2] = reading?.bursts ?? [];
    expect(b1.long.map((l) => [l.frame, l.cause])).toEqual([[2, "vsync gap"]]);
    expect(b1.activeModeFps).toBe(60);
    expect(b1.inputs.map((i) => i.action)).toEqual(["down", "up"]);
    expect([b1.sf.touchBoost, b1.sf.periodConfirmed, b1.sf.finalize, b1.sf.renderRate120].map(at)).toEqual([1003, 1030, 1038, 1040]);
    // SurfaceFlinger moved the app's pending vsync 5.26 ms later when the period was confirmed.
    expect(ms(b1.resnapNs)).toBe(5.26);
    expect(b1.p1VsyncIndex).toBe(0);
    expect(ms(b1.longestGapAfterP1Ns)).toBe(22);
    expect(b2.long).toEqual([]);
    expect(b2.activeModeFps).toBe(120);
    expect(b2.sf.touchBoost).toBeNull();
    expect(b2.phase).toBe("pop");
    expect(b2.frames.map((f) => f.vsyncId)).toEqual([21, 22, 22]);
  });

  test("print a line per burst and per frame", () => {
    const lines = reading ? formatReading("gallery", reading) : [];
    expect(lines.some((l) => l.startsWith("gallery burst 1 push") && l.includes("long=2:vsync gap"))).toBe(true);
    expect(lines.some((l) => /^ +f2 .*vsync_gap=22\.00/.test(l))).toBe(true);
  });
});

describe("the summary", () => {
  test("counts early frames, leaving out frames that share a vsync id", () => {
    if (!reading) throw new Error("no reading");
    const push = (l: string) => l.startsWith("gallery push bursts=");
    expect(summaryLines("gallery", reading).find(push)).toContain("early_frames=1/2");
    const shared = { ...reading, bursts: reading.bursts.map((b) => ({ ...b, frames: b.frames.map((f) => ({ ...f, vsyncId: 11 })) })) };
    expect(summaryLines("gallery", shared).find(push)).toContain("early_frames=0/0");
  });
});

describe("a long interval's cause", () => {
  const frame = (vsync: number, queueEnd: number, present: number): FrameReading => ({
    frame: 0, presentNs: t(present), expectedPresentNs: null, intervalNs: null, vsyncId: 1, onVsyncNs: t(vsync), renderRate: 120,
    queueEndNs: t(queueEnd), latencyNs: t(present) - t(queueEnd), main: null, render: null, gpuKhz: null,
  });
  const period = 8_333_333;

  test("a vsync callback that comes late is a vsync gap", () => {
    expect(classifyInterval(frame(0, 2, 20), frame(17, 19, 37), period)).toBe("vsync gap");
  });
  test("a frame that queues a period after its vsync is the app late", () => {
    expect(classifyInterval(frame(0, 2, 20), frame(8.3, 18, 36.6), period)).toBe("app late");
  });
  test("a frame shown before its expected time, then one shown on it, is an early present", () => {
    const early = { ...frame(0, 2, 12), expectedPresentNs: t(20) };
    const onTime = { ...frame(8.3, 10.3, 28.3), expectedPresentNs: t(28.3) };
    expect(classifyInterval(early, onTime, period)).toBe("early present ended");
  });
  test("regular vsyncs and queues with a longer wait to present are a present step", () => {
    expect(classifyInterval(frame(0, 2, 20), frame(8.3, 10.3, 36.6), period)).toBe("present step");
  });
  test("anything else is other", () => {
    expect(classifyInterval(frame(0, 2, 20), frame(8.3, 10.3, 31), period)).toBe("other");
  });
});

// ---- a gallery drawn from the NDK vsync callback (F7): no Choreographer slices, SurfaceFlinger holds ----

type NdkFrame = { queue: number; present: number; held: boolean };
const QUEUE_TO_PRESENT_MS = 18.5;
/** Wanted minus expected time of a hold: half a 120 Hz period. */
const HOLD_MS = 4.14;
const ndkBurst = (first: number, held: boolean[]): NdkFrame[] =>
  held.map((h, k) => ({ queue: first + 8.333 * k, present: first + 8.333 * k + QUEUE_TO_PRESENT_MS, held: h }));
// A warm-up burst the frames file does not hold, then three bursts. Bursts 1 and 2 rest 918 ms
// apart, under the one second the reader once split queues at.
const warmUp = ndkBurst(-500, [false, false, false]);
const ndkBursts = [ndkBurst(1000, [true, false, true]), ndkBurst(1935, [false, false, false]), ndkBurst(3500, [false, true, false])];
const ndkRows: Array<[number, string, number, number]> = ndkBursts.flatMap((frames, b) =>
  frames.map((f, k): [number, string, number, number] => [b + 1, b % 2 === 0 ? "push" : "pop", k + 1, f.present]));
const holdSlice = (tsMs: number, wantedMs: number) =>
  print(tsMs, SFT, `B|${SF}|not current desiredPresentTime: ${mono(wantedMs)} expectedPresentTime: ${mono(wantedMs - HOLD_MS)}`);

function buildNdkTrace(withHolds: boolean): Uint8Array {
  const events: number[][] = [];
  for (const f of [...warmUp, ...ndkBursts.flat()]) {
    events.push(sw(f.queue - 0.2, IDLE, RENDER), print(f.queue, GR, `B|${G}|queueBuffer`), print(f.queue + 0.3, GR, `E|${G}`), sw(f.queue + 0.4, RENDER, IDLE));
  }
  // The one Java deadline frame of the run, 2.4 ms before burst 1's first queue.
  events.push(print(997.5, G, `B|${G}|Choreographer#onVsync 77`), print(997.6, G, `E|${G}`), print(997.6, G, `B|${G}|Choreographer#doFrame 77`), print(999.6, G, `E|${G}`));
  const holds: number[][] = [];
  if (withHolds) {
    for (const f of ndkBursts.flat()) if (f.held) holds.push(holdSlice(f.present - 8, f.present - 4.15));
    // Another layer's hold, far from any present; and one whose wanted time fits burst 2's first
    // frame but is written before that frame was queued. A held frame's slice is written after the
    // next frame's queue began (8 ms before its present, a frame later at 120 Hz).
    holds.push(holdSlice(2500, 2510), holdSlice(1900, ndkBursts[1][0].present - 4.15));
  }
  const bytes: number[] = [
    ...clock(t(0), t(0) - OFFSET_NS),
    ...tree([[G, GALLERY.pkg], [SF, "/system/bin/surfaceflinger"]]),
    ...bundle(6, events), ...bundle(0, holds),
  ];
  ndkBursts.flat().forEach((f, i) => {
    if (i === 8) return; // burst 3's last present has no display frame
    const shown = i === 1 ? f.present + 0.2 : f.present; // burst 1's frame 2 is shown 0.2 ms after the frames file's time
    bytes.push(...displayFrame(f.present - 6, shown, 10 * i + 1, 1).flat());
  });
  bytes.push(...clock(t(5000), t(5000) - OFFSET_NS - 100));
  return new Uint8Array(bytes);
}

const ndkTrace = readFrameTrace(() => packetsOf(buildNdkTrace(true)), [GALLERY]);
const ndkApp = ndkTrace.apps.get("gallery");
const ndkTsv = parseFramesTsv(tsvOf(ndkRows));
const ndkReading = ndkApp ? analyseApp(ndkTrace, ndkApp, ndkTsv) : null;
const ndkFrames = ndkReading?.bursts.map((b) => b.frames) ?? [];

describe("a gallery drawn from the NDK vsync callback", () => {
  test("keeps SurfaceFlinger's holds with their wanted and expected times", () => {
    // Three held frames and the two holds that belong to no frame of the frames file.
    expect(ndkTrace.sf.holds.length).toBe(5);
    const first = ndkTrace.sf.holds[0];
    expect(ms(first.wantedNs - first.expectedNs)).toBe(HOLD_MS);
    expect(at(first.ts)).toBe(ndkBursts[0][0].present - 8);
  });

  test("has no vsync slices, yet aligns bursts whose rest gap is under a second", () => {
    expect(ndkApp?.onVsync.map((s) => s.id)).toEqual([77]);
    expect(ndkReading?.alignment?.matchedBursts).toBe(3);
    expect(ndkReading?.bursts.length).toBe(3);
    expect(ndkReading?.alignment?.presentsOnDisplayFrames).toBe(8);
    expect(ndkReading?.alignment?.presents).toBe(9);
  });

  test("still refuses a frames file whose rest gaps differ by more than the tolerance", () => {
    // 60 ms later keeps burst 3's first present within the latency window of its queue, so only the rest gap tells.
    const shifted = ndkRows.map(([b, p, f, when]): [number, string, number, number] => [b, p, f, b === 3 ? when + 60 : when]);
    expect(ndkApp && analyseApp(ndkTrace, ndkApp, parseFramesTsv(tsvOf(shifted))).alignment).toBeNull();
  });

  test("gives a frame no vsync when its doFrame already drew an earlier queue", () => {
    expect(ndkFrames.map((frames) => frames.map((f) => f.vsyncId))).toEqual([[77, null, null], [null, null, null], [null, null, null]]);
    const [, second] = ndkFrames[0];
    expect([second.onVsyncNs, second.expectedPresentNs, second.renderRate]).toEqual([null, null, null]);
    expect(ndkFrames[0][0].onVsyncNs).not.toBeNull();
  });

  test("reports the holds of each frame and their length, and none for a frame shown on time", () => {
    expect(ndkFrames.map((frames) => frames.map((f) => f.holds?.length))).toEqual([[1, 0, 1], [0, 0, 0], [0, 1, 0]]);
    const hold = ndkFrames[0][0].holds?.[0];
    expect(hold && ms(hold.wantedNs - hold.expectedNs)).toBe(HOLD_MS);
    // The wanted time is half a 120 Hz period before the present it makes.
    expect(hold && ms(ndkFrames[0][0].presentNs - hold.wantedNs)).toBe(4.15);
  });

  test("reports each present against the nearest display frame", () => {
    expect(ndkFrames[0].map((f) => ms(f.displayDeltaNs))).toEqual([0, -0.2, 0]);
    // Burst 3's last present has no display frame within half a period.
    expect(ndkFrames[2][2].displayDeltaNs).toBeNull();
  });

  test("has no vsync gaps or vsync index to report for a burst with no callback slice", () => {
    const burst = ndkReading?.bursts[1];
    expect([burst?.p1VsyncIndex, burst?.longestGapBeforeP1Ns, burst?.longestGapAfterP1Ns]).toEqual([null, null, null]);
  });

  test("says holds are not measurable when the trace has no hold slice", () => {
    const bare = readFrameTrace(() => packetsOf(buildNdkTrace(false)), [GALLERY]);
    const app = bare.apps.get("gallery");
    const read = app ? analyseApp(bare, app, ndkTsv) : null;
    expect(read?.bursts.flatMap((b) => b.frames.map((f) => f.holds))).toEqual(Array(9).fill(null));
    expect(read && formatReading("gallery", read).some((l) => l.includes("held=n/a"))).toBe(true);
  });

  test("prints, per frame with no vsync, the display delta and the hold", () => {
    const lines = ndkReading ? formatReading("gallery", ndkReading) : [];
    const f1 = lines.filter((l) => /^ +f1 /.test(l));
    expect(f1[0]).not.toContain("held=");
    expect(f1[1]).toContain("vsync=- vsync_gap=- rate=- vs_expected=-");
    expect(f1[1]).toContain("display=0.00 held=0");
    expect(lines.filter((l) => /^ +f3 /.test(l))[0]).toContain("display=0.00 held=1 hold=4.14");
  });

  test("counts the frames it placed and held, and marks early presents not measurable", () => {
    if (!ndkReading) throw new Error("no reading");
    const lines = summaryLines("gallery", ndkReading);
    const line = (phase: string) => lines.find((l) => l.startsWith(`gallery ${phase} placed_frames=`)) ?? "";
    expect(line("push")).toContain("placed_frames=6 no_vsync=5 held=3 hold_ms=4.14/4.14/4.14");
    expect(line("pop")).toContain("placed_frames=3 no_vsync=3 held=0 hold_ms=-");
    expect(line("pop")).toContain("early_present_of_no_vsync_frames=not_measurable");
    // Not "early_frames=0/0": no frame has the expected time a vsync event names.
    expect(lines.find((l) => l.startsWith("gallery pop bursts="))).toContain("early_frames=not_measurable");
    expect(lines.find((l) => l.startsWith("gallery push bursts="))).toContain("early_frames=not_measurable");
    // No gap is "n/a", not 0, when no frame has a vsync; the push phase has one that does.
    expect(lines.find((l) => l.startsWith("gallery pop bursts="))).toContain("vsync_gap_before_p1=n/a vsync_gap_after_p1=n/a");
    expect(lines.find((l) => l.startsWith("gallery push bursts="))).toContain("vsync_gap_before_p1=0 vsync_gap_after_p1=0");
  });
});

describe("a long interval's cause without a vsync", () => {
  const frame = (vsync: number | null, queueEnd: number, present: number): FrameReading => ({
    frame: 0, presentNs: t(present), expectedPresentNs: null, intervalNs: null, vsyncId: null, onVsyncNs: vsync === null ? null : t(vsync), renderRate: null,
    queueEndNs: t(queueEnd), latencyNs: t(present) - t(queueEnd), main: null, render: null, gpuKhz: null,
  });
  const period = 8_333_333;

  test("two frames with no vsync are not a vsync gap or an app late", () => {
    expect(classifyInterval(frame(null, 2, 20), frame(null, 19, 37), period)).toBe("other");
  });
  test("a frame with a vsync after one with none is not a vsync gap either", () => {
    expect(classifyInterval(frame(null, 2, 20), frame(17, 19, 37), period)).toBe("other");
    expect(classifyInterval(frame(0, 2, 20), frame(null, 19, 37), period)).toBe("other");
  });
  test("a wait to present that grew is still a present step", () => {
    expect(classifyInterval(frame(null, 2, 20), frame(null, 10.3, 36.6), period)).toBe("present step");
  });
});

describe("the drag", () => {
  const slice = (start: number, end: number) => ({ start: t(start), end: t(end), id: 1 });
  // Vsyncs at 0, 8.33 and 16.67 ms with a move each: drawn after it, drawn before it by the NDK
  // callback, and not drawn; a fourth vsync delivers none.
  const app = {
    doFrame: [slice(0, 2), slice(9.3, 10.5), slice(16.67, 18), slice(25, 26)],
    moves: [t(0.2), t(9.5), t(16.9)],
    ndkVsync: [t(1.9), t(8.33)],
    queues: [slice(3, 3.2), slice(10.8, 11)],
  } as unknown as Parameters<typeof readDrag>[0];

  test("counts the moves drawn in the vsync that delivered them", () => {
    expect(readDrag(app, t(-5), t(30), 8.333e6)).toEqual({ moves: 3, drawnInVsync: 1 });
  });

  test("reads only the vsyncs of the drag", () => {
    expect(readDrag(app, t(5), t(12), 8.333e6)).toEqual({ moves: 1, drawnInVsync: 0 });
  });
});
