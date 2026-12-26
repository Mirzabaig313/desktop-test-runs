// Tests of scripts/lab-energy-live.ts and scripts/lab-energy-live-report.ts (the reader of probe 12,
// the Live Updates measure) on traces built here with known events. Run:
//   bun test scripts/lab-energy-live.test.ts
import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { MARKER_ADVANCE, MARKER_START, percentile, readLiveRound, summarize, type Measure } from "./lab-energy-live.ts";
import { formatLiveReport } from "./lab-energy-live-report.ts";
import { buildSourceTrace, type SourceSpec } from "./lab-energy-test-support.ts";

const APP = "dev.framebind.gallery";
const LAB = "dev.framebind.lab.energy";
const POST = "AIDL::java::INotificationManager::enqueueNotificationWithTag::server";
const CHANNELS = "AIDL::java::INotificationManager::getNotificationChannels::server";
const ACCESS = "AIDL::java::IAccessibilityManager::sendAccessibilityEvent::server";
const S = 1e9;
const ms = (value: number) => value * 1e6;

// The app is process 500 (threads 501 and 502), system_server is 1000 (binder thread 1001), 2000 is
// another app (thread 2001), and 3000 is the test's own process (thread 3001), which writes markers.
const processes: Array<[number, string]> = [[500, APP], [1000, "system_server"], [2000, "other.app"], [3000, LAB]];
const threads: Array<[number, number, string]> = [
  [501, 500, "main"], [502, 500, "RenderThread"], [1001, 1000, "binder:1000_1"], [2001, 2000, "work"], [3001, 3000, "instr"],
];

/** A slice on a system_server binder thread, closed, and its reply to `to`. */
function call(at: number, name: string, to = 500): SourceSpec[] {
  return [
    { kind: "print", ts: at, tid: 1001, buf: `B|1000|${name}\n` },
    { kind: "print", ts: at + ms(5), tid: 1001, buf: "E|1000\n" },
    { kind: "binder", ts: at + ms(6), tid: 1001, toProc: to, reply: 1 },
  ];
}

const marker = (at: number, name: string): SourceSpec[] => [
  { kind: "print", ts: at, tid: 3001, buf: `B|3000|${name}\n` },
  { kind: "print", ts: at + 1000, tid: 3001, buf: "E|3000\n" },
];

const run = (cpu: number, tid: number, comm: string, from: number, to: number): SourceSpec[] => [
  { kind: "switch", ts: from, cpu, nextTid: tid, nextComm: comm },
  { kind: "switch", ts: to, cpu, nextTid: 0, nextComm: "swapper" },
];

// Start tapped at 1.000 s, its post at 1.120 s; Advance tapped at 3.500 s, its post at 3.570 s.
const START_AT = 1.0 * S;
const ADVANCE_AT = 3.5 * S;
const round: SourceSpec[] = [
  ...marker(START_AT, MARKER_START),
  ...call(1.1 * S, CHANNELS),
  ...call(1.12 * S, POST),
  ...call(1.2 * S, POST, 2000), // another app's post
  ...call(1.3 * S, ACCESS), // the accessibility connection's traffic
  ...marker(ADVANCE_AT, MARKER_ADVANCE),
  ...call(3.57 * S, POST),
  // Scheduling: every CPU is idle at 0.5 s, so each one has a known state from then on.
  ...[0, 1, 2].map((cpu): SourceSpec => ({ kind: "switch", ts: 0.5 * S, cpu, nextTid: 0, nextComm: "swapper" })),
  ...run(0, 501, "main", 1.0 * S, 1.3 * S), // 300 ms in the start window
  ...run(1, 502, "RenderThread", 1.5 * S, 1.6 * S), // 100 ms
  { kind: "newtask", ts: 1.1 * S, creator: 501, tid: 503 }, // a thread made in the trace, of the app
  ...run(1, 503, "Thread-3", 1.7 * S, 1.75 * S), // 50 ms
  ...run(2, 2001, "work", 1.0 * S, 2.0 * S), // another process: not counted
  ...run(0, 501, "main", 3.55 * S, 3.65 * S), // 100 ms in the advance window
  ...run(0, 501, "main", 4.7 * S, 4.8 * S), // after the advance window ends (3.57 + 1 s)
  { kind: "switch", ts: 5.0 * S, cpu: 0, nextTid: 0, nextComm: "swapper" },
];

