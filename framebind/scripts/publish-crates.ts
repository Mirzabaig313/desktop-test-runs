// Publishes every publishable crate of the workspace to crates.io, one after the other, each after the
// crates it depends on. The order comes from the manifests (`cargo metadata`), not from a list.
//
// Usage: bun scripts/publish-crates.ts --commit <tag or commit> [--dry-run | --upload --owner <login>]
//   --commit <tag or commit>  what is published: the git tree must be clean and at this commit
//   --dry-run                 the default: every check and `cargo package` with its test builds, no upload
//   --upload                  the same checks, then a typed confirmation, then the uploads
//   --owner <login>           your crates.io (GitHub) login; --upload needs it, and a dry run once one of
//                             the names exists there
//
// crates.io lets an account publish 5 new crates at once and then one every 10 minutes (new versions of
// existing crates: 30, then one a minute). The tool publishes one crate, waits until the index shows it,
// and goes on; when crates.io answers "too many" (HTTP 429) it waits until the time crates.io names.
//
// It can be stopped at any point and started again with the same command: it keeps no notes, and reads
// from the index which crates are there. A crate whose version is there is skipped when its checksum is
// the one of the package made here, and stops the tool when it is not. The same content proves nothing
// about who published it, since anybody can make these packages from the public commit: so every name
// that exists must belong to --owner, at the start, after each upload and once more at the end. Before
// each upload the names that are still free are looked up again.
//
// The token: run `cargo login` before. This tool takes no token, reads none and prints none; cargo
// finds it. How a release goes from start to end: docs/guides/releasing.md
// Exit codes: 0 done, 1 stopped with a sentence that says why, 64 bad arguments.
// Tests: bun test scripts/publish-crates.test.ts
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Stop, UsageError, askTerminal, localTime, printable, run, systemClock, type Clock, type Ran } from "./publish-support.ts";

/** The most bytes crates.io takes for one package. */
const MAX_PACKAGE_BYTES = 10 * 1024 * 1024;
/** crates.io's limits (https://crates.io/docs/rate-limits): how many at once, then one every so often. */
const NEW_CRATES = { atOnce: 5, everyMs: 10 * 60_000 };
const NEW_VERSIONS = { atOnce: 30, everyMs: 60_000 };
/** How long the index may take to show an uploaded crate, and how often it is asked. */
const INDEX_WAIT_MS = 15 * 60_000;
const INDEX_POLL_MS = 5_000;
/** Added to the time crates.io names, for a clock that runs a little ahead. */
const RETRY_MARGIN_MS = 5_000;
/** The shortest wait after a 429, for a clock that runs far ahead. */
const MIN_RETRY_MS = 30_000;
/** A time further away than this is not waited for. */
const MAX_RETRY_MS = 24 * 3_600_000;
/** How many 429 answers in a row for one crate before the tool stops. */
const MAX_REFUSALS = 20;
/** How often a wait prints that it is still waiting. */
const WAIT_LINE_MS = 5 * 60_000;
/** One request's time limit, and how often a request that got no answer is made. */
const REQUEST_MS = 30_000;
const REQUEST_TRIES = 3;
/** crates.io asks programs to send at most one request a second to its site (not to the index). */
const SITE_PAUSE_MS = 1_000;
/** How often the owners of a crate are asked for while the site does not know the crate. */
const OWNER_TRIES = 12;
/** Variables that make cargo log its requests; the uploads run without them. */
const LOG_VARIABLES = ["CARGO_LOG", "CARGO_HTTP_DEBUG"];
/** How the variables of cargo's own tests begin; one of them sends uploads, and the token, to another address. */
const CARGO_TEST_VARIABLES = "__CARGO_TEST_";
const LOST_NAME_ADVICE =
  "Stop here: publish nothing more, do not release the Maven Central deployment, and write to help@crates.io " +
  "(docs/guides/releasing.md, \"When something stops in the middle\")";

const USAGE = "usage: bun scripts/publish-crates.ts --commit <tag or commit> [--dry-run | --upload --owner <login>]";

