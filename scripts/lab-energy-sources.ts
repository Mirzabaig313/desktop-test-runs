// Reader for probe 10 of scripts/lab-energy.sh, the source probe of the Live Updates measure
// (design 2026-12-03-live-updates-plugin.md section 12): which of three Perfetto sources reach a
// trace recorded from the test on a Test Lab Pixel 8's user build while a live update is started
// and advanced. For each source it counts the events that the measure would use, and reports a
// source with no such event as missing, never as 0.
//
// Perfetto field numbers, read from the published protos (github.com/google/perfetto, main and tags
// v45.0 and v48.1) on 2026-12-05:
//   Trace.packet = 1. TracePacket: ftrace_events = 1, process_tree = 2, trace_config = 33,
//     android_input_event = 106 (v45; reserved since v48), winscope_extensions = 112 (v48 and
//     later), where WinscopeExtensions.android_input_event = 5.
//   AndroidInputEvent (one of): dispatcher_motion_event = 1, ..._redacted = 2, dispatcher_key_event
//     = 3, ..._redacted = 4, dispatcher_window_dispatch_event = 5, ..._redacted = 6.
//   TraceConfig: data_sources = 2 (DataSource.config = 1; DataSourceConfig: name = 1, ftrace_config
//     = 100). FtraceConfig: ftrace_events = 1, atrace_categories = 2.
//   FtraceEventBundle: cpu = 1, event = 2. FtraceEvent: timestamp = 1, pid = 2 (the thread that
//     wrote the event), print = 3 (PrintFtraceEvent: buf = 2), binder_transaction = 50
//     (BinderTransactionFtraceEvent: to_proc = 3, reply = 5), task_newtask = 235
//     (TaskNewtaskFtraceEvent: pid = 1, comm = 2, clone_flags = 3; the event's own pid is the thread
//     that made the new one).
// An atrace slice is a `print` event whose buf is `B|<tgid>|<slice name>`; a Java AIDL call writes
// `AIDL::java::<interface>::<method>::client` in the caller and `...::server` in the callee.
// The input event's packet layout is the one of the two protos above; whether the Pixel's own
// Perfetto uses the 106 or the 112 form is not known here, so both are read.
import { firstNumber, firstText, readFields } from "./lab-energy-report.ts";
import { parseSched, pidsNamed, type SchedTrace } from "./lab-energy-cpu.ts";

type Fields = ReturnType<typeof readFields>;

export type SourceName = "input" | "binder" | "aidl";
export type SourceState = "found" | "missing" | "not-in-config";

export type Reading = {
  state: SourceState;
  /** Events the measure would use: dispatcher input events, binder transactions to system_server, or slices that name the method. */
  matched: number;
  /** Events of the source in the trace at all, matching or not. */
  seen: number;
  /** Of the matched events, those written by the app's process; null when no app was named. */
  fromApp: number | null;
  /** Binder only: replies from system_server to the app's process, whoever sent the call; null when no app was named. */
  repliesToApp: number | null;
  /** Of the matched events, those written by system_server (aidl only); null elsewhere. */
  fromService: number | null;
  /** Whether the config embedded in the trace asked for the source; null when the trace holds no config. */
  asked: boolean | null;
  /** Whether system_server is in the trace's process list (binder only). */
  serviceKnown: boolean;
};

export type SourceReadings = Record<SourceName, Reading>;

const INPUT_SOURCE = "android.input.inputevent";
const BINDER_EVENT = "binder/binder_transaction";
const AIDL_CATEGORY = "aidl";
const NOTIFICATION_METHOD = "enqueueNotificationWithTag";
const NOTIFICATION_SERVICE = "system_server";
/** clone() flag: the new task shares its creator's process (it is a thread, not a new process). */
const CLONE_THREAD = 0x10000;
/** AndroidInputEvent fields 1 to 4: what InputDispatcher received (the window dispatches are 5 and 6). */
const DISPATCHER_EVENT_FIELDS = [1, 2, 3, 4];

function bytesOf(fields: Fields, field: number): Uint8Array | null {
  const found = fields.find((f) => f.field === field && typeof f.value !== "number");
  return found && typeof found.value !== "number" ? found.value : null;
}

function textsOf(fields: Fields, field: number): string[] {
  return fields.flatMap((f) => (f.field === field && typeof f.value !== "number" ? [new TextDecoder().decode(f.value)] : []));
}

type Config = { dataSources: string[]; ftraceEvents: string[]; atraceCategories: string[] };