const read = (events: SourceSpec[], options = {}, list = processes) =>
  readLiveRound(buildSourceTrace(events, list, threads), APP, options);
const valueOf = (measure: Measure) => ("value" in measure ? measure.value : null);
const whyMissing = (measure: Measure) => ("missing" in measure ? measure.missing : "");

describe("a round with a marker and a post for each tap", () => {
  const found = read(round);

  test("the time from the marker to the post's slice, for Start and for Advance", () => {
    expect(valueOf(found.start.latencyMs)).toBeCloseTo(120, 6);
    expect(valueOf(found.advance.latencyMs)).toBeCloseTo(70, 6);
  });

  test("CPU of the app's threads, including a thread made in the trace, up to 1 s after the post", () => {
    expect(valueOf(found.start.cpuMs)).toBeCloseTo(450, 6);
    expect(valueOf(found.advance.cpuMs)).toBeCloseTo(100, 6);
  });

  test("notification service calls answered to the app, not another app's or the accessibility connection's", () => {
    expect(valueOf(found.start.serviceCalls)).toBe(2);
    expect(valueOf(found.start.enqueueCalls)).toBe(1);
    expect(valueOf(found.advance.serviceCalls)).toBe(1);
    expect(valueOf(found.advance.enqueueCalls)).toBe(1);
  });

  test("one slice answers one reply: a later reply from the same thread is not another call", () => {
    const extra: SourceSpec = { kind: "binder", ts: 1.128 * S, tid: 1001, toProc: 500, reply: 1 };
    const twice = read([...round, extra]);
    expect(valueOf(twice.start.serviceCalls)).toBe(2);
    expect(valueOf(twice.start.enqueueCalls)).toBe(1);
  });

  test("the test's own clock stamp gives a second, separately named latency", () => {
    const stamped = read(round, { tapNs: { start: 0.9 * S, advance: 3.4 * S } });
    expect(valueOf(stamped.start.clockLatencyMs)).toBeCloseTo(220, 6);
    expect(valueOf(stamped.advance.clockLatencyMs)).toBeCloseTo(170, 6);
    expect(whyMissing(found.start.clockLatencyMs)).toContain("no clock stamp");
  });
});

describe("a trace whose markers did not arrive, with the test's own clock stamps", () => {
  const noMarkers = round.filter((e) => !(e.kind === "print" && e.tid === 3001));
  const stamps = { tapNs: { start: 0.9 * S, advance: 3.4 * S } };

  test("the marker latency stays missing and the stamp gives the tap-to-post time", () => {
    const stamped = read(noMarkers, stamps);
    expect(valueOf(stamped.start.latencyMs)).toBeNull();
    expect(whyMissing(stamped.start.latencyMs)).toContain("marker");
    expect(valueOf(stamped.start.clockLatencyMs)).toBeCloseTo(220, 6);
    expect(valueOf(stamped.advance.clockLatencyMs)).toBeCloseTo(170, 6);
  });

  test("the CPU time and the calls are read from the stamp, and the reading says so", () => {
    const stamped = read(noMarkers, stamps);
    expect(stamped.start.anchor).toBe("clock stamp");
    // The window starts at 0.9 s, 100 ms before the marker's, and every CPU is idle until 1.0 s.
    expect(valueOf(stamped.start.cpuMs)).toBeCloseTo(450, 6);
    expect(valueOf(stamped.start.serviceCalls)).toBe(2);
    expect(valueOf(stamped.advance.cpuMs)).toBeCloseTo(100, 6);
    expect(read(round, stamps).start.anchor).toBe("marker");
  });

  test("a tap with no marker and no stamp stays missing while the other tap is read", () => {
    const onlyStart = read(noMarkers, { tapNs: { start: 0.9 * S } });
    expect(valueOf(onlyStart.start.clockLatencyMs)).toBeCloseTo(220, 6);
    expect(valueOf(onlyStart.advance.clockLatencyMs)).toBeNull();
    expect(onlyStart.advance.anchor).toBeNull();
    expect(whyMissing(onlyStart.advance.cpuMs)).toContain("marker");
  });

  test("the 2 s rule holds for a stamp too", () => {
    const early = read(noMarkers, { tapNs: { start: 0.9 * S, advance: 1.5 * S } });
    expect(valueOf(early.advance.clockLatencyMs)).toBeNull();
    expect(whyMissing(early.advance.clockLatencyMs)).toContain("2 s");
  });
});

