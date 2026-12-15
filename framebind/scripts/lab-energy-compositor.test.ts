// Tests of the probe 8 parsers (the HWC layer table, the app's own layer in the timestats) and of the
// compositor section of the CPU report, on dumps and files written here. Run:
// bun test scripts/lab-energy-compositor.test.ts
import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { formatCpuReport, loadCpuArms } from "./lab-energy-cpu-report.ts";
import { appLayerStats, isAppLayer, parseHwcLayers, parseTimestatsLayers } from "./lab-energy-frames.ts";
import { COMPARISONS, loadArms } from "./lab-energy-report.ts";
import { buildTrace, railSet } from "./lab-energy-test-support.ts";

// Android 16's table: a "Layer name" line, then `Z | Window Type | Comp Type | ...`, then for each layer
// its name and a row of values.
const dash = "-".repeat(120);
const android16 = [
  "Display 4619827259835644672 (active) HWC layers:",
  dash,
  " Layer name",
  "           Z |  Window Type |  Comp Type |  Transform |   Disp Frame (LTRB) |          Source Crop (LTRB) |     Frame Rate (Explicit) (Seamlessness) [Focused]",
  dash,
  " SurfaceView[dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity]@0(BLAST)#4909",
  "  rel      0 |            0 |     DEVICE |          0 |    0    0 1080 2400 |    0.0    0.0 1080.0 2400.0 |                                              [*]",
  dash,
  " dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity#4905",
  "  rel     -1 |            1 |     CLIENT |          0 |    0    0 1080 2400 |    0.0    0.0 1080.0 2400.0 |                                              [*]",
  dash,
  " StatusBar#12",
  "  rel      0 |         2000 |     DEVICE |          0 |    0    0 1080   96 |    0.0    0.0 1080.0   96.0 |                                              [*]",
  dash,
  "something | else | entirely",
].join("\n");

// An older release: a Layer Class column before Comp Type, and a hex token before a name.
const android13 = [
  "Display 0 HWC layers:",
  dash,
  " Layer name",
  "           Z |  Window Type |  Layer Class |  Comp Type |  Transform",
  dash,
  " 8f3a2c1 VRI-dev.framebind.gallery/dev.framebind.gallery.MainActivity#77",
  "  rel      0 |            1 |            0 |     DEVICE |          0",
  dash,
].join("\n");

describe("the HWC layer table", () => {
  test("reads the composition type of each layer of Android 16's table", () => {
    const layers = parseHwcLayers(android16);
    expect(layers.map((l) => [l.name.replace(/dev\.framebind\.fluttertwin\.?/g, "F:"), l.compType])).toEqual([
      ["SurfaceView[F:/F:MainActivity]@0(BLAST)#4909", "DEVICE"],
      ["F:/F:MainActivity#4905", "CLIENT"],
      ["StatusBar#12", "DEVICE"],
    ]);
    expect(layers[0].row).toContain("DEVICE");
  });

  test("reads a table whose Comp Type column is not the third", () => {
    const [layer] = parseHwcLayers(android13);
    expect(layer.compType).toBe("DEVICE");
    expect(layer.name).toBe("8f3a2c1 VRI-dev.framebind.gallery/dev.framebind.gallery.MainActivity#77");
  });

  test("gives nothing for a dump without a table or with a row that is no composition type", () => {
    expect(parseHwcLayers("Display 0 HWC layers:\nno table here\n")).toEqual([]);
    expect(parseHwcLayers(" Layer name\n Z | Comp Type |\n a#1\n 0 | not a type |\n")).toEqual([]);
  });
});

describe("the app's own layer", () => {
  test("knows a window's layer, a prefixed one and a SurfaceView's", () => {
    const pkg = "dev.framebind.fluttertwin";
    expect(isAppLayer(`${pkg}/${pkg}.MainActivity#1`, pkg)).toBe(true);
    expect(isAppLayer(`VRI-${pkg}/${pkg}.MainActivity#1`, pkg)).toBe(true);
    expect(isAppLayer(`ab12 SurfaceView[${pkg}/${pkg}.MainActivity]@0(BLAST)#2`, pkg)).toBe(true);
    expect(isAppLayer(`dev.other/x#3`, pkg)).toBe(false);
    expect(isAppLayer(`StatusBar#12`, pkg)).toBe(false);
  });

  test("sums a layer's records and takes the layer with the most frames", () => {
    const pkg = "dev.framebind.fluttertwin";
    const text = [
      `layerName = SurfaceView[${pkg}/${pkg}.MainActivity]@0(BLAST)#9`, "totalFrames = 400", "droppedFrames = 3",
      `layerName = ${pkg}/${pkg}.MainActivity#8`, "totalFrames = 7", "droppedFrames = 0",
      `layerName = SurfaceView[${pkg}/${pkg}.MainActivity]@0(BLAST)#9`, "totalFrames = 100", "droppedFrames = 1",
      "layerName = dev.other/x#1", "totalFrames = 9000", "droppedFrames = 0",
    ].join("\n");
    const layers = parseTimestatsLayers(text, pkg);
    expect(layers.map((l) => [l.totalFrames, l.droppedFrames, l.records])).toEqual([[500, 4, 2], [7, 0, 1]]);
    expect(appLayerStats(layers)?.totalFrames).toBe(500);
    expect(appLayerStats([])).toBeNull();
  });
});

