// The probe 8 section of scripts/lab-energy-cpu-report.ts: what the compositor does per frame that an
// app presents. Per arm: the frames SurfaceFlinger presented for the app's own layer in the window
// (its timestats), the CPU time of `surfaceflinger` (and of its RenderEngine thread) and of the app
// in the window (the /proc snapshots), their ratios per presented frame, and the composition type of
// the app's layers in the HWC layer table of the `dumpsys SurfaceFlinger` kept after the window.
// Then per app and screen (the medians over its arms), the gallery against each twin, and the GPU
// energy per presented frame (probe 9's measure of the transition's per-frame cost).
import { existsSync, readFileSync } from "node:fs";
import {
  appLayerStats,
  isAppLayer,
  parseHwcLayers,
  parseTimestatsLayers,
  type LayerStats,
} from "./lab-energy-frames.ts";
import { COMPARISONS, median, type Arm } from "./lab-energy-report.ts";
import type { ArmCpu } from "./lab-energy-cpu-report.ts";

const read = (path: string) => (existsSync(path) ? readFileSync(path, "utf8") : null);
const fixed = (value: number | null | undefined, digits = 1) => (value == null ? "-" : value.toFixed(digits));
const medianOf = (values: Array<number | null>) => {
  const numbers = values.filter((v): v is number => v !== null && Number.isFinite(v));
  return numbers.length === 0 ? null : median(numbers);
};

export type CompositorRow = {
  arm: Arm;
  layer: LayerStats | null;
  presented: number | null;
  dropped: number | null;
  windowS: number;
  sfMs: number | null;
  renderEngineMs: number | null;
  appMs: number | null;
  sfMsPerFrame: number | null;
  appMsPerFrame: number | null;
  /** The composition type of the app's layers in the dump, e.g. `window:DEVICE` or `SurfaceView:DEVICE window:CLIENT`. */
  composition: string;
};

const layerKind = (name: string) => (name.replace(/^[0-9a-f]+ /, "").startsWith("SurfaceView[") ? "SurfaceView" : "window");

function compositionOf(arm: Arm, pkg: string): string {
  const dump = read(`${arm.prefix}sf-dump.txt`);
  if (dump === null) return "-";
  const layers = parseHwcLayers(dump).filter((layer) => isAppLayer(layer.name, pkg));
  if (layers.length === 0) return "none";
  return layers.length === 1 ? layers[0].compType : layers.map((l) => `${layerKind(l.name)}:${l.compType}`).join(" ");
}

const sumMs = (deltas: Array<{ ms: number }> | undefined) => (deltas === undefined ? null : deltas.reduce((a, d) => a + d.ms, 0));

/** The compositor's numbers for one arm; what the arm did not record is null. */
export function compositorRow(cpu: ArmCpu): CompositorRow {
  const arm = cpu.arm;
  const pkg = arm.meta["package"] ?? "";
  const stats = read(`${arm.prefix}sf-timestats.txt`);
  const layer = stats ? appLayerStats(parseTimestatsLayers(stats, pkg)) : null;
  const windowS = (Number(arm.meta["window_end_ms"]) - Number(arm.meta["window_start_ms"])) / 1000;
  const flinger = cpu.procs["surfaceflinger"];
  const presented = layer ? layer.totalFrames : null;
  const sfMs = sumMs(flinger);
  const appMs = sumMs(cpu.procs[pkg]);
  const perFrame = (ms: number | null) => (ms === null || presented === null || presented === 0 ? null : ms / presented);
  return {
    arm,
    layer,
    presented,
    dropped: layer ? layer.droppedFrames : null,
    windowS,
    sfMs,
    renderEngineMs: sumMs(flinger?.filter((thread) => /RenderEngine/.test(thread.comm))),
    appMs,
    sfMsPerFrame: perFrame(sfMs),
    appMsPerFrame: perFrame(appMs),
    composition: compositionOf(arm, pkg),
  };
}

const cell = (text: string, width = 10) => text.padStart(width);
// The app column is wide enough for probe 9's longest label, `GtransitionNoOpaque`.
const APP_COLUMN_WIDTH = 21;
const perSecond = (row: CompositorRow) => (row.presented === null || row.windowS <= 0 ? null : row.presented / row.windowS);

