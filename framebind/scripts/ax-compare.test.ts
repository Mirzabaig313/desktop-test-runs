// Tests of scripts/ax-compare.ts on the hand-written dumps in scripts/fixtures/ax-compare/, which
// hold known differences between a gallery page and the SwiftUI twin's page. No app and no
// Accessibility grant is needed. The last block runs the built reader's `--self-test` when
// target/apple/tools/ax-dump exists.
// Run: bun test scripts/ax-compare.test.ts
import { afterAll, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { comparePage, customActionName, formatReport, parseDump, run, windowElements } from "./ax-compare.ts";

const FIXTURES = join(import.meta.dir, "fixtures", "ax-compare");
const fixture = (name: string) => readFileSync(join(FIXTURES, name), "utf8");
const page = (kind: string) => {
  const gallery = windowElements(parseDump(fixture(`gallery-${kind}.ax`)));
  const twin = windowElements(parseDump(fixture(`twin-${kind}.ax`)));
  return comparePage(kind, gallery, twin);
};
const line = (fields: string[]) => fields.join("\t");

describe("parseDump", () => {
  test("reads every field and skips comments", () => {
    const all = parseDump(fixture("gallery-fields.ax"));
    const app = all.find((e) => e.role === "AXApplication");
    const window = all.find((e) => e.role === "AXWindow");
    const secure = all.find((e) => e.subrole === "AXSecureTextField");
    expect(app).toMatchObject({ depth: 0, role: "AXApplication", subrole: null, actions: [], frame: null, title: "Framebind Gallery" });
    expect(window).toMatchObject({ depth: 1, subrole: "AXStandardWindow", actions: ["AXRaise"], frame: { x: 100, y: 100, w: 800, h: 600 } });
    expect(secure).toMatchObject({ role: "AXTextField", title: "Password", value: { kind: "hidden" } });
    expect(parseDump(fixture("gallery-fields.ax"))).toHaveLength(12);
  });

  test("reads the value kinds", () => {
    const text = [
      line(["0", "AXStaticText", "-", "-", "-", "-", "6", "-"]),
      line(["0", "AXSlider", "-", "-", "-", "-", "#", "-"]),
      line(["0", "AXGroup", "-", "-", "-", "-", "-", "modal,disabled"]),
    ].join("\n");
    const [a, b, c] = parseDump(text);
    expect(a.value).toEqual({ kind: "text", length: 6 });
    expect(b.value).toEqual({ kind: "other" });
    expect(c.value).toEqual({ kind: "none" });
    expect(c.flags).toEqual(["modal", "disabled"]);
  });

  test("refuses a line with the wrong field count", () => {
    expect(() => parseDump(line(["0", "AXButton", "-"]))).toThrow("line 1: 3 fields, expected 8");
  });

  test("refuses a value column that holds text", () => {
    const leaked = line(["0", "AXTextField", "-", "-", "-", "Email", "hunter2", "-"]);
    expect(() => parseDump(leaked)).toThrow("line 1: the value column holds text");
  });

  test("refuses an unknown flag", () => {
    const bad = line(["0", "AXButton", "-", "-", "-", "OK", "-", "modal,secret"]);
    expect(() => parseDump(bad)).toThrow("line 1: bad flag");
  });

  test("refuses a carriage return", () => {
    const crlf = `${line(["0", "AXButton", "-", "-", "-", "OK", "-", "-"])}\r\n`;
    expect(() => parseDump(crlf)).toThrow("line 1: carriage return");
  });

  test("refuses a depth that jumps down two levels", () => {
    const text = [line(["0", "AXApplication", "-", "-", "-", "-", "-", "-"]), line(["2", "AXButton", "-", "-", "-", "-", "-", "-"])].join("\n");
    expect(() => parseDump(text)).toThrow("line 2: depth 2 follows depth 0");
  });
});

describe("windowElements", () => {
  test("keeps only the window's elements", () => {
    const kept = windowElements(parseDump(fixture("twin-fields.ax")));
    expect(kept.map((e) => e.role)).not.toContain("AXMenuBar");
    expect(kept.map((e) => e.role)).not.toContain("AXMenuBarItem");
    expect(kept.map((e) => e.role)).not.toContain("AXApplication");
    expect(kept.map((e) => e.role)).not.toContain("AXWindow");
    expect(kept).toHaveLength(7);
  });

  test("keeps a dialog window's line", () => {
    const text = [
      line(["0", "AXApplication", "-", "-", "-", "-", "-", "-"]),
      line(["1", "AXWindow", "AXDialog", "-", "-", "Sure?", "-", "modal"]),
      line(["2", "AXButton", "-", "AXPress", "-", "OK", "-", "-"]),
    ].join("\n");
    expect(windowElements(parseDump(text)).map((e) => e.role)).toEqual(["AXWindow", "AXButton"]);
  });
});

describe("comparePage on the Fields fixtures", () => {
  const report = page("fields");

  test("counts the elements of each app", () => {
    expect(report.counts).toEqual({ gallery: 8, twin: 7 });
    expect(report.roleCounts).toEqual([["AXGroup", 2, 1]]);
  });

  test("names the elements only one app has", () => {
    expect(report.onlyGallery).toEqual(['AXButton "Submit"', 'AXTextField/AXSecureTextField "Password"']);
    expect(report.onlyTwin).toEqual(['AXButton "Clear"', 'AXTextField "Password"']);
  });

  test("names the actions only one app has", () => {
    expect(report.actionDiffs).toEqual([{ key: 'AXButton "Show password"', onlyGallery: ["AXPress"], onlyTwin: [] }]);
  });

  test("reports a field secure in one app", () => {
    expect(report.secureDiffs).toEqual([{ title: "Password", gallery: true, twin: false }]);
  });

  test("counts every difference", () => {
    expect(report.differences).toBe(7);
  });
});

describe("comparePage on the List fixtures", () => {
  const report = page("list");

  test("names the rows' custom actions of each app", () => {
    expect(report.customActions).toEqual({ gallery: ["Archive", "Delete"], twin: ["Delete"] });
    expect(report.actionDiffs.map((d) => d.key)).toEqual(['AXRow "Row 1"', 'AXRow "Row 2"']);
  });

  test("reports a dialog modal in one app", () => {
    expect(report.dialogs).toEqual({ gallery: { dialogs: 1, modal: 1 }, twin: { dialogs: 1, modal: 0 } });
    expect(report.differences).toBe(3);
  });
});

describe("the recorded twin dumps", () => {
  const real = (name: string) => parseDump(fixture(`real-twin-${name}.ax`));
  const titles = (name: string) => windowElements(real(name)).flatMap((e) => (e.title === null ? [] : [e.title]));

  test("Home holds the Home page's card titles", () => {
    const home = titles("home");
    for (const title of ["Widget gallery", "Pages", "Counter", "Buttons", "Theme", "List", "Fields", "Reset", "Filled", "Tonal", "Follow system", "Dark"]) {
      expect(home).toContain(title);
    }
  });

  test("a secure field's value is never read", () => {
    const secure = real("fields").filter((e) => e.subrole === "AXSecureTextField");
    expect(secure.length).toBeGreaterThan(0);
    for (const field of secure) expect(field.value).toEqual({ kind: "hidden" });
  });

  test("List rows carry the Delete custom action", () => {
    const rows = real("list").filter((e) => e.title?.startsWith("Row "));
    expect(rows.length).toBeGreaterThan(0);
    expect(rows[0].actions.map(customActionName)).toContain("Delete");
  });

  test("each page equals itself and differs from Home", () => {
    for (const name of ["home", "list", "fields", "text"]) {
      const own = windowElements(real(name));
      expect(comparePage(name, own, own).differences).toBe(0);
    }
    expect(comparePage("x", windowElements(real("home")), windowElements(real("fields"))).differences).toBeGreaterThan(5);
  });
});

describe("the gallery's dump from before the adapter", () => {
  test("shows the twin's Home elements as missing", () => {
    const gallery = windowElements(parseDump(fixture("real-gallery-before-adapter.ax")));
    const twin = windowElements(parseDump(fixture("real-twin-home.ax")));
    const report = comparePage("home", gallery, twin);
    expect(report.onlyTwin).toContain('AXButton "Reset"');
    expect(report.onlyGallery).toEqual(["AXStaticText (text of 17 characters)"]); // the title bar's text
    expect(report.differences).toBeGreaterThan(10);
  });
});

describe("secure fields with no title", () => {
  const field = (subrole: string | null): string => line(["2", "AXTextField", subrole ?? "-", "-", "-", "-", subrole ? "*" : "-", "-"]);
  const window = line(["1", "AXWindow", "AXStandardWindow", "-", "-", "-", "-", "-"]);
  const dump = (...fields: string[]) => windowElements(parseDump([window, ...fields].join("\n")));

  test("are compared by count", () => {
    const report = comparePage("x", dump(field("AXSecureTextField"), field("AXSecureTextField")), dump(field("AXSecureTextField"), field(null)));
    expect(report.secureCounts).toEqual({ gallery: 2, twin: 1 });
    expect(report.secureDiffs).toEqual([]);
    expect(report.differences).toBe(1);
    expect(formatReport(report)).toContain("secure fields: gallery 2, twin 1");
  });

  test("are not a difference when the counts match", () => {
    const same = dump(field("AXSecureTextField"));
    expect(comparePage("x", same, same).differences).toBe(0);
  });
});

describe("customActionName", () => {
  test("reads a custom action's name", () => {
    expect(customActionName("Name:Delete Target:0x0 Selector:(null)")).toBe("Delete");
    expect(customActionName("Name:Mark as read Target:0x6000 Selector:foo:")).toBe("Mark as read");
  });

  test("returns null for a system action", () => {
    expect(customActionName("AXPress")).toBeNull();
  });
});

describe("a page with no differences", () => {
  test("reports none and exits clean", () => {
    const same = windowElements(parseDump(fixture("gallery-list.ax")));
    const report = comparePage("list", same, same);
    expect(report.differences).toBe(0);
    expect(formatReport(report).at(-1)).toBe("no differences");
  });
});

describe("formatReport", () => {
  test("prints the page, the counts and each difference", () => {
    const lines = formatReport(page("fields"));
    expect(lines[0]).toBe("## fields");
    expect(lines).toContain("elements: gallery 8, twin 7");
    expect(lines).toContain('only the gallery has: AXButton "Submit"');
    expect(lines).toContain('only the twin has: AXButton "Clear"');
    expect(lines).toContain('actions only the gallery has on AXButton "Show password": AXPress');
    expect(lines).toContain('secure flag differs on "Password": gallery secure, twin not secure');
    expect(lines.at(-1)).toBe("differences: 7");
  });
});

describe("run", () => {
  const read = (path: string) => readFileSync(path, "utf8");
  const dir = (name: string) => join(FIXTURES, name);

  test("reports each page triple and counts the differences", () => {
    const result = run(["fields", dir("gallery-fields.ax"), dir("twin-fields.ax"), "list", dir("gallery-list.ax"), dir("twin-list.ax")], read);
    expect(result.lines).toContain("## fields");
    expect(result.lines).toContain("## list");
    expect(result.differences).toBe(10);
  });

  test("refuses arguments that are not page triples", () => {
    expect(() => run(["fields", dir("gallery-fields.ax")], read)).toThrow("usage: ax-compare.ts");
    expect(() => run([], read)).toThrow("usage: ax-compare.ts");
  });

  test("names the file that does not parse", () => {
    expect(() => run(["x", "bad.ax", "bad.ax"], () => "0\tAXButton")).toThrow("bad.ax: line 1: 2 fields, expected 8");
  });
});

describe("the command line", () => {
  const dir = mkdtempSync(join(tmpdir(), "ax-compare-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  const script = join(import.meta.dir, "ax-compare.ts");
  const cli = (...args: string[]) => {
    const result = Bun.spawnSync(["bun", script, ...args]);
    return { code: result.exitCode, out: result.stdout.toString(), err: result.stderr.toString() };
  };
  const path = (name: string) => join(FIXTURES, name);

  test("exits 0 for a page that equals itself", () => {
    const result = cli("list", path("gallery-list.ax"), path("gallery-list.ax"));
    expect(result.code).toBe(0);
    expect(result.out).toContain("no differences");
  });

  test("exits 1 for the Fields fixtures", () => {
    const result = cli("fields", path("gallery-fields.ax"), path("twin-fields.ax"));
    expect(result.code).toBe(1);
    expect(result.out).toContain("differences: 7");
  });

  test("exits 2 for a missing file", () => {
    const result = cli("x", path("missing.ax"), path("gallery-list.ax"));
    expect(result.code).toBe(2);
    expect(result.err).toContain("ax-compare:");
  });

  test("exits 2 for a malformed dump", () => {
    const bad = join(dir, "bad.ax");
    writeFileSync(bad, "0\tAXButton\n");
    const result = cli("x", bad, path("gallery-list.ax"));
    expect(result.code).toBe(2);
    expect(result.err).toContain("line 1: 2 fields, expected 8");
  });
});

const BINARY = join(import.meta.dir, "..", "target", "apple", "tools", "ax-dump");
describe("the built reader", () => {
  test.skipIf(!existsSync(BINARY))("passes its self-test without a grant", () => {
    const result = Bun.spawnSync([BINARY, "--self-test"]);
    expect(result.stdout.toString()).toContain("self-test passed");
    expect(result.exitCode).toBe(0);
  });
});
