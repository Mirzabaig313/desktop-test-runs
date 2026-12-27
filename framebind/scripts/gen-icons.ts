// Generates `crates/framebind-widgets/src/icons/mod.rs` from the Lucide SVG sources in
// `crates/framebind-widgets/assets/lucide/`: one `IconData` constant per icon, its shapes as SVG path
// data. Run from the repository's root with `bun scripts/gen-icons.ts`; no npm package is needed.
//
// The sources are Lucide's own `icons/<name>.svg` files: a 24 x 24 view box, stroked 2 wide with
// round caps and joins, no fill, made of `path`, `circle`, `ellipse`, `rect` (rounded with
// `rx`/`ry`), `line`, `polyline` and `polygon`. Anything else (a group, a transform, another
// style) stops the script with an error rather than draw the icon wrong.
//
// The output is deterministic (the same sources always give the same bytes) and formatted as
// `rustfmt` formats it. It records two FNV-1a 64 hashes: of the inputs (each source's file name
// and bytes, in name order, then this script's bytes) and of the generated code below that
// line. `icons_rs_is_up_to_date` in `framebind-widgets` recomputes both, so a source, this script or
// the output changed without regenerating fails the tests (the test needs no `bun`).

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dir, "..");
const assets = join(root, "crates/framebind-widgets/assets/lucide");
const output = join(root, "crates/framebind-widgets/src/icons/mod.rs");
const script = join(root, "scripts/gen-icons.ts");

/** The Lucide release the sources come from (see `assets/lucide/README.md`). */
const RELEASE = "1.73.0";
/**
 * rustfmt's default line width, and the widest array items and the widest call arguments it
 * keeps on one line (both 60% of it).
 */
const MAX_WIDTH = 100;
const ARRAY_WIDTH = 60;
const FN_CALL_WIDTH = 60;

function fail(message: string): never {
  throw new Error(message);
}

/** FNV-1a, 64 bits, over `chunks` in order. */
function fnv1a64(chunks: Uint8Array[]): string {
  let hash = 0xcbf29ce484222325n;
  for (const chunk of chunks) {
    for (const byte of chunk) {
      hash ^= BigInt(byte);
      hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
    }
  }
  return hash.toString(16).padStart(16, "0");
}

/** `n` with at most 4 decimals and no trailing zeros, never `-0` or an exponent. */
function num(n: number): string {
  if (!Number.isFinite(n)) fail(`not a finite number: ${n}`);
  let s = n.toFixed(4).replace(/\.?0+$/, "");
  if (s === "-0") s = "0";
  return s;
}

/** A Rust `f32` literal for `n`. */
function f32(n: number): string {
  const s = num(n);
  return s.includes(".") ? s : `${s}.0`;
}

type Attrs = Map<string, string>;