type Summary = { label: string; rows: CompositorRow[] };

function summaryLine(group: Summary): string {
  const { label, rows } = group;
  const comps = [...new Set(rows.map((r) => r.composition))].join(", ");
  return `  ${label.padEnd(12)} n=${rows.length}  presented ${fixed(medianOf(rows.map(perSecond)))}/s`
    + `  surfaceflinger ${fixed(medianOf(rows.map((r) => r.sfMs)), 0)} ms = ${fixed(medianOf(rows.map((r) => r.sfMsPerFrame)), 2)} ms/frame`
    + `  RenderEngine ${fixed(medianOf(rows.map((r) => r.renderEngineMs)), 0)} ms`
    + `  app ${fixed(medianOf(rows.map((r) => r.appMs)), 0)} ms = ${fixed(medianOf(rows.map((r) => r.appMsPerFrame)), 2)} ms/frame`
    + `  composition ${comps}`;
}

/** First against second, a metric of the two groups' medians: both values, the difference and the ratio. */
function pairLine(name: string, first: number | null, second: number | null, digits: number): string {
  if (first === null || second === null) return `    ${name.padEnd(22)} no data`;
  const ratio = second === 0 ? "-" : `x${(first / second).toFixed(2)}`;
  const diff = first - second;
  return `    ${name.padEnd(22)} ${first.toFixed(digits)} against ${second.toFixed(digits)}  (${diff >= 0 ? "+" : ""}${diff.toFixed(digits)}, ${ratio})`;
}

const SCREENS = ["feed", "transition"];
// A label names its screen: `Gfeed`, `Ctransition`, and probe 9's `GtransitionBlend`.
const onScreen = (label: string) => SCREENS.some((screen) => label.includes(screen));
const sameScreen = (first: string, second: string) =>
  SCREENS.some((screen) => first.includes(screen) && second.includes(screen));

const mean = (values: number[]) => values.reduce((a, b) => a + b, 0) / values.length;

/** The GPU rail power of the floor arms, the empty activity in front: null when the run has none. */
function floorGpuMw(arms: Arm[]): number | null {
  const floor = arms.map((arm) => (arm.kind === "floor" ? arm.power["GPU"] : null)).filter((v): v is number => typeof v === "number");
  return floor.length === 0 ? null : median(floor);
}

/**
 * The GPU floor to subtract from the rails, and how to say where it came from: the value given with
 * `--gpu-floor`, else the median GPU power of the run's floor arms, else none (0 is subtracted).
 */
export function gpuFloor(arms: Arm[], gpuFloorMw: number | null): { mw: number; source: string } {
  const fromArms = floorGpuMw(arms);
  if (gpuFloorMw !== null) return { mw: gpuFloorMw, source: `floor ${fixed(gpuFloorMw, 2)} mW (given with --gpu-floor)` };
  if (fromArms !== null) return { mw: fromArms, source: `floor ${fixed(fromArms, 2)} mW (the median of the floor arms)` };
  return { mw: 0, source: "no floor: nothing subtracted" };
}

/** `(GPU mW - floor) x window seconds / presented frames`, in mJ; null when any of them is missing. */
function gpuMjPerFrame(row: CompositorRow, floorMw: number): number | null {
  const gpu = row.arm.power["GPU"];
  if (typeof gpu !== "number" || row.presented === null || row.presented === 0 || !(row.windowS > 0)) return null;
  return ((gpu - floorMw) * row.windowS) / row.presented;
}

/**
 * The GPU energy per presented frame of each app and screen, with the floor subtracted: the value
 * given with `--gpu-floor`, else the median GPU power of the run's floor arms, else none. Then each
 * pair of `COMPARISONS` on one screen, first against second.
 */
