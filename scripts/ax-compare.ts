// Reader and comparison of two `ax-dump` outputs (benchmarks/apple-swiftui/tools/ax-dump.swift):
// the gallery's accessibility tree on the Mac against the SwiftUI twin's, page by page.
//
// Usage: bun scripts/ax-compare.ts <page> <gallery dump> <twin dump> [<page> <gallery dump> <twin dump> ...]
//   Exit 0: no differences. Exit 1: differences printed. Exit 2: a bad argument or a dump that does not parse.
//
// A dump is tab-separated text, one element per line, in depth-first order (`#` lines are comments):
//   depth, role, subrole, actions (comma-separated), frame (x,y,w,h in points), title, value, flags
//   An absent field is `-`. The value column is `-` (none), a character count (a text value),
//   `#` (a value that is not text) or `*` (a secure field, whose value is never read). It never
//   holds a value's text, and the reader refuses a line whose value column does.
//   Flags are `modal` and `disabled`.
//
// What is compared: the elements of each app's window (the menu bar and the standard window's own
// line are dropped), by role, subrole and title (an element with no title but a text value by its
// length), the actions of the elements both apps have, the rows' custom actions, the dialogs and
// their modality, and a masked field's secure flag. Frames are not compared: the two apps lay out
// differently. Wording differences show as an element only one app has; the maintainer judges them.
import { readFileSync } from "node:fs";

export type ValueKind = { kind: "none" } | { kind: "text"; length: number } | { kind: "other" } | { kind: "hidden" };
export type Frame = { x: number; y: number; w: number; h: number };
export type AxElement = {
  depth: number;
  role: string;
  subrole: string | null;
  actions: string[];
  frame: Frame | null;
  title: string | null;
  value: ValueKind;
  flags: string[];
};

const FIELD_COUNT = 8;
const USAGE = "usage: ax-compare.ts <page> <gallery dump> <twin dump> [<page> <gallery dump> <twin dump> ...]";
const TEXT_INPUT_ROLES = new Set(["AXTextField", "AXTextArea", "AXComboBox"]);
const FLAGS = new Set(["modal", "disabled"]);
const DIALOG_SUBROLES = new Set(["AXDialog", "AXSystemDialog"]);

const dash = (field: string): string | null => (field === "-" ? null : field);

function parseValue(field: string, where: string): ValueKind {
  if (field === "-") return { kind: "none" };
  if (field === "*") return { kind: "hidden" };
  if (field === "#") return { kind: "other" };
  if (/^\d+$/.test(field)) return { kind: "text", length: Number(field) };
  throw new Error(`${where}: the value column holds text`);
}

function parseFrame(field: string, where: string): Frame | null {
  if (field === "-") return null;
  const match = /^(-?\d+),(-?\d+),(-?\d+),(-?\d+)$/.exec(field);
  if (!match) throw new Error(`${where}: bad frame`);
  return { x: Number(match[1]), y: Number(match[2]), w: Number(match[3]), h: Number(match[4]) };
}

function parseFlags(field: string, where: string): string[] {
  const flags = dash(field)?.split(",") ?? [];
  if (flags.some((flag) => !FLAGS.has(flag))) throw new Error(`${where}: bad flag`);
  return flags;
}

export function parseDump(text: string): AxElement[] {
  const elements: AxElement[] = [];
  const lines = text.split("\n");
  for (let index = 0; index < lines.length; index++) {
    const raw = lines[index];
    if (raw === "" || raw.startsWith("#")) continue;
    const where = `line ${index + 1}`;
    if (raw.includes("\r")) throw new Error(`${where}: carriage return`);
    const fields = raw.split("\t");
    if (fields.length !== FIELD_COUNT) throw new Error(`${where}: ${fields.length} fields, expected ${FIELD_COUNT}`);
    const [depthText, role, subrole, actions, frame, title, value, flags] = fields;
    if (!/^\d+$/.test(depthText)) throw new Error(`${where}: bad depth`);
    const depth = Number(depthText);
    const previous = elements.at(-1);
    if (previous && depth > previous.depth + 1) throw new Error(`${where}: depth ${depth} follows depth ${previous.depth}`);
    elements.push({
      depth,
      role,
      subrole: dash(subrole),
      actions: dash(actions)?.split(",") ?? [],
      frame: parseFrame(frame, where),
      title: dash(title),
      value: parseValue(value, where),
      flags: parseFlags(flags, where),
    });
  }
  return elements;
}

/** The elements inside the app's windows. The menu bar is the same in both apps and a standard window's own line carries the app's name. */
export function windowElements(all: AxElement[]): AxElement[] {
  const kept: AxElement[] = [];
  let windowDepth: number | null = null;
  for (const element of all) {
    if (windowDepth !== null && element.depth <= windowDepth) windowDepth = null;
    if (element.role === "AXWindow") {
      windowDepth = element.depth;
      if (element.subrole !== "AXStandardWindow") kept.push(element);
    } else if (windowDepth !== null) {
      kept.push(element);
    }
  }
  return kept;
}