/** Everything outside the tool, so a test can put stand-ins in its place. */
export interface World {
  /** The workspace's folder. */
  root: string;
  cargo: string;
  git: string;
  /** The sparse index and the site, without a slash at the end. */
  index: string;
  site: string;
  clock: Clock;
  out(line: string): void;
  ask(question: string): string;
}

interface Options {
  commit: string;
  upload: boolean;
  owner?: string;
}

export interface Crate {
  name: string;
  version: string;
  /** The publishable crates that must be in the index before this one. */
  needs: string[];
  /** A crate with programs only, which no crate can depend on. */
  programOnly: boolean;
}

interface Package extends Crate {
  /** The SHA-256 of the package made here, as the index writes it. */
  checksum: string;
}

export function readArguments(args: string[]): Options {
  const options: Options = { commit: "", upload: false };
  let dryRun = false;
  for (let i = 0; i < args.length; i++) {
    const value = args[i + 1];
    if (args[i] === "--upload") options.upload = true;
    else if (args[i] === "--dry-run") dryRun = true;
    else if (args[i] === "--commit" && value && /^[A-Za-z0-9][A-Za-z0-9._/+-]*$/.test(value)) {
      options.commit = value;
      i++;
    } else if (args[i] === "--owner" && value && /^[A-Za-z0-9][A-Za-z0-9-]*$/.test(value)) {
      options.owner = value;
      i++;
      // The argument is not repeated: somebody may have pasted a token there.
    } else throw new UsageError(`argument ${i + 1} is not one this tool takes\n${USAGE}`);
  }
  if (options.upload && dryRun) throw new UsageError(`--dry-run and --upload exclude each other\n${USAGE}`);
  if (!options.commit) throw new UsageError(`--commit is missing\n${USAGE}`);
  if (options.upload && !options.owner) throw new UsageError(`--upload needs --owner, your crates.io login\n${USAGE}`);
  return options;
}

interface MetadataPackage {
  name: string;
  version: string;
  publish: string[] | null;
  dependencies: { name: string; req: string; kind: string | null; path?: string | null }[];
  targets: { kind: string[] }[];
}

/** The publishable crates of `cargo metadata --no-deps`, with what each needs published before it. */
export function publishableCrates(packages: MetadataPackage[]): Crate[] {
  const published = packages.filter((p) => p.publish === null || p.publish.includes("crates-io"));
  const names = new Set(published.map((p) => p.name));
  return published.map((p) => {
    const needs = new Set<string>();
    for (const dependency of p.dependencies) {
      if (!dependency.path) continue;
      // cargo leaves a dev-dependency without a version out of the package.
      if (dependency.kind === "dev" && dependency.req === "*") continue;
      if (!names.has(dependency.name)) {
        throw new Stop(`${p.name} depends on ${dependency.name}, which is in this workspace and is not published`);
      }
      if (dependency.req === "*") throw new Stop(`${p.name} depends on ${dependency.name} without a version`);
      needs.add(dependency.name);
    }
    const programOnly = p.targets.every((t) => t.kind.every((k) => ["bin", "example", "test", "bench", "custom-build"].includes(k)));
    return { name: p.name, version: p.version, needs: [...needs].sort(), programOnly };
  });
}

/**
 * The crates, each after what it needs; where the manifests leave the order open, by name. A crate with
 * programs only comes last: nothing can depend on it, and people run it once the libraries are there.
 */
export function publishOrder(crates: Crate[]): Crate[] {
  const left = [...crates].sort((a, b) => Number(a.programOnly) - Number(b.programOnly) || (a.name < b.name ? -1 : 1));
  const done = new Set<string>();
  const order: Crate[] = [];
  while (left.length > 0) {
    const next = left.findIndex((c) => c.needs.every((n) => done.has(n)));
    if (next < 0) {
      throw new Stop(
        `these crates need each other, or something that does, so none can be first: ${left.map((c) => c.name).join(", ")}` +
          " (a dev-dependency counts when it has a version; without one, cargo leaves it out)",
      );
    }
    const [crate] = left.splice(next, 1);
    done.add(crate!.name);
    order.push(crate!);
  }
  return order;
}