function readConfig(bytes: Uint8Array): Config {
  const config: Config = { dataSources: [], ftraceEvents: [], atraceCategories: [] };
  for (const source of readFields(bytes)) {
    if (source.field !== 2 || typeof source.value === "number") continue;
    const sourceConfig = bytesOf(readFields(source.value), 1);
    if (!sourceConfig) continue;
    const fields = readFields(sourceConfig);
    config.dataSources.push(firstText(fields, 1));
    const ftrace = bytesOf(fields, 100);
    if (!ftrace) continue;
    const ftraceFields = readFields(ftrace);
    config.ftraceEvents.push(...textsOf(ftraceFields, 1));
    config.atraceCategories.push(...textsOf(ftraceFields, 2));
  }
  return config;
}

/** The AndroidInputEvent of a packet, from either layout, or null. */
function inputEventOf(packet: Fields): Fields | null {
  const direct = bytesOf(packet, 106);
  if (direct) return readFields(direct);
  const winscope = bytesOf(packet, 112);
  const nested = winscope ? bytesOf(readFields(winscope), 5) : null;
  return nested ? readFields(nested) : null;
}

type Tally = { matched: number; seen: number; fromApp: number; fromService: number; repliesToApp: number };
const emptyTally = (): Tally => ({ matched: 0, seen: 0, fromApp: 0, fromService: 0, repliesToApp: 0 });

type Context = { appPids: Set<number>; servicePids: Set<number> };
type BinderEvent = { tid: number; toProc: number; reply: boolean };
export type NewTask = { ts: number; creator: number; tid: number; flags: number };
/** What the ftrace events hold that needs the whole trace before it can be tallied. */
type Collected = { tallies: { binder: Tally; aidl: Tally }; binder: BinderEvent[]; newTasks: NewTask[] };

/** `B|<tgid>|<name>` slices only; the name is everything after the second bar. */
function tallySlice(buf: string, context: Context, tally: Tally): void {
  const parts = buf.trim().split("|");
  if (parts[0] !== "B") return;
  const name = parts.slice(2).join("|");
  if (!name.startsWith("AIDL::")) return;
  tally.seen++;
  if (!name.includes(NOTIFICATION_METHOD)) return;
  tally.matched++;
  const pid = Number(parts[1]);
  if (context.appPids.has(pid)) tally.fromApp++;
  if (context.servicePids.has(pid)) tally.fromService++;
}

function collectFtraceEvent(event: Fields, context: Context, collected: Collected): void {
  const tid = firstNumber(event, 2);
  const binder = bytesOf(event, 50);
  if (binder) {
    const fields = readFields(binder);
    collected.binder.push({ tid, toProc: firstNumber(fields, 3), reply: firstNumber(fields, 5) !== 0 });
  }
  const newTask = bytesOf(event, 235);
  if (newTask) {
    const fields = readFields(newTask);
    collected.newTasks.push({ ts: firstNumber(event, 1), creator: tid, tid: firstNumber(fields, 1), flags: firstNumber(fields, 3) });
  }
  const print = bytesOf(event, 3);
  if (print) tallySlice(firstText(readFields(print), 2), context, collected.tallies.aidl);
}

/**
 * The process of each thread: the start scan's, then the threads made in the trace, in the order
 * they were made (a thread can be made by one that was itself made in the trace). The events of a
 * trace are not in time order across CPUs, so this runs after the whole trace is read.
 */
export function tgidsWithNewTasks(scanned: Map<number, number>, newTasks: NewTask[]): Map<number, number> {
  const tgidOf = new Map(scanned);
  for (const task of [...newTasks].sort((a, b) => a.ts - b.ts)) {
    if ((task.flags & CLONE_THREAD) === 0) {
      tgidOf.set(task.tid, task.tid);
      continue;
    }
    const creatorTgid = tgidOf.get(task.creator);
    if (creatorTgid !== undefined) tgidOf.set(task.tid, creatorTgid);
  }
  return tgidOf;
}

function tallyBinder(events: BinderEvent[], tgidOf: Map<number, number>, context: Context, tally: Tally): void {
  for (const event of events) {
    tally.seen++;
    const writerPid = tgidOf.get(event.tid) ?? -1;
    if (event.reply) {
      if (context.servicePids.has(writerPid) && context.appPids.has(event.toProc)) tally.repliesToApp++;
      continue;
    }
    if (!context.servicePids.has(event.toProc)) continue;
    tally.matched++;
    if (context.appPids.has(writerPid)) tally.fromApp++;
  }
}

function reading(state: SourceState, tally: Tally, asked: boolean | null, extra: Partial<Reading> = {}): Reading {
  return { state, matched: tally.matched, seen: tally.seen, fromApp: null, repliesToApp: null, fromService: null, asked, serviceKnown: true, ...extra };
}