function gpuEnergyLines(arms: Arm[], rows: CompositorRow[], gpuFloorMw: number | null): string[] {
  const { mw: floor, source } = gpuFloor(arms, gpuFloorMw);
  const lines = ["", `GPU energy per presented frame, (GPU mW - floor) x window s / presented frames, in mJ; ${source}`];
  const byLabel = new Map<string, number[]>();
  for (const label of new Set(rows.map((r) => r.arm.label))) {
    const values = rows.filter((r) => r.arm.label === label).map((r) => gpuMjPerFrame(r, floor)).filter((v): v is number => v !== null);
    byLabel.set(label, values);
    const range = values.length === 0 ? "-" : `${fixed(median(values), 3)} mJ [${fixed(Math.min(...values), 3)} .. ${fixed(Math.max(...values), 3)}]  mean ${fixed(mean(values), 3)}`;
    lines.push(`  ${label} n=${rows.filter((r) => r.arm.label === label).length}  ${range}`);
  }
  for (const [first, second] of COMPARISONS) {
    const a = byLabel.get(first);
    const b = byLabel.get(second);
    if (!a || !b || !sameScreen(first, second)) continue;
    lines.push(`  ${first} against ${second}`, pairLine("GPU mJ/frame", a.length ? median(a) : null, b.length ? median(b) : null, 3));
  }
  return lines;
}

/**
 * Per arm, per app and screen, the gallery against each twin on each screen, and the GPU energy per
 * presented frame. Empty without timestats. [gpuFloorMw] is the floor to subtract from the GPU rails.
 */
export function compositorLines(arms: Arm[], cpuArms: ArmCpu[], gpuFloorMw: number | null = null): string[] {
  const rows = cpuArms
    .filter((cpu) => cpu.arm.meta["package"] !== undefined && read(`${cpu.arm.prefix}sf-timestats.txt`) !== null)
    .map(compositorRow)
    .filter((row) => onScreen(row.arm.label));
  if (rows.length === 0) return [];
  const lines = ["", "Compositor work per presented frame of the app's own layer (SurfaceFlinger's timestats; /proc CPU in the window)"];
  const columns = (cells: string[]) => cells.map((text, i) => cell(text, i === 1 ? APP_COLUMN_WIDTH : 10)).join("");
  lines.push(columns(["arm", "app", "presented", "pres/s", "dropped", "sf ms", "sf ms/fr", "RE ms", "app ms", "app ms/fr"]) + "  composition");
  for (const row of rows) {
    lines.push(columns([
      String(row.arm.number), row.arm.label, row.presented === null ? "-" : String(row.presented), fixed(perSecond(row)),
      row.dropped === null ? "-" : String(row.dropped), fixed(row.sfMs, 0), fixed(row.sfMsPerFrame, 2), fixed(row.renderEngineMs, 0),
      fixed(row.appMs, 0), fixed(row.appMsPerFrame, 2),
    ]) + `  ${row.composition}`);
  }
  const groups: Summary[] = [...new Set(rows.map((r) => r.arm.label))].map((label) => ({ label, rows: rows.filter((r) => r.arm.label === label) }));
  lines.push("", "Per app and screen (median over its arms)", ...groups.map(summaryLine));
  const byLabel = new Map(groups.map((g) => [g.label, g.rows]));
  lines.push("", "The gallery against each twin, per screen: first against second");
  for (const [first, second] of COMPARISONS) {
    const a = byLabel.get(first);
    const b = byLabel.get(second);
    if (!a || !b || !sameScreen(first, second)) continue;
    lines.push(`  ${first} against ${second}`);
    lines.push(pairLine("presented a second", medianOf(a.map(perSecond)), medianOf(b.map(perSecond)), 1));
    lines.push(pairLine("surfaceflinger ms/frame", medianOf(a.map((r) => r.sfMsPerFrame)), medianOf(b.map((r) => r.sfMsPerFrame)), 2));
    lines.push(pairLine("RenderEngine ms", medianOf(a.map((r) => r.renderEngineMs)), medianOf(b.map((r) => r.renderEngineMs)), 0));
    lines.push(pairLine("app ms/frame", medianOf(a.map((r) => r.appMsPerFrame)), medianOf(b.map((r) => r.appMsPerFrame)), 2));
    lines.push(pairLine("surfaceflinger ms", medianOf(a.map((r) => r.sfMs)), medianOf(b.map((r) => r.sfMs)), 0));
  }
  return [...lines, ...gpuEnergyLines(arms, rows, gpuFloorMw)];
}

export type { LayerStats };