describe("what is not in the trace is missing, never 0", () => {
  test("without the markers every measure of the update is missing and says the marker", () => {
    const noMarkers = read(round.filter((e) => !(e.kind === "print" && e.tid === 3001)));
    for (const update of [noMarkers.start, noMarkers.advance]) {
      for (const measure of [update.latencyMs, update.cpuMs, update.serviceCalls, update.enqueueCalls]) {
        expect(valueOf(measure)).toBeNull();
        expect(whyMissing(measure)).toContain("marker");
      }
    }
  });

  test("without a post from system_server the measures are missing, the marker is not blamed", () => {
    const noPost = read(round.filter((e) => !(e.kind === "print" && e.tid === 1001 && e.buf.includes("enqueue"))));
    expect(valueOf(noPost.start.latencyMs)).toBeNull();
    expect(whyMissing(noPost.start.latencyMs)).toContain("enqueueNotificationWithTag");
    expect(valueOf(noPost.start.cpuMs)).toBeNull();
    expect(valueOf(noPost.start.serviceCalls)).toBeNull();
  });

  test("a post that is answered to another app is not the app's post", () => {
    const events = [...marker(START_AT, MARKER_START), ...call(1.12 * S, POST, 2000), ...run(0, 501, "main", 1 * S, 1.1 * S)];
    const other = read(events);
    expect(valueOf(other.start.latencyMs)).toBeNull();
    expect(whyMissing(other.start.latencyMs)).toContain("answered to the app");
  });

  test("a trace without system_server in its process list says so", () => {
    const noService = read(round, {}, [[500, APP], [3000, LAB]]);
    expect(valueOf(noService.start.latencyMs)).toBeNull();
    expect(whyMissing(noService.start.latencyMs)).toContain("system_server");
  });

  test("an app that is not in the process list is found by the pid the probe recorded, or not at all", () => {
    const noApp: Array<[number, string]> = [[1000, "system_server"], [3000, LAB]];
    const unknown = read(round, {}, noApp);
    expect(valueOf(unknown.start.latencyMs)).toBeNull();
    expect(valueOf(unknown.start.cpuMs)).toBeNull();
    const recorded = read(round, { appPids: [500] }, noApp);
    expect(valueOf(recorded.start.latencyMs)).toBeCloseTo(120, 6);
    expect(valueOf(recorded.start.cpuMs)).toBeCloseTo(450, 6);
  });

  test("a trace with no scheduling events has no CPU time, not 0 ms", () => {
    const noSched = read(round.filter((e) => e.kind !== "switch"));
    expect(valueOf(noSched.start.latencyMs)).toBeCloseTo(120, 6);
    expect(valueOf(noSched.start.cpuMs)).toBeNull();
    expect(whyMissing(noSched.start.cpuMs)).toContain("sched_switch");
    expect(valueOf(noSched.start.serviceCalls)).toBe(2);
  });

  test("a trace that ends before the window does keeps the latency and loses the CPU time", () => {
    const cut = read(round.filter((e) => e.ts < 3.9 * S));
    expect(valueOf(cut.advance.latencyMs)).toBeCloseTo(70, 6);
    expect(valueOf(cut.advance.cpuMs)).toBeNull();
    expect(whyMissing(cut.advance.cpuMs)).toContain("ends before");
  });
});

