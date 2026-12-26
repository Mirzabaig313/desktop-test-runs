// Parsers for probe 7 of scripts/lab-energy.sh: how many frames the gallery drew and how many the
// compositor presented in a window.
//   1. The gallery's own `frames=` lines (tag Framebind, one a second while it draws, with
//      debug.framebind.frame_stats=1): `arm-NN-framebind-log.txt` (`logcat -d -v epoch`), or Test
//      Lab's logcat file (threadtime lines: month-day, wall-clock time of the device's zone).
//   2. SurfaceFlinger's per-layer statistics (`--timestats -dump`, cleared just before the window):
//      the frames presented and dropped.
//   3. `dumpsys SurfaceFlinger --latency <layer>`: the timestamps of the layer's last 127 frames, on
//      CLOCK_MONOTONIC in ns, which the meta file's window_*_mono_ns share.

export type FrameLine = {
  epochMs: number;
  frames: number;
  uiAvgUs: number;
  renderAvgUs: number;
  uiP99Us: number;
  renderP99Us: number;
};

function fields(message: string): Record<string, number> {
  const out: Record<string, number> = {};
  for (const pair of message.trim().split(/\s+/)) {
    const [key, value] = pair.split("=");
    if (key !== undefined && value !== undefined && /^\d+$/.test(value)) out[key] = Number(value);
  }
  return out;
}

function frameLineOf(epochMs: number, message: string): FrameLine | null {
  const f = fields(message);
  if (f["frames"] === undefined) return null;
  return {
    epochMs,
    frames: f["frames"],
    uiAvgUs: f["ui_avg_us"] ?? 0,
    renderAvgUs: f["render_avg_us"] ?? 0,
    uiP99Us: f["ui_p99_us"] ?? 0,
    renderP99Us: f["render_p99_us"] ?? 0,
  };
}

const EPOCH_LINE = /^\s*(\d+)\.(\d{3})\s+\d+\s+\d+\s+[VDIWEF]\s+Framebind\s*:\s*(frames=.*)$/;
const THREADTIME_LINE = /^(\d\d)-(\d\d) (\d\d):(\d\d):(\d\d)\.(\d{3})\s+\d+\s+\d+\s+[VDIWEF]\s+Framebind\s*:\s*(frames=.*)$/;

/**
 * The `frames=` lines of a log. Epoch lines (`logcat -v epoch`) carry their time; threadtime lines
 * have no year and no zone, so [year] and [utcOffsetMin] (minutes east of UTC, from the meta
 * file) give them one.
 */
export function parseFrameLines(text: string, options: { year?: number; utcOffsetMin?: number } = {}): FrameLine[] {
  const lines: FrameLine[] = [];
  for (const raw of text.split("\n")) {
    const epoch = EPOCH_LINE.exec(raw);
    if (epoch) {
      const parsed = frameLineOf(Number(epoch[1]) * 1000 + Number(epoch[2]), epoch[3]);
      if (parsed) lines.push(parsed);
      continue;
    }
    const wall = THREADTIME_LINE.exec(raw);
    if (!wall || options.year === undefined) continue;
    const [, month, day, hour, minute, second, milli, message] = wall;
    const utc = Date.UTC(options.year, Number(month) - 1, Number(day), Number(hour), Number(minute), Number(second), Number(milli));
    const parsed = frameLineOf(utc - (options.utcOffsetMin ?? 0) * 60_000, message);
    if (parsed) lines.push(parsed);
  }
  return lines;
}

export type FrameStats = {
  lines: number;
  frames: number;
  /** Frames a second over the whole window: frames drawn in it, divided by its length. */
  perSecond: number;
  /** The average microseconds per frame, weighted by each line's frames; null with no frames. */
  uiAvgUs: number | null;
  renderAvgUs: number | null;
};

/** The lines whose time is inside [startMs, endMs] (epoch ms), summed. */
export function frameStats(lines: FrameLine[], startMs: number, endMs: number): FrameStats {
  const inside = lines.filter((line) => line.epochMs >= startMs && line.epochMs <= endMs);
  const frames = inside.reduce((sum, line) => sum + line.frames, 0);
  const weighted = (pick: (line: FrameLine) => number) =>
    frames === 0 ? null : inside.reduce((sum, line) => sum + pick(line) * line.frames, 0) / frames;
  return {
    lines: inside.length,
    frames,
    perSecond: endMs > startMs ? frames / ((endMs - startMs) / 1000) : 0,
    uiAvgUs: weighted((line) => line.uiAvgUs),
    renderAvgUs: weighted((line) => line.renderAvgUs),
  };
}

export type Latency = {
  periodNs: number;
  /** The actual presentation time of each frame that has one, ns, in order. */
  presentNs: number[];
};

/** `dumpsys SurfaceFlinger --latency`: the refresh period, then three timestamps a frame. */
export function parseLatency(text: string): Latency | null {
  const rows = text.split("\n").map((line) => line.trim()).filter((line) => line !== "");
  if (rows.length === 0 || !/^\d+$/.test(rows[0])) return null;
  const presentNs: number[] = [];
  for (const row of rows.slice(1)) {
    const parts = row.split(/\s+/);
    if (parts.length !== 3) continue;
    // A frame not yet presented has the largest 64-bit value, which is not a safe integer.
    if (parts[1].length > 16) continue;
    const actual = Number(parts[1]);
    if (Number.isFinite(actual) && actual > 0) presentNs.push(actual);
  }
  return { periodNs: Number(rows[0]), presentNs };
}

export type LatencyFrames = {
  /** Frames presented inside the window. */
  inWindow: number;
  /** The seconds the 127-frame history covers, and the frames a second over them. */
  coveredS: number;
  perSecond: number;
  /** The median time between two presented frames, ms. */
  medianIntervalMs: number | null;
};

