// Tests of scripts/publish-central.ts and scripts/publish-bundle.ts against stand-ins: made-up staging
// folders, a local server that plays Central's Portal, a stub `security` and a stub `gpg`. Where a real
// gpg is installed, a throwaway key in a temporary home signs too. The clock is the test's. Run:
//   bun test scripts/publish-central.test.ts
import { afterAll, beforeEach, describe, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { inflateRawSync } from "node:zlib";
import { pomProblems, signatureProblem } from "./publish-bundle.ts";
import { errorLines, main, releaseVersion, unsafeSetting, type World } from "./publish-central.ts";

const KEY = "A".repeat(24) + "0123456789ABCDEF";
const OTHER_KEY = "B".repeat(40);
const ID = "28570f16-da32-4c14-bd2e-c1acc0782365";
/** The two halves of the made-up token; no output may hold them, in any form. */
const USER = "markerUser";
const PASSWORD = "marker-pass-9c41e7";
const ENCODED = Buffer.from(`${USER}:${PASSWORD}`).toString("base64");

const scratch = mkdtempSync(join(tmpdir(), "pc-test-"));
let lines: string[] = [];
let answer = "";
let now = 0;
let staging = "";
let round = 0;
let world: World;

/** What the stand-in Portal does and got. */
const portal = {
  requests: [] as string[],
  bundle: null as { name: string; bytes: Buffer } | null,
  states: [] as string[],
  errors: undefined as unknown,
  purls: ["pkg:maven/dev.framebind/host@0.1.0?type=aar"],
  /** Statuses given in place of the answer, one for each request. */
  broken: [] as (number | "redirect" | "echo")[],
};

/** The answers of each stand-in key server, in turn; the last one stays. */
let keyServers: Record<string, string[]> = {};

const server = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  async fetch(request) {
    const url = new URL(request.url);
    portal.requests.push(`${request.method} ${url.pathname}${url.search}`);
    if (url.pathname.startsWith("/keys")) {
      const [, , name, asked] = url.pathname.split("/");
      const answers = keyServers[name!]!;
      const next = answers.length > 1 ? answers.shift() : answers[0];
      if (request.headers.get("authorization")) throw new Error("a key server got the token");
      if (next === "redirect") return Response.redirect("/stolen", 302);
      if (next === "page") return new Response("<html>please sign in</html>");
      return next === "found" && asked === KEY ? new Response("-----BEGIN PGP PUBLIC KEY BLOCK-----\n\nx\n") : new Response("not found", { status: 404 });
    }
    if (url.pathname === "/stolen") throw new Error("a redirect was followed");
    if (request.headers.get("authorization") !== `Bearer ${ENCODED}`) return new Response("", { status: 401 });
    const broken = portal.broken.shift();
    if (broken === "redirect") return Response.redirect("/stolen", 307);
    if (broken === "echo") return new Response(`bad request: Bearer ${ENCODED}, ${USER}:${PASSWORD} \u001b[31mred`, { status: 400 });
    if (broken) return new Response("try later", { status: broken });
    if (url.pathname.endsWith("/upload")) {
      const file = (await request.formData()).get("bundle") as unknown as File;
      portal.bundle = { name: file.name, bytes: Buffer.from(await file.arrayBuffer()) };
      return new Response(ID, { status: 201 });
    }
    if (url.pathname.endsWith("/status")) {
      const deploymentState = portal.states.length > 1 ? portal.states.shift() : portal.states[0];
      return Response.json({ deploymentId: ID, deploymentState, purls: portal.purls, errors: portal.errors });
    }
    return new Response(null, { status: 204 });
  },
});

function program(name: string, body: string): string {
  const file = join(scratch, name);
  writeFileSync(file, `#!/bin/sh\n${body}\n`);
  chmodSync(file, 0o755);
  return file;
}

// The stand-in signature is the key's name and the file's SHA-256; the stub answers as gpg 2 does.
const STUB_GPG = program(
  "gpg",
  `sig=$6 file=$7
read -r key sum <"$sig"
echo "gpg: noise on standard error [GNUPG:] VALIDSIG" >&2
if [ "$sum" != "$(openssl dgst -sha256 -r "$file" | cut -d' ' -f1)" ]; then echo "[GNUPG:] BADSIG 0 x"; exit 1; fi
echo "[GNUPG:] GOODSIG 0 x"
echo "[GNUPG:] VALIDSIG $key 2026-12-31 1 0 4 0 1 10 00 $key"`,
);