describe("CPU time is missing, not 0, when the app's threads or the scheduling state are unknown", () => {
  // The app's process (500) is not in the process list; its threads are, except the main thread,
  // whose tid is the pid (the scan lists a process's main thread among the processes only).
  const noApp: Array<[number, string]> = [[1000, "system_server"], [3000, LAB]];
  const withRender: Array<[number, number, string]> = [[502, 500, "RenderThread"], [1001, 1000, "binder:1000_1"], [3001, 3000, "instr"]];
  const base: SourceSpec[] = [
    ...marker(START_AT, MARKER_START),
    ...call(1.12 * S, POST),
    ...[0, 1].map((cpu): SourceSpec => ({ kind: "switch", ts: 0.5 * S, cpu, nextTid: 0, nextComm: "swapper" })),
    { kind: "switch", ts: 5.0 * S, cpu: 0, nextTid: 0, nextComm: "swapper" },
  ];
  const readWith = (events: SourceSpec[], list: Array<[number, number, string]>) =>
    readLiveRound(buildSourceTrace(events, noApp, list), APP, { appPids: [500] });

  test("a thread whose tid is the app's pid is the app's main thread", () => {
    const events = [...base, ...run(0, 500, "main", 1.0 * S, 1.3 * S), ...run(1, 502, "RenderThread", 1.5 * S, 1.6 * S)];
    expect(valueOf(readWith(events, withRender).start.cpuMs)).toBeCloseTo(400, 6);
  });

  test("no thread of the app in the process list means no CPU time", () => {
    const events = [...base, ...run(0, 777, "other", 1.0 * S, 1.3 * S)];
    const unknown = readWith(events, withRender.filter(([tid]) => tid !== 502));
    expect(valueOf(unknown.start.cpuMs)).toBeNull();
    expect(whyMissing(unknown.start.cpuMs)).toContain("not in the process list");
    expect(valueOf(unknown.start.latencyMs)).toBeCloseTo(120, 6);
  });

  test("a CPU with no scheduling event before the window makes the CPU time unknown", () => {
    const quiet = read([...round, { kind: "bundle", cpu: 3 }]);
    expect(valueOf(quiet.start.cpuMs)).toBeNull();
    expect(whyMissing(quiet.start.cpuMs)).toContain("CPU 3");
    const late = read([...round, { kind: "switch", ts: 1.5 * S, cpu: 3, nextTid: 0, nextComm: "swapper" }]);
    expect(valueOf(late.start.cpuMs)).toBeNull();
    expect(whyMissing(late.start.cpuMs)).toContain("CPU 3");
    expect(valueOf(late.start.serviceCalls)).toBe(2);
  });

  test("events the kernel lost make the CPU time unknown", () => {
    const lost = read([...round, { kind: "bundle", cpu: 1, lostEvents: true }]);
    expect(valueOf(lost.start.cpuMs)).toBeNull();
    expect(whyMissing(lost.start.cpuMs)).toContain("lost");
    expect(valueOf(lost.start.latencyMs)).toBeCloseTo(120, 6);
  });
});

describe("the stamp is used only when the trace is on the boot clock", () => {
  const stamps = { tapNs: { start: 0.9 * S, advance: 3.4 * S } };
  const otherClock: SourceSpec = { kind: "bundle", cpu: 0, clock: 3 };

  test("a trace on another ftrace clock refuses the stamp", () => {
    const refused = read([...round, otherClock], stamps);
    expect(valueOf(refused.start.clockLatencyMs)).toBeNull();
    expect(whyMissing(refused.start.clockLatencyMs)).toContain("boot clock");
    expect(valueOf(refused.start.latencyMs)).toBeCloseTo(120, 6);
    expect(refused.start.anchor).toBe("marker");
  });

  test("without markers a refused stamp leaves nothing to anchor on", () => {
    const noMarkers = round.filter((e) => !(e.kind === "print" && e.tid === 3001));
    const refused = read([...noMarkers, otherClock], stamps);
    expect(refused.start.anchor).toBeNull();
    expect(valueOf(refused.start.cpuMs)).toBeNull();
    expect(whyMissing(refused.start.cpuMs)).toContain("boot clock");
  });
});

describe("each marker is paired with its own post", () => {
  test("events written out of time order read the same", () => {
    const shuffled = [...round].sort((a, b) => ((a.ts * 7919) % 1013) - ((b.ts * 7919) % 1013));
    expect(shuffled).not.toEqual(round);
    expect(read(shuffled)).toEqual(read(round));
  });

  test("a Start with no post does not take the Advance's post", () => {
    const events = round.filter((e) => !(e.kind === "print" && e.tid === 1001 && e.ts < 2 * S && e.buf.includes("enqueue")));
    const lone = read(events);
    expect(valueOf(lone.start.latencyMs)).toBeNull();
    expect(valueOf(lone.advance.latencyMs)).toBeCloseTo(70, 6);
  });

  test("an Advance tapped less than 2 s after the last post is not measured", () => {
    const early = read([...round.filter((e) => !(e.kind === "print" && e.tid === 3001 && e.ts >= 3 * S)), ...marker(1.5 * S, MARKER_ADVANCE)]);
    expect(valueOf(early.advance.latencyMs)).toBeNull();
    expect(whyMissing(early.advance.latencyMs)).toContain("2 s");
  });
});

