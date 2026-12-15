// The Live Updates plugin's share of one release APK, read from the APK itself: no second build,
// no source change (measure 5 of the design's section 12, the maintainer's decision of 2026-12-06).
// The plugin's Kotlin classes are counted in the APK's dex (dexdump's code sizes, with R8's
// mapping.txt to give each class its original name), and its Rust code in the APK's native library
// (llvm-nm's symbol sizes, for the symbols of the plugin crate). The comparison is the twin's Live
// update page: its classes in the twin's dex, found the same way.
//
// This is an estimate. R8 merges, inlines and removes classes, so a class can lose its code to its
// caller; the dex numbers are code bytes only (not the string, type and method tables); and Rust's
// LTO inlines the crate's functions into their callers, so the library's symbol sizes undercount
// the crate. A release library built with `strip = true` has no symbols at all, and is reported as
// not measurable.
// Usage: bun scripts/live-update-size.ts gallery|twin --apk <apk> --mapping <mapping.txt>
//          [--so <native library with symbols>] [--prefix <class name prefix>]...
// The mapping must be the one R8 wrote for this APK: its `pg_map_id` is compared with the id R8
// writes into the dex.
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export type DexClass = { name: string; codeBytes: number };
export type Share = { classes: number; codeBytes: number; totalClasses: number; totalCodeBytes: number };
export type NativeShare = { symbols: number; bytes: number; totalBytes: number };