const hash = (kind: string, bytes: string | Buffer) => createHash(kind).update(bytes).digest("hex");

function pom(artifact: string, more: { group?: string; version?: string; without?: string; dependency?: string; packaging?: string } = {}): string {
  const fields: Record<string, string> = {
    name: `<name>Framebind ${artifact}</name>`,
    description: "<description>A &amp; B</description>",
    url: "<url>https://example.com</url>",
    licenses: "<licenses><license><name>MIT License</name><url>https://example.com/mit</url></license></licenses>",
    developers: "<developers><developer><id>x</id><name>The authors</name></developer></developers>",
    scm: "<scm><connection>scm:git:x</connection><developerConnection>scm:git:y</developerConnection><url>https://example.com</url></scm>",
  };
  delete fields[more.without ?? ""];
  return `<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0" xmlns:xsi='x'>
  <!-- do_not_remove: published-with-gradle-metadata -->
  <modelVersion>4.0.0</modelVersion>
  <groupId>${more.group ?? "dev.framebind"}</groupId><artifactId>${artifact}</artifactId><version>${more.version ?? "0.1.0"}</version>
  <packaging>${more.packaging ?? "aar"}</packaging>
  ${Object.values(fields).join("\n  ")}
  ${more.dependency ?? ""}
</project>`;
}

type Sign = (file: string) => void;
const stubSign: Sign = (file) => writeFileSync(`${file}.asc`, `${KEY} ${hash("sha256", readFileSync(file))}\n`);

/** Writes one file as Gradle does: with four checksums, its signature, and the signature's checksums. */
function put(folder: string, name: string, content: string, sign: Sign = stubSign): void {
  mkdirSync(folder, { recursive: true });
  const file = join(folder, name);
  writeFileSync(file, content);
  sign(file);
  for (const one of [file, `${file}.asc`]) for (const kind of ["md5", "sha1", "sha256", "sha512"]) writeFileSync(`${one}.${kind}`, hash(kind, readFileSync(one)));
}

/** A staging repository with one artifact, as `release-publication.gradle.kts` fills it. Returns its folder. */
function stage(artifact: string, options: { group?: string; version?: string; pom?: string; sign?: Sign } = {}): string {
  const { group = "dev.framebind", version = "0.1.0", sign } = options;
  const repository = join(staging, artifact);
  const above = join(repository, ...group.split("."), artifact);
  const folder = join(above, version);
  const base = `${artifact}-${version}`;
  put(folder, `${base}.pom`, options.pom ?? pom(artifact, { group, version }), sign);
  for (const name of [`${base}.aar`, `${base}-sources.jar`, `${base}-javadoc.jar`, `${base}.module`]) put(folder, name, `${name} `.repeat(50), sign);
  writeFileSync(join(above, "maven-metadata.xml"), "<metadata/>");
  writeFileSync(join(above, "maven-metadata.xml.sha1"), "x");
  return repository;
}

const folderOf = (artifact: string) => join(staging, artifact, "dev/framebind", artifact, "0.1.0");
const output = () => lines.join("\n");
const bundle = (...folders: string[]) => main(["bundle", "--version", "0.1.0", "--key", KEY, ...folders], world);

/** The files of a zip by its list at the end, unpacked. */
function unzip(zip: Buffer): Map<string, Buffer> {
  const files = new Map<string, Buffer>();
  let at = zip.readUInt32LE(zip.length - 6);
  for (let left = zip.readUInt16LE(zip.length - 12); left > 0; left--) {
    const size = zip.readUInt16LE(at + 28);
    const name = zip.toString("ascii", at + 46, at + 46 + size);
    const start = zip.readUInt32LE(at + 42) + 30 + size;
    const packed = zip.subarray(start, start + zip.readUInt32LE(at + 20));
    files.set(name, zip.readUInt16LE(at + 10) === 8 ? inflateRawSync(packed) : packed);
    at += 46 + size;
  }
  return files;
}

