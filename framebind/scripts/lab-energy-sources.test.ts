// Tests of scripts/lab-energy-sources.ts and scripts/lab-energy-sources-report.ts (the reader of
// probe 10, the source probe) on traces built here with known events. Run:
//   bun test scripts/lab-energy-sources.test.ts
import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describeSource, readSources } from "./lab-energy-sources.ts";
import { formatSourceReport } from "./lab-energy-sources-report.ts";
import { buildSourceTrace, type EmbeddedConfig, type SourceSpec } from "./lab-energy-test-support.ts";

const APP = "dev.framebind.gallery";
const SERVICE = "system_server";
const AIDL_CLIENT = "AIDL::java::INotificationManager::enqueueNotificationWithTag::client";
const AIDL_SERVER = "AIDL::java::INotificationManager::enqueueNotificationWithTag::server";

// The app is process 500 (thread 501 is its main thread), system_server is process 1000 (thread
// 1001), and a third process, 2000, is not the notification service.
const processes: Array<[number, string]> = [[500, APP], [1000, SERVICE], [2000, "surfaceflinger"]];
const threads: Array<[number, number, string]> = [[501, 500, "main"], [1001, 1000, "binder:1000_1"], [2001, 2000, "sf"]];

const asked: EmbeddedConfig = {
  dataSources: ["android.input.inputevent", "linux.ftrace", "linux.process_stats"],
  ftraceEvents: ["binder/binder_transaction"],
  atraceCategories: ["aidl"],
};

const everything: SourceSpec[] = [
  { kind: "input", ts: 1, layout: "packet", event: 1 },
  { kind: "input", ts: 2, layout: "packet", event: 3 },
  { kind: "input", ts: 3, layout: "packet", event: 5 }, // window dispatch: not an input event of the user
  { kind: "binder", ts: 4, tid: 501, toProc: 1000 },
  { kind: "binder", ts: 5, tid: 501, toProc: 1000 },
  { kind: "binder", ts: 6, tid: 2001, toProc: 1000 },
  { kind: "binder", ts: 7, tid: 501, toProc: 2000 }, // not to the notification service
  { kind: "binder", ts: 8, tid: 501, toProc: 1000, reply: 1 }, // the app's reply to a call from system_server
  { kind: "binder", ts: 8, tid: 1001, toProc: 500, reply: 1 }, // system_server's reply to a call from the app
  { kind: "print", ts: 9, tid: 501, buf: `B|500|${AIDL_CLIENT}\n` },
  { kind: "print", ts: 10, tid: 1001, buf: `B|1000|${AIDL_SERVER}\n` },
  { kind: "print", ts: 11, tid: 501, buf: "B|500|AIDL::java::IActivityManager::getRunningAppProcesses::client\n" },
  { kind: "print", ts: 12, tid: 501, buf: "E|500\n" },
  { kind: "print", ts: 13, tid: 501, buf: `S|500|${AIDL_CLIENT}|7\n` }, // an async slice, not the call
];

// `null` for the config means a trace with no config packet, and for the app no app named.
const read = (events: SourceSpec[], config: EmbeddedConfig | null = asked, app: string | null = APP) =>
  readSources(buildSourceTrace(events, processes, threads, config ?? undefined), app ?? undefined);

describe("a trace with every source", () => {
  const found = read(everything);

  test("counts the input events the dispatcher traced, not the window dispatches", () => {
    expect(found.input).toMatchObject({ state: "found", matched: 2, seen: 3 });
  });

  test("counts binder transactions to system_server, by who sent them, not replies or other targets", () => {
    expect(found.binder).toMatchObject({ state: "found", matched: 3, seen: 6, fromApp: 2, repliesToApp: 1 });
  });

  test("counts the slices that name enqueueNotificationWithTag, on each side", () => {
    expect(found.aidl).toMatchObject({ state: "found", matched: 2, seen: 3, fromApp: 1, fromService: 1 });
  });

  test("reads the input event of a newer Perfetto, inside the winscope extension", () => {
    const newer = read([{ kind: "input", ts: 1, layout: "winscope", event: 2 }]);
    expect(newer.input).toMatchObject({ state: "found", matched: 1 });
  });

  test("gives no split by app when no app is named", () => {
    const unnamed = read(everything, asked, null);
    expect(unnamed.binder.fromApp).toBeNull();
    expect(unnamed.aidl.fromApp).toBeNull();
    expect(unnamed.binder.matched).toBe(3);
  });
});

