// Tests of scripts/lab-energy-report.ts: the trace reader on the recorded probe 2 trace (a Pixel 8
// on Test Lab: 24 rails, 11 samples over 9.6 s), and the arithmetic and the report on traces built
// here with known numbers. Run: bun test scripts/lab-energy-report.test.ts
import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  averagePowerMw,
  compareApps,
  energyAt,
  formatReport,
  groupPowerMw,
  loadArms,
  median,
  parseMeta,
  parseRails,
  spread,
  summarizeApp,
  type Rail,
} from "./lab-energy-report.ts";

import { buildTrace, railSet } from "./lab-energy-test-support.ts";

describe("the recorded probe 2 trace", () => {
  const rails = parseRails(new Uint8Array(readFileSync(join(import.meta.dir, "fixtures/lab-energy/probe2-rails.perfetto-trace"))));
  const byName = (name: string) => rails.find((rail) => rail.name === name) as Rail;
  const power = (name: string) => {
    const s = byName(name).samples;
    return averagePowerMw(byName(name), s[0].t, s[s.length - 1].t) as number;
  };

  test("holds 24 rails of 11 samples", () => {
    expect(rails.length).toBe(24);
    expect(rails.every((rail) => rail.samples.length === 11)).toBe(true);
  });

  test("names the two GPU rails with their subsystem", () => {
    expect(byName("S2S_VDD_G3D").subsystem).toBe("GPU");
    expect(byName("S8S_VDD_G3D_L2").subsystem).toBe("GPU");
  });

  test("gives the average power that was read by hand", () => {
    expect(Math.abs(power("S2S_VDD_G3D") - 4.1)).toBeLessThan(0.05);
    expect(Math.abs(power("S8S_VDD_G3D_L2") - 1.6)).toBeLessThan(0.05);
    expect(Math.abs(power("VSYS_PWR_DISPLAY") - 98.5)).toBeLessThan(0.05);
    expect(Math.abs(power("S4M_VDD_CPUCL0") - 445.9)).toBeLessThan(0.05);
  });

  test("sums the groups over the whole span", () => {
    // Each rail has its own sample times, a few ms apart: take the span all of them cover.
    const start = Math.max(...rails.map((rail) => rail.samples[0].t));
    const end = Math.min(...rails.map((rail) => rail.samples[10].t));
    const groups = groupPowerMw(rails, start, end);
    expect(Math.abs((groups.GPU as number) - 5.7)).toBeLessThan(0.5);
    expect(Math.abs((groups.display as number) - 148.5)).toBeLessThan(0.5);
    expect(Math.abs((groups.CPU as number) - 822.8)).toBeLessThan(2);
    expect(groups.memory as number).toBeGreaterThan(100);
  });
});

describe("power over a window", () => {
  test("interpolates the cumulative energy between samples", () => {
    const rail: Rail = { index: 0, name: "a", subsystem: "GPU", samples: [{ t: 1000, e: 0 }, { t: 2000, e: 100_000 }, { t: 4000, e: 500_000 }] };
    expect(energyAt(rail, 1500)).toBe(50_000);
    expect(energyAt(rail, 3000)).toBe(300_000);
    // 100 mW in the first second, 200 mW after: [1500, 3500] holds 0.5 s of the first and 1.5 s of the second.
    expect(averagePowerMw(rail, 1500, 3500)).toBe(175);
  });

  test("gives no number outside the samples or for an empty window", () => {
    const rail: Rail = { index: 0, name: "a", subsystem: "GPU", samples: [{ t: 1000, e: 0 }, { t: 2000, e: 100_000 }] };
    expect(averagePowerMw(rail, 500, 1500)).toBeNull();
    expect(averagePowerMw(rail, 1500, 2500)).toBeNull();
    expect(averagePowerMw(rail, 1500, 1500)).toBeNull();
  });

  test("reads a trace built here and sums each group", () => {
    const rails = parseRails(buildTrace(railSet(40)));
    expect(rails.length).toBe(9);
    const groups = groupPowerMw(rails, 1500, 5500);
    expect(groups.GPU).toBe(50);
    expect(groups.CPU).toBe(360);
    expect(groups.memory).toBe(160);
    expect(groups.display).toBe(100);
    expect(groups.all).toBe(40 + 10 + 300 + 40 + 20 + 70 + 90 + 100 + 5);
  });

  test("gives null for a group when the window is outside the samples", () => {
    const groups = groupPowerMw(parseRails(buildTrace(railSet(40))), 500, 5500);
    expect(Object.values(groups).every((value) => value === null)).toBe(true);
  });

  test("refuses a trace that ends inside a field", () => {
    const whole = buildTrace(railSet(40));
    expect(() => parseRails(whole)).not.toThrow();
    expect(() => parseRails(whole.subarray(0, whole.length - 5))).toThrow("trace ends inside a field");
    expect(() => parseRails(new Uint8Array([0x0a, 0x80]))).toThrow("trace ends inside a varint");
  });
});