beforeEach(() => {
  staging = join(scratch, `s${++round}`);
  mkdirSync(staging);
  lines = [];
  now = 0;
  answer = "";
  Object.assign(portal, { requests: [], bundle: null, states: ["VALIDATED"], errors: undefined, purls: ["pkg:maven/dev.framebind/host@0.1.0?type=aar"], broken: [] });
  world = {
    portal: `http://127.0.0.1:${server.port}`,
    keyServers: ["one", "two", "three"].map((name) => ({ name, url: (key) => `http://127.0.0.1:${server.port}/keys/${name}/${key}` })),
    gpg: STUB_GPG,
    security: program("security", `[ "$*" = "find-generic-password -a central -s framebind-central-portal -w" ] && echo '${USER}:${PASSWORD}'`),
    bundles: join(staging, "out"),
    clock: {
      now: () => now,
      sleep: async (ms) => {
        now += ms;
      },
    },
    out: (line) => {
      lines.push(line);
      // Every line of every test is searched for the token.
      for (const secret of [USER, PASSWORD, ENCODED]) expect(line).not.toContain(secret);
    },
    ask: (question) => {
      lines.push(question);
      return answer;
    },
    readToken: async () => `${USER}:${PASSWORD}\n`,
  };
});

afterAll(() => {
  server.stop(true);
  rmSync(scratch, { recursive: true, force: true });
});