describe("the compositor section of a run on disk", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-compositor-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  const folder = join(dir, "run");
  mkdirSync(folder, { recursive: true });
  const thread = (tid: number, comm: string, ticks: number) => `${tid} (${comm}) S 1 1 0 0 -1 0 0 0 0 0 ${ticks} 0 0 0`;
  // The ticks (10 ms each) of the app's one thread, surfaceflinger's main thread and its RenderEngine.
  const snapshot = (pkg: string, app: number, sf: number, engine: number) => [
    "## uptime", "100.00 0.00", `## proc ${pkg} 500`, thread(500, pkg, app),
    "## proc surfaceflinger 600", thread(600, "surfaceflinger", sf), thread(601, "RenderEngine", engine),
    "## proc system_server 700", thread(700, "system_server", 0),
  ].join("\n");
  const arm = (n: number, label: string, pkg: string, app: number, sf: number, engine: number, presented: number, layer: string, dump: string) => {
    const prefix = join(folder, `arm-0${n}-`);
    writeFileSync(`${prefix}meta.txt`, [`arm=${n}`, `label=${label}`, "kind=feed", "round=1", `package=${pkg}`, "window_start_ms=2000", "window_end_ms=42000", "arm_ms=40000"].join("\n"));
    writeFileSync(`${prefix}cpu-before.txt`, snapshot(pkg, 0, 0, 0));
    writeFileSync(`${prefix}cpu-after.txt`, snapshot(pkg, app, sf, engine));
    writeFileSync(`${prefix}sf-timestats.txt`, `layerName = ${layer}\ntotalFrames = ${presented}\ndroppedFrames = 2\n`);
    writeFileSync(`${prefix}sf-dump.txt`, dump);
  };
  const gal = "dev.framebind.gallery";
  const comp = "dev.framebind.composetwin";
  const flu = "dev.framebind.fluttertwin";
  const table = (name: string, type: string) => [" Layer name", "  Z | Window Type | Comp Type | Transform", dash, ` ${name}`, `  rel 0 | 1 | ${type} | 0`].join("\n");
  // Gallery: 100 frames, surfaceflinger 3,000 ms (1,000 of it RenderEngine), the app 1,000 ms.
  arm(1, "Gfeed", gal, 100, 200, 100, 100, `VRI-${gal}/${gal}.MainActivity#1`, table(`VRI-${gal}/${gal}.MainActivity#1`, "CLIENT"));
  // Compose: 400 frames, surfaceflinger 1,500 ms, the app 5,000 ms.
  arm(2, "Cfeed", comp, 500, 100, 50, 400, `${comp}/${comp}.MainActivity#2`, table(`${comp}/${comp}.MainActivity#2`, "DEVICE"));
  // Flutter: frames on the SurfaceView; the window layer is also composed (by the client).
  arm(3, "Ffeed", flu, 300, 100, 50, 300, `SurfaceView[${flu}/${flu}.MainActivity]@0(BLAST)#3`, android16);
  const arms = loadArms(dir);
  const report = formatCpuReport(arms, loadCpuArms(arms), 6);

  test("prints the presented frames, the surfaceflinger and app CPU per frame and the composition", () => {
    expect(report).toContain("Compositor work per presented frame");
    // Gallery: 3,000 ms / 100 frames = 30 ms, RenderEngine 1,000 ms, the app 10 ms a frame, CLIENT.
    expect(report).toMatch(/1\s+Gfeed\s+100\s+2\.5\s+2\s+3000\s+30\.00\s+1000\s+1000\s+10\.00\s+CLIENT/);
    expect(report).toMatch(/2\s+Cfeed\s+400\s+10\.0\s+2\s+1500\s+3\.75\s+500\s+5000\s+12\.50\s+DEVICE/);
    expect(report).toMatch(/3\s+Ffeed\s+300\s+7\.5\s+2\s+1500\s+5\.00\s+500\s+3000\s+10\.00\s+SurfaceView:DEVICE window:CLIENT/);
  });

  test("prints the gallery against each twin", () => {
    expect(report).toContain("Gfeed against Cfeed");
    expect(report).toContain("Gfeed against Ffeed");
    expect(report).toContain("surfaceflinger ms/frame 30.00 against 3.75  (+26.25, x8.00)");
    expect(report).toContain("presented a second     2.5 against 10.0  (-7.5, x0.25)");
    // A pair is printed only when both of its apps have an arm.
    expect(report).not.toContain("Gtransition against Ctransition");
  });

  test("prints nothing without timestats or for arms of other screens", () => {
    const none = formatCpuReport(arms, loadCpuArms(arms).map((c) => ({ ...c, arm: { ...c.arm, prefix: join(dir, "missing-") } })), 6);
    expect(none).not.toContain("Compositor work per presented frame");
  });
});