describe("medians and differences", () => {
  test("median and spread", () => {
    expect(median([3, 1, 2])).toBe(2);
    expect(median([4, 1, 3, 2])).toBe(2.5);
    expect(spread([5, 1, 3])).toBe(4);
  });

  test("a difference larger than both spreads is beyond them, a smaller one is inside", () => {
    const wide = compareApps({ n: 4, median: 100, min: 99, max: 101, spread: 2 }, { n: 4, median: 200, min: 198, max: 204, spread: 6 });
    expect(wide.diffMw).toBe(-100);
    expect(wide.percent).toBe(-50);
    expect(wide.inside).toBe(false);
    const narrow = compareApps({ n: 4, median: 101, min: 99, max: 103, spread: 4 }, { n: 4, median: 100, min: 99, max: 102, spread: 3 });
    expect(narrow.inside).toBe(true);
  });
});

describe("a run of arms on disk", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-report-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));

  // Arm n of one round: label, GPU power. Window 2000 to 62000 ms, trace 1000 to 66000 ms.
  const arms = [
    ["G", 100], ["G0", 101], ["C", 200], ["F", 300], ["F", 304], ["C", 204], ["G0", 103], ["G", 102],
  ] as const;
  const trace = (gpuMw: number) => {
    const sampleTimes = Array.from({ length: 66 }, (_, i) => 1000 + i * 1000);
    return buildTrace(railSet(gpuMw).map((rail) => ({ ...rail, sampleTimes })));
  };
  const meta = (number: number, label: string, extra: Record<string, string> = {}) =>
    Object.entries({
      arm: String(number), label, round: "1", window_start_ms: "2000", window_end_ms: "62000",
      events_accepted: "100", events_total: "100", thermal_before: "0", thermal_after: "0",
      first_row_before_text: "Row 1", first_row_after_text: "Row 340", ...extra,
    }).map(([key, value]) => `${key}=${value}`).join("\n");

  arms.forEach(([label, gpuMw], i) => {
    const folder = join(dir, "nested", "shiba");
    mkdirSync(folder, { recursive: true });
    const prefix = join(folder, `arm-0${i + 1}-`);
    writeFileSync(`${prefix}meta.txt`, meta(i + 1, label));
    writeFileSync(`${prefix}rails.perfetto-trace`, trace(gpuMw));
  });
  // Arm 9 has no trace and a list that did not scroll; arm 10 has a thermal status before.
  writeFileSync(join(dir, "nested", "arm-09-meta.txt"), meta(9, "G", { first_row_after_text: "Row 1" }));
  writeFileSync(join(dir, "nested", "arm-10-meta.txt"), meta(10, "G", { thermal_before: "2" }));
  writeFileSync(join(dir, "nested", "arm-10-bstats-uid.txt"), "9,0,i,uid,10234,dev.framebind.gallery\n9,10234,l,pwi,uid,0.25,1\n");
  writeFileSync(join(dir, "nested", "arm-10-rails.perfetto-trace"), trace(110));

  // Arm 11 kept only the whole checkin (the filter found no uid on the phone): the reader takes the
  // meta file's uid and the line of that uid, not the first pwi line.
  writeFileSync(join(dir, "nested", "arm-11-meta.txt"), meta(11, "C", { uid: "10234" }));
  writeFileSync(
    join(dir, "nested", "arm-11-bstats-checkin.txt"),
    "9,10111,l,pwi,uid,9.5,0\n9,10234,l,pwi,uid,0.75,0\n9,0,l,bt,1\n",
  );
  writeFileSync(join(dir, "nested", "arm-11-rails.perfetto-trace"), trace(210));
  // Arm 12 has a checkin and a uid that is not in it.
  writeFileSync(join(dir, "nested", "arm-12-meta.txt"), meta(12, "C", { uid: "10999" }));
  writeFileSync(join(dir, "nested", "arm-12-bstats-checkin.txt"), "9,10111,l,pwi,uid,9.5,0\n");
  writeFileSync(join(dir, "nested", "arm-12-rails.perfetto-trace"), trace(210));

  const loaded = loadArms(dir);

  test("finds every arm in nested folders, in order", () => {
    expect(loaded.map((arm) => arm.number)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
  });

  test("takes the estimate of the meta file's uid from the whole checkin", () => {
    expect(loaded[10].batteryMah).toBe(0.75);
    expect(loaded[11].batteryMah).toBeNull();
  });

  test("reads the power of each group over the window", () => {
    expect(loaded[0].power.GPU).toBe(110);
    expect(loaded[2].power.GPU).toBe(210);
    expect(loaded[0].power.display).toBe(100);
  });

  test("warns about a missing trace, a list that did not scroll and a warm device", () => {
    expect(loaded[8].warnings).toContain("no trace file");
    expect(loaded[8].warnings).toContain("list did not scroll");
    expect(loaded[9].warnings).toContain("thermal status 2 before");
    expect(loaded[0].warnings).toEqual([]);
  });

  test("reads the battery statistics estimate of the uid", () => {
    expect(loaded[9].batteryMah).toBe(0.25);
    expect(loaded[0].batteryMah).toBeNull();
  });

  test("summarises an app over its arms", () => {
    const g = summarizeApp(loaded.slice(0, 8), "G", "GPU");
    expect(g).toEqual({ n: 2, median: 111, min: 110, max: 112, spread: 2 });
  });

  test("the report states the differences and when they are inside the spread", () => {
    const report = formatReport(loaded.slice(0, 8));
    expect(report).toContain("G against C");
    expect(report).toContain("G against F");
    expect(report).toContain("G0 against G");
    // G 111 against C 212: far beyond both spreads. G0 112 against G 111: inside the spread.
    expect(report).toMatch(/G against C\n\s+GPU\s+-101\.0 mW \(-47\.6%\)\s+lower, beyond the spread/);
    expect(report).toMatch(/G0 against G\n\s+GPU\s+\+1\.0 mW \(\+0\.9%\)\s+inside the spread/);
  });

  test("the report marks an arm with a warning", () => {
    expect(formatReport(loaded)).toContain("! no trace file");
  });

  test("a run without the scales file says they were not recorded", () => {
    expect(formatReport(loaded).split("\n")[0]).toBe("animation scales: not recorded in this run");
  });
});