/** Obfuscated class name to original class name, from R8's mapping.txt (class lines start in column 0). */
export function parseMapping(text: string): Map<string, string> {
  const names = new Map<string, string>();
  for (const line of text.split("\n")) {
    const found = /^([^\s#][^\s]*) -> ([^\s]+):$/.exec(line);
    if (found) names.set(found[2], found[1]);
  }
  return names;
}

/** The `pg_map_id` line of a mapping file, or null. */
export function mappingMapId(text: string): string | null {
  return /^# pg_map_id: ([0-9a-f]+)/m.exec(text)?.[1] ?? null;
}

/** The mapping id R8 writes into the dex (`"pg-map-id":"<hex>"` in its marker), or null. */
export function dexMapId(dexText: string): string | null {
  return /pg-map-id":"([0-9a-f]+)/.exec(dexText)?.[1] ?? null;
}

/** Each class of `dexdump -f` output with the bytes of its code: 16-bit code units times 2, summed over its methods. */
export function parseDexClasses(dexdump: string): DexClass[] {
  const classes: DexClass[] = [];
  for (const line of dexdump.split("\n")) {
    const descriptor = /^\s+Class descriptor\s+: 'L(.*);'$/.exec(line);
    if (descriptor) {
      classes.push({ name: descriptor[1].replaceAll("/", "."), codeBytes: 0 });
      continue;
    }
    const units = /^\s+insns size\s+: (\d+) 16-bit code units/.exec(line);
    if (units && classes.length > 0) classes[classes.length - 1].codeBytes += Number(units[1]) * 2;
  }
  return classes;
}

/** The classes whose original name (the mapping's, else their own) starts with one of the prefixes, against all classes. */
export function shareOfClasses(classes: DexClass[], mapping: Map<string, string>, prefixes: string[]): Share {
  const share: Share = { classes: 0, codeBytes: 0, totalClasses: classes.length, totalCodeBytes: 0 };
  for (const c of classes) {
    share.totalCodeBytes += c.codeBytes;
    const original = mapping.get(c.name) ?? c.name;
    if (prefixes.some((prefix) => original.startsWith(prefix))) {
      share.classes++;
      share.codeBytes += c.codeBytes;
    }
  }
  return share;
}

/**
 * Sizes of the symbols named `crate` in `llvm-nm -S -C --size-sort` output (`<address> <size> <type>
 * <name>`, sizes in hex), against all symbols. Null when the library has no symbols.
 */
export function parseNmSizes(nm: string, crate: string): NativeShare | null {
  const result: NativeShare = { symbols: 0, bytes: 0, totalBytes: 0 };
  let seen = false;
  for (const line of nm.split("\n")) {
    const found = /^[0-9a-f]+ ([0-9a-f]+) \S (.+)$/.exec(line.trim());
    if (!found) continue;
    seen = true;
    const size = parseInt(found[1], 16);
    result.totalBytes += size;
    if (found[2].includes(crate)) {
      result.symbols++;
      result.bytes += size;
    }
  }
  return seen ? result : null;
}

export type Report = {
  label: string;
  apkBytes: number;
  dexBytes: number;
  share: Share;
  prefixes: string[];
  /** The plugin crate's symbols, or null for a library with none; undefined when no native library is read (the twin). */
  rust?: NativeShare | null;
  crate: string;
};

const percent = (part: number, whole: number) => (whole === 0 ? "0.0" : ((part / whole) * 100).toFixed(1));

/** The report in words: the dex share, the Rust share or why there is none, and the caveat. */
export function formatShare(r: Report): string {
  const lines = [
    `${r.label}: APK ${r.apkBytes} bytes, dex files ${r.dexBytes} bytes`,
    `  Kotlin classes (${r.prefixes.join(", ")}): ${r.share.classes} of ${r.share.totalClasses} classes, ` +
      `${r.share.codeBytes} of ${r.share.totalCodeBytes} code bytes (${percent(r.share.codeBytes, r.share.totalCodeBytes)}%)`,
  ];
  if (r.rust === null) {
    lines.push(`  Rust (${r.crate}): not measurable: the library has no symbols (the release profile strips them)`);
  } else if (r.rust !== undefined) {
    lines.push(`  Rust (${r.crate}): ${r.rust.symbols} symbols, ${r.rust.bytes} of ${r.rust.totalBytes} symbol bytes (${percent(r.rust.bytes, r.rust.totalBytes)}%)`);
  }
  lines.push("  These are estimates: R8 and LTO merge and inline code across the plugin's boundary, and the dex figure counts code bytes only.");
  return lines.join("\n");
}

const DEFAULT_PREFIXES = {
  gallery: ["dev.framebind.plugin.liveupdate."],
  twin: ["dev.framebind.composetwin.Live", "dev.framebind.composetwin.SmallIcon", "dev.framebind.composetwin.ComposableSingletons$LiveUpdate"],
};
const PLUGIN_CRATE = "framebind_plugin_live_update";

function run(command: string, args: string[]): string {
  const result = spawnSync(command, args, { encoding: "utf8", maxBuffer: 1 << 30 });
  if (result.error || result.status !== 0) throw new Error(`${command} failed: ${result.error?.message ?? result.stderr.slice(0, 200)}`);
  return result.stdout;
}

/** The newest file named `name` under `<sdk>/<folder>/<version>/<sub>`, or null. */
function newestTool(sdk: string, folder: string, sub: string, name: string): string | null {
  const root = join(sdk, folder);
  if (!existsSync(root)) return null;
  const versions = readdirSync(root).sort().reverse();
  return versions.map((v) => join(root, v, sub, name)).find(existsSync) ?? null;
}

function sdkRoot(): string {
  return process.env.ANDROID_HOME ?? process.env.ANDROID_SDK_ROOT ?? join(process.env.HOME ?? "", "Library/Android/sdk");
}

function dexNames(apk: string): string[] {
  return run("unzip", ["-Z1", apk]).split("\n").filter((name) => /^classes\d*\.dex$/.test(name));
}

function readDex(apk: string, mappingText: string): { classes: DexClass[]; dexBytes: number } {
  const dexdump = newestTool(sdkRoot(), "build-tools", ".", "dexdump");
  if (!dexdump) throw new Error("dexdump is not in the SDK's build-tools");
  const mappingId = mappingMapId(mappingText);
  const classes: DexClass[] = [];
  let dexBytes = 0;
  const dir = mkdtempSync(join(tmpdir(), "live-size-"));
  try {
    for (const name of dexNames(apk)) {
      const file = join(dir, name);
      writeFileSync(file, spawnSync("unzip", ["-p", apk, name], { maxBuffer: 1 << 30 }).stdout);
      dexBytes += statSync(file).size;
      const id = dexMapId(readFileSync(file, "latin1"));
      if (id !== mappingId) throw new Error(`the mapping (${mappingId}) is not the one of this APK (${id})`);
      classes.push(...parseDexClasses(run(dexdump, ["-f", file])));
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  return { classes, dexBytes };
}

function readNative(apk: string, so: string | null): NativeShare | null {
  const sdk = sdkRoot();
  const nm = newestTool(sdk, "ndk", "toolchains/llvm/prebuilt/darwin-x86_64/bin", "llvm-nm");
  if (!nm) throw new Error("llvm-nm is not in the SDK's NDK");
  const dir = mkdtempSync(join(tmpdir(), "live-size-so-"));
  try {
    let file = so;
    if (file === null) {
      const entry = run("unzip", ["-Z1", apk]).split("\n").find((name) => /^lib\/arm64-v8a\/.*\.so$/.test(name));
      if (!entry) throw new Error("the APK has no arm64-v8a native library");
      file = join(dir, "lib.so");
      writeFileSync(file, spawnSync("unzip", ["-p", apk, entry], { maxBuffer: 1 << 30 }).stdout);
    }
    return parseNmSizes(run(nm, ["-S", "-C", "--size-sort", file]), PLUGIN_CRATE);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function option(args: string[], name: string): string | null {
  const at = args.indexOf(name);
  return at >= 0 && at + 1 < args.length ? args[at + 1] : null;
}

if (import.meta.main) {
  const [kind, ...args] = process.argv.slice(2);
  const apk = option(args, "--apk");
  const mappingPath = option(args, "--mapping");
  if ((kind !== "gallery" && kind !== "twin") || !apk || !mappingPath) {
    console.error("usage: bun scripts/live-update-size.ts gallery|twin --apk <apk> --mapping <mapping.txt> [--so <library>] [--prefix <name>]...");
    process.exit(2);
  }
  const mappingText = readFileSync(mappingPath, "utf8");
  const prefixes = args.flatMap((a, i) => (a === "--prefix" && i + 1 < args.length ? [args[i + 1]] : []));
  const used = prefixes.length > 0 ? prefixes : DEFAULT_PREFIXES[kind];
  const { classes, dexBytes } = readDex(apk, mappingText);
  const share = shareOfClasses(classes, parseMapping(mappingText), used);
  const rust = kind === "gallery" ? readNative(apk, option(args, "--so")) : undefined;
  console.log(formatShare({ label: kind, apkBytes: statSync(apk).size, dexBytes, share, prefixes: used, rust, crate: PLUGIN_CRATE }));
}
