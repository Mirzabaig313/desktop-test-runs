// Shared by the tests of the probe 3 and probe 4 readers: a protobuf writer for the few message
// shapes of a Perfetto trace, a power-rails trace with known numbers, and a sched trace.

export const varint = (value: number): number[] => {
  const out: number[] = [];
  let rest = value;
  while (rest >= 128) {
    out.push((rest % 128) | 0x80);
    rest = Math.floor(rest / 128);
  }
  out.push(rest);
  return out;
};
export const numberField = (field: number, value: number) => [...varint(field * 8), ...varint(value)];
export const bytesField = (field: number, body: number[]) => [...varint(field * 8 + 2), ...varint(body.length), ...body];
export const textField = (field: number, text: string) => bytesField(field, [...new TextEncoder().encode(text)]);

export type RailSpec = { index: number; name: string; subsystem: string; powerMw: number; sampleTimes: number[] };

/** A trace whose rail k has the constant power powerMw: energy = power * t, in microwatt-seconds. */
export function buildTrace(rails: RailSpec[]): Uint8Array {
  const packet = (inner: number[]) => bytesField(1, bytesField(40, inner));
  const bytes: number[] = [...bytesField(1, numberField(1, 99))]; // an unrelated packet, skipped
  for (const rail of rails) {
    const descriptor = [...numberField(1, rail.index), ...textField(2, rail.name), ...textField(3, rail.subsystem)];
    bytes.push(...packet(bytesField(1, descriptor)));
  }
  for (const t of rails[0].sampleTimes) {
    const samples = rails.map((rail) =>
      bytesField(2, [...numberField(1, rail.index), ...numberField(2, t), ...numberField(3, rail.powerMw * t)]),
    );
    bytes.push(...packet(samples.flat()));
  }
  return new Uint8Array(bytes);
}

export const times = [1000, 2000, 3000, 4000, 5000, 6000];
export const railSet = (gpuMw: number): RailSpec[] => [
  { index: 0, name: "S2S_VDD_G3D", subsystem: "GPU", powerMw: gpuMw, sampleTimes: times },
  { index: 1, name: "S8S_VDD_G3D_L2", subsystem: "GPU", powerMw: 10, sampleTimes: times },
  { index: 2, name: "S4M_VDD_CPUCL0", subsystem: "CPU(LITTLE)", powerMw: 300, sampleTimes: times },
  { index: 3, name: "S3M_VDD_CPUCL1", subsystem: "CPU(MID)", powerMw: 40, sampleTimes: times },
  { index: 4, name: "S2M_VDD_CPUCL2", subsystem: "CPU(BIG)", powerMw: 20, sampleTimes: times },
  { index: 5, name: "S4S_VDD2H_MEM", subsystem: "DDR", powerMw: 70, sampleTimes: times },
  { index: 6, name: "S1M_VDD_MIF", subsystem: "MIF", powerMw: 90, sampleTimes: times },
  { index: 7, name: "VSYS_PWR_DISPLAY", subsystem: "Display", powerMw: 100, sampleTimes: times },
  { index: 8, name: "VSYS_PWR_MODEM", subsystem: "MODEM", powerMw: 5, sampleTimes: times },
];

// ---- sched traces ----

export type SchedSpec =
  | { kind: "switch"; ts: number; cpu: number; nextTid: number; nextComm: string; prevTid?: number; prevComm?: string }
  | { kind: "freq"; ts: number; cpu: number; khz: number }
  | { kind: "idle"; ts: number; cpu: number; state: number }
  | { kind: "newtask"; ts: number; cpu: number; creatorTid: number; tid: number; comm: string }
  | { kind: "rename"; ts: number; cpu: number; tid: number; oldComm: string; newComm: string };