describe("the animation scales at the top of the report", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-scales-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "arm-01-meta.txt"), "arm=1\nlabel=G\nround=1\nwindow_start_ms=0\nwindow_end_ms=60000\n");
  const scales = (mode: string, window: number, transition: number, animator: number) =>
    writeFileSync(
      join(dir, "00-animation-scales.txt"),
      `mode=${mode}\nwindow_x100=${window}\ntransition_x100=${transition}\nanimator_x100=${animator}`,
    );

  test("prints the scales found and says they were set to 1", () => {
    scales("set", 0, 0, 50);
    const first = formatReport(loadArms(dir)).split("\n")[0];
    expect(first).toBe("animation scales found on the phone: window 0, transition 0, animator 0.5; set to 1 for the run");
    expect(formatReport(loadArms(dir))).not.toContain("! a scale was 0");
  });

  test("warns when a scale of 0 was kept", () => {
    scales("keep", 100, 0, 100);
    const report = formatReport(loadArms(dir));
    expect(report.split("\n")[0]).toContain("window 1, transition 0, animator 1; kept as they were");
    expect(report).toContain("! a scale was 0 and was kept");
  });

  test("a kept scale of 1 has no warning", () => {
    scales("keep", 100, 100, 100);
    expect(formatReport(loadArms(dir))).not.toContain("! a scale was 0");
  });
});

