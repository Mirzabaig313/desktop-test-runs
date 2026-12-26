// Tests of scripts/glass-weight.ts on figures and log lines written here. Run: bun test scripts/glass-weight.test.ts
import { describe, expect, test } from "bun:test";
import { type Figures, glassWeights, median, roundsOf, summary } from "./glass-weight.ts";

const FIGURES: Figures = { passNs: 900_000, glassNs: 280_000, solidNs: 200_000, backdropPx: 100_000, blurPx: 100_000, compositePx: 250_000 };

describe("the weights", () => {
  test("give back the measured times with the model of weights.rs", () => {
    const w = glassWeights(FIGURES);
    expect(w).toEqual({ pass: 1.5, composite: 0.32 });
    expect((4 + 1) * FIGURES.backdropPx * w.pass + FIGURES.blurPx * w.pass).toBeCloseTo(FIGURES.passNs);
    expect(FIGURES.solidNs + FIGURES.compositePx * w.composite).toBeCloseTo(FIGURES.glassNs);
  });
  test("are refused for a composite of nothing or less", () => {
    expect(() => glassWeights({ ...FIGURES, glassNs: 200_000 })).toThrow("too noisy");
  });
  test("are refused for a figure that is missing", () => {
    for (const key of Object.keys(FIGURES)) {
      for (const bad of [0, Number.NaN]) expect(() => glassWeights({ ...FIGURES, [key]: bad })).toThrow("missing");
    }
  });
  test("median", () => {
    expect([median([3, 1, 2]), median([4, 1, 2, 3])]).toEqual([2, 2.5]);
    expect(() => median([])).toThrow();
  });
});

const log = (message: string) => `12-26 10:00:00.000  4242  4250 I Framebind: ${message}`;
const replay = (ns: number, glass = "") => log(`replay passes=32 frames=20 median_ns=${ns} p10_ns=1 p90_ns=9 surface_px=100${glass}`);
const times = (ns: number | string) => ` glass_median_ns=${ns} glass_p10_ns=${ns} glass_p90_ns=${ns}`;
const areas = "glass_backdrop_area_px=100000 glass_blur_area_px=100000 glass_composite_area_px=250000";
const report = (glassNs: string, reused = 0) => log(`report ui_ns=1 gpu_ns=2 glass_surfaces=1 ${areas} glass_reused=${reused} glass_gpu_ns=${glassNs}`);
const many = (line: string) => Array.from({ length: 6 }, () => line);

/** A round's log; the first line of each run is of other frames. */
const solid = (n: number) => [`arm=solid round=${n}`, replay(999_999), ...many(replay(200_000)), report("--")];
const glass = (n: number, ns = 280_000) => [`arm=glass round=${n}`, replay(999_999, times("--")), ...many(replay(ns, times(900_000))), report("3")];

describe("a log", () => {
  test("gives a round's figures without the first line", () => {
    expect(roundsOf([...solid(1), ...glass(1)].join("\n"))).toEqual([FIGURES]);
  });
  test("gives the median weights over the rounds as the line of weights.rs", () => {
    const text = [...solid(1), ...glass(1), ...solid(2), ...glass(2, 300_000), ...solid(3), ...glass(3, 290_000)].join("\n");
    expect(summary(roundsOf(text)).split("\n").at(-1)).toBe("    glass: Some(GlassWeights { pass: 1.50000, composite: 0.36000 }),");
  });
  const refused: [string, string[], string][] = [
    ["nothing", [], "no run"],
    ["a round with one arm", solid(1), "lacks one"],
    ["too few lines", [...solid(1).slice(0, 4), report("--"), ...glass(1)], "replay lines"],
    ["glass drawn solid", [...solid(1), ...glass(1).slice(0, -1), report("--")], "drawn again"],
    ["a backdrop kept", [...solid(1), ...glass(1).slice(0, -1), report("3", 1)], "drawn again"],
    ["glass in the solid arm", [...solid(1).slice(0, -1), report("3"), ...glass(1)], "surface solid"],
    ["no times of the pass", [...solid(1), "arm=glass round=1", ...many(replay(280_000, times("--"))), replay(280_000), report("3")], "times of the glass pass"],
    ["a glass warning", [...solid(1), ...glass(1), log("warning=GlassOverBudget count=1")], "warning=GlassOverBudget"],
    ["a refused property", [...solid(1), ...glass(1), log("warning=RendererProp count=1")], "warning=RendererProp"],
  ];
  for (const [what, lines, why] of refused) {
    test(`with ${what} is refused`, () => expect(() => roundsOf(lines.join("\n"))).toThrow(why));
  }
});
