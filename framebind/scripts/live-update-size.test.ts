// Tests of scripts/live-update-size.ts (the Live Updates plugin's share of a release APK) on dexdump,
// mapping and llvm-nm text written here. Run:
//   bun test scripts/live-update-size.test.ts
import { describe, expect, test } from "bun:test";
import {
  dexMapId,
  formatShare,
  mappingMapId,
  parseDexClasses,
  parseMapping,
  parseNmSizes,
  shareOfClasses,
} from "./live-update-size.ts";

const MAPPING = `# compiler: R8
# pg_map_id: abc123
dev.framebind.plugin.liveupdate.LiveUpdatePlugin -> a.a:
    void <clinit>() -> <clinit>
    1:2:void onCall(int) -> a
dev.framebind.plugin.liveupdate.LiveUpdatePlugin$Companion -> a.b:
dev.framebind.plugin.liveupdate.SmallIcon -> a.c:
dev.framebind.plugin.liveupdatefake.Other -> a.d:
dev.framebind.host.RustBridge -> dev.framebind.host.RustBridge:
`;

const dexClass = (index: number, descriptor: string, insns: number[]) =>
  [
    `Class #${index}            -`,
    `  Class descriptor  : '${descriptor}'`,
    "  Direct methods    -",
    ...insns.flatMap((n, i) => [`    #${i}              : (in ${descriptor})`, `      name          : 'm${i}'`, `      insns size    : ${n} 16-bit code units`]),
    "  Virtual methods   -",
  ].join("\n");

const DEXDUMP = [
  dexClass(0, "La/a;", [10, 5]), // LiveUpdatePlugin: 15 units = 30 bytes
  dexClass(1, "La/b;", [4]), // its Companion: 8 bytes
  dexClass(2, "La/c;", [20]), // SmallIcon: 40 bytes
  dexClass(3, "La/d;", [100]), // a class of a package with a similar name: 200 bytes
  dexClass(4, "Ldev/framebind/host/RustBridge;", [50]), // 100 bytes
  dexClass(5, "Ldev/framebind/gallery/MainActivity;", []), // no code
].join("\n");

describe("the mapping", () => {
  const mapping = parseMapping(MAPPING);

  test("maps each obfuscated class name to its original, and nothing from member lines or comments", () => {
    expect(mapping.get("a.a")).toBe("dev.framebind.plugin.liveupdate.LiveUpdatePlugin");
    expect(mapping.get("a.b")).toBe("dev.framebind.plugin.liveupdate.LiveUpdatePlugin$Companion");
    expect(mapping.size).toBe(5);
  });

  test("the id in the mapping and the id R8 writes into the dex are compared", () => {
    expect(mappingMapId(MAPPING)).toBe("abc123");
    expect(dexMapId('x ~~R8{"backend":"dex","pg-map-id":"abc123","version":"9"} y')).toBe("abc123");
    expect(dexMapId("no marker here")).toBeNull();
  });
});

describe("the dex", () => {
  const classes = parseDexClasses(DEXDUMP);

  test("reads each class's name and the bytes of its code (16-bit units times 2)", () => {
    expect(classes.map((c) => c.name)).toEqual(["a.a", "a.b", "a.c", "a.d", "dev.framebind.host.RustBridge", "dev.framebind.gallery.MainActivity"]);
    expect(classes.map((c) => c.codeBytes)).toEqual([30, 8, 40, 200, 100, 0]);
  });

  test("the share counts the classes whose original name starts with a prefix, inner classes included", () => {
    const share = shareOfClasses(classes, parseMapping(MAPPING), ["dev.framebind.plugin.liveupdate."]);
    expect(share).toEqual({ classes: 3, codeBytes: 78, totalClasses: 6, totalCodeBytes: 378 });
  });

  test("a class the mapping does not name keeps its own name", () => {
    const share = shareOfClasses(classes, parseMapping(MAPPING), ["dev.framebind.gallery."]);
    expect(share).toMatchObject({ classes: 1, codeBytes: 0 });
  });

  test("a prefix that matches nothing gives zero classes, not a failure", () => {
    expect(shareOfClasses(classes, parseMapping(MAPPING), ["no.such."])).toMatchObject({ classes: 0, codeBytes: 0 });
  });
});

describe("the native library", () => {
  const NM = [
    "0000000000001000 0000000000000100 t _ZN28framebind_plugin_live_update4wire6encode17h1234E",
    "0000000000002000 0000000000000050 T framebind_plugin_live_update::LiveUpdate::update",
    "0000000000003000 0000000000001000 t framebind_core::signal::Signal<T>::set",
    "0000000000004000 0000000000000010 b framebind_plugin_live_update::STATE",
  ].join("\n");

  test("sums the sizes of the crate's symbols, read as hex, against all symbols", () => {
    expect(parseNmSizes(NM, "framebind_plugin_live_update")).toEqual({ symbols: 3, bytes: 0x100 + 0x50 + 0x10, totalBytes: 0x100 + 0x50 + 0x1000 + 0x10 });
  });

  test("a library with no symbols is not measurable, never 0", () => {
    expect(parseNmSizes("libframebind_gallery_android.so: no symbols\n", "framebind_plugin_live_update")).toBeNull();
    expect(parseNmSizes("", "framebind_plugin_live_update")).toBeNull();
  });

  test("a library with symbols but none of the crate's reads 0 symbols", () => {
    expect(parseNmSizes("0000000000003000 0000000000001000 t other::f", "framebind_plugin_live_update")).toEqual({ symbols: 0, bytes: 0, totalBytes: 0x1000 });
  });
});

describe("the report", () => {
  const share = { classes: 3, codeBytes: 78, totalClasses: 6, totalCodeBytes: 378 };

  test("states the dex share, the Rust share or that it is not measurable, and that it is an estimate", () => {
    const text = formatShare({ label: "gallery", apkBytes: 6000000, dexBytes: 100000, share, prefixes: ["dev.framebind.plugin.liveupdate."], rust: null, crate: "framebind_plugin_live_update" });
    expect(text).toContain("3 of 6 classes, 78 of 378 code bytes (20.6%)");
    expect(text).toContain("not measurable: the library has no symbols");
    expect(text).toContain("estimate");
  });

  test("prints the Rust bytes against the library's symbols when there are symbols", () => {
    const text = formatShare({ label: "gallery", apkBytes: 1, dexBytes: 1, share, prefixes: ["p."], rust: { symbols: 3, bytes: 160, totalBytes: 1360 }, crate: "framebind_plugin_live_update" });
    expect(text).toContain("3 symbols, 160 of 1360 symbol bytes (11.8%)");
  });
});