function stateOf(asked: boolean | null, tally: Tally): SourceState {
  if (asked === false) return "not-in-config";
  return tally.matched > 0 ? "found" : "missing";
}

/**
 * The three sources of a trace. [appName] is the package the probe started (its process is found
 * by its command line in the process list); [appPids] are pids the probe recorded for it (the
 * list can miss the app); without either the readings carry no split by app.
 */
export function readSources(trace: Uint8Array, appName?: string, appPids: number[] = []): SourceReadings {
  const tree = parseSched(trace);
  const context: Context = {
    appPids: new Set([...(appName ? pidsNamed(tree, appName) : []), ...appPids]),
    servicePids: pidsNamed(tree, NOTIFICATION_SERVICE),
  };
  const input = emptyTally();
  const collected: Collected = { tallies: { binder: emptyTally(), aidl: emptyTally() }, binder: [], newTasks: [] };
  let config: Config | null = null;
  for (const packet of readFields(trace)) {
    if (packet.field !== 1 || typeof packet.value === "number") continue;
    const fields = readFields(packet.value);
    const configBytes = bytesOf(fields, 33);
    if (configBytes) config = readConfig(configBytes);
    const inputEvent = inputEventOf(fields);
    if (inputEvent) {
      input.seen++;
      if (inputEvent.some((f) => DISPATCHER_EVENT_FIELDS.includes(f.field))) input.matched++;
    }
    const bundle = bytesOf(fields, 1);
    if (!bundle) continue;
    for (const entry of readFields(bundle)) {
      if (entry.field === 2 && typeof entry.value !== "number") collectFtraceEvent(readFields(entry.value), context, collected);
    }
  }
  const { binder, aidl } = collected.tallies;
  tallyBinder(collected.binder, tgidsWithNewTasks(tree.tgidOf, collected.newTasks), context, binder);
  const asked = (wanted: (c: Config) => boolean) => (config ? wanted(config) : null);
  const askedInput = asked((c) => c.dataSources.includes(INPUT_SOURCE));
  const askedBinder = asked((c) => c.ftraceEvents.includes(BINDER_EVENT));
  const askedAidl = asked((c) => c.atraceCategories.includes(AIDL_CATEGORY));
  const named = context.appPids.size > 0 || appName !== undefined;
  return {
    input: reading(stateOf(askedInput, input), input, askedInput),
    binder: reading(stateOf(askedBinder, binder), binder, askedBinder, {
      fromApp: named ? binder.fromApp : null,
      repliesToApp: named ? binder.repliesToApp : null,
      serviceKnown: context.servicePids.size > 0,
    }),
    aidl: reading(stateOf(askedAidl, aidl), aidl, askedAidl, {
      fromApp: named ? aidl.fromApp : null,
      fromService: aidl.fromService,
    }),
  };
}

const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;

function whyMissing(name: SourceName, r: Reading): string {
  if (name === "input") {
    return r.seen === 0 ? "no input event in the trace" : `${count(r.seen, "input event")} in the trace, none from the dispatcher`;
  }
  if (name === "binder") {
    const seen = r.seen === 0 ? "no binder transaction in the trace" : `${count(r.seen, "binder transaction")} in the trace`;
    if (!r.serviceKnown) return `${seen}; ${NOTIFICATION_SERVICE} is not in the process list`;
    return r.seen === 0 ? seen : `${seen}, none to ${NOTIFICATION_SERVICE}`;
  }
  return r.seen === 0 ? "no AIDL slice in the trace" : `${count(r.seen, "AIDL slice")} in the trace, none name ${NOTIFICATION_METHOD}`;
}

/** One reading in words: its count and split, or "missing" with why, or "not in the config". */
export function describeSource(name: SourceName, r: Reading): string {
  if (r.state === "not-in-config") return "not in the config";
  if (r.state === "missing") {
    const unknown = r.asked === null ? "; the trace holds no config" : "";
    return `missing (${whyMissing(name, r)}${unknown})`;
  }
  const split: string[] = [];
  if (r.fromApp !== null) split.push(`${r.fromApp} from the app`);
  if (r.repliesToApp !== null) split.push(`${r.repliesToApp} ${r.repliesToApp === 1 ? "reply" : "replies"} to the app`);
  if (r.fromService !== null) split.push(`${r.fromService} from ${NOTIFICATION_SERVICE}`);
  return `found ${r.matched}${split.length > 0 ? ` (${split.join(", ")})` : ""}`;
}
