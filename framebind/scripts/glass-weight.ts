// The glass weight of the cost model from the log lines of `scripts/glass-weight.sh`: the gallery's calibration
// scene of the glass pass under replay, drawn with glass and with its solid fallback, in turn.
//   bun scripts/glass-weight.ts <log file>
// The file holds a line `arm=<solid|glass> round=<n>` before the lines of each start. The two weights go into
// `POCO_WEIGHTS.glass` in crates/framebind-gallery/src/tests/scene_set/weights.rs, whose model they belong to.
import { readFileSync } from "node:fs";

/** What one round measured: times in ns, areas in px of the surface or of the pass's own images. */
export type Figures = {
  /** The page, the shrink and the blur of one frame. */
  passNs: number;
  /** One replay pass of the scene with its glass composited, and with the solid fallback in its place. */
  glassNs: number;
  solidNs: number;
  /** `GlassCost`'s areas: the backdrop and the blur in half-size pixels. */
  backdropPx: number;
  blurPx: number;
  compositePx: number;
};

/** In ns per px, as `GlassWeights` in weights.rs. */
export type Weights = { pass: number; composite: number };

/** The page's pixels for one of the half-size backdrop: `PAGE_PER_BACKDROP` in weights.rs. */
const PAGE_PER_BACKDROP = 4;

/**
 * The weights that give back what was measured: the pass's time over every pixel it writes (the page, the
 * half-size backdrop, the blur), and what the composite costs past the solid fallback over the surface.
 */
export function glassWeights(f: Figures): Weights {
  if (![f.passNs, f.glassNs, f.solidNs, f.backdropPx, f.blurPx, f.compositePx].every((n) => Number.isFinite(n) && n > 0)) {
    throw new Error("a figure is missing or not above 0");
  }
  if (f.glassNs <= f.solidNs) {
    throw new Error(`the glass scene (${f.glassNs} ns) is no slower than the solid one (${f.solidNs} ns): the run is too noisy`);
  }
  return {
    pass: f.passNs / ((PAGE_PER_BACKDROP + 1) * f.backdropPx + f.blurPx),
    composite: (f.glassNs - f.solidNs) / f.compositePx,
  };
}

/** The middle value, or the mean of the two middle ones. */
export function median(values: number[]): number {
  if (values.length === 0) throw new Error("no value to take a median of");
  const sorted = [...values].sort((a, b) => a - b);
  const half = sorted.length >> 1;
  return sorted.length % 2 === 1 ? sorted[half] : (sorted[half - 1] + sorted[half]) / 2;
}

type Fields = Record<string, string>;
type Run = { arm: string; round: number; replays: Fields[]; reports: Fields[] };

/** Replay lines a run must have after the first, which may hold frames of the start. */
const MIN_LINES = 5;

function fieldsOf(line: string): Fields {
  return Object.fromEntries(line.split(/\s+/).filter((f) => f.includes("=")).map((f) => f.split("=", 2)));
}

function numbers(lines: Fields[], key: string): number[] {
  return lines.map((l) => Number(l[key])).filter((n) => Number.isFinite(n));
}

/** The runs of a log. Throws at a warning that says the figures are not of what was asked for. */
export function parseRuns(text: string): Run[] {
  const runs: Run[] = [];
  for (const raw of text.split("\n")) {
    const arm = /^arm=(solid|glass) round=(\d+)\s*$/.exec(raw);
    if (arm) {
      runs.push({ arm: arm[1], round: Number(arm[2]), replays: [], reports: [] });
      continue;
    }
    const message = /Framebind\s*:\s*(.*)$/.exec(raw)?.[1].trim();
    const run = runs.at(-1);
    if (message === undefined || run === undefined) continue;
    const warning = /^warning=(Glass|Replay|RendererProp)\w*/.exec(message);
    if (warning) throw new Error(`round ${run.round}, ${run.arm}: the gallery logged ${warning[0]}`);
    if (message.startsWith("replay ")) run.replays.push(fieldsOf(message));
    if (message.startsWith("report ")) run.reports.push(fieldsOf(message));
  }
  return runs;
}