describe("bundle", () => {
  test("packs several folders, without the metadata and the signatures' checksums, the same bytes each time", async () => {
    const needsHost = "<dependencies><dependency><groupId>dev.framebind</groupId><artifactId>host</artifactId><version>0.1.0</version></dependency></dependencies>";
    const folders = [stage("host"), stage("plugin-https", { pom: pom("plugin-https", { dependency: needsHost }) })];
    expect(await bundle(...folders)).toBe(0);
    const zip = readFileSync(join(staging, "out/framebind-0.1.0.zip"));
    const files = unzip(zip);
    // 5 files each, with a signature and four checksums beside every one.
    expect(files.size).toBe(2 * 5 * 6);
    const names = [...files.keys()];
    expect(names.some((n) => n.includes("maven-metadata") || /\.asc\./.test(n))).toBe(false);
    for (const [name, bytes] of files) {
      expect(bytes.equals(readFileSync(join(staging, name.split("/")[2]!, name)))).toBe(true);
      expect(output()).toContain(name);
    }
    expect(output()).not.toContain("Note:");
    expect(portal.requests).toEqual([]);
    expect(await bundle(...folders)).toBe(0);
    expect(readFileSync(join(staging, "out/framebind-0.1.0.zip")).equals(zip)).toBe(true);
    if (Bun.which("unzip")) expect(Bun.spawnSync(["unzip", "-tq", join(staging, "out/framebind-0.1.0.zip")]).exitCode).toBe(0);
    lines = [];
    expect(await bundle(folders[1]!)).toBe(0);
    expect(output()).toContain("Note: dev.framebind:host:0.1.0 is needed by a POM here");
  });

  test("a Gradle plugin's marker, a POM alone in a group below ours, goes in", async () => {
    const id = "dev.framebind.app.gradle.plugin";
    const repository = join(staging, "marker");
    put(join(repository, "dev/framebind/app", id, "0.1.0"), `${id}-0.1.0.pom`, pom(id, { group: "dev.framebind.app", packaging: "pom" }));
    expect(await bundle(repository)).toBe(0);
  });

  const refusals: [string, (host: string) => void, string][] = [
    ["a missing signature", () => rmSync(join(folderOf("host"), "host-0.1.0.module.asc")), "host-0.1.0.module.asc is missing"],
    ["a signature of another file", () => writeFileSync(join(folderOf("host"), "host-0.1.0.aar.asc"), `${KEY} 00\n`), "host-0.1.0.aar.asc is not the signature of the file"],
    ["another key", () => writeFileSync(join(folderOf("host"), "host-0.1.0.aar.asc"), `${OTHER_KEY} ${hash("sha256", readFileSync(join(folderOf("host"), "host-0.1.0.aar")))}\n`), `is made with the key ${OTHER_KEY}`],
    ["a missing checksum", () => rmSync(join(folderOf("host"), "host-0.1.0.aar.sha1")), "host-0.1.0.aar.sha1 is missing"],
    ["a wrong checksum", () => writeFileSync(join(folderOf("host"), "host-0.1.0.aar.md5"), "0"), "host-0.1.0.aar.md5 is not the checksum"],
    ["missing sources", () => ["", ".asc", ".md5", ".sha1", ".sha256", ".sha512"].forEach((end) => rmSync(join(folderOf("host"), `host-0.1.0-sources.jar${end}`))), "host-0.1.0-sources.jar is missing"],
    ["a leftover signature", () => writeFileSync(join(folderOf("host"), "host-0.1.0-old.jar.asc"), "x"), "host-0.1.0-old.jar.asc stands beside no file"],
    ["a file of another name", () => writeFileSync(join(folderOf("host"), "notes.txt"), "x"), "does not start with host-0.1.0"],
    ["a link", (host) => symlinkSync("/etc/hosts", join(host, "dev/framebind/host/0.1.0/host-0.1.0.txt")), "is a link"],
    ["an empty folder", (host) => rmSync(join(host, "dev"), { recursive: true }), "holds no artifact"],
  ];
  test.each(refusals)("refuses %s and writes no zip", async (_, change, sentence) => {
    const host = stage("host");
    change(host);
    expect(await bundle(host)).toBe(1);
    expect(output()).toContain(sentence);
    expect(existsSync(join(staging, "out"))).toBe(false);
  });

  test("refuses another group, another version, a SNAPSHOT and the same file twice", async () => {
    expect(await bundle(stage("a", { group: "com.example" }))).toBe(1);
    expect(await bundle(stage("b", { group: "dev.framebinder" }))).toBe(1);
    expect(await bundle(stage("c", { version: "0.2.0" }))).toBe(1);
    expect(await bundle(stage("d", { version: "0.1.0-SNAPSHOT" }))).toBe(1);
    const host = stage("host");
    expect(await bundle(host, host)).toBe(1);
    expect(await main(["bundle", "--version", "0.1.0-SNAPSHOT", "--key", KEY, host], world)).toBe(1);
    for (const sentence of ["the group com.example is not", "the group dev.framebinder is not", "version 0.2.0, and this bundle", "d-0.1.0-SNAPSHOT-javadoc.jar: a SNAPSHOT", "in more than one of the folders", "publish-central: a SNAPSHOT"]) {
      expect(output()).toContain(sentence);
    }
  });

  test("refuses a file or a signature that changes while gpg reads it", async () => {
    for (const what of ["$file", "$sig"]) {
      const host = stage(what === "$file" ? "host" : "host-two");
      world.gpg = program("changing-gpg", `sig=$6 file=$7\n"${STUB_GPG}" "$@" || exit 1\necho more >>"${what}"`);
      expect(await bundle(host)).toBe(1);
    }
    expect(output()).toContain("host-0.1.0.aar changed while it was checked");
    expect(output()).toContain("host-two-0.1.0.aar changed while it was checked");
    expect(existsSync(join(staging, "out"))).toBe(false);
  });

  test("names every field a POM lacks", () => {
    const problems = (text: string) => pomProblems(text, "dev.framebind", "host", "0.1.0");
    expect(problems(pom("host"))).toEqual([]);
    for (const [without, word] of [["name", "<name>"], ["description", "<description>"], ["url", "<url>"], ["licenses", "<license>"], ["developers", "<developer>"], ["scm", "<scm>"]]) {
      expect(problems(pom("host", { without })).join()).toContain(word!);
    }
    expect(problems(pom("other"))).toEqual(["<artifactId> is not host"]);
    const dependency = (version: string) => `<dependencies><dependency><groupId>g</groupId><artifactId>a</artifactId>${version}</dependency></dependencies>`;
    expect(problems(pom("host", { dependency: dependency("") }))).toEqual(["names no version for its dependency g:a"]);
    expect(problems(pom("host", { dependency: dependency("<version>1-SNAPSHOT</version>") }))).toEqual(["depends on a SNAPSHOT version of g:a"]);
    for (const broken of ["", "<project>", "<!DOCTYPE x><project/>", "<project></name>", "<project/><project/>"]) expect(problems(broken)).toEqual(["is not XML this tool can read"]);
  });

  test("reads gpg's status lines", () => {
    const good = (signer: string, primary: string) => `[GNUPG:] GOODSIG 0 x\n[GNUPG:] VALIDSIG ${signer} 2026-12-31 1 0 4 0 1 10 00 ${primary}\n`;
    expect(signatureProblem(good(KEY, KEY), 0, KEY)).toBeNull();
    expect(signatureProblem(good(KEY, KEY), 0, KEY.slice(-16))).toContain("not with");
    expect(signatureProblem(good(OTHER_KEY, KEY), 0, KEY)).toContain("signing subkey");
    expect(signatureProblem(good(KEY, KEY), 1, KEY)).toContain("could not be verified");
    expect(signatureProblem("[GNUPG:] EXPKEYSIG 0 x", 0, KEY)).toContain("expired");
    expect(signatureProblem("[GNUPG:] REVKEYSIG 0 x", 0, KEY)).toContain("revoked");
    expect(signatureProblem("[GNUPG:] ERRSIG 0\n[GNUPG:] NO_PUBKEY 0", 2, KEY)).toContain("not in your keyring");
  });
});

