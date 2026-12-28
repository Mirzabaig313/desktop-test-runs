// Tests of scripts/publish-crates.ts against stand-ins: a stub cargo, a real git repository in a
// temporary folder, and one local server that plays the index, crates.io's owner list and its upload
// limits (the same bucket as crates.io's own source). The clock is the test's, so no wait is real. Run:
//   bun test scripts/publish-crates.test.ts
import { afterAll, beforeEach, describe, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { appendFileSync, chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { indexPath, main, publishOrder, publishableCrates, readArguments, remainingMs, retryTime, type World } from "./publish-crates.ts";
import { UsageError } from "./publish-support.ts";

const START = Date.parse("2026-12-31T10:00:00Z");
const MINUTE = 60_000;
/** Stands in the environment as cargo's token would; no output may hold it. */
const MARKER = "cio-marker-token-5f1d";

const scratch = mkdtempSync(join(tmpdir(), "publish-crates-test-"));
let now = START;
let lines: string[] = [];
let answer = "0.1.0";
let round = 0;
let world: World;
let folder = "";

/** What the server holds, set back before each test. */
const site = {
  index: new Map<string, { vers: string; cksum: string; from: number }[]>(),
  owners: new Map<string, string[]>(),
  /** What crates.io counts for the account: new crates and new versions apart. */
  buckets: { crates: { tokens: 5, refilled: START, used: false }, versions: { tokens: 30, refilled: START, used: false } },
  uploads: [] as string[],
  ownerLookups: 0,
  /** Before this time the owner list knows no crate, as one that is behind. */
  ownersFrom: 0,
  /** Answers by hand for one crate's next upload: `lost` keeps the crate and breaks the answer. */
  next: new Map<string, "lost" | "down" | "login" | "far" | "other" | "taken" | "squatted">(),
  indexDelay: 0,
};

/** crates.io's own rule (src/rate_limiter.rs): 5 new crates at once, then one every 10 minutes; 30 new versions, then one a minute. */
function takeToken(kind: "crates" | "versions"): number | null {
  const [atOnce, every] = kind === "crates" ? [5, 10 * MINUTE] : [30, MINUTE];
  const bucket = site.buckets[kind];
  const refill = Math.floor((now - bucket.refilled) / every);
  if (!bucket.used) Object.assign(bucket, { refilled: now, used: true });
  else {
    bucket.tokens = Math.min(atOnce, Math.max(0, bucket.tokens - 1) + refill);
    bucket.refilled += refill * every;
  }
  return bucket.tokens >= 1 ? null : bucket.refilled + every;
}

function takeUpload(name: string, version: string, body: Buffer): Response {
  const by = site.next.get(name);
  site.next.delete(name);
  if (by === "down") return new Response("cargo-says:spurious network error", { status: 500 });
  if (by === "login") return new Response("cargo-says:the remote server responded with an error (status 403 Forbidden): authentication failed", { status: 403 });
  if (by === "far") return new Response(limited(now + 48 * 60 * MINUTE), { status: 429 });
  // Somebody registered the name since the last look: with another version, or with this very package.
  if (by === "taken" || by === "squatted") {
    site.owners.set(name, ["attacker"]);
    const cksum = createHash("sha256").update(body).digest("hex");
    site.index.set(name, [{ vers: by === "taken" ? "0.0.1" : version, cksum, from: 0 }]);
  }
  if (site.index.has(name) && !site.owners.get(name)?.some((o) => o.toLowerCase() === "me")) return new Response(`cargo-says:${NOT_YOURS}`, { status: 403 });
  const until = takeToken(site.index.has(name) ? "versions" : "crates");
  site.uploads.push(until === null ? name : `${name} refused`);
  if (until !== null) return new Response(limited(until), { status: 429 });
  const cksum = createHash("sha256").update(by === "other" ? "somebody else's" : body).digest("hex");
  site.index.set(name, [...(site.index.get(name) ?? []), { vers: version, cksum, from: now + site.indexDelay }]);
  if (!site.owners.has(name)) site.owners.set(name, ["me"]);
  return by === "lost" ? new Response("cargo-says:operation timed out", { status: 500 }) : new Response("ok");
}

/** crates.io's words when the name belongs to another account (src/controllers/krate/publish.rs). */
const NOT_YOURS =
  "the remote server responded with an error (status 403 Forbidden): this crate exists but you don't seem to be an owner. If you believe this is a mistake, perhaps you need to accept an invitation to be an owner before publishing.";

/** cargo 1.101.0's wording around crates.io's answer. */
function limited(until: number): string {
  return `cargo-says:the remote server responded with an error (status 429 Too Many Requests): You have published too many new crates in a short period of time. Please try again after ${new Date(until).toUTCString()} and see https://crates.io/docs/rate-limits for more details.`;
}

const server = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  async fetch(request) {
    const { pathname } = new URL(request.url);
    const parts = pathname.split("/").filter(Boolean);
    if (parts[0] === "upload") return takeUpload(parts[1]!, parts[2]!, Buffer.from(await request.arrayBuffer()));
    if (parts[0] === "api") site.ownerLookups++;
    if (parts[0] === "api" && now < site.ownersFrom) return new Response("", { status: 404 });
    if (parts[0] === "api") return Response.json({ users: (site.owners.get(parts[3]!) ?? []).map((login) => ({ login })) });
    const name = parts.at(-1)!;
    const shown = (site.index.get(name) ?? []).filter((v) => v.from <= now);
    if (pathname !== `/index/${indexPath(name)}` || shown.length === 0) return new Response("no such key", { status: 404 });
    return new Response(shown.map((v) => JSON.stringify({ name, vers: v.vers, cksum: v.cksum })).join("\n"));
  },
});