function eventBytes(spec: SchedSpec): number[] {
  const head = numberField(1, spec.ts);
  if (spec.kind === "newtask") {
    const body = [...numberField(1, spec.tid), ...textField(2, spec.comm), ...numberField(3, 0x3d0f00)];
    return [...head, ...numberField(2, spec.creatorTid), ...bytesField(235, body)];
  }
  if (spec.kind === "rename") {
    const body = [...numberField(1, spec.tid), ...textField(2, spec.oldComm), ...textField(3, spec.newComm)];
    return [...head, ...numberField(2, spec.tid), ...bytesField(236, body)];
  }
  if (spec.kind === "switch") {
    const body = [
      ...textField(1, spec.prevComm ?? "x"), ...numberField(2, spec.prevTid ?? 1), ...numberField(3, 120), ...numberField(4, 1),
      ...textField(5, spec.nextComm), ...numberField(6, spec.nextTid), ...numberField(7, 120),
    ];
    return [...head, ...numberField(2, 1), ...bytesField(4, body)];
  }
  if (spec.kind === "freq") return [...head, ...bytesField(11, [...numberField(1, spec.khz), ...numberField(2, spec.cpu)])];
  return [...head, ...bytesField(13, [...numberField(1, spec.state), ...numberField(2, spec.cpu)])];
}

/**
 * A trace with the given events (one bundle per CPU that has switch events; frequency and idle
 * events go in the bundle of their CPU), a process tree, and a packet of another kind that the
 * reader skips. Process tree: `processes` are [pid, cmdline], `threads` are [tid, tgid, name].
 */
export function buildSchedTrace(
  events: SchedSpec[],
  processes: Array<[number, string]>,
  threads: Array<[number, number, string]>,
): Uint8Array {
  const bytes: number[] = [...bytesField(1, [...numberField(8, 5), ...numberField(99, 1)])];
  const tree = [
    ...processes.flatMap(([pid, cmdline]) => bytesField(1, [...numberField(1, pid), ...textField(3, cmdline)])),
    ...threads.flatMap(([tid, tgid, name]) => bytesField(2, [...numberField(1, tid), ...textField(2, name), ...numberField(3, tgid)])),
  ];
  bytes.push(...bytesField(1, bytesField(2, tree)));
  for (const cpu of [...new Set(events.map((e) => e.cpu))]) {
    const bundle = [...numberField(1, cpu), ...events.filter((e) => e.cpu === cpu).flatMap((e) => bytesField(2, eventBytes(e)))];
    bytes.push(...bytesField(1, bytesField(1, bundle)));
  }
  return new Uint8Array(bytes);
}

// ---- source probe traces (probe 10) ----

/**
 * What the source probe's reader looks for: an input event (`layout` says where the packet keeps
 * it: TracePacket field 106 as in Perfetto v45, or WinscopeExtensions field 5 in field 112 as in
 * v48; `event` is the AndroidInputEvent field: 1 and 2 motion, 3 and 4 key, 5 and 6 window
 * dispatch), a binder transaction, and a `print` event (an atrace slice, `buf` is `B|<pid>|<name>`).
 */
export type SourceSpec =
  | { kind: "input"; ts: number; layout: "packet" | "winscope"; event: number }
  | { kind: "binder"; ts: number; tid: number; toProc: number; reply?: number }
  | { kind: "print"; ts: number; tid: number; buf: string }
  // A thread made while the trace runs (`task/task_newtask`): `flags` default to a thread of the
  // creator's own process (CLONE_THREAD set); 0 is a new process.
  | { kind: "newtask"; ts: number; creator: number; tid: number; flags?: number }
  // A scheduling switch on `cpu` (it goes in that CPU's bundle): `nextTid` starts to run.
  | { kind: "switch"; ts: number; cpu: number; nextTid: number; nextComm: string; prevTid?: number; prevComm?: string }
  // A CPU's bundle with no event of its own: `lostEvents` sets FtraceEventBundle.lost_events (3),
  // `clock` sets FtraceEventBundle.ftrace_clock (5, 0 or absent is the boot clock).
  | { kind: "bundle"; cpu: number; lostEvents?: boolean; clock?: number };