describe("the warm-up line of the report", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-warmup-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "arm-01-meta.txt"), "arm=1\nlabel=G\nround=1\nwindow_start_ms=0\nwindow_end_ms=60000\n");
  const warmUp = (text: string) => writeFileSync(join(dir, "00-warmup.txt"), text);
  const warmUpLine = () => formatReport(loadArms(dir)).split("\n").filter((line) => line.includes("warm-up"));

  test("a run without the record says the warm-up was not recorded", () => {
    expect(warmUpLine()).toEqual(["warm-up: not recorded in this run"]);
  });

  test("names the warm-up arm and its length, and says it is not measured", () => {
    warmUp("label=Gfeed\nrequested_ms=120000\nwindow_ms=120004\nskipped=0\n");
    expect(warmUpLine()).toEqual(["warm-up before the first arm: Gfeed, 120 s, not measured"]);
  });

  test("warns when the warm-up did not run", () => {
    warmUp("label=G\nrequested_ms=120000\nwindow_ms=0\nskipped=1\n");
    expect(warmUpLine()).toEqual(["! warm-up skipped (G): the first arm can read high"]);
  });

  test("the warm-up record is no arm: loadArms still finds only the arm", () => {
    warmUp("label=G\nrequested_ms=120000\nwindow_ms=120004\nskipped=0\n");
    expect(loadArms(dir).length).toBe(1);
  });

  test("a record that is not a number of milliseconds is read as not recorded", () => {
    warmUp("label=G\nrequested_ms=abc\nwindow_ms=\nskipped=0\n");
    expect(warmUpLine()).toEqual(["warm-up: not recorded in this run"]);
  });
});

describe("the compile line of the report", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-compile-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "arm-01-meta.txt"), "arm=1\nlabel=G\nround=1\nwindow_start_ms=0\nwindow_end_ms=60000\n");
  const compile = (text: string) => writeFileSync(join(dir, "00-compile.txt"), text);
  const compileLines = () => formatReport(loadArms(dir)).split("\n").filter((line) => /compile/.test(line));

  test("a run without the record says the compile was not recorded", () => {
    expect(compileLines()).toEqual(["compile before the run: not recorded in this run"]);
  });

  test("names each app and its exit status", () => {
    compile("dev.framebind.gallery=0\ndev.framebind.composetwin=0\ndev.framebind.fluttertwin=0\n");
    expect(compileLines()).toEqual([
      "compile before the run (speed, forced): dev.framebind.gallery exit 0, " +
        "dev.framebind.composetwin exit 0, dev.framebind.fluttertwin exit 0",
    ]);
  });

  test("a failed compile is printed with its status and a warning", () => {
    compile("dev.framebind.gallery=0\ndev.framebind.composetwin=1\n");
    expect(compileLines()).toEqual([
      "compile before the run (speed, forced): dev.framebind.gallery exit 0, dev.framebind.composetwin exit 1",
      "! compile failed (dev.framebind.composetwin, exit 1): its first arm can read high",
    ]);
  });

  test("a record with no app line is read as not recorded", () => {
    compile("not a pair\n");
    expect(compileLines()).toEqual(["compile before the run: not recorded in this run"]);
  });

  test("the compile record is no arm: loadArms still finds only the arm", () => {
    compile("dev.framebind.gallery=0\n");
    expect(loadArms(dir).length).toBe(1);
  });
});

describe("meta files", () => {
  test("reads key=value lines and ignores the rest", () => {
    expect(parseMeta("arm=3\nlabel=G0\nnot a pair\nfirst_row_before_text=Row 1\n")).toEqual({
      arm: "3",
      label: "G0",
      first_row_before_text: "Row 1",
    });
  });
});