/** The name of a custom action ("Name:Delete Target:0x0 Selector:(null)" is "Delete"), or null for a system action. */
export function customActionName(action: string): string | null {
  const match = /^Name:(.*?)(?:\s+Target:.*)?$/s.exec(action);
  return match ? match[1] : null;
}

const actionLabel = (action: string): string => {
  const custom = customActionName(action);
  return custom === null ? action : `${custom} (custom)`;
};

/** Names an element by role, subrole and title; one with no title but a text value by that value's length; otherwise null. */
function keyOf(element: AxElement): string | null {
  const kind = element.subrole ? `${element.role}/${element.subrole}` : element.role;
  if (element.title !== null) return `${kind} "${element.title}"`;
  if (element.value.kind === "text") return `${kind} (text of ${element.value.length} characters)`;
  return null;
}

export type PageReport = {
  page: string;
  counts: { gallery: number; twin: number };
  roleCounts: [string, number, number][];
  onlyGallery: string[];
  onlyTwin: string[];
  actionDiffs: { key: string; onlyGallery: string[]; onlyTwin: string[] }[];
  customActions: { gallery: string[]; twin: string[] };
  dialogs: { gallery: { dialogs: number; modal: number }; twin: { dialogs: number; modal: number } };
  secureDiffs: { title: string; gallery: boolean; twin: boolean }[];
  secureCounts: { gallery: number; twin: number };
  differences: number;
};

const count = (items: string[]): Map<string, number> => {
  const map = new Map<string, number>();
  for (const item of items) map.set(item, (map.get(item) ?? 0) + 1);
  return map;
};

const surplus = (own: Map<string, number>, other: Map<string, number>): string[] =>
  [...own]
    .filter(([key, n]) => n > (other.get(key) ?? 0))
    .map(([key, n]) => (n - (other.get(key) ?? 0) > 1 ? `${key} (x${n - (other.get(key) ?? 0)})` : key))
    .sort();

const sorted = (set: Iterable<string>): string[] => [...set].sort();

function actionsByKey(elements: AxElement[]): Map<string, Set<string>> {
  const map = new Map<string, Set<string>>();
  for (const element of elements) {
    const key = keyOf(element);
    if (key === null) continue;
    const set = map.get(key) ?? new Set<string>();
    for (const action of element.actions) set.add(actionLabel(action));
    map.set(key, set);
  }
  return map;
}

function dialogCounts(elements: AxElement[]): { dialogs: number; modal: number } {
  const dialogs = elements.filter((e) => e.role === "AXSheet" || (e.subrole !== null && DIALOG_SUBROLES.has(e.subrole)));
  return { dialogs: dialogs.length, modal: dialogs.filter((e) => e.flags.includes("modal")).length };
}

const secureTitles = (elements: AxElement[]): Map<string, boolean> => {
  const map = new Map<string, boolean>();
  for (const e of elements) {
    if (!TEXT_INPUT_ROLES.has(e.role) || e.title === null) continue;
    map.set(e.title, (map.get(e.title) ?? false) || e.subrole === "AXSecureTextField");
  }
  return map;
};

const secureCount = (elements: AxElement[]): number => elements.filter((e) => e.subrole === "AXSecureTextField").length;

const customNames = (elements: AxElement[]): string[] =>
  sorted(new Set(elements.flatMap((e) => e.actions.map(customActionName).filter((n): n is string => n !== null))));

