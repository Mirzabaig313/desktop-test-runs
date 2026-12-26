// Tests of the GPU energy per push-and-pop cycle section of scripts/lab-energy-cpu-report.ts (probe
// 11), on runs written here with known numbers. Run: bun test scripts/lab-energy-cycle.test.ts
//
// An arm's window is 40 s and `flings=10` (its meta file counts the 10 cycles it sent); the GPU group
// reads `gpu + 10` mW (railSet), and the floor given is 2 mW, so an arm's energy per cycle is
// (gpu + 10 - 2) x 40 / 10 = (gpu + 8) x 4 mJ.
import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { formatCpuReport, loadCpuArms } from "./lab-energy-cpu-report.ts";
import { loadArms } from "./lab-energy-report.ts";
import { buildTrace, railSet } from "./lab-energy-test-support.ts";

const dir = mkdtempSync(join(tmpdir(), "lab-energy-cycle-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

const gal = "dev.framebind.gallery";
const comp = "dev.framebind.composetwin";

type ArmSpec = { label: string; gpuMw: number; kind?: string; flings?: number | null; presented?: number };

/** Writes a run of arms: meta, rails and the two snapshots, and SurfaceFlinger's frame counts where `presented` is set. */
function run(name: string, specs: ArmSpec[]): string {
  const folder = join(dir, name);
  mkdirSync(folder, { recursive: true });
  specs.forEach(({ label, gpuMw, kind = "transition", flings = 10, presented }, index) => {
    const number = index + 1;
    const pkg = label.startsWith("G") ? gal : comp;
    const prefix = join(folder, `arm-${String(number).padStart(2, "0")}-`);
    const meta = [`arm=${number}`, `label=${label}`, `kind=${kind}`, "round=1", `package=${pkg}`, "window_start_ms=2000", "window_end_ms=42000", "arm_ms=40000"];
    if (flings !== null) meta.push(`flings=${flings}`);
    writeFileSync(`${prefix}meta.txt`, meta.join("\n"));
    writeFileSync(`${prefix}rails.perfetto-trace`, buildTrace(railSet(gpuMw).map((rail) => ({ ...rail, sampleTimes: [1000, 5000, 50000] }))));
    const snapshot = ["## uptime", "100.00 0.00", `## proc ${pkg} 500`, "500 (main) S 1 1 0 0 -1 0 0 0 0 0 0 0 0 0"].join("\n");
    writeFileSync(`${prefix}cpu-before.txt`, snapshot);
    writeFileSync(`${prefix}cpu-after.txt`, snapshot);
    if (presented !== undefined) writeFileSync(`${prefix}sf-timestats.txt`, `layerName = ${pkg}/${pkg}.MainActivity#1\ntotalFrames = ${presented}\ndroppedFrames = 0\n`);
  });
  return folder;
}

const arms = (gpus: number[], label: string, kind = "transition", presented?: number): ArmSpec[] =>
  gpus.map((gpuMw) => ({ label, gpuMw, kind, presented }));
// Energies per cycle: 12, 13, 14 mW read 80, 84, 88 mJ; 17, 18, 19 read 100, 104, 108 mJ; 11 reads 76.
const report = (folder: string, floor: number | null = 2) => {
  const loaded = loadArms(folder);
  return formatCpuReport(loaded, loadCpuArms(loaded), 6, null, floor);
};
const section = (text: string) => text.slice(text.indexOf("GPU energy per push-and-pop cycle")).split("\n");
const line = (text: string, start: string) => section(text).find((l) => l.trimStart().startsWith(start)) ?? "";

describe("the GPU energy per push-and-pop cycle", () => {
  // Gallery 80, 84, 88: mean 84, sample sd 4, standard error 4 / sqrt 3 = 2.309. Twin 76, 88, 88: mean 84,
  // sd sqrt(48) = 6.928, standard error 4.000. Ratio 1.000; its error is
  // 1 x sqrt((2.309 / 84)^2 + (4 / 84)^2) = 0.05499, the interval 1 +- 1.96 x 0.05499 = 0.892 to 1.108.
  const level = run("level", [...arms([12, 13, 14], "Gtransition", "transition", 400), ...arms([11, 14, 14], "Ctransition", "transition", 480)]);

  test("prints n, median, mean, standard error and range per label", () => {
    const text = report(level);
    expect(text).toContain("GPU energy per push-and-pop cycle, (GPU mW - floor) x window s / cycles, in mJ; floor 2.00 mW (given with --gpu-floor)");
    expect(line(text, "Gtransition n=")).toBe("  Gtransition n=3  median 84.000 mJ [80.000 .. 88.000]  mean 84.000  standard error 2.309");
    expect(line(text, "Ctransition n=")).toBe("  Ctransition n=3  median 88.000 mJ [76.000 .. 88.000]  mean 84.000  standard error 4.000");
  });

  test("an interval that includes 1 reads level", () => {
    const text = report(level);
    expect(text).toContain("  Gtransition against Ctransition");
    expect(text).toContain("    ratio of the means x1.000, 95% interval 0.892 to 1.108");
    expect(text).toContain("    verdict: level (the interval includes 1)");
  });

  // Gallery 100, 104, 108 against twin 80, 84, 88: ratio 104 / 84 = 1.2381, error 1.2381 x
  // sqrt((2.309 / 104)^2 + (2.309 / 84)^2) = 0.04376, interval 1.152 to 1.324.
  test("an interval above 1 reads behind", () => {
    const text = report(run("behind", [...arms([17, 18, 19], "Gtransition"), ...arms([12, 13, 14], "Ctransition")]));
    expect(text).toContain("ratio of the means x1.238, 95% interval 1.152 to 1.324");
    expect(text).toContain("verdict: behind (the interval lies above 1)");
  });

  // The same arms swapped: ratio 84 / 104 = 0.8077, error 0.8077 x 0.03534 = 0.02854, interval 0.752 to 0.864.
  test("an interval below 1 reads ahead", () => {
    const text = report(run("ahead", [...arms([12, 13, 14], "Gtransition"), ...arms([17, 18, 19], "Ctransition")]));
    expect(text).toContain("ratio of the means x0.808, 95% interval 0.752 to 0.864");
    expect(text).toContain("verdict: ahead (the interval lies below 1)");
  });

  test("divides by the cycles the arm recorded", () => {
    // 20 cycles in the same 40 s window: half the energy of a 10-cycle arm (84 mJ -> 42 mJ).
    const text = report(run("cycles", [{ label: "Gtransition", gpuMw: 13, flings: 20 }, { label: "Ctransition", gpuMw: 13, flings: 20 }]));
    expect(line(text, "Gtransition n=")).toContain("median 42.000 mJ");
  });

  test("leaves out an arm that records no cycles and counts it", () => {
    const text = report(run("nocycles", [...arms([12, 14], "Gtransition"), { label: "Gtransition", gpuMw: 99, flings: null }, { label: "Gtransition", gpuMw: 99, flings: 0 }, ...arms([13, 13], "Ctransition")]));
    expect(line(text, "Gtransition n=")).toContain("n=2 ");
    expect(line(text, "Gtransition n=")).toContain("mean 84.000");
    expect(text).toContain("arms without a cycle count: 2");
  });

  test("gives no interval and no verdict with fewer than two arms of a label", () => {
    const text = report(run("single", [{ label: "Gtransition", gpuMw: 13 }, ...arms([12, 14], "Ctransition")]));
    expect(line(text, "Gtransition n=")).toContain("standard error -");
    expect(text).toContain("no interval: a label has fewer than 2 arms");
    expect(text).not.toContain("verdict:");
  });

  test("gives no verdict when a mean is not above 0", () => {
    // The twin reads 12 mW (gpu 2) against a floor of 12 mW: 0 mJ, so the ratio has no meaning.
    const text = report(run("zero", [...arms([12, 14], "Gtransition"), ...arms([2, 2], "Ctransition")]), 12);
    expect(text).toContain("no ratio: a mean is not above 0");
    expect(text).not.toContain("verdict:");
  });

  test("takes the floor from the floor arms when none is given", () => {
    const folder = run("floor", [{ label: "floor", gpuMw: 0, kind: "floor", flings: null }, ...arms([12, 14], "Gtransition"), ...arms([13, 13], "Ctransition")]);
    const text = report(folder, null);
    expect(text).toContain("floor 10.00 mW (the median of the floor arms)");
    // (22 - 10) x 40 / 10 = 48 mJ and (24 - 10) x 40 / 10 = 56 mJ.
    expect(line(text, "Gtransition n=")).toContain("mean 52.000");
  });

  test("keeps the per-frame section, and prints the cycle section after it", () => {
    const text = report(level);
    expect(text).toContain("GPU energy per presented frame");
    expect(text.indexOf("GPU energy per push-and-pop cycle")).toBeGreaterThan(text.indexOf("GPU energy per presented frame"));
  });

  test("prints no cycle section for arms that are not transition arms", () => {
    const text = report(run("feed", [...arms([12, 13], "Gfeed", "feed"), ...arms([12, 13], "Cfeed", "feed")]));
    expect(text).not.toContain("push-and-pop");
  });
});