describe("binder calls from a thread the process scan did not list", () => {
  // The gallery's plugin-bg thread is made at the Start tap, inside the trace.
  const made = (ts: number, creator: number, tid: number, flags?: number): SourceSpec => ({ kind: "newtask", ts, creator, tid, flags });
  const call = (ts: number, tid: number): SourceSpec => ({ kind: "binder", ts, tid, toProc: 1000 });

  test("attributes a thread made in the trace to its creator's process", () => {
    expect(read([made(1, 501, 777), call(2, 777), call(3, 777)]).binder).toMatchObject({ matched: 2, fromApp: 2 });
  });

  test("follows a thread made by a thread made in the trace, whatever the order of the events", () => {
    expect(read([call(4, 778), made(3, 777, 778), made(1, 501, 777)]).binder).toMatchObject({ matched: 1, fromApp: 1 });
  });

  test("does not count a thread made by another process for the app", () => {
    expect(read([made(1, 2001, 779), call(2, 779)]).binder).toMatchObject({ matched: 1, fromApp: 0 });
  });

  test("takes a new process (no CLONE_THREAD) for a process of its own", () => {
    expect(read([made(1, 501, 900, 0), call(2, 900)]).binder).toMatchObject({ matched: 1, fromApp: 0 });
  });

  test("leaves a thread nobody made and nobody listed out of the app's count", () => {
    expect(read([call(1, 4242)]).binder).toMatchObject({ matched: 1, fromApp: 0 });
  });

  test("counts system_server's replies to the app's pid, whoever sent the call", () => {
    const reply = (ts: number, tid: number, toProc: number): SourceSpec => ({ kind: "binder", ts, tid, toProc, reply: 1 });
    const found = read([call(1, 4242), reply(2, 1001, 500), reply(3, 1001, 500), reply(4, 1001, 2000), reply(5, 2001, 500)]);
    expect(found.binder).toMatchObject({ matched: 1, fromApp: 0, repliesToApp: 2 });
  });

  test("takes the pids the probe recorded for the app when the process list does not name it", () => {
    const events = [call(1, 501), { kind: "binder", ts: 2, tid: 1001, toProc: 500, reply: 1 } as SourceSpec];
    const trace = buildSourceTrace(events, [[1000, SERVICE]], threads, asked);
    expect(readSources(trace, APP).binder).toMatchObject({ fromApp: 0, repliesToApp: 0 });
    expect(readSources(trace, APP, [500]).binder).toMatchObject({ fromApp: 1, repliesToApp: 1 });
  });
});

describe("a trace where a source is missing", () => {
  test("reports a source with no event as missing, with a count of 0 matches and 0 seen", () => {
    const nothing = read([]);
    for (const source of [nothing.input, nothing.binder, nothing.aidl]) {
      expect(source).toMatchObject({ state: "missing", matched: 0, seen: 0 });
    }
  });

  test("tells a source that reached the trace from one that matched nothing", () => {
    const events: SourceSpec[] = [
      { kind: "input", ts: 1, layout: "packet", event: 5 },
      { kind: "binder", ts: 2, tid: 501, toProc: 2000 },
      { kind: "print", ts: 3, tid: 1001, buf: "B|1000|AIDL::java::IActivityManager::getTasks::server\n" },
    ];
    const none = read(events);
    expect(none.input).toMatchObject({ state: "missing", seen: 1 });
    expect(none.binder).toMatchObject({ state: "missing", seen: 1 });
    expect(none.aidl).toMatchObject({ state: "missing", seen: 1 });
  });

  test("finds the service side of aidl with no slice from the app", () => {
    const serverOnly = read([{ kind: "print", ts: 1, tid: 1001, buf: `B|1000|${AIDL_SERVER}\n` }]);
    expect(serverOnly.aidl).toMatchObject({ state: "found", matched: 1, fromApp: 0, fromService: 1 });
  });

  test("reports binder as missing when system_server is not in the process list", () => {
    const trace = buildSourceTrace([{ kind: "binder", ts: 1, tid: 501, toProc: 1000 }], [[500, APP]], threads, asked);
    expect(readSources(trace, APP).binder).toMatchObject({ state: "missing", matched: 0, seen: 1 });
    expect(describeSource("binder", readSources(trace, APP).binder)).toContain("system_server is not in the process list");
  });

  test("reports a source the config did not ask for as not in the config, whatever the events", () => {
    const noInput: EmbeddedConfig = { ...asked, dataSources: ["linux.ftrace"] };
    const noBinder: EmbeddedConfig = { ...asked, ftraceEvents: ["sched/sched_switch"] };
    const noAidl: EmbeddedConfig = { ...asked, atraceCategories: ["gfx"] };
    expect(read(everything, noInput).input.state).toBe("not-in-config");
    expect(read(everything, noBinder).binder.state).toBe("not-in-config");
    expect(read(everything, noAidl).aidl.state).toBe("not-in-config");
    expect(read(everything, noInput).binder.state).toBe("found");
  });

  test("keeps a missing source apart from a trace that holds no config", () => {
    const unknown = read([], null);
    expect(unknown.input.state).toBe("missing");
    expect(describeSource("input", unknown.input)).toContain("the trace holds no config");
  });

  test("refuses a trace that ends inside a field", () => {
    const bytes = buildSourceTrace(everything, processes, threads, asked);
    expect(() => readSources(bytes.subarray(0, bytes.length - 3), APP)).toThrow("trace ends inside a field");
  });
});

