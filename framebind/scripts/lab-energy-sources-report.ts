// Prints what probe 10 (the source probe) found, per arm: for each of the three Perfetto sources of
// the Live Updates measure, a count of the matching events or "missing".
// Usage: bun scripts/lab-energy-sources-report.ts <folder with arm-NN-meta.txt and arm-NN-task.perfetto-trace>
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describeSource, readSources, type SourceName } from "./lab-energy-sources.ts";

const SOURCE_LABELS: Record<SourceName, string> = {
  input: "input events (android.input.inputevent)",
  binder: "binder to system_server",
  aidl: "aidl enqueueNotificationWithTag",
};

/** `key=value` lines of an arm's meta file. */
function readMeta(path: string): Map<string, string> {
  const meta = new Map<string, string>();
  for (const line of readFileSync(path, "utf8").split("\n")) {
    const at = line.indexOf("=");
    if (at > 0) meta.set(line.slice(0, at).trim(), line.slice(at + 1).trim());
  }
  return meta;
}

/** The pid the probe recorded for the app (`arm-NN-app-pid.txt`); none when the file is missing or empty. */
function readAppPids(folder: string, prefix: string): number[] {
  const path = join(folder, `${prefix}-app-pid.txt`);
  if (!existsSync(path)) return [];
  return readFileSync(path, "utf8").split(/\s+/).filter((word) => /^\d+$/.test(word)).map(Number);
}

function formatArm(folder: string, prefix: string): string[] {
  const meta = readMeta(join(folder, `${prefix}-meta.txt`));
  const packageName = meta.get("package") ?? "";
  const lines = [`${prefix} ${meta.get("label") ?? "?"} ${packageName}`.trimEnd()];
  const others = [...meta].filter(([key]) => !["arm", "label", "package"].includes(key));
  if (others.length > 0) lines.push(`  probe: ${others.map(([key, value]) => `${key}=${value}`).join(" ")}`);
  const tracePath = join(folder, `${prefix}-task.perfetto-trace`);
  if (!existsSync(tracePath)) return [...lines, "  no trace (the arm wrote none)"];
  let readings;
  try {
    readings = readSources(new Uint8Array(readFileSync(tracePath)), packageName || undefined, readAppPids(folder, prefix));
  } catch (error) {
    // The reader refuses a trace that ends inside a field or a varint (a cut-off copy): say so for this arm and go on.
    const message = error instanceof Error ? error.message : String(error);
    return [...lines, message.startsWith("trace ends inside") ? "  trace cut off" : `  trace unreadable (${message})`];
  }
  for (const name of Object.keys(SOURCE_LABELS) as SourceName[]) {
    lines.push(`  ${SOURCE_LABELS[name]}: ${describeSource(name, readings[name])}`);
  }
  return lines;
}

/** The report of one probe 10 folder: one block per `arm-NN-meta.txt`. */
export function formatSourceReport(folder: string): string {
  const prefixes = readdirSync(folder)
    .flatMap((name) => /^(arm-\d+)-meta\.txt$/.exec(name)?.[1] ?? [])
    .sort();
  if (prefixes.length === 0) return `no arm-NN-meta.txt in ${folder}`;
  return prefixes.flatMap((prefix) => formatArm(folder, prefix)).join("\n");
}

if (import.meta.main) {
  const folder = process.argv[2];
  if (!folder) {
    console.error("usage: bun scripts/lab-energy-sources-report.ts <folder>");
    process.exit(2);
  }
  console.log(formatSourceReport(folder));
}
