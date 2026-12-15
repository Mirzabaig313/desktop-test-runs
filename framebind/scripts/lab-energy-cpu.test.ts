// Tests of scripts/lab-energy-cpu.ts and scripts/lab-energy-cpu-report.ts on traces and snapshot
// files built here with known numbers. Run: bun test scripts/lab-energy-cpu.test.ts
import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  averageMhz,
  clustersOf,
  cpuBusy,
  parseSched,
  parseSnapshot,
  pidsNamed,
  policyAverages,
  threadDeltas,
  threadUsage,
} from "./lab-energy-cpu.ts";
import { formatCpuReport, loadCpuArms } from "./lab-energy-cpu-report.ts";
import { loadArms } from "./lab-energy-report.ts";
import { buildSchedTrace, buildTrace, railSet, type SchedSpec } from "./lab-energy-test-support.ts";

const S = 1e9; // one second in ns
const processes: Array<[number, string]> = [[100, "dev.framebind.gallery"], [200, "/system/bin/surfaceflinger"]];
// The process scan lists no main thread among a process's threads (tid 100 and 200 are the pids).
const threads: Array<[number, number, string]> = [[101, 100, "RenderThread"], [300, 100, "late"]];

// cpu 0 (little): thread 100 from 1.0 s to 1.6 s, 500 MHz until 1.3 s, then 1000 MHz.
// cpu 4 (mid): thread 101 from 1.1 s to 1.5 s at 2000 MHz. cpu 8 (big): thread 200 from 1.2 s to 1.3 s, frequency unknown.
// cpu 1 (little): thread 300 from 1.2 s on, never switched out.
const events: SchedSpec[] = [
  { kind: "freq", ts: 0.9 * S, cpu: 0, khz: 500_000 },
  { kind: "switch", ts: 1.0 * S, cpu: 0, nextTid: 100, nextComm: "gallery-ui" },
  { kind: "freq", ts: 1.0 * S, cpu: 4, khz: 2_000_000 },
  { kind: "switch", ts: 1.1 * S, cpu: 4, nextTid: 101, nextComm: "RenderThread" },
  { kind: "switch", ts: 1.2 * S, cpu: 8, nextTid: 200, nextComm: "surfaceflinger" },
  { kind: "switch", ts: 1.2 * S, cpu: 1, nextTid: 300, nextComm: "late" },
  { kind: "freq", ts: 1.3 * S, cpu: 0, khz: 1_000_000 },
  { kind: "switch", ts: 1.3 * S, cpu: 8, nextTid: 0, nextComm: "swapper/8" },
  { kind: "idle", ts: 1.4 * S, cpu: 8, state: 1 },
  { kind: "switch", ts: 1.5 * S, cpu: 4, nextTid: 0, nextComm: "swapper/4" },
  { kind: "switch", ts: 1.6 * S, cpu: 0, nextTid: 0, nextComm: "swapper/0" },
];
const trace = parseSched(buildSchedTrace(events, processes, threads));
const { clusterOf } = clustersOf([]);
const ms = (ns: number) => Math.round(ns / 1e6);