// Probe 9: the transition in the gallery (G), with the old blended dim (GB), without its opaque path
// (GNO), and in the Compose twin (C), three passes; GtransitionNoDepth (GND) is a label of earlier runs. The GPU energy per presented frame is
// (GPU mW - floor) x window / presented frames; the GPU group is the two GPU rails, so railSet(gpu)
// reads `gpu + 10` mW.
describe("probe 9: the GPU energy per presented frame", () => {
  const dir = mkdtempSync(join(tmpdir(), "lab-energy-probe9-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  const folder = join(dir, "run");
  mkdirSync(folder, { recursive: true });
  const gal = "dev.framebind.gallery";
  const comp = "dev.framebind.composetwin";
  const snapshot = (pkg: string) => ["## uptime", "100.00 0.00", `## proc ${pkg} 500`, "500 (main) S 1 1 0 0 -1 0 0 0 0 0 0 0 0 0"].join("\n");
  let number = 0;
  const arm = (label: string, pkg: string, gpuMw: number, presented: number) => {
    number += 1;
    const prefix = join(folder, `arm-${String(number).padStart(2, "0")}-`);
    const meta = [`arm=${number}`, `label=${label}`, "kind=transition", "round=1", `package=${pkg}`, "window_start_ms=2000", "window_end_ms=42000", "arm_ms=40000"];
    writeFileSync(`${prefix}meta.txt`, meta.join("\n"));
    writeFileSync(`${prefix}rails.perfetto-trace`, buildTrace(railSet(gpuMw).map((rail) => ({ ...rail, sampleTimes: [1000, 5000, 50000] }))));
    writeFileSync(`${prefix}cpu-before.txt`, snapshot(pkg));
    writeFileSync(`${prefix}cpu-after.txt`, snapshot(pkg));
    writeFileSync(`${prefix}sf-timestats.txt`, `layerName = ${pkg}/${pkg}.MainActivity#1\ntotalFrames = ${presented}\ndroppedFrames = 0\n`);
  };
  // The gallery's third arm is an outlier (GPU 40 mW), so the median of its three arms is the first two.
  for (const gpuMw of [12, 12, 30]) arm("Gtransition", gal, gpuMw, 400);
  for (const _ of [1, 2, 3]) arm("GtransitionNoDepth", gal, 10, 420);
  for (const _ of [1, 2, 3]) arm("GtransitionNoOpaque", gal, 15, 400);
  for (const _ of [1, 2, 3]) arm("GtransitionBlend", gal, 16, 400);
  for (const _ of [1, 2, 3]) arm("Ctransition", comp, 7, 480);

  const withFloorArm = join(dir, "run-floor");
  mkdirSync(withFloorArm, { recursive: true });
  const floorPrefix = join(withFloorArm, "arm-01-");
  writeFileSync(`${floorPrefix}meta.txt`, ["arm=1", "label=floor", "kind=floor", "round=1", "window_start_ms=2000", "window_end_ms=42000", "arm_ms=40000"].join("\n"));
  writeFileSync(`${floorPrefix}rails.perfetto-trace`, buildTrace(railSet(0).map((rail) => ({ ...rail, sampleTimes: [1000, 5000, 50000] }))));
  // Copy the four labels' first arm into the floor run: 1.2 mJ for the gallery against a floor of 10 mW.
  for (const [n, label, pkg, gpuMw, presented] of [[2, "Gtransition", gal, 12, 400], [3, "Ctransition", comp, 7, 480]] as const) {
    const prefix = join(withFloorArm, `arm-0${n}-`);
    writeFileSync(`${prefix}meta.txt`, [`arm=${n}`, `label=${label}`, "kind=transition", "round=1", `package=${pkg}`, "window_start_ms=2000", "window_end_ms=42000", "arm_ms=40000"].join("\n"));
    writeFileSync(`${prefix}rails.perfetto-trace`, buildTrace(railSet(gpuMw).map((rail) => ({ ...rail, sampleTimes: [1000, 5000, 50000] }))));
    writeFileSync(`${prefix}cpu-before.txt`, snapshot(pkg));
    writeFileSync(`${prefix}cpu-after.txt`, snapshot(pkg));
    writeFileSync(`${prefix}sf-timestats.txt`, `layerName = ${pkg}/${pkg}.MainActivity#1\ntotalFrames = ${presented}\ndroppedFrames = 0\n`);
  }

  const report = (floor: number | null = null, from = folder) => {
    const arms = loadArms(from);
    return formatCpuReport(arms, loadCpuArms(arms), 6, null, floor);
  };
  // A line of the energy section: the labels also head lines of the rail tables above it.
  const line = (text: string, start: string) =>
    text.slice(text.indexOf("GPU energy per presented frame")).split("\n").find((l) => l.trimStart().startsWith(start)) ?? "";

  test("the labels of probe 9 are compared against Gtransition", () => {
    expect(COMPARISONS).toContainEqual(["GtransitionNoDepth", "Gtransition"]);
    expect(COMPARISONS).toContainEqual(["GtransitionNoOpaque", "Gtransition"]);
    expect(COMPARISONS).toContainEqual(["GtransitionBlend", "Gtransition"]);
    expect(COMPARISONS).toContainEqual(["Gtransition", "Ctransition"]);
  });

  test("prints the presented frames and the pairs of probe 9's labels in the compositor section", () => {
    const text = report();
    // The long labels keep a space from the arm number in both tables.
    expect(text).toMatch(/\n\s+4 +GtransitionNoDepth\s+420\s+10\.5\s/);
    expect(text).toMatch(/\n\s+7 +GtransitionNoOpaque\s+1\s+25\.0\s/);
    expect(text).toContain("GtransitionNoDepth against Gtransition");
    expect(text).toMatch(/\n\s+10 +GtransitionBlend\s+400\s+10\.0\s/);
    expect(text).toContain("GtransitionNoOpaque against Gtransition");
    expect(text).toContain("GtransitionBlend against Gtransition");
    expect(text).toContain("Gtransition against Ctransition");
  });

  test("subtracts the floor given with --gpu-floor: (22 - 2) mW x 40 s / 400 frames = 2.000 mJ", () => {
    const text = report(2);
    expect(text).toContain("GPU energy per presented frame");
    expect(line(text, "Gtransition ")).toContain("2.000 mJ");
    // (20 - 2) x 40 / 420, (25 - 2) x 40 / 400 and (17 - 2) x 40 / 480.
    expect(line(text, "GtransitionNoDepth ")).toContain("1.714 mJ");
    expect(line(text, "GtransitionNoOpaque ")).toContain("2.300 mJ");
    // (26 - 2) x 40 / 400.
    expect(line(text, "GtransitionBlend ")).toContain("2.400 mJ");
    expect(line(text, "Ctransition ")).toContain("1.250 mJ");
    expect(text).toContain("floor 2.00 mW (given with --gpu-floor)");
  });

  test("prints the differences against Gtransition in mJ a frame", () => {
    const text = report(2);
    expect(text).toContain("GPU mJ/frame           1.714 against 2.000  (-0.286, x0.86)");
    expect(text).toContain("GPU mJ/frame           2.300 against 2.000  (+0.300, x1.15)");
    expect(text).toContain("GPU mJ/frame           2.400 against 2.000  (+0.400, x1.20)");
    expect(text).toContain("GPU mJ/frame           2.000 against 1.250  (+0.750, x1.60)");
  });

  test("takes the floor from the floor arms when it is not given", () => {
    const text = report(null, withFloorArm);
    expect(text).toContain("floor 10.00 mW (the median of the floor arms)");
    // (22 - 10) x 40 / 400.
    expect(line(text, "Gtransition ")).toContain("1.200 mJ");
  });

  test("with no floor it subtracts nothing and says so", () => {
    const text = report();
    expect(text).toContain("no floor: nothing subtracted");
    expect(line(text, "Gtransition ")).toContain("2.200 mJ");
  });

  test("a value of --gpu-floor wins over the floor arms", () => {
    expect(report(4, withFloorArm)).toContain("floor 4.00 mW (given with --gpu-floor)");
  });

  test("an arm with no presented frames has no energy per frame", () => {
    arm("GtransitionZero", gal, 12, 0);
    const text = report(2);
    expect(line(text, "GtransitionZero ")).toBe("  GtransitionZero n=1  -");
  });
});