/** Plays `cargo metadata`, `cargo package` and `cargo publish`, and writes every call down. */
const STUB_CARGO = `
import { appendFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
const home = ${JSON.stringify(scratch)}; const args = process.argv.slice(2);
const folder = readFileSync(home + "/current", "utf8");
appendFileSync(folder + "/calls", args.join(" ") + "\\n");
if (process.env.CARGO_LOG && args[0] !== "metadata") { console.error("CARGO_LOG reached cargo " + process.env.CARGO_REGISTRY_TOKEN); }
if (args[0] === "metadata") { console.log(readFileSync(folder + "/metadata.json", "utf8")); process.exit(0); }
const picked = args.flatMap((a, i) => (args[i - 1] === "-p" ? [a.split("@")] : []));
const file = (n, v) => folder + "/target/package/" + n + "-" + v + ".crate";
if (existsSync(folder + "/package-fails")) { console.error("error: failed to verify package tarball"); process.exit(101); }
if (args[0] === "package") {
  mkdirSync(folder + "/target/package", { recursive: true });
  for (const [n, v] of picked) await Bun.write(file(n, v), "package of " + n + (existsSync(folder + "/content-" + n) ? readFileSync(folder + "/content-" + n, "utf8") : ""));
  console.error("    Packaged " + picked.length); process.exit(0);
}
const [n, v] = picked[0];
const answer = await fetch("http://127.0.0.1:${server.port}/upload/" + n + "/" + v, { method: "PUT", body: readFileSync(file(n, v)) });
if (answer.ok) { console.error("    Uploaded " + n); process.exit(0); }
console.error("error: failed to publish " + n + "\\n\\nCaused by:\\n  " + (await answer.text()).replace("cargo-says:", "")); process.exit(101);
`;
writeFileSync(join(scratch, "cargo.ts"), STUB_CARGO);
writeFileSync(join(scratch, "cargo"), `#!/bin/sh\nexec "${process.execPath}" "${join(scratch, "cargo.ts")}" "$@"\n`);
chmodSync(join(scratch, "cargo"), 0o755);