export function comparePage(page: string, gallery: AxElement[], twin: AxElement[]): PageReport {
  const galleryKeys = count(gallery.map(keyOf).filter((k): k is string => k !== null));
  const twinKeys = count(twin.map(keyOf).filter((k): k is string => k !== null));
  const galleryRoles = count(gallery.map((e) => e.role));
  const twinRoles = count(twin.map((e) => e.role));
  const roleCounts = sorted(new Set([...galleryRoles.keys(), ...twinRoles.keys()]))
    .map((role): [string, number, number] => [role, galleryRoles.get(role) ?? 0, twinRoles.get(role) ?? 0])
    .filter(([, g, t]) => g !== t);

  const galleryActions = actionsByKey(gallery);
  const twinActions = actionsByKey(twin);
  const actionDiffs: PageReport["actionDiffs"] = [];
  for (const key of sorted(galleryActions.keys())) {
    const theirs = twinActions.get(key);
    if (!theirs) continue;
    const ours = galleryActions.get(key) as Set<string>;
    const onlyGallery = sorted([...ours].filter((a) => !theirs.has(a)));
    const onlyTwin = sorted([...theirs].filter((a) => !ours.has(a)));
    if (onlyGallery.length > 0 || onlyTwin.length > 0) actionDiffs.push({ key, onlyGallery, onlyTwin });
  }

  const dialogs = { gallery: dialogCounts(gallery), twin: dialogCounts(twin) };
  const gallerySecure = secureTitles(gallery);
  const twinSecure = secureTitles(twin);
  const secureDiffs: PageReport["secureDiffs"] = [];
  for (const title of sorted(gallerySecure.keys())) {
    const theirs = twinSecure.get(title);
    const ours = gallerySecure.get(title) as boolean;
    if (theirs !== undefined && theirs !== ours) secureDiffs.push({ title, gallery: ours, twin: theirs });
  }

  const report: PageReport = {
    page,
    counts: { gallery: gallery.length, twin: twin.length },
    roleCounts,
    onlyGallery: surplus(galleryKeys, twinKeys),
    onlyTwin: surplus(twinKeys, galleryKeys),
    actionDiffs,
    customActions: { gallery: customNames(gallery), twin: customNames(twin) },
    dialogs,
    secureDiffs,
    secureCounts: { gallery: secureCount(gallery), twin: secureCount(twin) },
    differences: 0,
  };
  const dialogsDiffer = dialogs.gallery.dialogs !== dialogs.twin.dialogs || dialogs.gallery.modal !== dialogs.twin.modal;
  // Fields with a title are compared one by one; the twin's fields have none, so the count stands for them.
  const secureCountDiffers = secureDiffs.length === 0 && report.secureCounts.gallery !== report.secureCounts.twin;
  report.differences =
    roleCounts.length +
    report.onlyGallery.length +
    report.onlyTwin.length +
    actionDiffs.length +
    secureDiffs.length +
    (secureCountDiffers ? 1 : 0) +
    (dialogsDiffer ? 1 : 0);
  return report;
}

export function formatReport(report: PageReport): string[] {
  const lines = [`## ${report.page}`, `elements: gallery ${report.counts.gallery}, twin ${report.counts.twin}`];
  for (const [role, g, t] of report.roleCounts) lines.push(`${role}: gallery ${g}, twin ${t}`);
  for (const key of report.onlyGallery) lines.push(`only the gallery has: ${key}`);
  for (const key of report.onlyTwin) lines.push(`only the twin has: ${key}`);
  for (const diff of report.actionDiffs) {
    if (diff.onlyGallery.length > 0) lines.push(`actions only the gallery has on ${diff.key}: ${diff.onlyGallery.join(", ")}`);
    if (diff.onlyTwin.length > 0) lines.push(`actions only the twin has on ${diff.key}: ${diff.onlyTwin.join(", ")}`);
  }
  const { gallery: gc, twin: tc } = report.customActions;
  if (gc.length > 0 || tc.length > 0) lines.push(`custom actions: gallery [${gc.join(", ")}], twin [${tc.join(", ")}]`);
  const { gallery: gd, twin: td } = report.dialogs;
  if (gd.dialogs > 0 || td.dialogs > 0) lines.push(`dialogs: gallery ${gd.dialogs} (${gd.modal} modal), twin ${td.dialogs} (${td.modal} modal)`);
  for (const diff of report.secureDiffs) {
    const word = (secure: boolean) => (secure ? "secure" : "not secure");
    lines.push(`secure flag differs on "${diff.title}": gallery ${word(diff.gallery)}, twin ${word(diff.twin)}`);
  }
  const { gallery: gs, twin: ts } = report.secureCounts;
  if (gs > 0 || ts > 0) lines.push(`secure fields: gallery ${gs}, twin ${ts}`);
  lines.push(report.differences === 0 ? "no differences" : `differences: ${report.differences}`);
  return lines;
}

function readElements(path: string, read: (path: string) => string): AxElement[] {
  try {
    return windowElements(parseDump(read(path)));
  } catch (error) {
    throw new Error(`${path}: ${(error as Error).message}`);
  }
}

export function run(args: string[], read: (path: string) => string): { lines: string[]; differences: number } {
  if (args.length === 0 || args.length % 3 !== 0) throw new Error(USAGE);
  const lines: string[] = [];
  let differences = 0;
  for (let i = 0; i < args.length; i += 3) {
    const report = comparePage(args[i], readElements(args[i + 1], read), readElements(args[i + 2], read));
    if (lines.length > 0) lines.push("");
    lines.push(...formatReport(report));
    differences += report.differences;
  }
  return { lines, differences };
}

if (import.meta.main) {
  try {
    const { lines, differences } = run(process.argv.slice(2), (path) => readFileSync(path, "utf8"));
    console.log(lines.join("\n"));
    process.exit(differences > 0 ? 1 : 0);
  } catch (error) {
    console.error(`ax-compare: ${(error as Error).message}`);
    process.exit(2);
  }
}
