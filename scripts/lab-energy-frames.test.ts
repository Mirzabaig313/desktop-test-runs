// Tests of scripts/lab-energy-frames.ts and the probe 7 sections of the CPU report, on logs, dumps
// and traces written here with known numbers. Run: bun test scripts/lab-energy-frames.test.ts
import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { nameAt, parseSched, processThreads, threadHistories } from "./lab-energy-cpu.ts";
import { formatCpuReport, loadCpuArms } from "./lab-energy-cpu-report.ts";
import { frameStats, latencyFrames, parseFrameLines, parseLatency, parseTimestats } from "./lab-energy-frames.ts";
import { loadArms } from "./lab-energy-report.ts";
import { buildSchedTrace, buildTrace, railSet, type SchedSpec } from "./lab-energy-test-support.ts";

const line = (frames: number, ui: number, render: number) =>
  `frames=${frames} ui_avg_us=${ui} ui_p99_us=${ui * 2} render_avg_us=${render} render_p99_us=${render * 2} atlas=4`;

describe("the gallery's frames= lines", () => {
  const epoch = [
    `1764590001.250  4242  4250 I Framebind: ${line(8, 100, 400)}`,
    `1764590002.250  4242  4250 I Framebind: ${line(6, 200, 500)}`,
    `1764590003.250  4242  4250 W Other: ${line(99, 1, 1)}`,
    "a line that is not a log line",
    `1764590009.250  4242  4250 I Framebind: warning=RendererProp count=1`,
  ].join("\n");

  test("reads epoch lines of the Framebind tag only", () => {
    const lines = parseFrameLines(epoch);
    expect(lines.map((l) => [l.epochMs, l.frames, l.uiAvgUs, l.renderAvgUs, l.uiP99Us])).toEqual([
      [1764590001250, 8, 100, 400, 200],
      [1764590002250, 6, 200, 500, 400],
    ]);
  });

  test("reads threadtime lines with a year and the device's zone", () => {
    // 2025-11-30 13:36:41.250 at UTC+5:30 is 08:06:41.250 UTC.
    const text = `11-30 13:36:41.250  4242  4250 I Framebind: ${line(8, 100, 400)}`;
    const [parsed] = parseFrameLines(text, { year: 2025, utcOffsetMin: 330 });
    expect(parsed.epochMs).toBe(Date.UTC(2025, 10, 30, 8, 6, 41, 250));
    expect(parseFrameLines(text)).toEqual([]);
  });

  test("sums the lines inside the window, weighting the time per frame by frames", () => {
    const stats = frameStats(parseFrameLines(epoch), 1764590000000, 1764590010000);
    expect(stats.lines).toBe(2);
    expect(stats.frames).toBe(14);
    expect(stats.perSecond).toBeCloseTo(1.4, 10);
    expect(stats.uiAvgUs).toBeCloseTo((8 * 100 + 6 * 200) / 14, 10);
    expect(stats.renderAvgUs).toBeCloseTo((8 * 400 + 6 * 500) / 14, 10);
    const none = frameStats(parseFrameLines(epoch), 1764590100000, 1764590110000);
    expect(none.frames).toBe(0);
    expect(none.uiAvgUs).toBeNull();
  });
});

describe("SurfaceFlinger's counts", () => {
  test("reads --latency: the period, and no frame that is not presented yet", () => {
    const text = "16666666\n1000000000 1000000000 1000000000\n1125000000 1125000000 1130000000\n"
      + "1250000000 9223372036854775807 9223372036854775807\nnot a row\n";
    const latency = parseLatency(text)!;
    expect(latency.periodNs).toBe(16666666);
    expect(latency.presentNs).toEqual([1000000000, 1125000000]);
    expect(parseLatency("")).toBeNull();
    expect(parseLatency("Permission Denial: nope")).toBeNull();
  });

  test("counts the frames in the window and the rate over the history", () => {
    const presentNs = [0, 1, 2, 3, 4].map((i) => 1e12 + i * 125e6);
    const result = latencyFrames({ periodNs: 16666666, presentNs }, 1e12 + 100e6, 1e12 + 400e6);
    expect(result.inWindow).toBe(3); // 125 ms, 250 ms and 375 ms
    expect(result.coveredS).toBeCloseTo(0.5, 10);
    expect(result.perSecond).toBeCloseTo(8, 10);
    expect(result.medianIntervalMs).toBeCloseTo(125, 10);
  });

  test("sums the timestats records of the package's layers", () => {
    const text = [
      "layerName = dev.framebind.gallery/dev.framebind.gallery.MainActivity#123", "totalFrames = 300", "droppedFrames = 2",
      "layerName = ab12 dev.framebind.gallery/dev.framebind.gallery.MainActivity#123", "totalFrames = 20", "droppedFrames = 0",
      "layerName = VRI-dev.framebind.gallery/dev.framebind.gallery.MainActivity#9", "totalFrames = 5", "droppedFrames = 1",
      "layerName = dev.other/x#4", "totalFrames = 900", "droppedFrames = 9",
    ].join("\n");
    expect(parseTimestats(text, "dev.framebind.gallery")).toEqual({ records: 3, totalFrames: 325, droppedFrames: 3 });
    expect(parseTimestats(text, "dev.nothing")).toBeNull();
  });
});