type Dependency = [name: string, kind?: "dev" | "build", req?: string];

function crate(name: string, dependencies: Dependency[] = [], more: { version?: string; publish?: string[]; kind?: string } = {}) {
  return {
    name,
    version: more.version ?? "0.1.0",
    publish: more.publish ?? null,
    dependencies: dependencies.map(([n, kind, req]) => ({ name: n, kind: kind ?? null, req: req ?? "=0.1.0", path: `/w/${n}` })),
    targets: [{ kind: [more.kind ?? "lib"] }],
  };
}

function git(...args: string[]): string {
  const ran = Bun.spawnSync(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", ...args], { cwd: folder });
  if (ran.exitCode !== 0) throw new Error(`git ${args[0]}: ${ran.stderr}`);
  return ran.stdout.toString().trim();
}

/** A workspace of these crates, committed and tagged v0.1.0. */
function workspace(packages: ReturnType<typeof crate>[]): void {
  writeFileSync(join(folder, "metadata.json"), JSON.stringify({ packages, target_directory: join(folder, "target") }));
  git("init", "-q");
  git("add", ".");
  git("commit", "-qm", "all");
  git("tag", "v0.1.0");
}

const SMALL = [crate("c-widgets", [["b-core"], ["d-test", "dev", "*"]]), crate("b-core", [["a-layout", "build"]]), crate("a-layout"), crate("d-test", [["b-core"]]), crate("gallery", [["c-widgets", undefined, "*"]], { publish: [] })];

function publish(...more: string[]): Promise<number> {
  const owner = more.includes("--upload") && !more.includes("--owner") ? ["--owner", "me"] : [];
  return main(["--commit", "v0.1.0", ...owner, ...more], world);
}

const output = () => lines.join("\n");
const calls = () => readFileSync(join(folder, "calls"), "utf8").trim().split("\n");

beforeEach(() => {
  folder = join(scratch, `w${++round}`);
  mkdirSync(folder);
  writeFileSync(join(folder, ".gitignore"), "calls\ntarget\ncontent-*\npackage-fails\n");
  writeFileSync(join(scratch, "current"), folder);
  now = START;
  lines = [];
  answer = "0.1.0";
  Object.assign(site, { uploads: [], ownerLookups: 0, ownersFrom: 0, indexDelay: 0, buckets: { crates: { tokens: 5, refilled: START, used: false }, versions: { tokens: 30, refilled: START, used: false } } });
  for (const map of [site.index, site.owners, site.next]) map.clear();
  process.env.CARGO_REGISTRY_TOKEN = MARKER;
  process.env.CARGO_LOG = "trace";
  world = {
    root: folder,
    cargo: join(scratch, "cargo"),
    git: "git",
    index: `http://127.0.0.1:${server.port}/index`,
    site: `http://127.0.0.1:${server.port}`,
    clock: {
      now: () => now,
      sleep: async (ms) => {
        now += ms;
      },
    },
    out: (line) => {
      lines.push(line);
      // Every line of every test is searched for the token.
      expect(line).not.toContain(MARKER);
    },
    ask: (question) => {
      lines.push(question);
      return answer;
    },
  };
});

afterAll(() => {
  server.stop(true);
  rmSync(scratch, { recursive: true, force: true });
  delete process.env.CARGO_REGISTRY_TOKEN;
  delete process.env.CARGO_LOG;
});

describe("the order", () => {
  const order = (...packages: ReturnType<typeof crate>[]) => publishOrder(publishableCrates(packages)).map((c) => c.name);

  test("each crate comes after what it needs, a program last, and unpublished crates not at all", () => {
    expect(order(...SMALL, crate("a-tool", [], { kind: "bin" }))).toEqual(["a-layout", "b-core", "c-widgets", "d-test", "a-tool"]);
  });

  test("a dev-dependency counts when it has a version", () => {
    expect(order(crate("a", [["b", "dev"]]), crate("b"))).toEqual(["b", "a"]);
    expect(order(crate("a", [["b", "dev", "*"]]), crate("b"))).toEqual(["a", "b"]);
  });

  test("a circle, a dependency that is not published and one without a version stop it", () => {
    expect(() => order(crate("a", [["b"]]), crate("b", [["a", "dev"]]), crate("c"))).toThrow(/need each other.*a, b /);
    expect(() => order(crate("a", [["b"]]), crate("b", [], { publish: [] }))).toThrow("a depends on b, which is in this workspace and is not published");
    expect(() => order(crate("a", [["b", undefined, "*"]]), crate("b"))).toThrow("without a version");
  });

  // On a fresh machine the first cargo call fetches the pinned toolchain.
  test("this repository's own manifests give an order", () => {
    const ran = Bun.spawnSync(["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"], { cwd: join(import.meta.dir, "..") });
    const crates = publishableCrates(JSON.parse(ran.stdout.toString()).packages);
    const names = publishOrder(crates).map((c) => c.name);
    expect(names.length).toBe(crates.length);
    for (const c of crates) for (const need of c.needs) expect(names.indexOf(need)).toBeLessThan(names.indexOf(c.name));
    expect(names.at(-1)).toBe("framebind-cli");
  }, 180_000);
});

describe("reading cargo and the index", () => {
  test("the time of a 429, from crates.io's sentence, from a header, and without one", () => {
    expect(retryTime(limited(START + 7 * MINUTE), START)).toBe(START + 7 * MINUTE);
    const page = (header: string) => `failed to get a 200 OK response, got 429\nheaders:\n\tserver: x\n\t${header}\nbody:\nslow down`;
    expect(retryTime(page("retry-after: 90"), START)).toBe(START + 90_000);
    expect(retryTime(page("retry-after: Thu, 31 Dec 2026 10:03:00 GMT"), START)).toBe(START + 3 * MINUTE);
    expect(retryTime(page("x: y"), START)).toBe("unknown");
    expect(retryTime("the remote server responded with an error (status 400 Bad Request): 429 is no name", START)).toBeNull();
  });

  test("the index's folders and the time the limits take", () => {
    expect([indexPath("a"), indexPath("ab"), indexPath("abc"), indexPath("Framebind-core")]).toEqual(["1/a", "2/ab", "3/a/abc", "fr/am/framebind-core"]);
    expect(remainingMs({ crates: 27, versions: 0 }, { crates: 5, versions: 30 })).toBe(220 * MINUTE);
    expect(remainingMs({ crates: 0, versions: 32 }, { crates: 5, versions: 30 })).toBe(2 * MINUTE);
  });

  test("a wrong command line is refused without repeating it", () => {
    for (const args of [[], ["--commit"], ["--commit", "-x"], ["--commit", "v1", "--upload", "--dry-run", "--owner", "me"], ["--commit", "v1", "--upload"], ["--commit", "v1", MARKER], ["--token", MARKER]]) {
      let message = "";
      try {
        readArguments(args);
      } catch (error) {
        expect(error).toBeInstanceOf(UsageError);
        message = (error as Error).message;
      }
      expect(message).toContain("usage:");
      expect(message).not.toContain(MARKER);
    }
    expect(readArguments(["--commit", "v1"]).upload).toBe(false);
  });
});

describe("without --upload", () => {
  test("a dry run checks and packages everything, and never calls cargo publish", async () => {
    workspace(SMALL);
    expect(await publish()).toBe(0);
    expect(calls()).toEqual(["metadata --no-deps --locked --format-version 1", "package --locked -p a-layout@0.1.0 -p b-core@0.1.0 -p c-widgets@0.1.0 -p d-test@0.1.0"]);
    expect(output()).toContain("new crates 4, new versions of existing crates 0");
    expect(output()).toContain("nothing was uploaded");
    expect(await publish("--dry-run")).toBe(0);
    expect(calls().some((c) => c.startsWith("publish"))).toBe(false);
  });

  test("a commit id does as well as a tag, and a tag wins over a branch of its name", async () => {
    workspace(SMALL);
    expect(await main(["--commit", git("rev-parse", "HEAD")], world)).toBe(0);
    expect(await main(["--commit", git("rev-parse", "--short", "HEAD")], world)).toBe(0);
    git("branch", "v0.1.0");
    expect(await publish()).toBe(0);
  });

  test("a wrong typed answer uploads nothing", async () => {
    workspace(SMALL);
    answer = "yes";
    expect(await publish("--upload")).toBe(1);
    expect(site.uploads).toEqual([]);
  });

  test("a changed file, a new file, another commit, an unknown tag and a branch stop it", async () => {
    workspace(SMALL);
    writeFileSync(join(folder, "new.txt"), "x");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("?? new.txt");
    git("add", ".");
    git("commit", "-qm", "more");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("the tree is not at v0.1.0");
    expect(await main(["--commit", "v9"], world)).toBe(1);
    expect(output()).toContain("v9 is no tag and no commit id");
    git("branch", "abcdef1");
    for (const moving of ["HEAD", "abcdef1", git("branch", "--show-current"), "FETCH_HEAD"]) {
      lines = [];
      expect(await main(["--commit", moving], world)).toBe(1);
      expect(output()).toContain("is no tag and no commit id");
    }
    expect(existsSync(join(folder, "calls"))).toBe(false);
  });

  test("a package that does not build, and one over the size limit, stop it", async () => {
    workspace(SMALL);
    writeFileSync(join(folder, "package-fails"), "");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("failed to verify package tarball");
    rmSync(join(folder, "package-fails"));
    writeFileSync(join(folder, "content-b-core"), "x".repeat(10 * 1024 * 1024));
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("the package of b-core has");
    expect(site.uploads).toEqual([]);
  });
});

describe("uploading", () => {
  const many = Array.from({ length: 8 }, (_, i) => crate(`crate-${i}`, i > 0 ? [[`crate-${i - 1}`]] : []));

  test("goes in order, waits for the index and through the limits, and says how long it takes", async () => {
    workspace(many);
    site.indexDelay = 20_000;
    expect(await publish("--upload")).toBe(0);
    expect(site.uploads.filter((u) => !u.includes("refused"))).toEqual(many.map((c) => c.name));
    expect(site.uploads.filter((u) => u.includes("refused"))).toEqual(["crate-5 refused", "crate-6 refused", "crate-7 refused"]);
    // Three waits of 10 minutes at most: it goes on when crates.io lets it, not a fixed time later.
    expect(now - START).toBeLessThan(33 * MINUTE);
    expect(now - START).toBeGreaterThan(29 * MINUTE);
    expect(output()).toContain("make this take about 30 min");
    expect(output()).toContain("still waiting, ");
    expect(output()).toContain("All 8 crates are on crates.io and belong to me.");
    expect(output()).not.toContain("CARGO_LOG reached cargo");
  }, 180_000);

  test("stopped in the middle and started again, it goes on where it was", async () => {
    workspace(SMALL);
    site.next.set("c-widgets", "down");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("spurious network error");
    expect(output()).toContain("c-widgets was not published");
    expect(site.uploads).toEqual(["a-layout", "b-core"]);
    lines = [];
    expect(await publish("--upload")).toBe(0);
    expect(site.uploads).toEqual(["a-layout", "b-core", "c-widgets", "d-test"]);
    expect(output()).toContain("a-layout 0.1.0  (there already, same content)");
    lines = [];
    expect(await publish("--upload")).toBe(0);
    expect(output()).toContain("Nothing is left to do");
    expect(site.uploads.length).toBe(4);
  });

  test("an upload whose answer was lost counts when the index has it", async () => {
    workspace(SMALL);
    site.next.set("b-core", "lost");
    expect(await publish("--upload")).toBe(0);
    expect(site.uploads).toEqual(["a-layout", "b-core", "c-widgets", "d-test"]);
  });

  test("a crate that is there with other content stops it, before and during the uploads", async () => {
    workspace(SMALL);
    site.next.set("b-core", "other");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("crates.io has b-core 0.1.0 with other content");
    lines = [];
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("crates.io has b-core 0.1.0 with other content");
    expect(site.uploads).toEqual(["a-layout", "b-core"]);
  });

  test("a name of somebody else stops it, one of the user's own does not", async () => {
    workspace(SMALL);
    site.index.set("b-core", [{ vers: "0.0.1", cksum: "00", from: 0 }]);
    site.owners.set("b-core", ["Somebody"]);
    expect(await publish()).toBe(1);
    expect(output()).toContain("name your crates.io login with --owner");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("b-core on crates.io belongs to Somebody, not to me");
    expect(site.uploads).toEqual([]);
    site.owners.set("b-core", ["Me", "Somebody"]);
    expect(await publish("--upload")).toBe(0);
    expect(output()).toContain("Note: b-core also belongs to Somebody");
    expect(output()).toContain("new crates 3, new versions of existing crates 1");
  });

  test("a crate with this very content that somebody else published stops it, before the uploads and among them", async () => {
    workspace(SMALL);
    site.next.set("a-layout", "squatted");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("a-layout on crates.io belongs to attacker, not to me");
    lines = [];
    expect(await publish()).toBe(1);
    expect(output()).toContain("--owner");
    expect(await publish("--owner", "me")).toBe(1);
    expect(output()).toContain("a-layout on crates.io belongs to attacker, not to me");
    expect(site.uploads).toEqual([]);
  });

  test("the owners of all crates are asked once more at the end", async () => {
    workspace(SMALL);
    expect(await publish("--upload")).toBe(0);
    expect(output()).toContain("All 4 crates are on crates.io and belong to me.");
    lines = [];
    site.ownerLookups = 0;
    expect(await publish("--upload")).toBe(0);
    expect(site.ownerLookups).toBeGreaterThanOrEqual(4);
    // Lost while the last crate is on its way.
    folder = join(scratch, `w${++round}`);
    mkdirSync(folder);
    writeFileSync(join(folder, ".gitignore"), "calls\ntarget\n");
    writeFileSync(join(scratch, "current"), folder);
    world.root = folder;
    workspace(SMALL.map((p) => ({ ...p, version: "0.1.1", dependencies: p.dependencies.map((d) => ({ ...d, req: d.req === "*" ? "*" : "=0.1.1" })) })));
    answer = "0.1.1";
    const sleep = world.clock.sleep;
    world.clock.sleep = async (ms) => {
      if (site.uploads.length === 8) site.owners.set("a-layout", ["attacker"]);
      await sleep(ms);
    };
    site.indexDelay = 20_000;
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("a-layout on crates.io belongs to attacker, not to me");
  });

  test("an owner list that does not know a new crate yet is asked again, and not without end", async () => {
    workspace(SMALL);
    site.ownersFrom = START + 30_000;
    expect(await publish("--upload")).toBe(0);
    site.ownersFrom = Infinity;
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("crates.io's list of the owners of a-layout could not be read");
  });

  test("a name lost during the run stops it at once, and is not taken for a bad login", async () => {
    workspace(SMALL);
    site.next.set("c-widgets", "taken");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("the name c-widgets now belongs to somebody else on crates.io");
    expect(output()).toContain("help@crates.io");
    expect(output()).not.toContain("did not accept the login");
    expect(site.uploads).toEqual(["a-layout", "b-core"]);
  });

  test("before each upload every name that is left is looked up again", async () => {
    workspace(SMALL);
    const ask = world.ask;
    world.ask = (question) => {
      site.index.set("d_test", [{ vers: "0.0.1", cksum: "00", from: START + 1 }]);
      now += 1;
      return ask(question);
    };
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("the name d-test now belongs to somebody else");
    expect(site.uploads).toEqual([]);
  });

  test("a release candidate holds the names, and the final version then has the limit of new versions", async () => {
    const all = (version: string) => Array.from({ length: 33 }, (_, i) => crate(`crate-${String(i).padStart(2, "0")}`, i > 0 ? [[`crate-${String(i - 1).padStart(2, "0")}`, undefined, `=${version}`]] : [], { version }));
    workspace(all("0.1.0-rc.1"));
    answer = "0.1.0-rc.1";
    expect(await publish("--upload")).toBe(0);
    // 28 waits of 10 minutes for new crates.
    expect(Math.round((now - START) / MINUTE)).toBeGreaterThanOrEqual(280);
    writeFileSync(join(folder, "metadata.json"), JSON.stringify({ packages: all("0.1.0"), target_directory: join(folder, "target") }));
    git("commit", "-qam", "final");
    git("tag", "v0.1.0-final");
    Object.assign(site, { uploads: [] });
    lines = [];
    answer = "0.1.0";
    const begun = now;
    expect(await main(["--commit", "v0.1.0-final", "--upload", "--owner", "me"], world)).toBe(0);
    expect(output()).toContain("new crates 0, new versions of existing crates 33");
    expect(output()).toContain("make this take about 3 min");
    expect(site.uploads.filter((u) => u.includes("refused"))).toEqual(["crate-30 refused", "crate-31 refused", "crate-32 refused"]);
    expect(now - begun).toBeLessThan(6 * MINUTE);
  }, 180_000);

  test("a setting of cargo's own tests that sends uploads elsewhere is refused, and its value not shown", async () => {
    workspace(SMALL);
    process.env.__CARGO_TEST_CRATES_IO_URL_DO_NOT_USE_THIS = `http://127.0.0.1:1/${MARKER}`;
    try {
      expect(await publish()).toBe(1);
      expect(output()).toContain("__CARGO_TEST_CRATES_IO_URL_DO_NOT_USE_THIS");
      expect(existsSync(join(folder, "calls"))).toBe(false);
    } finally {
      delete process.env.__CARGO_TEST_CRATES_IO_URL_DO_NOT_USE_THIS;
    }
  });

  test("a name that differs in - and _ only is taken", async () => {
    workspace(SMALL);
    site.index.set("d_test", [{ vers: "1.0.0", cksum: "00", from: 0 }]);
    expect(await publish()).toBe(1);
    expect(output()).toContain("crates.io has a crate d_test, so d-test is taken");
  });

  test("a refused login names cargo login, and a wait of days is not begun", async () => {
    workspace(SMALL);
    site.next.set("a-layout", "login");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("run `cargo login`");
    site.next.set("a-layout", "far");
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("more than a day away");
    expect(now).toBe(START);
  });

  test("an index that never shows the crate ends the wait", async () => {
    workspace(SMALL);
    site.indexDelay = 24 * 60 * MINUTE;
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("a-layout was uploaded and the index does not show it after 15 min");
  });

  test("a tree or a package that changes during the waits stops it before the next upload", async () => {
    workspace(SMALL);
    const ask = world.ask;
    world.ask = (question) => {
      writeFileSync(join(folder, "content-a-layout"), "changed");
      return ask(question);
    };
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("the package of a-layout is not the one that was checked");
    rmSync(join(folder, "content-a-layout"));
    world.ask = (question) => {
      appendFileSync(join(folder, "metadata.json"), " ");
      return ask(question);
    };
    expect(await publish("--upload")).toBe(1);
    expect(output()).toContain("changes that are in no commit");
    expect(site.uploads).toEqual([]);
  });
});