describe("the words for a reading", () => {
  test("a missing source never reads as 0 events", () => {
    const text = describeSource("input", read([]).input);
    expect(text).toContain("missing");
    expect(text).not.toMatch(/\b0 (input )?events\b/);
  });

  test("a found source reads as its count, with the split", () => {
    expect(describeSource("binder", read(everything).binder)).toBe("found 3 (2 from the app, 1 reply to the app)");
    expect(describeSource("aidl", read(everything).aidl)).toBe("found 2 (1 from the app, 1 from system_server)");
    expect(describeSource("input", read(everything).input)).toBe("found 2");
  });

  test("a missing source that reached the trace says how many events of it were there", () => {
    const text = describeSource("binder", read([{ kind: "binder", ts: 1, tid: 501, toProc: 2000 }]).binder);
    expect(text).toBe("missing (1 binder transaction in the trace, none to system_server)");
  });

  test("a source not in the config says so", () => {
    expect(describeSource("aidl", read(everything, { ...asked, atraceCategories: [] }).aidl)).toBe("not in the config");
  });
});

describe("the report of a probe folder", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-sources-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  const meta = (label: string, pkg: string) => `arm=1\nlabel=${label}\npackage=${pkg}\ngrant_ok=1\ntap_start_accepted=2\n`;

  writeFileSync(join(dir, "arm-01-meta.txt"), meta("G", APP));
  writeFileSync(join(dir, "arm-01-task.perfetto-trace"), buildSourceTrace(everything, processes, threads, asked));
  writeFileSync(join(dir, "arm-02-meta.txt"), meta("C", "dev.framebind.composetwin"));
  writeFileSync(join(dir, "arm-02-task.perfetto-trace"), buildSourceTrace([], processes, threads, asked));
  writeFileSync(join(dir, "arm-03-meta.txt"), meta("X", APP));
  // The process list does not name the app; the pid file the probe wrote does.
  const noApp = buildSourceTrace(
    [{ kind: "binder", ts: 1, tid: 501, toProc: 1000 }, { kind: "binder", ts: 2, tid: 1001, toProc: 500, reply: 1 }],
    [[1000, SERVICE]], threads, asked,
  );
  writeFileSync(join(dir, "arm-04-meta.txt"), meta("P", APP));
  writeFileSync(join(dir, "arm-04-task.perfetto-trace"), noApp);
  writeFileSync(join(dir, "arm-04-app-pid.txt"), "500\n");
  writeFileSync(join(dir, "arm-05-meta.txt"), meta("Q", APP));
  writeFileSync(join(dir, "arm-05-task.perfetto-trace"), noApp);
  // An arm whose trace is cut off, between two arms that read.
  writeFileSync(join(dir, "arm-06-meta.txt"), meta("T", APP));
  const whole = buildSourceTrace(everything, processes, threads, asked);
  writeFileSync(join(dir, "arm-06-task.perfetto-trace"), whole.subarray(0, whole.length - 3));
  writeFileSync(join(dir, "arm-07-meta.txt"), meta("Z", APP));
  writeFileSync(join(dir, "arm-07-task.perfetto-trace"), whole);

  const report = formatSourceReport(dir);

  test("prints one block per arm with the three sources in the words of the reading", () => {
    expect(report).toContain("arm-01 G dev.framebind.gallery");
    expect(report).toContain("input events (android.input.inputevent): found 2");
    expect(report).toContain("binder to system_server: found 3 (2 from the app, 1 reply to the app)");
    expect(report).toContain("aidl enqueueNotificationWithTag: found 2 (1 from the app, 1 from system_server)");
  });

  test("prints a trace with no events as missing, never as 0", () => {
    const second = report.split("arm-02")[1].split("arm-03")[0];
    expect(second).toContain("input events (android.input.inputevent): missing");
    expect(second).not.toMatch(/: 0\b|found 0/);
  });

  test("says when an arm wrote no trace, and prints the arm's own numbers", () => {
    expect(report.split("arm-03")[1]).toContain("no trace");
    expect(report).toContain("grant_ok=1 tap_start_accepted=2");
  });

  test("reads the app's pid file, so a process list without the app still splits the calls", () => {
    expect(report.split("arm-04")[1].split("arm-05")[0]).toContain("binder to system_server: found 1 (1 from the app, 1 reply to the app)");
    expect(report.split("arm-05")[1].split("arm-06")[0]).toContain("binder to system_server: found 1 (0 from the app, 0 replies to the app)");
  });

  test("says a cut-off trace is cut off and goes on to the next arm", () => {
    expect(report.split("arm-06")[1].split("arm-07")[0]).toContain("trace cut off");
    expect(report.split("arm-07")[1]).toContain("aidl enqueueNotificationWithTag: found 2");
  });

  test("says so for a folder with no arm", () => {
    const empty = mkdtempSync(join(tmpdir(), "lab-energy-sources-empty-"));
    try {
      expect(formatSourceReport(empty)).toContain("no arm-NN-meta.txt");
    } finally {
      rmSync(empty, { recursive: true, force: true });
    }
  });
});