describe("the sched trace", () => {
  test("reads the events in time order and the process tree", () => {
    expect(trace.events.length).toBe(events.length);
    expect(trace.events.map((e) => e.ts)).toEqual([...trace.events.map((e) => e.ts)].sort((a, b) => a - b));
    expect(trace.tgidOf.get(101)).toBe(100);
    // A main thread is attributed from the process entry: its tid is the pid.
    expect(trace.tgidOf.get(100)).toBe(100);
    expect(trace.tgidOf.get(200)).toBe(200);
    expect(trace.processName.get(200)).toBe("/system/bin/surfaceflinger");
    expect(trace.firstTs).toBe(0.9 * S);
    expect(trace.lastTs).toBe(1.6 * S);
  });

  test("finds a process by its command line or the end of its path", () => {
    expect([...pidsNamed(trace, "dev.framebind.gallery")]).toEqual([100]);
    expect([...pidsNamed(trace, "surfaceflinger")]).toEqual([200]);
    expect(pidsNamed(trace, "nothing").size).toBe(0);
  });

  test("counts CPU time inside the window by thread, cluster and frequency", () => {
    const usage = threadUsage(trace, 1.05 * S, 1.55 * S, clusterOf, 3);
    const ui = usage.get(100)!;
    expect(ms(ui.ns)).toBe(500);
    expect(ui.clusterNs.map(ms)).toEqual([500, 0, 0]);
    expect(Math.round(averageMhz(ui)!)).toBe(750); // 250 ms at 500 MHz, 250 ms at 1000 MHz
    expect(ui.pid).toBe(100);
    const render = usage.get(101)!;
    expect(ms(render.ns)).toBe(400);
    expect(render.clusterNs.map(ms)).toEqual([0, 400, 0]);
    expect(Math.round(averageMhz(render)!)).toBe(2000);
  });

  test("keeps a thread of unknown frequency out of the average", () => {
    const flinger = threadUsage(trace, 1.05 * S, 1.55 * S, clusterOf, 3).get(200)!;
    expect(ms(flinger.ns)).toBe(100);
    expect(flinger.clusterNs.map(ms)).toEqual([0, 0, 100]);
    expect(averageMhz(flinger)).toBeNull();
  });

  test("does not count idle, and stops a running thread at the end of the trace", () => {
    const usage = threadUsage(trace, 1.05 * S, 5 * S, clusterOf, 3);
    expect(usage.has(0)).toBe(false);
    expect(ms(usage.get(300)!.ns)).toBe(400); // from 1.2 s to the last event at 1.6 s
    expect(ms(usage.get(100)!.ns)).toBe(550); // 1.05 s to 1.6 s
  });

  test("counts only what is inside the window", () => {
    const usage = threadUsage(trace, 1.4 * S, 1.45 * S, clusterOf, 3);
    expect(ms(usage.get(100)!.ns)).toBe(50);
    expect(usage.has(200)).toBe(false);
  });

  test("refuses a trace that ends inside a field", () => {
    const bytes = buildSchedTrace(events, processes, threads);
    expect(() => parseSched(bytes.subarray(0, bytes.length - 3))).toThrow("trace ends inside a field");
  });
});

const before = `## uptime
100.50 400.00
## stat
cpu  1 1 1 1 1 1 1 1
cpu0 100 0 50 800 50 0 0 0
cpu4 10 0 10 70 10 0 0 0
## policy policy0 related=0 1 2 3
500000 1000
1000000 3000
## policy policy4 related=4 5 6 7
2000000 4000
## policy policy8 related=8
2500000 10
## proc dev.framebind.gallery 1234
1234 (dev.framebind.gallery) S 1 1234 0 0 -1 4194560 100 0 0 0 300 100 0 0
1240 (RenderThread) S 1 1234 0 0 -1 4194560 100 0 0 0 50 10 0 0
## proc surfaceflinger 600
600 (surfaceflinger) S 1 600 0 0 -1 4194560 100 0 0 0 20 20 0 0
`;
const after = `## uptime
160.60 800.00
## stat
cpu  1 1 1 1 1 1 1 1
cpu0 200 0 100 1600 100 0 0 0
cpu4 20 0 20 140 20 0 0 0
## policy policy0 related=0 1 2 3
500000 1500
1000000 3500
## policy policy4 related=4 5 6 7
2000000 4400
## policy policy8 related=8
2500000 10
## proc dev.framebind.gallery 1234
1234 (dev.framebind.gallery) S 1 1234 0 0 -1 4194560 100 0 0 0 330 110 0 0
1240 (RenderThread) S 1 1234 0 0 -1 4194560 100 0 0 0 90 20 0 0
1250 (a b) c) S 1 1234 0 0 -1 4194560 100 0 0 0 5 5 0 0
## proc surfaceflinger 600
600 (surfaceflinger) S 1 600 0 0 -1 4194560 100 0 0 0 30 40 0 0
`;