describe.skipIf(!Bun.which("gpg"))("bundle with a real gpg", () => {
  test("a throwaway key's signatures pass; a changed file, another key and a subkey do not", async () => {
    const home = join(scratch, "g");
    mkdirSync(home, { mode: 0o700 });
    const before = process.env.GNUPGHOME;
    process.env.GNUPGHOME = home;
    const gpg = (...args: string[]) => {
      const ran = Bun.spawnSync(["gpg", "--batch", "--pinentry-mode", "loopback", "--passphrase", "", ...args], { env: { ...process.env } });
      if (ran.exitCode !== 0) throw new Error(`gpg ${args[0]}: ${ran.stderr}`);
      return ran.stdout.toString();
    };
    const fingerprints = () => gpg("--with-colons", "--with-subkey-fingerprint", "--list-keys").split("\n").filter((l) => l.startsWith("fpr:")).map((l) => l.split(":")[9]!);
    try {
      gpg("--quick-generate-key", "Test One <one@example.com>", "rsa3072", "sign", "1d");
      const [one] = fingerprints();
      const signWith = (key: string): Sign => (file) => void gpg("--yes", "--armor", "--local-user", key, "--detach-sign", file);
      world.gpg = "gpg";
      const check = (folder: string) => main(["bundle", "--version", "0.1.0", "--key", one!, folder], world);
      expect(await check(stage("host", { sign: signWith(one!) }))).toBe(0);
      put(folderOf("host"), "host-0.1.0.module", "changed", () => {});
      expect(await check(join(staging, "host"))).toBe(1);
      expect(output()).toContain("host-0.1.0.module.asc is not the signature of the file");
      gpg("--quick-generate-key", "Test Two <two@example.com>", "ed25519", "sign", "1d");
      const two = fingerprints().find((f) => f !== one)!;
      expect(await check(stage("plugin-two", { sign: signWith(two) }))).toBe(1);
      expect(output()).toContain(`is made with the key ${two}`);
      gpg("--quick-add-key", one!, "rsa3072", "sign", "1d");
      const sub = fingerprints().find((f) => f !== one && f !== two)!;
      expect(await check(stage("plugin-sub", { sign: signWith(`${sub}!`) }))).toBe(1);
      expect(output()).toContain("signing subkey");
    } finally {
      Bun.spawnSync(["gpgconf", "--kill", "all"], { env: { ...process.env } });
      if (before === undefined) delete process.env.GNUPGHOME;
      else process.env.GNUPGHOME = before;
    }
  }, 60_000);
});

