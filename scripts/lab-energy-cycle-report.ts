// The GPU energy per push-and-pop cycle section of scripts/lab-energy-cpu-report.ts (probe 11). A
// transition arm taps the first "Open" (a page is pushed) and sends Back (it is popped) in a fixed
// schedule, so both apps do the same user work per cycle, whatever number of frames each presents:
// the gallery's motion stops at half a pixel from rest and presents fewer frames than the Compose
// twin's for the same motion. The reading is per cycle, (GPU mW - floor) x window s / cycles, in mJ.
//
// The cycles of an arm are the `flings=` line of its meta file: `ArmProbe.timedWindow` counts one
// action per cycle there, and a transition action is one push and one pop. An arm without that line,
// or with 0, has no cycle count and is left out.
import { median, type Arm } from "./lab-energy-report.ts";
import { gpuFloor } from "./lab-energy-compositor-report.ts";

const fixed = (value: number | null, digits = 3) => (value === null ? "-" : value.toFixed(digits));
const mean = (values: number[]) => values.reduce((a, b) => a + b, 0) / values.length;

/** The pairs read per cycle: the gallery's transition against the Compose twin's. */
const CYCLE_PAIRS: Array<[string, string]> = [["Gtransition", "Ctransition"]];

/** The z value of a two-sided 95% interval of the normal distribution. */
const Z_95 = 1.96;

/** `(GPU mW - floor) x window seconds / cycles`, in mJ; null when the arm lacks the GPU rail, the window or the cycles. */
function mjPerCycle(arm: Arm, floorMw: number): number | null {
  const gpu = arm.power["GPU"];
  const cycles = Number(arm.meta["flings"]);
  const windowS = (Number(arm.meta["window_end_ms"]) - Number(arm.meta["window_start_ms"])) / 1000;
  if (typeof gpu !== "number" || !Number.isFinite(cycles) || cycles <= 0 || !(windowS > 0)) return null;
  return ((gpu - floorMw) * windowS) / cycles;
}

type CycleStats = { n: number; median: number; mean: number; min: number; max: number; standardError: number | null };

/** The standard error of the mean is the sample standard deviation (n - 1) over the square root of n; none for one arm. */
function statsOf(values: number[]): CycleStats | null {
  if (values.length === 0) return null;
  const average = mean(values);
  const variance = values.length < 2 ? null : values.reduce((a, v) => a + (v - average) ** 2, 0) / (values.length - 1);
  return {
    n: values.length,
    median: median(values),
    mean: average,
    min: Math.min(...values),
    max: Math.max(...values),
    standardError: variance === null ? null : Math.sqrt(variance / values.length),
  };
}

type Ratio = { ratio: number; low: number; high: number };

/**
 * The ratio of the first mean to the second with an approximate 95% interval by the delta method:
 * for R = a / b with independent means, the variance of R is about R^2 x ((se_a / a)^2 + (se_b / b)^2),
 * and the interval is R +- 1.96 x its square root. Null with a reason when it is not defined.
 */
function ratioOf(first: CycleStats, second: CycleStats): Ratio | string {
  if (first.standardError === null || second.standardError === null) return "no interval: a label has fewer than 2 arms";
  if (!(first.mean > 0) || !(second.mean > 0)) return "no ratio: a mean is not above 0";
  const ratio = first.mean / second.mean;
  const error = ratio * Math.sqrt((first.standardError / first.mean) ** 2 + (second.standardError / second.mean) ** 2);
  return { ratio, low: ratio - Z_95 * error, high: ratio + Z_95 * error };
}

/** Level when the interval includes 1, behind when it lies above 1, ahead when below (AGENTS.md rule 17). */
function verdictOf({ low, high }: Ratio): string {
  if (low > 1) return "behind (the interval lies above 1)";
  if (high < 1) return "ahead (the interval lies below 1)";
  return "level (the interval includes 1)";
}

function labelLine(label: string, stats: CycleStats): string {
  return `  ${label} n=${stats.n}  median ${fixed(stats.median)} mJ [${fixed(stats.min)} .. ${fixed(stats.max)}]`
    + `  mean ${fixed(stats.mean)}  standard error ${fixed(stats.standardError)}`;
}

function pairLines(first: string, second: string, byLabel: Map<string, CycleStats>): string[] {
  const a = byLabel.get(first);
  const b = byLabel.get(second);
  if (!a || !b) return [];
  const result = ratioOf(a, b);
  const lines = [`  ${first} against ${second}`];
  if (typeof result === "string") return [...lines, `    ${result}`];
  return [
    ...lines,
    `    ratio of the means x${fixed(result.ratio)}, 95% interval ${fixed(result.low)} to ${fixed(result.high)}`,
    `    verdict: ${verdictOf(result)}`,
  ];
}

/**
 * Per transition label the energy per cycle (n arms, median, mean, standard error of the mean, range)
 * and for each pair the ratio of the means and its verdict. Empty when the run has no transition arm.
 * [gpuFloorMw] is the floor given with `--gpu-floor`, else the floor arms', else none.
 */
export function cycleLines(arms: Arm[], gpuFloorMw: number | null = null): string[] {
  const transition = arms.filter((arm) => arm.kind === "transition");
  if (transition.length === 0) return [];
  const { mw, source } = gpuFloor(arms, gpuFloorMw);
  const lines = ["", `GPU energy per push-and-pop cycle, (GPU mW - floor) x window s / cycles, in mJ; ${source}`];
  const byLabel = new Map<string, CycleStats>();
  for (const label of new Set(transition.map((arm) => arm.label))) {
    const mine = transition.filter((arm) => arm.label === label);
    const stats = statsOf(mine.map((arm) => mjPerCycle(arm, mw)).filter((v): v is number => v !== null));
    if (stats === null) {
      lines.push(`  ${label} n=0  -`);
      continue;
    }
    byLabel.set(label, stats);
    lines.push(labelLine(label, stats));
    if (stats.n < mine.length) lines.push(`    arms without a cycle count: ${mine.length - stats.n}`);
  }
  for (const [first, second] of CYCLE_PAIRS) lines.push(...pairLines(first, second, byLabel));
  return lines;
}