describe("percentiles and the summary", () => {
  const values = Array.from({ length: 20 }, (_, i) => 20 - i);

  test("the median and the 90th percentile interpolate between ranks", () => {
    expect(percentile([1, 2, 3, 4], 0.5)).toBe(2.5);
    const summary = summarize(values);
    expect(summary).toMatchObject({ n: 20, median: 10.5, min: 1, max: 20 });
    expect(summary?.p90).toBeCloseTo(18.1, 9);
  });

  test("no values have no summary", () => {
    expect(summarize([])).toBeNull();
  });
});

describe("the report of a probe 12 folder", () => {
  const folder = mkdtempSync(join(tmpdir(), "lab-live-"));
  afterAll(() => rmSync(folder, { recursive: true, force: true }));
  const writeTrace = (name: string, bytes: Uint8Array) => writeFileSync(join(folder, name), bytes);
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "arm-01-meta.txt"), `arm=1\nlabel=G\npackage=${APP}\nr01_start_ns=${0.9 * S}\nr01_advance_ns=${3.4 * S}\nr02_start_ns=${0.9 * S}\nr02_advance_ns=${3.4 * S}\nstart_moved=0\nadvance_moved=1\nrounds_done=3\ncompleted=1`);
  writeFileSync(join(folder, "arm-02-meta.txt"), `arm=2\nlabel=C\npackage=dev.framebind.composetwin`);
  writeTrace("arm-01-r01-task.perfetto-trace", buildSourceTrace(round, processes, threads));
  writeTrace("arm-01-r02-task.perfetto-trace", buildSourceTrace(round.filter((e) => !(e.kind === "print" && e.tid === 3001)), processes, threads));
  writeTrace("arm-01-r03-task.perfetto-trace", buildSourceTrace(round, processes, threads).slice(0, 40));
  const report = formatLiveReport(folder);

  test("one block per arm, the statistics with n and the missing count", () => {
    expect(report).toContain("arm-01 G dev.framebind.gallery");
    expect(report).toMatch(/Start, tap to post \(ms\): median 120\.0, 90th percentile 120\.0, n=1, missing 2/);
    expect(report).toMatch(/Advance, tap to post \(ms\): median 70\.0.*n=1, missing 2/);
  });

  test("a round without markers is counted missing and its reason is printed once with its count", () => {
    expect(report).toMatch(/missing: 1 x marker missing/);
  });

  test("a cut-off trace is a missing round, not an error", () => {
    expect(report).toMatch(/1 x trace cut off|1 x trace unreadable/);
  });

  test("the test's own clock stamp is printed on its own line, with the rounds that had no marker", () => {
    expect(report).toMatch(/Start, from the test's clock stamp \(ms\): median 220\.0.*n=2, missing 1/);
    expect(report).toMatch(/Start anchored on the marker in 1 round, on the clock stamp in 1, on neither in 1/);
  });

  test("rounds anchored on the stamp have rows of their own for the CPU time and the calls", () => {
    expect(report).toMatch(/Start, CPU of the app's threads, tap to 1 s after the post \(ms\), rounds anchored on the marker: median 450\.0.*n=1, missing 1/);
    expect(report).toMatch(/Start, CPU of the app's threads, tap to 1 s after the post \(ms\), rounds anchored on the stamp: median 450\.0.*n=1, missing 0/);
    expect(report).toMatch(/Start, calls into the notification service in that window, rounds anchored on the stamp: median 2\.0/);
  });

  test("whether the buttons moved is printed, or that it was not checked", () => {
    expect(report).toContain("buttons after the rounds: start_moved=0 advance_moved=1");
    expect(report).toContain("buttons after the rounds: not checked");
  });

  test("a folder with no arm says so", () => {
    const empty = mkdtempSync(join(tmpdir(), "lab-live-empty-"));
    try {
      expect(formatLiveReport(empty)).toContain("no arm-NN-meta.txt");
    } finally {
      rmSync(empty, { recursive: true, force: true });
    }
  });
});