describe("the /proc and /sys snapshots", () => {
  const b = parseSnapshot(before);
  const a = parseSnapshot(after);

  test("reads the uptime, the policies and the threads", () => {
    expect(b.uptimeS).toBe(100.5);
    expect(b.policies.map((p) => p.cpus)).toEqual([[0, 1, 2, 3], [4, 5, 6, 7], [8]]);
    expect(b.processes.map((p) => p.name)).toEqual(["dev.framebind.gallery", "surfaceflinger"]);
    expect(b.processes[0].threads.get(1234)).toEqual({ comm: "dev.framebind.gallery", ticks: 400 });
  });

  test("reads a thread name that holds spaces and a parenthesis", () => {
    expect(a.processes[0].threads.get(1250)).toEqual({ comm: "a b) c", ticks: 10 });
  });

  test("gives CPU ms per thread, counting a new thread from zero", () => {
    const deltas = threadDeltas(b, a, "dev.framebind.gallery");
    expect(deltas.map((d) => [d.comm, d.ms])).toEqual([["RenderThread", 500], ["dev.framebind.gallery", 400], ["a b) c", 100]]);
    expect(threadDeltas(b, a, "surfaceflinger")[0].ms).toBe(300);
    expect(threadDeltas(b, a, "nothing")).toEqual([]);
  });

  test("gives the busy share of each CPU", () => {
    const busy = cpuBusy(b, a);
    expect(busy.get(0)).toBeCloseTo(0.15, 10); // 150 busy ticks of 1000
    expect(busy.get(4)).toBeCloseTo(0.2, 10);
  });

  test("gives the average frequency of each policy", () => {
    const averages = policyAverages(b, a);
    expect(averages[0].mhz).toBe(750); // 500 ticks at 500 MHz, 500 at 1000 MHz
    expect(averages[1].mhz).toBe(2000);
    expect(averages[2].mhz).toBeNull(); // no time passed in policy8
  });

  test("names the clusters from the policies, little to big", () => {
    const { clusterOf: of, names } = clustersOf(b.policies);
    expect(names).toEqual(["little", "mid", "big"]);
    expect([0, 3, 4, 7, 8].map(of)).toEqual([0, 0, 1, 1, 2]);
  });

  test("ignores lines that do not parse", () => {
    const messy = parseSnapshot("## proc x 1\nnot a stat line\n1 (a) S 1 1 0 0\n## stat\ncpu0 broken\n");
    expect(messy.processes[0].threads.size).toBe(0);
    expect(messy.cpuTicks.size).toBe(1);
  });
});