describe("the Portal", () => {
  const zip = () => {
    const file = join(staging, "framebind-0.1.0.zip");
    writeFileSync(file, "PK\x03\x04 the bundle");
    return file;
  };

  test("upload sends the zip as USER_MANAGED and waits until Central is done", async () => {
    portal.states = ["PENDING", "VALIDATING", "VALIDATED"];
    expect(await main(["upload", zip()], world)).toBe(0);
    expect(portal.requests[0]).toBe("POST /api/v1/publisher/upload?name=framebind-0.1.0&publishingType=USER_MANAGED");
    expect(portal.requests.slice(1)).toEqual(Array(3).fill(`POST /api/v1/publisher/status?id=${ID}`));
    expect(portal.bundle).toEqual({ name: "framebind-0.1.0.zip", bytes: Buffer.from("PK\x03\x04 the bundle") });
    expect(output()).toContain(`Deployment id: ${ID}`);
    expect(output()).toContain("Nothing is public until: release");
  });

  test("a failed validation prints Central's errors in full", async () => {
    portal.states = ["FAILED"];
    portal.errors = { "pkg:maven/dev.framebind/host@0.1.0": ["Javadocs must be provided", "Invalid signature"], common: ["Namespace is not allowed"] };
    expect(await main(["upload", zip()], world)).toBe(1);
    for (const line of ["pkg:maven/dev.framebind/host@0.1.0:", "- Javadocs must be provided", "- Invalid signature", "- Namespace is not allowed", `drop ${ID}`]) expect(output()).toContain(line);
    expect(errorLines([{ a: 1 }]).join("")).toContain('"a": 1');
    expect(await main(["status", ID], world)).toBe(1);
  });

  test("an upload with a lost answer is not sent twice, and a file that is no zip not at all", async () => {
    portal.broken = [502];
    expect(await main(["upload", zip()], world)).toBe(1);
    expect(output()).toContain("may have arrived all the same");
    expect(portal.requests.length).toBe(1);
    expect(await main(["upload", import.meta.path], world)).toBe(1);
    expect(await main(["upload", join(staging, "none.zip")], world)).toBe(1);
    expect(portal.requests.length).toBe(1);
  });

  test("a few answers may fail while it waits, and not more", async () => {
    portal.states = ["VALIDATING", "VALIDATED"];
    portal.broken = [0, 503, 429, 500] as number[];
    expect(await main(["upload", zip()], world)).toBe(0);
    portal.broken = [0, 503, 503, 503, 503, 503, 503] as number[];
    expect(await main(["upload", zip()], world)).toBe(1);
    portal.broken = [];
    portal.states = ["VALIDATING"];
    lines = [];
    expect(await main(["upload", zip()], world)).toBe(1);
    expect(output()).toContain(`ask again later with: status ${ID}`);
  });

  test("release needs a VALIDATED deployment, our packages and the typed version", async () => {
    const released = () => portal.requests.filter((r) => r === `POST /api/v1/publisher/deployment/${ID}`).length;
    for (const typed of ["", "yes", "0.1.1"]) {
      answer = typed;
      expect(await main(["release", ID], world)).toBe(1);
    }
    answer = "0.1.0";
    portal.states = ["VALIDATING"];
    expect(await main(["release", ID], world)).toBe(1);
    portal.states = ["VALIDATED"];
    portal.purls = ["pkg:maven/com.example/x@0.1.0"];
    expect(await main(["release", ID], world)).toBe(1);
    expect(released()).toBe(0);
    portal.purls = ["pkg:maven/dev.framebind/host@0.1.0", "pkg:maven/dev.framebind/plugin-https@0.1.0"];
    portal.states = ["VALIDATED", "PUBLISHING", "PUBLISHED"];
    expect(await main(["release", ID], world)).toBe(0);
    expect(released()).toBe(1);
    expect(releaseVersion([])).toBeNull();
    expect(releaseVersion(["pkg:maven/dev.framebind/a@1.0.0", "pkg:maven/dev.framebind/b@2.0.0"])).toBeNull();
  });

  test("drop takes a VALIDATED or FAILED deployment only", async () => {
    portal.states = ["PUBLISHED"];
    expect(await main(["drop", ID], world)).toBe(1);
    expect(portal.requests.some((r) => r.startsWith("DELETE"))).toBe(false);
    portal.states = ["FAILED"];
    expect(await main(["drop", ID], world)).toBe(0);
    expect(portal.requests.at(-1)).toBe(`DELETE /api/v1/publisher/deployment/${ID}`);
  });
});

describe("key", () => {
  test("counts how often each server has the key, and passes when one always has it", async () => {
    keyServers = { one: ["found", "missing", "found", "page", "redirect", "found"], two: ["found"], three: ["missing"] };
    expect(await main(["key", KEY.toLowerCase()], world)).toBe(0);
    expect(output()).toContain("one: 7 of 10");
    expect(output()).toContain("two: 10 of 10");
    expect(output()).toContain("three: 0 of 10");
    expect(portal.requests.length).toBe(30);
    expect(portal.requests.every((r) => r.startsWith("GET /keys/"))).toBe(true);
  });

  test("does not pass on a server that answers now and then, or on none", async () => {
    keyServers = { one: ["missing", "found"], two: ["missing"], three: ["page"] };
    expect(await main(["key", KEY], world)).toBe(1);
    expect(output()).toContain("one: 9 of 10");
    expect(output()).toContain("Wait before you run upload");
    world.keyServers = [{ name: "gone", url: () => "http://127.0.0.1:1/" }];
    expect(await main(["key", KEY], world)).toBe(1);
    expect(output()).toContain("gone: 0 of 10 (10 without an answer)");
  });
});