/** Where the sparse index keeps a crate (https://doc.rust-lang.org/cargo/reference/registry-index.html). */
export function indexPath(name: string): string {
  const lower = name.toLowerCase();
  if (lower.length <= 2) return `${lower.length}/${lower}`;
  if (lower.length === 3) return `3/${lower[0]}/${lower}`;
  return `${lower.slice(0, 2)}/${lower.slice(2, 4)}/${lower}`;
}

/**
 * When crates.io lets the next publish through, read from what cargo printed: null when the failure is
 * no 429, `unknown` when it names no time. cargo prints the answer's text ("Please try again after Sun,
 * 27 Dec 2026 10:00:00 GMT") or, for an answer that is not crates.io's own JSON, its headers.
 */
export function retryTime(output: string, now: number): number | "unknown" | null {
  if (!/\(status 429\b|got 429\b/.test(output)) return null;
  const date = /(?:try again after|retry-after:)\s+([A-Z][a-z]{2}, \d{1,2} [A-Z][a-z]{2} \d{4} \d{2}:\d{2}:\d{2} GMT)/i.exec(output);
  if (date) return Date.parse(date[1]!);
  const seconds = /retry-after:\s+(\d{1,6})\b/i.exec(output);
  return seconds ? now + Number(seconds[1]) * 1000 : "unknown";
}

/** About how long the rest takes, when `free` more uploads of each kind go through at once. */
export function remainingMs(left: { crates: number; versions: number }, free: { crates: number; versions: number }): number {
  const crates = Math.max(0, left.crates - free.crates) * NEW_CRATES.everyMs;
  const versions = Math.max(0, left.versions - free.versions) * NEW_VERSIONS.everyMs;
  return Math.max(crates, versions);
}

function duration(ms: number): string {
  const minutes = Math.ceil(ms / 60_000);
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

/** crates.io counts `-` and `_` as the same letter in a name: the other way to write this one. */
function twin(name: string): string {
  return name.replaceAll("-", "_");
}

function lostName(name: string): string {
  return `the name ${name} now belongs to somebody else on crates.io: it was taken while this release was under way. ${LOST_NAME_ADVICE}`;
}

/** Reads crates.io without a token: which versions a name has, and who owns it. */
class Registry {
  constructor(private readonly world: World) {}

  /** The answer's text, or null when there is nothing at that address. */
  private async get(url: string): Promise<string | null> {
    for (let attempt = 1; ; attempt++) {
      let status = "no answer";
      try {
        const answer = await fetch(url, {
          redirect: "manual",
          headers: { "user-agent": "framebind-publish-crates", "cache-control": "no-cache" },
          signal: AbortSignal.timeout(REQUEST_MS),
        });
        if (answer.status === 200) return await answer.text();
        if ([404, 410, 451].includes(answer.status)) return null;
        status = `status ${answer.status}`;
      } catch {
        // Counted below as no answer.
      }
      if (attempt === REQUEST_TRIES) throw new Stop(`${new URL(url).host} could not be read (${status}); start the tool again later`);
      await this.world.clock.sleep(2_000 * attempt);
    }
  }

  /** The checksum of each version of a crate, or null when the name is free. */
  async versions(name: string): Promise<Map<string, string> | null> {
    const text = await this.get(`${this.world.index}/${indexPath(name)}`);
    if (text === null) return null;
    const found = new Map<string, string>();
    for (const line of text.split("\n").filter(Boolean)) {
      let entry: { vers?: unknown; cksum?: unknown };
      try {
        entry = JSON.parse(line);
      } catch {
        throw new Stop(`the index holds something for ${name} that cannot be read`);
      }
      if (typeof entry.vers !== "string" || typeof entry.cksum !== "string") throw new Stop(`the index holds something for ${name} that cannot be read`);
      found.set(entry.vers, entry.cksum);
    }
    return found;
  }

  /** The logins of a crate's owners; a team's is `github:<organisation>:<team>`. */
  async owners(name: string): Promise<string[]> {
    let text: string | null = null;
    // The site may know a crate that was uploaded just now a little later than the index does.
    for (let attempt = 0; text === null && attempt < OWNER_TRIES; attempt++) {
      await this.world.clock.sleep(attempt === 0 ? SITE_PAUSE_MS : INDEX_POLL_MS);
      text = await this.get(`${this.world.site}/api/v1/crates/${name}/owners`);
    }
    try {
      const users = (JSON.parse(text ?? "") as { users: { login: string }[] }).users;
      return users.map((u) => printable(u.login));
    } catch {
      throw new Stop(`crates.io's list of the owners of ${name} could not be read`);
    }
  }
}

/** One run of the tool, after its command line is read. */
class Release {
  private readonly registry: Registry;
  private target = "";
  private commitId = "";
  /** The crates whose other owners were named already. */
  private readonly shared = new Set<string>();

  constructor(
    private readonly world: World,
    private readonly options: Options,
  ) {
    this.registry = new Registry(world);
  }

  async start(): Promise<void> {
    const { world, options } = this;
    const elsewhere = Object.keys(process.env).find((name) => name.startsWith(CARGO_TEST_VARIABLES));
    if (elsewhere) throw new Stop(`the environment sets ${elsewhere}, a switch of cargo's own tests that can send the uploads and your token elsewhere; unset it first`);
    await this.checkTree();
    world.out(`The tree is clean and at ${options.commit} (${this.commitId}).`);
    const order = publishOrder(publishableCrates(await this.metadata()));
    if (order.length === 0) throw new Stop("cargo metadata names no crate that can be published");
    const names = await this.checkNames(order);
    world.out(`\nPackaging ${order.length} crates and building each from its package. Nothing is uploaded by this.`);
    const packages = await this.packageAll(order);
    const left = packages.filter((p) => !this.isThere(p, names.get(p.name)!));
    const fresh = new Set(left.filter((p) => names.get(p.name) === null).map((p) => p.name));
    this.summary(packages, left, fresh);
    if (left.length === 0) world.out("\nEvery crate is on crates.io already, with the content made here. Nothing is left to do.");
    else if (!options.upload) return world.out("\nThis was a dry run: nothing was uploaded. --upload in place of --dry-run publishes.");
    else {
      this.confirm(left);
      await this.publishAll(left, fresh);
    }
    if (!options.upload) return;
    world.out("\nAsking crates.io once more who owns each crate.");
    for (const crate of packages) await this.checkOwner(crate.name);
    world.out(`All ${packages.length} crates are on crates.io and belong to ${options.owner}.`);
  }

  private async git(...args: string[]): Promise<Ran> {
    return run([this.world.git, ...args], { cwd: this.world.root });
  }

  /** The commit the user named: by a tag, or by its id. HEAD or a branch moves along with the tree and would say nothing. */
  private async namedCommit(): Promise<string> {
    const { commit } = this.options;
    const tag = await this.git("rev-parse", "--verify", "--quiet", `refs/tags/${commit}^{commit}`);
    if (tag.code === 0) return tag.stdout.trim();
    if (/^[0-9a-f]{7,64}$/.test(commit)) {
      const found = await this.git("rev-parse", "--verify", "--quiet", `${commit}^{commit}`);
      // A branch may have a name that looks like an id.
      if (found.code === 0 && found.stdout.startsWith(commit)) return found.stdout.trim();
    }
    throw new Stop(`${commit} is no tag and no commit id in this repository (HEAD or a branch does not do: name what you release)`);
  }

  /** The tree holds what the user named and nothing else. Run again before each upload. */
  private async checkTree(): Promise<void> {
    const wanted = await this.namedCommit();
    const head = await this.git("rev-parse", "--verify", "HEAD");
    if (head.code !== 0 || head.stdout.trim() !== wanted) {
      throw new Stop(`the tree is not at ${this.options.commit}; check it out first`);
    }
    if (this.commitId && this.commitId !== head.stdout.trim()) throw new Stop(`${this.options.commit} names another commit than when this run started`);
    this.commitId = head.stdout.trim();
    const status = await this.git("status", "--porcelain", "--untracked-files=all");
    if (status.code !== 0) throw new Stop("git status failed");
    if (status.stdout.trim() !== "") {
      const lines = status.stdout.trimEnd().split("\n");
      throw new Stop(`the tree has changes that are in no commit:\n${lines.slice(0, 20).join("\n")}${lines.length > 20 ? `\nand ${lines.length - 20} more` : ""}`);
    }
  }

  private async metadata(): Promise<MetadataPackage[]> {
    const child = Bun.spawnSync([this.world.cargo, "metadata", "--no-deps", "--locked", "--format-version", "1"], { cwd: this.world.root });
    if (child.exitCode !== 0) throw new Stop(`cargo metadata failed:\n${child.stderr}`);
    const read = JSON.parse(child.stdout.toString()) as { packages: MetadataPackage[]; target_directory: string };
    this.target = read.target_directory;
    return read.packages;
  }

  /** What the index has for each name. A name that exists must be the user's own. */
  private async checkNames(order: Crate[]): Promise<Map<string, Map<string, string> | null>> {
    const names = new Map<string, Map<string, string> | null>();
    for (const crate of order) {
      const versions = await this.registry.versions(crate.name);
      names.set(crate.name, versions);
      if (versions !== null) await this.checkOwner(crate.name);
      else if (await this.isTwinTaken(crate.name)) throw new Stop(`crates.io has a crate ${twin(crate.name)}, so ${crate.name} is taken`);
    }
    return names;
  }

  private async isTwinTaken(name: string): Promise<boolean> {
    return twin(name) !== name && (await this.registry.versions(twin(name))) !== null;
  }

  /** Stops unless a crate that exists belongs to --owner, whatever its versions and their content are. */
  private async checkOwner(name: string): Promise<void> {
    const { owner } = this.options;
    if (!owner) throw new Stop(`crates.io has a crate ${name} already; if it is yours, name your crates.io login with --owner`);
    const owners = await this.registry.owners(name);
    const others = owners.filter((o) => o.toLowerCase() !== owner.toLowerCase());
    if (others.length === owners.length) throw new Stop(`the crate ${name} on crates.io belongs to ${owners.join(", ") || "nobody"}, not to ${owner}. ${LOST_NAME_ADVICE}`);
    if (others.length > 0 && !this.shared.has(name)) this.world.out(`Note: ${name} also belongs to ${others.join(", ")}, who can publish it too.`);
    this.shared.add(name);
  }

  /** The names that were free at the start and are still to come: each is free, or it is ours by now. */
  private async checkNamesLeft(names: string[]): Promise<void> {
    const taken = await Promise.all(names.map(async (name) => ({ name, itself: (await this.registry.versions(name)) !== null, twin: await this.isTwinTaken(name) })));
    for (const { name, itself, twin } of taken) {
      if (itself ? !(await this.isOurs(name)) : twin) throw new Stop(lostName(name));
    }
  }

  private async isOurs(name: string): Promise<boolean> {
    return (await this.registry.owners(name)).some((o) => o.toLowerCase() === this.options.owner?.toLowerCase());
  }

  private checksum(crate: Crate): string {
    const file = join(this.target, "package", `${crate.name}-${crate.version}.crate`);
    let bytes: Buffer;
    try {
      bytes = readFileSync(file);
    } catch {
      throw new Stop(`cargo package left no file ${file}`);
    }
    if (bytes.length > MAX_PACKAGE_BYTES) throw new Stop(`the package of ${crate.name} has ${bytes.length} bytes; crates.io takes at most ${MAX_PACKAGE_BYTES}`);
    return createHash("sha256").update(bytes).digest("hex");
  }

  private async packageAll(order: Crate[]): Promise<Package[]> {
    const picked = order.flatMap((c) => ["-p", `${c.name}@${c.version}`]);
    const ran = await this.cargo("package", "--locked", ...picked);
    if (ran.code !== 0) throw new Stop("cargo package failed (its own words are above); nothing was uploaded by this run");
    return order.map((crate) => ({ ...crate, checksum: this.checksum(crate) }));
  }

  private cargo(...args: string[]): Promise<Ran> {
    return run([this.world.cargo, ...args], {
      cwd: this.world.root,
      without: LOG_VARIABLES,
      showLine: (line) => {
        if (line.trim()) this.world.out(`  ${printable(line)}`);
      },
    });
  }

  /** Whether the index has this version; stops when it has it with another content. */
  private isThere(crate: Package, versions: Map<string, string> | null): boolean {
    const found = versions?.get(crate.version);
    if (found === undefined) return false;
    if (found === crate.checksum) return true;
    throw new Stop(
      `crates.io has ${crate.name} ${crate.version} with other content than the package made here ` +
        `(${found.slice(0, 16)}... there, ${crate.checksum.slice(0, 16)}... here). It is somebody else's crate, or it was published from ` +
        "another commit or with another cargo version. If it is yours: go on from the commit and the toolchain it was published with, or raise the version",
    );
  }

  private summary(packages: Package[], left: Package[], fresh: Set<string>): void {
    const { out } = this.world;
    out(`\nThe order, worked out from the manifests:`);
    const waiting = new Set(left.map((p) => p.name));
    packages.forEach((p, i) => {
      const state = !waiting.has(p.name) ? "there already, same content" : fresh.has(p.name) ? "new crate" : "new version";
      out(`${String(i + 1).padStart(3)}. ${p.name} ${p.version}  (${state})`);
    });
    if (left.length === 0) return;
    const count = { crates: fresh.size, versions: left.length - fresh.size };
    const time = remainingMs(count, { crates: NEW_CRATES.atOnce, versions: NEW_VERSIONS.atOnce });
    out(`\nTo publish: new crates ${count.crates}, new versions of existing crates ${count.versions}.`);
    out(`crates.io's limits make this take about ${time > 0 ? duration(time) : "a few minutes"}, more when you published there in the last hour.`);
  }

  private confirm(left: Package[]): void {
    const count = new Map<string, number>();
    for (const p of left) count.set(p.version, (count.get(p.version) ?? 0) + 1);
    const version = [...count].sort((a, b) => b[1] - a[1])[0]![0];
    this.world.out("\nTreat this as final: a version on crates.io can never be replaced, and a crate that another one needs cannot be deleted.");
    const typed = this.world.ask(`Type the version, ${version}, to publish ${left.length} crates: `);
    if (typed !== version) throw new Stop("that is not the version; nothing was uploaded");
  }

  private async publishAll(left: Package[], fresh: Set<string>): Promise<void> {
    const free = { crates: NEW_CRATES.atOnce, versions: NEW_VERSIONS.atOnce };
    for (const [i, crate] of left.entries()) {
      const kind = fresh.has(crate.name) ? "crates" : "versions";
      const rest = left.slice(i);
      const freshLeft = rest.filter((p) => fresh.has(p.name)).length;
      const time = () => remainingMs({ crates: freshLeft, versions: rest.length - freshLeft }, free);
      this.world.out(`\n[${i + 1}/${left.length}] ${crate.name} ${crate.version}; done at about ${localTime(this.world.clock.now() + time())}`);
      const namesLeft = rest.filter((p) => fresh.has(p.name)).map((p) => p.name);
      await this.publishOne(crate, { namesLeft, everyMs: (kind === "crates" ? NEW_CRATES : NEW_VERSIONS).everyMs }, () => {
        free[kind] = 1;
        this.world.out(`  ${rest.length} left, done about ${duration(time())} after that.`);
      });
      free[kind] = Math.max(0, free[kind] - 1);
      this.world.out(`  ${crate.name} ${crate.version} is on crates.io. ${left.length - i - 1} left.`);
    }
  }

  /** Uploads one crate, through as many 429 answers as it takes, until the index shows it. */
  private async publishOne(crate: Package, about: { namesLeft: string[]; everyMs: number }, refused: () => void): Promise<void> {
    for (let refusals = 0; refusals < MAX_REFUSALS; refusals++) {
      await this.checkTree();
      await this.checkSamePackage(crate);
      await this.checkNamesLeft(about.namesLeft);
      const ran = await this.cargo("publish", "--locked", "--no-verify", "--registry", "crates-io", "-p", `${crate.name}@${crate.version}`);
      const again = ran.code === 0 ? null : retryTime(ran.output, this.world.clock.now());
      if (again === null) return this.settle(crate, ran);
      await this.waitForTurn(again, about.everyMs, refused);
    }
    throw new Stop(`crates.io refused ${crate.name} ${MAX_REFUSALS} times in a row for its limits; run the same command again later`);
  }

  /** The package made alone, now that what it needs is in the index, is the one that was checked. */
  private async checkSamePackage(crate: Package): Promise<void> {
    const ran = await this.cargo("package", "--locked", "--no-verify", "-p", `${crate.name}@${crate.version}`);
    if (ran.code !== 0) throw new Stop(`cargo package failed for ${crate.name}; it was not uploaded. Run the same command again to go on from here`);
    if (this.checksum(crate) !== crate.checksum) {
      throw new Stop(`the package of ${crate.name} is not the one that was checked at the start; it was not uploaded. Run the same command again to check anew`);
    }
  }

  /** After an upload that was not refused for the limits: it is in the index, or the tool stops. */
  private async settle(crate: Package, ran: Ran): Promise<void> {
    const sent = ran.code === 0 || /already (uploaded|exists)/.test(ran.output);
    // An upload whose answer was lost may have arrived all the same.
    if (await this.waitForIndex(crate, sent ? INDEX_WAIT_MS : 0)) return this.checkOwner(crate.name);
    if (/don't seem to be an owner/.test(ran.output)) throw new Stop(lostName(crate.name));
    const next = "Run the same command again to go on from here";
    if (sent) throw new Stop(`${crate.name} was uploaded and the index does not show it after ${duration(INDEX_WAIT_MS)}. ${next}`);
    if (/please run `cargo login|\(status 401\b|\(status 403\b/.test(ran.output)) {
      throw new Stop(
        `crates.io did not accept the login, and ${crate.name} was not published. Make a token at https://crates.io/settings/tokens ` +
          `(scopes publish-new and publish-update), run \`cargo login\` and paste it there, never here. ${next}`,
      );
    }
    throw new Stop(`${crate.name} was not published; cargo's own words are above. ${next}`);
  }

  private async waitForIndex(crate: Package, forMs: number): Promise<boolean> {
    const end = this.world.clock.now() + forMs;
    for (;;) {
      if (this.isThere(crate, await this.registry.versions(crate.name))) return true;
      if (this.world.clock.now() >= end) return false;
      await this.world.clock.sleep(INDEX_POLL_MS);
    }
  }

  private async waitForTurn(again: number | "unknown", everyMs: number, refused: () => void): Promise<void> {
    const { clock, out } = this.world;
    const start = clock.now();
    const named = again === "unknown" ? start + everyMs : again + RETRY_MARGIN_MS;
    if (named - start > MAX_RETRY_MS) throw new Stop(`crates.io names ${localTime(named)} as the time to go on, which is more than a day away; run the same command again then`);
    const end = Math.max(named, start + MIN_RETRY_MS);
    out(`  crates.io's limit is reached${again === "unknown" ? " (it named no time)" : ""}; waiting until ${localTime(end)}. Ctrl-C is safe here.`);
    refused();
    let nextLine = start + WAIT_LINE_MS;
    // In short steps: a machine that slept goes on when it wakes, not a whole wait later.
    while (clock.now() < end) {
      await clock.sleep(Math.min(10_000, end - clock.now()));
      if (clock.now() >= nextLine && clock.now() < end) {
        out(`  still waiting, ${duration(end - clock.now())} to go`);
        nextLine += WAIT_LINE_MS;
      }
    }
  }
}

/** Runs the tool and answers its exit code; every expected failure is one printed sentence. */
export async function main(args: string[], world: World): Promise<number> {
  try {
    await new Release(world, readArguments(args)).start();
    return 0;
  } catch (error) {
    if (error instanceof UsageError) {
      world.out(`publish-crates: ${error.message}`);
      return 64;
    }
    world.out(`publish-crates: ${printable(error instanceof Stop ? error.message : `unexpected failure: ${String(error)}`)}`);
    return 1;
  }
}

if (import.meta.main) {
  process.exit(
    await main(process.argv.slice(2), {
      root: join(import.meta.dir, ".."),
      cargo: "cargo",
      git: "git",
      index: "https://index.crates.io",
      site: "https://crates.io",
      clock: systemClock,
      out: (line) => console.log(line),
      ask: askTerminal,
    }),
  );
}