/** The attributes of one start tag, refusing anything that is not `name="value"`. */
function attributes(tag: string, raw: string): Attrs {
  const attrs: Attrs = new Map();
  const rest = raw.replace(/([\w:-]+)="([^"]*)"/g, (_, name: string, value: string) => {
    if (attrs.has(name)) fail(`<${tag}>: ${name} twice`);
    attrs.set(name, value);
    return "";
  });
  if (rest.replace(/\//, "").trim() !== "") fail(`<${tag}>: cannot read "${rest.trim()}"`);
  return attrs;
}

function number(tag: string, attrs: Attrs, name: string, fallback?: number): number {
  const value = attrs.get(name);
  if (value === undefined) {
    if (fallback === undefined) fail(`<${tag}>: no ${name}`);
    return fallback;
  }
  if (!/^[+-]?(\d+\.?\d*|\.\d+)$/.test(value.trim())) fail(`<${tag}>: ${name}="${value}"`);
  return Number(value);
}

/**
 * `value`, which must be above 0: SVG draws nothing for a circle, ellipse or rect with a zero
 * radius or side (and a negative one is an error), where a path made from it would still
 * stroke a dot or a line. Such a source is refused rather than drawn wrong.
 */
function positive(tag: string, name: string, value: number): number {
  if (!(value > 0)) fail(`<${tag}>: ${name}="${value}" draws nothing; remove the shape`);
  return value;
}

/** The pairs of a `points` attribute. */
function points(tag: string, value: string | undefined): [number, number][] {
  if (value === undefined) fail(`<${tag}>: no points`);
  const ns = value.trim().split(/[\s,]+/).map(Number);
  if (ns.length < 4 || ns.length % 2 !== 0 || ns.some((n) => !Number.isFinite(n))) {
    fail(`<${tag}>: points="${value}"`);
  }
  const out: [number, number][] = [];
  for (let i = 0; i < ns.length; i += 2) out.push([ns[i], ns[i + 1]]);
  return out;
}

/** An elliptical arc to (x, y), sweeping clockwise. */
function arc(rx: number, ry: number, x: number, y: number): string {
  return `A${num(rx)} ${num(ry)} 0 0 1 ${num(x)} ${num(y)}`;
}

/** An ellipse as two half arcs from its left end. */
function ellipse(cx: number, cy: number, rx: number, ry: number): string {
  return `M${num(cx - rx)} ${num(cy)}${arc(rx, ry, cx + rx, cy)}${arc(rx, ry, cx - rx, cy)}Z`;
}

/** What a shape element draws, as path data. */
function shape(tag: string, attrs: Attrs, stroke: number | null): string {
  const allowed: Record<string, string[]> = {
    path: ["d"],
    circle: ["cx", "cy", "r"],
    ellipse: ["cx", "cy", "rx", "ry"],
    rect: ["x", "y", "width", "height", "rx", "ry"],
    line: ["x1", "y1", "x2", "y2"],
    polyline: ["points"],
    polygon: ["points"],
  };
  const known = allowed[tag] ?? fail(`<${tag}> is not a shape this script reads`);
  for (const [name, value] of attrs) {
    if (known.includes(name)) continue;
    // A filled dot inside its own stroke (Lucide's `key-round` and `tag`): the stroke covers
    // the fill, so the stroked outline alone draws it.
    if (name === "fill" && value === "currentColor" && tag === "circle" && stroke !== null) {
      if (number(tag, attrs, "r") <= stroke / 2) continue;
    }
    fail(`<${tag}>: ${name}="${value}" is not supported`);
  }
  switch (tag) {
    case "path": {
      const d = attrs.get("d") ?? fail("<path>: no d");
      return d.trim().replace(/\s+/g, " ");
    }
    case "circle": {
      const r = positive(tag, "r", number(tag, attrs, "r"));
      return ellipse(number(tag, attrs, "cx", 0), number(tag, attrs, "cy", 0), r, r);
    }
    case "ellipse":
      return ellipse(
        number(tag, attrs, "cx", 0),
        number(tag, attrs, "cy", 0),
        positive(tag, "rx", number(tag, attrs, "rx")),
        positive(tag, "ry", number(tag, attrs, "ry")),
      );
    case "rect": {
      const x = number(tag, attrs, "x", 0);
      const y = number(tag, attrs, "y", 0);
      const w = positive(tag, "width", number(tag, attrs, "width"));
      const h = positive(tag, "height", number(tag, attrs, "height"));
      // SVG 1.1: a missing radius takes the other's value; each is at most half the side.
      const rxAttr = attrs.has("rx") ? number(tag, attrs, "rx") : undefined;
      const ryAttr = attrs.has("ry") ? number(tag, attrs, "ry") : undefined;
      const rx = Math.min(rxAttr ?? ryAttr ?? 0, w / 2);
      const ry = Math.min(ryAttr ?? rxAttr ?? 0, h / 2);
      if (rx <= 0 || ry <= 0) {
        return `M${num(x)} ${num(y)}H${num(x + w)}V${num(y + h)}H${num(x)}Z`;
      }
      return (
        `M${num(x + rx)} ${num(y)}H${num(x + w - rx)}${arc(rx, ry, x + w, y + ry)}` +
        `V${num(y + h - ry)}${arc(rx, ry, x + w - rx, y + h)}H${num(x + rx)}` +
        `${arc(rx, ry, x, y + h - ry)}V${num(y + ry)}${arc(rx, ry, x + rx, y)}Z`
      );
    }
    case "line":
      return (
        `M${num(number(tag, attrs, "x1", 0))} ${num(number(tag, attrs, "y1", 0))}` +
        `L${num(number(tag, attrs, "x2", 0))} ${num(number(tag, attrs, "y2", 0))}`
      );
    default: {
      const ps = points(tag, attrs.get("points"));
      const [first, ...rest] = ps;
      const line = rest.map(([x, y]) => `${num(x)} ${num(y)}`).join(" ");
      return `M${num(first[0])} ${num(first[1])}L${line}${tag === "polygon" ? "Z" : ""}`;
    }
  }
}

type Icon = { name: string; viewBox: number; stroke: number | null; paths: string[] };

/** One Lucide source file. */
function icon(name: string, svg: string): Icon {
  const tags = [...svg.matchAll(/<(\/?)([\w-]+)([^>]*)>/g)];
  const open = tags.filter((t) => t[1] === "");
  if (open.length === 0 || open[0][2] !== "svg") fail(`${name}: no <svg> first`);
  const rootAttrs = attributes("svg", open[0][3]);
  const want: Record<string, string | null> = {
    xmlns: "http://www.w3.org/2000/svg",
    width: null,
    height: null,
    viewBox: null,
    fill: null,
    stroke: null,
    "stroke-width": null,
    "stroke-linecap": null,
    "stroke-linejoin": null,
  };
  for (const [attr, value] of rootAttrs) {
    if (!(attr in want)) fail(`${name}: <svg ${attr}> is not supported`);
    const exact = want[attr];
    if (exact !== null && value !== exact) fail(`${name}: <svg ${attr}="${value}">`);
  }
  const box = (rootAttrs.get("viewBox") ?? fail(`${name}: no viewBox`)).trim().split(/\s+/);
  if (box.length !== 4 || box[0] !== "0" || box[1] !== "0" || box[2] !== box[3]) {
    fail(`${name}: the view box must be a square from 0 0`);
  }
  const viewBox = Number(box[2]);
  let stroke: number | null;
  if (rootAttrs.get("stroke") === "currentColor" && rootAttrs.get("fill") === "none") {
    stroke = Number(rootAttrs.get("stroke-width") ?? "1");
    if (
      rootAttrs.get("stroke-linecap") !== "round" ||
      rootAttrs.get("stroke-linejoin") !== "round"
    ) {
      fail(`${name}: strokes must have round caps and joins`);
    }
  } else if (
    rootAttrs.get("fill") === "currentColor" &&
    (rootAttrs.get("stroke") ?? "none") === "none"
  ) {
    stroke = null;
  } else {
    fail(`${name}: neither a stroked nor a filled icon`);
  }
  const paths = open.slice(1).map((t) => shape(t[2], attributes(t[2], t[3]), stroke));
  if (paths.length === 0) fail(`${name}: no shapes`);
  return { name, viewBox, stroke, paths };
}

/** A Rust string literal (the path data holds no quote or backslash; checked). */
function literal(s: string): string {
  if (/["\\]/.test(s)) fail(`cannot quote ${s}`);
  return `"${s}"`;
}

/** The paths argument `&[...]`, laid out as rustfmt lays it out at this indent. */
function pathsArg(paths: string[]): string {
  const quoted = paths.map(literal);
  const items = quoted.join(", ");
  const oneLine = `    &[${items}],`;
  if (items.length <= ARRAY_WIDTH && oneLine.length <= MAX_WIDTH) return oneLine;
  return ["    &[", ...quoted.map((q) => `        ${q},`), "    ],"].join("\n");
}

/**
 * `pub const NAME: IconData = IconData::new(...);`, laid out as rustfmt lays it out: the call
 * stays on one line when its arguments fit `fn_call_width` (60% of the line), after the `=` if
 * the line fits, else alone on the next line; otherwise one argument per line.
 */
function iconConst(i: { name: string; viewBox: number; stroke: number | null; paths: string[] }) {
  const head = `pub const ${constName(i.name)}: IconData = IconData::new(`;
  const stroke = i.stroke === null ? "None" : `Some(${f32(i.stroke)})`;
  const quoted = i.paths.map(literal).join(", ");
  const args = [literal(i.name), f32(i.viewBox), `&[${quoted}]`, stroke].join(", ");
  const oneLine = `${head}${args});`;
  if (args.length <= FN_CALL_WIDTH && oneLine.length <= MAX_WIDTH) return oneLine;
  const call = `    IconData::new(${args});`;
  if (args.length <= FN_CALL_WIDTH && call.length <= MAX_WIDTH) {
    return [`pub const ${constName(i.name)}: IconData =`, call].join("\n");
  }
  return [
    head,
    `    ${literal(i.name)},`,
    `    ${f32(i.viewBox)},`,
    pathsArg(i.paths),
    `    ${stroke},`,
    ");",
  ].join("\n");
}

function constName(name: string): string {
  return name.toUpperCase().replace(/-/g, "_");
}

const encoder = new TextEncoder();
const files = readdirSync(assets)
  .filter((f) => f.endsWith(".svg"))
  .sort();
const inputs: Uint8Array[] = [];
const icons = files.map((file) => {
  const bytes = readFileSync(join(assets, file));
  inputs.push(encoder.encode(file), new Uint8Array([0]), bytes, new Uint8Array([0]));
  return icon(file.slice(0, -4), bytes.toString("utf8"));
});
inputs.push(readFileSync(script));

const body: string[] = ["", "use framebind_core::IconData;", ""];
for (const i of icons) {
  body.push(
    `/// Lucide's \`${i.name}\`.`,
    iconConst(i),
    "",
  );
}
body.push(
  "/// Every bundled icon, by name: for a gallery or a test. Naming this compiles them all in.",
  "pub const ALL: &[IconData] = &[",
  ...icons.map((i) => `    ${constName(i.name)},`),
  "];",
  "",
  "#[cfg(test)]",
  "mod tests;",
  "",
);
const code = body.join("\n");

const header = [
  `//! The bundled icons: ${icons.length} from Lucide ${RELEASE} (ISC licence; the ones ` +
    "Lucide took",
  "//! from Feather are MIT: see `assets/lucide/LICENSE` and `assets/lucide/README.md`).",
  "//!",
  "//! Generated by `scripts/gen-icons.ts` from `assets/lucide/*.svg`: do not edit. To change it,",
  "//! change the sources and run `bun scripts/gen-icons.ts` from the repository's root;",
  "//! `icons_rs_is_up_to_date` fails until then.",
  "//!",
  "//! Each icon is a constant named after its Lucide name (`trash` is `TRASH`): only the icons a",
  "//! build uses are compiled in.",
  "",
  `// gen-icons inputs: fnv1a64 ${fnv1a64(inputs)}`,
  `// gen-icons output: fnv1a64 ${fnv1a64([encoder.encode(code)])}`,
].join("\n");

writeFileSync(output, `${header}\n${code}`);
console.log(`wrote ${icons.length} icons to crates/framebind-widgets/src/icons/mod.rs`);