const S = 1e9;
// The gallery is pid 500 (main thread 500); thread 510 is created by 500 as "Thread-2" and renamed;
// 520 is created by 510; 600 is created by an unrelated thread.
const events: SchedSpec[] = [
  { kind: "newtask", ts: 1.5 * S, cpu: 1, creatorTid: 500, tid: 510, comm: "Thread-2" },
  { kind: "rename", ts: 1.7 * S, cpu: 1, tid: 510, oldComm: "Thread-2", newComm: "fb-render" },
  { kind: "newtask", ts: 1.8 * S, cpu: 2, creatorTid: 510, tid: 520, comm: "Thread-3" },
  { kind: "newtask", ts: 1.9 * S, cpu: 2, creatorTid: 999, tid: 600, comm: "other" },
  { kind: "switch", ts: 2.5 * S, cpu: 1, nextTid: 510, nextComm: "fb-render" },
  { kind: "switch", ts: 3.5 * S, cpu: 1, nextTid: 0, nextComm: "swapper/1" },
  { kind: "switch", ts: 2.6 * S, cpu: 2, nextTid: 500, nextComm: "dev.framebind.gallery" },
  { kind: "switch", ts: 3.1 * S, cpu: 2, nextTid: 0, nextComm: "swapper/2" },
];
const trace = parseSched(buildSchedTrace(events, [[500, "dev.framebind.gallery"]], []));

describe("thread histories", () => {
  test("keeps the creator, the first name and each rename of a thread", () => {
    const history = threadHistories(trace).get(510)!;
    expect(history.creatorTid).toBe(500);
    expect(history.createdTs).toBe(1.5 * S);
    // Its first switch, at 2.5 s, adds nothing: it already has a name from its creation.
    expect(history.names.map((n) => [n.how, n.name, n.from ?? ""])).toEqual([
      ["new", "Thread-2", ""],
      ["rename", "fb-render", "Thread-2"],
    ]);
    expect(nameAt(history, 1.6 * S)).toBe("Thread-2");
    expect(nameAt(history, 2 * S)).toBe("fb-render");
    expect(nameAt(undefined, 0)).toBe("?");
  });

  test("names a thread by the first switch when its creation is not in the trace", () => {
    const history = threadHistories(trace).get(500)!;
    expect(history.creatorTid).toBeNull();
    expect(history.names).toEqual([{ ts: 2.6 * S, name: "dev.framebind.gallery", how: "seen" }]);
  });

  test("finds the threads a thread of the process created, and no others", () => {
    expect([...processThreads(trace, [500])].sort()).toEqual([500, 510, 520]);
    expect(processThreads(trace, [999]).has(600)).toBe(true);
  });
});