describe("the token", () => {
  test("comes from the keychain or from standard input, and a missing or odd one is not shown", async () => {
    expect(await main(["status", ID, "--keychain"], world)).toBe(0);
    world.security = program("no-security", "exit 44");
    expect(await main(["status", ID, "--keychain"], world)).toBe(1);
    expect(output()).toContain("security add-generic-password -a central -s framebind-central-portal -w");
    for (const odd of ["", PASSWORD, `${USER}:${PASSWORD} more`, `${USER} ${PASSWORD}`]) {
      world.readToken = async () => odd;
      expect(await main(["status", ID], world)).toBe(1);
    }
    expect(portal.requests.length).toBe(1);
  });

  test("is not in an answer that repeats it, in an unexpected error or in a refused argument", async () => {
    portal.broken = ["echo"];
    expect(await main(["status", ID], world)).toBe(1);
    expect(output()).toContain("bad request: Bearer [token], [token] red");
    world.clock.now = () => {
      throw new Error(`Bearer ${ENCODED}`);
    };
    const file = join(staging, "a.zip");
    writeFileSync(file, "PK\x03\x04");
    expect(await main(["upload", file], world)).toBe(1);
    expect(output()).toContain("unexpected failure (Error)");
    for (const args of [[`${USER}:${PASSWORD}`], ["status", `${USER}:${PASSWORD}`], ["status", ID, PASSWORD], ["bundle", `--token=${PASSWORD}`], ["bundle", "--version", PASSWORD], ["bundle", "--version", "0.1.0", "--key", PASSWORD, "x"], ["bundle", "--version", "0.1.0", "--key", KEY.slice(-16), "x"], ["key", KEY.slice(-16)], ["key", PASSWORD], ["key"]]) {
      expect(await main(args, world)).toBe(64);
    }
  });

  test("goes to no redirect, to no unreachable host's error, and a refused one is named", async () => {
    portal.broken = ["redirect"];
    expect(await main(["status", ID], world)).toBe(1);
    expect(output()).toContain("answered with a redirect");
    expect(portal.requests.length).toBe(1);
    portal.broken = [401];
    expect(await main(["status", ID], world)).toBe(1);
    expect(output()).toContain("did not accept the token");
    world.portal = "http://127.0.0.1:1";
    expect(await main(["status", ID], world)).toBe(1);
    expect(output()).toContain("could not be reached");
  });

  test("names a setting that prints requests or trusts any server", () => {
    expect(unsafeSetting({})).toBeNull();
    expect(unsafeSetting({ NODE_TLS_REJECT_UNAUTHORIZED: "0" })).toContain("any server");
    expect(unsafeSetting({ BUN_CONFIG_VERBOSE_FETCH: "curl" })).toContain("prints requests");
  });

  test("the program itself, with the token piped in, prints none of it and sends to https only", () => {
    // Each environment stops it before any request.
    for (const setting of [{ NODE_TLS_REJECT_UNAUTHORIZED: "0" }, { BUN_CONFIG_VERBOSE_FETCH: "curl" }]) {
      const ran = Bun.spawnSync([process.execPath, join(import.meta.dir, "publish-central.ts"), "status", ID], {
        stdin: Buffer.from(`${USER}:${PASSWORD}\n`),
        env: { PATH: process.env.PATH, ...setting },
      });
      const all = `${ran.stdout}${ran.stderr}`;
      expect(all).toContain(`the environment sets ${Object.keys(setting)[0]}`);
      expect(ran.exitCode).toBe(1);
      for (const secret of [USER, PASSWORD, ENCODED]) expect(all).not.toContain(secret);
    }
    expect(readFileSync(join(import.meta.dir, "publish-central.ts"), "utf8")).toContain('const PORTAL = "https://central.sonatype.com";');
  });
});