/** The figures of one round from its two runs. */
function figuresOf(solid: Run, glass: Run): Figures {
  for (const run of [solid, glass]) {
    if (run.replays.length <= MIN_LINES) {
      throw new Error(`round ${run.round}, ${run.arm}: ${run.replays.length} replay lines, more than ${MIN_LINES} wanted`);
    }
  }
  // The first report may be of a frame before the scene; the last is of the scene. The solid one holds the
  // model of its surface too, and no time of a glass pass, since none ran.
  const [solidReport, report] = [solid.reports.at(-1), glass.reports.at(-1)];
  if (solidReport?.glass_surfaces !== "1" || solidReport.glass_gpu_ns !== "--") {
    throw new Error(`round ${solid.round}, solid: no report of the scene with its surface solid`);
  }
  if (report?.glass_surfaces !== "1" || report.glass_reused !== "0" || report.glass_gpu_ns === "--") {
    throw new Error(`round ${glass.round}, glass: no report of the scene with its backdrop drawn again`);
  }
  const passes = numbers(glass.replays.slice(1), "glass_median_ns");
  if (passes.length < MIN_LINES) throw new Error(`round ${glass.round}, glass: ${passes.length} times of the glass pass`);
  return {
    passNs: median(passes),
    glassNs: median(numbers(glass.replays.slice(1), "median_ns")),
    solidNs: median(numbers(solid.replays.slice(1), "median_ns")),
    backdropPx: Number(report.glass_backdrop_area_px),
    blurPx: Number(report.glass_blur_area_px),
    compositePx: Number(report.glass_composite_area_px),
  };
}

/** The figures of every round, in order. */
export function roundsOf(text: string): Figures[] {
  const runs = parseRuns(text);
  const rounds = [...new Set(runs.map((r) => r.round))];
  if (rounds.length === 0) throw new Error("the log holds no run");
  return rounds.map((round) => {
    const [solid, glass] = ["solid", "glass"].map((arm) => runs.find((r) => r.round === round && r.arm === arm));
    if (solid === undefined || glass === undefined) throw new Error(`round ${round} lacks one of its two runs`);
    return figuresOf(solid, glass);
  });
}

/** What the script prints: a line for each round, then the weights and where they go. */
export function summary(rounds: Figures[]): string {
  const weights = rounds.map(glassWeights);
  const lines = rounds.map((f, i) => {
    const w = weights[i];
    return (
      `round ${i + 1}: pass ${f.passNs} ns, scene with glass ${f.glassNs} ns, solid ${f.solidNs} ns per replay pass; ` +
      `pass ${w.pass.toFixed(5)}, composite ${w.composite.toFixed(5)} ns per px`
    );
  });
  const { backdropPx, blurPx, compositePx } = rounds[0];
  lines.push(`areas: backdrop ${backdropPx}, blur ${blurPx}, composite ${compositePx} px`);
  const of = (key: keyof Weights) => median(weights.map((w) => w[key])).toFixed(5);
  lines.push("POCO_WEIGHTS in crates/framebind-gallery/src/tests/scene_set/weights.rs, in place of `glass: None`:");
  lines.push(`    glass: Some(GlassWeights { pass: ${of("pass")}, composite: ${of("composite")} }),`);
  return lines.join("\n");
}

if (import.meta.main) {
  const file = process.argv[2];
  if (file === undefined || process.argv.length !== 3) {
    console.error("usage: bun scripts/glass-weight.ts <log file>");
    process.exit(2);
  }
  try {
    console.log(summary(roundsOf(readFileSync(file, "utf8"))));
  } catch (error) {
    console.error(`error: ${error instanceof Error ? error.message : error}`);
    process.exit(1);
  }
}