describe("the probe 7 report of a run on disk", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-frames-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  const folder = join(dir, "run");
  mkdirSync(folder, { recursive: true });
  const prefix = join(folder, "arm-01-");
  const meta = [
    "arm=1", "label=S6", "kind=s6", "round=1", "package=dev.framebind.gallery", "window_start_ms=2000", "window_end_ms=42000",
    "arm_ms=40000", "window_start_epoch_ms=1764590000000", "window_end_epoch_ms=1764590040000",
    "window_start_mono_ns=5000000000000", "window_end_mono_ns=5040000000000", "utc_offset_min=330",
    "events_accepted=0", "events_total=0", "thermal_before=0", "first_row_before_text=Card 1", "first_row_after_text=Card 1",
  ].join("\n");
  writeFileSync(`${prefix}meta.txt`, meta);
  const times = Array.from({ length: 46 }, (_, i) => 1000 + i * 1000);
  writeFileSync(`${prefix}rails.perfetto-trace`, buildTrace(railSet(10).map((r) => ({ ...r, sampleTimes: times }))));
  writeFileSync(`${prefix}framebind-log.txt`, [
    `1763000000.000  4242  4250 I Framebind: ${line(50, 1, 1)}`, // an earlier arm: outside the window
    `1764590005.000  4242  4250 I Framebind: ${line(8, 120, 450)}`,
    `1764590006.000  4242  4250 I Framebind: ${line(8, 120, 450)}`,
    `1764590007.000  4242  4250 I Framebind: ${line(8, 120, 450)}`,
  ].join("\n"));
  writeFileSync(`${prefix}sf-timestats.txt`, "layerName = dev.framebind.gallery/dev.framebind.gallery.MainActivity#7\ntotalFrames = 320\ndroppedFrames = 1\n");
  const mono = (i: number) => 5e12 + 10e9 + i * 125e6;
  writeFileSync(`${prefix}sf-latency.txt`, `16666666\n${[0, 1, 2, 3, 4].map((i) => `${mono(i)} ${mono(i)} ${mono(i)}`).join("\n")}\n`);
  writeFileSync(`${prefix}cpu-after.txt`, "## uptime\n100.00 0.00\n## proc dev.framebind.gallery 500\n"
    + "500 (dev.framebind.gallery) S 1 500 0 0 -1 0 0 0 0 0 10 10 0 0\n510 (fb-render) S 1 500 0 0 -1 0 0 0 0 0 10 10 0 0\n");
  writeFileSync(`${prefix}task.perfetto-trace`, buildSchedTrace([
    ...events.map((e) => ({ ...e, ts: e.ts })),
  ], [[500, "dev.framebind.gallery"]], []));

  const arms = loadArms(dir);
  const report = formatCpuReport(arms, loadCpuArms(arms), 6);

  test("prints the gallery's frames a second, its time per frame and the compositor's count", () => {
    expect(report).toContain("Frames in the window");
    // 24 frames in a 40 s window: 0.6 a second; 320 presented: 8 a second; the 5-frame tail: 8 a second.
    expect(report).toMatch(/1\s+S6\s+s6\s+0\.6\s+120\s+450\s+8\.0\s+1\s+8\.0\s+125\.00/);
    expect(report).toMatch(/S6\s+n=1\s+drawn 0\.6\/s\s+presented 8\.0\/s\s+ui 120 us\s+render 450 us/);
  });

  test("prints the history of the gallery's threads, naming Thread-2 and who made it", () => {
    expect(report).toContain("Threads of dev.framebind.gallery in arm 1 (S6)");
    expect(report).toContain('created -0.50 s by 500 "dev.framebind.gallery"');
    expect(report).toContain('new "Thread-2" at -0.50 s; rename "Thread-2" -> "fb-render" at -0.30 s');
    // The thread made by thread 510 is a thread of the process too.
    expect(report).toContain('by 510 "fb-render"');
    expect(report).not.toMatch(/\b600\b.*created/);
  });

  test("uses Test Lab's logcat when an arm has no log of its own", () => {
    rmSync(`${prefix}framebind-log.txt`);
    // The device's wall clock (UTC+5:30) at epoch 1764590005 s, which is inside the window.
    const local = new Date(1764590005000 + 330 * 60_000);
    const two = (n: number) => String(n).padStart(2, "0");
    const stamp = `${two(local.getUTCMonth() + 1)}-${two(local.getUTCDate())} ${two(local.getUTCHours())}:${two(local.getUTCMinutes())}:${two(local.getUTCSeconds())}.000`;
    const logcat = parseFrameLines(`${stamp}  4242  4250 I Framebind: ${line(12, 7, 9)}`, {
      year: local.getUTCFullYear(),
      utcOffsetMin: 330,
    });
    const text = formatCpuReport(arms, loadCpuArms(arms), 6, logcat);
    expect(text).toMatch(/1\s+S6\s+s6\s+0\.3\s+7\s+9\s+8\.0/);
  });
});