type SourceEventSpec = Exclude<SourceSpec, { kind: "input" | "bundle" }>;

/** The config a trace embeds in its first packet (TracePacket.trace_config, field 33). */
export type EmbeddedConfig = { dataSources: string[]; ftraceEvents: string[]; atraceCategories: string[] };

function sourceEventBytes(spec: SourceEventSpec): number[] {
  if (spec.kind === "switch") return eventBytes(spec);
  if (spec.kind === "newtask") {
    const body = [...numberField(1, spec.tid), ...textField(2, "t"), ...numberField(3, spec.flags ?? 0x3d0f00)];
    return [...numberField(1, spec.ts), ...numberField(2, spec.creator), ...bytesField(235, body)];
  }
  const head = [...numberField(1, spec.ts), ...numberField(2, spec.tid)];
  if (spec.kind === "print") return [...head, ...bytesField(3, [...numberField(1, 0), ...textField(2, spec.buf)])];
  const body = [...numberField(1, 7), ...numberField(3, spec.toProc), ...numberField(5, spec.reply ?? 0)];
  return [...head, ...bytesField(50, body)];
}

function embeddedConfigBytes(config: EmbeddedConfig): number[] {
  const ftrace = [...config.ftraceEvents.flatMap((e) => textField(1, e)), ...config.atraceCategories.flatMap((c) => textField(2, c))];
  const sources = config.dataSources.map((name) => {
    const inner = [...textField(1, name), ...(name === "linux.ftrace" ? bytesField(100, ftrace) : [])];
    return bytesField(2, bytesField(1, inner));
  });
  return bytesField(1, bytesField(33, sources.flat()));
}

/**
 * A trace with the given events, a process tree (`processes` are [pid, cmdline], `threads` are
 * [tid, tgid, name]), and, when `config` is given, the config packet a real trace starts with.
 * Ftrace events go in one bundle on CPU 0, except the switches, which go in the bundle of their CPU.
 */
export function buildSourceTrace(
  events: SourceSpec[],
  processes: Array<[number, string]>,
  threads: Array<[number, number, string]>,
  config?: EmbeddedConfig,
): Uint8Array {
  const bytes: number[] = config ? embeddedConfigBytes(config) : [];
  const tree = [
    ...processes.flatMap(([pid, cmdline]) => bytesField(1, [...numberField(1, pid), ...textField(3, cmdline)])),
    ...threads.flatMap(([tid, tgid, name]) => bytesField(2, [...numberField(1, tid), ...textField(2, name), ...numberField(3, tgid)])),
  ];
  bytes.push(...bytesField(1, bytesField(2, tree)));
  for (const event of events) {
    if (event.kind !== "input") continue;
    const input = bytesField(event.event, [...numberField(1, 99)]);
    const packet = event.layout === "packet" ? bytesField(106, input) : bytesField(112, bytesField(5, input));
    bytes.push(...bytesField(1, [...numberField(8, event.ts), ...packet]));
  }
  const ftraceEvents = events.filter((e): e is SourceEventSpec => e.kind !== "input" && e.kind !== "bundle");
  const headers = events.filter((e): e is Extract<SourceSpec, { kind: "bundle" }> => e.kind === "bundle");
  const cpuOf = (e: SourceEventSpec) => (e.kind === "switch" ? e.cpu : 0);
  for (const cpu of new Set([0, ...ftraceEvents.map(cpuOf), ...headers.map((h) => h.cpu)])) {
    const ftrace = ftraceEvents.filter((e) => cpuOf(e) === cpu).flatMap((e) => bytesField(2, sourceEventBytes(e)));
    const extra = headers.filter((h) => h.cpu === cpu).flatMap((h) => [
      ...(h.lostEvents ? numberField(3, 1) : []),
      ...(h.clock ? numberField(5, h.clock) : []),
    ]);
    bytes.push(...bytesField(1, bytesField(1, [...numberField(1, cpu), ...extra, ...ftrace])));
  }
  return new Uint8Array(bytes);
}