export function latencyFrames(latency: Latency, startNs: number, endNs: number): LatencyFrames {
  const times = latency.presentNs;
  const inWindow = times.filter((t) => t >= startNs && t <= endNs).length;
  const coveredS = times.length > 1 ? (times[times.length - 1] - times[0]) / 1e9 : 0;
  const gaps = times.slice(1).map((t, i) => (t - times[i]) / 1e6).sort((a, b) => a - b);
  const mid = Math.floor(gaps.length / 2);
  const median = gaps.length === 0 ? null : gaps.length % 2 === 1 ? gaps[mid] : (gaps[mid - 1] + gaps[mid]) / 2;
  return {
    inWindow,
    coveredS,
    perSecond: coveredS > 0 ? (times.length - 1) / coveredS : 0,
    medianIntervalMs: median,
  };
}

export type Timestats = { records: number; totalFrames: number; droppedFrames: number };

/**
 * `dumpsys SurfaceFlinger --timestats -dump`: the records of the layers of package [pkg] summed (it
 * keeps one record per display and render rate). A layer name may carry a hex token and a space, or
 * the prefix "VRI-". Null when no layer of the package has a record.
 */
export function parseTimestats(text: string, pkg: string): Timestats | null {
  let inRecord = false;
  const stats: Timestats = { records: 0, totalFrames: 0, droppedFrames: 0 };
  for (const raw of text.split("\n")) {
    const line = raw.replace(/\r$/, "");
    if (line.startsWith("layerName = ")) {
      const name = line.slice("layerName = ".length).replace(/^[0-9a-f]+ /, "");
      inRecord = name.startsWith(`${pkg}/`) || name.startsWith(`VRI-${pkg}/`);
      if (inRecord) stats.records++;
    } else if (inRecord && line.startsWith("totalFrames = ")) {
      stats.totalFrames += Number(line.slice("totalFrames = ".length));
    } else if (inRecord && line.startsWith("droppedFrames = ")) {
      stats.droppedFrames += Number(line.slice("droppedFrames = ".length));
    }
  }
  return stats.records === 0 ? null : stats;
}

// ---- probe 8: the arm app's own layer, and the HWC layer table of `dumpsys SurfaceFlinger` ----

/**
 * Whether a layer name belongs to package [pkg]: a window's frame layer `<pkg>/<activity>#<n>` (on
 * Android 16 with the prefix "VRI-"), or a SurfaceView's buffer layer `SurfaceView[<pkg>/<activity>]...`
 * (where a Flutter app's frames go). A hex token and a space may come first.
 */
export function isAppLayer(name: string, pkg: string): boolean {
  const bare = name.replace(/^[0-9a-f]+ /, "");
  return bare.startsWith(`${pkg}/`) || bare.startsWith(`VRI-${pkg}/`) || bare.startsWith(`SurfaceView[${pkg}/`);
}

export type LayerStats = { name: string; records: number; totalFrames: number; droppedFrames: number };

/** Per layer of package [pkg] in `--timestats -dump`: its records summed (one per display and render rate). */
export function parseTimestatsLayers(text: string, pkg: string): LayerStats[] {
  const layers = new Map<string, LayerStats>();
  let current: LayerStats | null = null;
  for (const raw of text.split("\n")) {
    const line = raw.replace(/\r$/, "");
    if (line.startsWith("layerName = ")) {
      const name = line.slice("layerName = ".length);
      current = null;
      if (isAppLayer(name, pkg)) {
        current = layers.get(name) ?? { name, records: 0, totalFrames: 0, droppedFrames: 0 };
        current.records++;
        layers.set(name, current);
      }
    } else if (current && line.startsWith("totalFrames = ")) {
      current.totalFrames += Number(line.slice("totalFrames = ".length));
    } else if (current && line.startsWith("droppedFrames = ")) {
      current.droppedFrames += Number(line.slice("droppedFrames = ".length));
    }
  }
  return [...layers.values()];
}

/** The app's own layer: the one of the package with the most frames (the others hold few or none). */
export function appLayerStats(layers: LayerStats[]): LayerStats | null {
  return layers.reduce<LayerStats | null>(
    (best, layer) => (best === null || layer.totalFrames > best.totalFrames ? layer : best),
    null,
  );
}

export type HwcLayer = { name: string; compType: string; row: string };

/**
 * The layers of the HWC layer tables (`Display <id> HWC layers:`) with their composition type. A table
 * is a header row with a `Comp Type` column (Android 16: a `Layer name` line, then `Z | Window Type |
 * Comp Type | ...`; older releases add a `Layer Class` column), and for each layer its name on a line of
 * its own and a row of `|` separated values below it. Dashed lines between them are ignored.
 */
export function parseHwcLayers(dump: string): HwcLayer[] {
  const layers: HwcLayer[] = [];
  let compIndex = -1;
  let pendingName: string | null = null;
  for (const raw of dump.split("\n")) {
    const trimmed = raw.replace(/\r$/, "").trim();
    if (trimmed.includes("|")) {
      const columns = trimmed.split("|").map((column) => column.trim());
      const header = columns.indexOf("Comp Type");
      if (header >= 0) {
        compIndex = header;
        pendingName = null;
      } else if (compIndex >= 0 && pendingName !== null && /^[A-Z_]+$/.test(columns[compIndex] ?? "")) {
        layers.push({ name: pendingName, compType: columns[compIndex], row: trimmed });
        pendingName = null;
      }
    } else if (compIndex >= 0 && trimmed !== "" && !/^-+$/.test(trimmed) && trimmed !== "Layer name") {
      pendingName = trimmed;
    }
  }
  return layers;
}