describe("the report of a run on disk", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-cpu-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  const folder = join(dir, "run");
  mkdirSync(folder, { recursive: true });
  const railTimes = Array.from({ length: 70 }, (_, i) => 1000 + i * 1000);
  const rails = (cpuScale: number) =>
    buildTrace(railSet(10).map((r) => ({ ...r, powerMw: r.subsystem.startsWith("CPU") ? r.powerMw * cpuScale : r.powerMw, sampleTimes: railTimes })));
  const meta = (n: number, label: string, kind: string, extra: string[] = []) =>
    [`arm=${n}`, `label=${label}`, `kind=${kind}`, "round=1", "package=dev.framebind.gallery", "window_start_ms=2000", "window_end_ms=62000",
      "arm_ms=60000", "events_accepted=10", "events_total=10", "thermal_before=0", "first_row_before_text=Row 1",
      `first_row_after_text=${kind === "fling" ? "Row 200" : "Row 1"}`, ...extra].join("\n");
  const arms: Array<[number, string, string, number]> = [[1, "floor", "floor", 1], [2, "G", "fling", 2], [3, "GF", "feed", 3], [4, "GF0", "feed", 4], [5, "rest", "rest", 1.5]];
  // Probe 5 and 6 arms: a sheets arm that ended with its dialog open, one that ended right, and S6.
  const extraArms: Array<[number, string, string, number, string[]]> = [
    [6, "Gsheets", "sheets", 2, ["end_state_ok=0", "end_state_details=end_card1=1 end_done=0 end_close=1"]],
    [7, "Csheets", "sheets", 3, ["end_state_ok=1", "end_state_details=end_card1=1 end_done=1 end_close=0"]],
    [8, "S6", "s6", 2, []],
    [9, "S6r", "s6", 1.8, []],
    [10, "S6p", "s6", 1.6, []],
  ];
  for (const [n, label, kind, scale, extra] of extraArms) {
    const prefix = join(folder, `arm-${String(n).padStart(2, "0")}-`);
    writeFileSync(`${prefix}meta.txt`, meta(n, label, kind, extra));
    writeFileSync(`${prefix}rails.perfetto-trace`, rails(scale));
  }
  for (const [n, label, kind, scale] of arms) {
    const prefix = join(folder, `arm-0${n}-`);
    writeFileSync(`${prefix}meta.txt`, meta(n, label, kind));
    writeFileSync(`${prefix}rails.perfetto-trace`, rails(scale));
    writeFileSync(`${prefix}cpu-before.txt`, before);
    writeFileSync(`${prefix}cpu-after.txt`, after);
  }
  // The window of the sched trace is 2 s to 62 s, so the events fall outside it: a trace with no time in the window.
  writeFileSync(join(folder, "arm-02-sched.perfetto-trace"), buildSchedTrace([
    { kind: "freq", ts: 1.9e9, cpu: 0, khz: 1_000_000 },
    { kind: "switch", ts: 2.0e9, cpu: 0, nextTid: 100, nextComm: "gallery-ui" },
    { kind: "switch", ts: 2.5e9, cpu: 0, nextTid: 0, nextComm: "swapper/0" },
  ], processes, threads));
  const loaded = loadArms(dir);
  const cpuArms = loadCpuArms(loaded);
  const report = formatCpuReport(loaded, cpuArms, 3);

  test("knows each arm's kind and does not warn about a list that cannot scroll", () => {
    expect(loaded.slice(0, 5).map((a) => a.kind)).toEqual(["floor", "fling", "feed", "feed", "rest"]);
    expect(loaded[4].warnings).toEqual([]);
    expect(loaded[2].warnings).toEqual([]);
  });

  test("prints the floor and the CPU rails over it", () => {
    expect(report).toContain("Floor: the lab app's empty activity in front, no input (1 arms)");
    // CPU rails are 360 mW at scale 1 and 720 at scale 2: 360 over the floor.
    expect(report).toMatch(/G {5}n=1 {2}360\.0/);
    expect(report).toMatch(/rest {2}n=1 {2}180\.0/);
  });

  test("prints GF against GF0 and GF against G beside the other pairs", () => {
    expect(report).toContain("GF against GF0");
    expect(report).toContain("GF against G\n");
    expect(report).not.toContain("G0 against G");
  });

  test("prints CPU ms per thread of the app, surfaceflinger and system_server", () => {
    expect(report).toContain("RenderThread");
    expect(report).toMatch(/app process: 1000 ms/);
    expect(report).toMatch(/surfaceflinger: 300 ms/);
    expect(report).toContain("system_server: 0 ms");
  });

  test("prints the cluster frequency from time_in_state and the busy share", () => {
    expect(report).toMatch(/little 15\.0% 750 MHz/);
    expect(report).toMatch(/mid 20\.0% 2000 MHz/);
  });

  test("prints the sched trace's threads by cluster when there is a trace", () => {
    const row = report.split("\n").find((line) => line.includes("gallery-ui") && line.includes("MHz") && line.includes("app"));
    // Arm 2's window is 2 s to 62 s; the thread ran 0.5 s on a little core at 1000 MHz.
    expect(row).toMatch(/gallery-ui +500 +0 +0 ms +1000 MHz/);
  });

  test("warns when a heavy screen ends in the wrong state", () => {
    expect(loaded[5].warnings).toEqual(["end state wrong (end_card1=1 end_done=0 end_close=1)"]);
    expect(loaded[6].warnings).toEqual([]);
  });

  test("prints the screen pairs of probe 5 and the resting pairs of probe 6", () => {
    for (const pair of ["S6 against rest", "S6r against S6", "S6p against S6r", "Gsheets against Csheets"]) {
      expect(report).toContain(pair);
    }
    // A pair is printed only when both of its apps have an arm.
    expect(report).not.toContain("Gsheets against Fsheets");
    expect(report).not.toContain("Gfeed against Cfeed");
    // S6p (1.6 x 360 mW of CPU) against S6r (1.8 x 360): 72 mW lower.
    expect(report).toMatch(/S6p against S6r\n\s+GPU[^\n]*\n\s+CPU\s+-72\.0 mW \(-11\.1%\)/);
  });

  test("takes the window length of an arm from its meta file", () => {
    const prefix = join(folder, "arm-11-");
    writeFileSync(`${prefix}meta.txt`, meta(11, "S6", "s6", ["arm_ms=50000"]).replace("window_end_ms=62000", "window_end_ms=52000"));
    writeFileSync(`${prefix}rails.perfetto-trace`, rails(2));
    const short = loadArms(dir).find((a) => a.number === 11)!;
    expect(short.warnings).toEqual([]);
    rmSync(`${prefix}meta.txt`);
    writeFileSync(`${prefix}meta.txt`, meta(11, "S6", "s6", ["arm_ms=50000"]));
    expect(loadArms(dir).find((a) => a.number === 11)!.warnings).toEqual(["window 60000 ms"]);
    rmSync(`${prefix}meta.txt`);
    rmSync(`${prefix}rails.perfetto-trace`);
  });

  test("says so when an app has no sched trace", () => {
    const without = formatCpuReport(loaded.filter((a) => a.label !== "G"), loadCpuArms(loaded.filter((a) => a.label !== "G")), 3);
    expect(without).toContain("no sched trace in this run");
  });
});
