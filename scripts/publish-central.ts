// Publishes the Kotlin libraries to Maven Central through the Central Portal's API
// (https://central.sonatype.org/publish/publish-portal-api/), in steps the maintainer runs one by one.
//
// Usage:
//   bun scripts/publish-central.ts bundle --version <version> --key <fingerprint> [--out <zip>] <staging folder>...
//       checks the folders Gradle's signed publish wrote and packs them; no network, no token
//   bun scripts/publish-central.ts key <fingerprint>
//       asks the key servers Central uses, several times each, whether they have the public key; no token
//   bun scripts/publish-central.ts upload <zip>      [--keychain]
//       sends the zip and waits for Central's checks; nothing is public by this
//   bun scripts/publish-central.ts status <id>       [--keychain]
//   bun scripts/publish-central.ts drop <id>         [--keychain]   throws an unpublished deployment away
//   bun scripts/publish-central.ts release <id>      [--keychain]   makes it public, for good, after a typed answer
//
// The Portal token is `<user name>:<password>` on one line. It comes from the macOS keychain with
// --keychain (the entry `framebind-central-portal`), else from standard input: typed or pasted at the
// question, where it does not show, or piped. It is never an argument and never printed, also not in an
// error. It goes to https://central.sonatype.com only, and no redirect is followed.
// How a release goes from start to end: docs/guides/releasing.md
// Exit codes: 0 done, 1 stopped with a sentence that says why, 64 bad arguments.
// Tests: bun test scripts/publish-central.test.ts
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { basename, join } from "node:path";
import { NAMESPACE, makeBundle } from "./publish-bundle.ts";
import { Stop, UsageError, askTerminal, printable, systemClock, type Clock } from "./publish-support.ts";

const PORTAL = "https://central.sonatype.com";
const DEPLOYMENTS_PAGE = "https://central.sonatype.com/publishing/deployments";
/** The keychain entry's service and account names. */
const KEYCHAIN_SERVICE = "framebind-central-portal";
const KEYCHAIN_ACCOUNT = "central";

const REQUEST_MS = 60_000;
const UPLOAD_MS = 30 * 60_000;
const POLL_MS = 10_000;
/** How long the tool watches Central's checks and Central's publishing before it leaves them to `status`. */
const VALIDATION_WAIT_MS = 30 * 60_000;
const PUBLISH_WAIT_MS = 60 * 60_000;
/** How many questions in a row may fail for the network while the tool watches. */
const MAX_FAILED_POLLS = 6;

/** How often `key` asks each server. One name can stand for several machines that do not know the same keys yet. */
const KEY_TRIES = 10;
const KEY_PAUSE_MS = 2_000;
const KEY_REQUEST_MS = 10_000;

/** The servers Central reads public keys from (https://central.sonatype.org/publish/requirements/gpg/). */
const KEY_SERVERS: KeyServer[] = [
  { name: "keyserver.ubuntu.com", url: (key) => `https://keyserver.ubuntu.com/pks/lookup?op=get&options=mr&search=0x${key}` },
  { name: "keys.openpgp.org", url: (key) => `https://keys.openpgp.org/vks/v1/by-fingerprint/${key}` },
  { name: "pgp.mit.edu", url: (key) => `https://pgp.mit.edu/pks/lookup?op=get&options=mr&search=0x${key}` },
];

const USAGE = [
  "usage: bun scripts/publish-central.ts bundle --version <version> --key <fingerprint> [--out <zip>] <staging folder>...",
  "       bun scripts/publish-central.ts key <fingerprint>",
  "       bun scripts/publish-central.ts upload <zip> [--keychain]",
  "       bun scripts/publish-central.ts status | drop | release <deployment id> [--keychain]",
].join("\n");

interface KeyServer {
  name: string;
  url(key: string): string;
}

/** Everything outside the tool, so a test can put stand-ins in its place. */
export interface World {
  portal: string;
  keyServers: KeyServer[];
  gpg: string;
  security: string;
  /** Where a bundle goes without --out. */
  bundles: string;
  clock: Clock;
  out(line: string): void;
  ask(question: string): string;
  /** The token's line from standard input. */
  readToken(): Promise<string>;
}

type Command =
  | { name: "key"; key: string }
  | { name: "bundle"; version: string; key: string; zip?: string; folders: string[] }
  | { name: "upload" | "status" | "drop" | "release"; subject: string; keychain: boolean };

/** A key's whole fingerprint: a shorter id can belong to more than one key. */
function readFingerprint(text = ""): string {
  const key = text.replace(/^0x/i, "").replaceAll(" ", "").toUpperCase();
  if (!/^([0-9A-F]{40}|[0-9A-F]{64})$/.test(key)) throw new UsageError(`the key is missing, or is not a whole fingerprint (40 or 64 digits, 0-9 and A-F)\n${USAGE}`);
  return key;
}

function readBundleArguments(args: string[]): Command {
  const given: Record<string, string> = {};
  const folders: string[] = [];
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]!;
    if (["--version", "--key", "--out"].includes(arg) && args[i + 1]) given[arg] = args[++i]!;
    else if (arg.startsWith("-")) throw new UsageError(`argument ${i + 2} is not one this tool takes\n${USAGE}`);
    else folders.push(arg);
  }
  const version = given["--version"] ?? "";
  if (!/^\d+\.\d+\.\d+[0-9A-Za-z.-]*$/.test(version)) throw new UsageError(`--version is missing or is no version\n${USAGE}`);
  if (/SNAPSHOT$/i.test(version)) throw new Stop("a SNAPSHOT version cannot go to Maven Central");
  const key = readFingerprint(given["--key"]);
  if (folders.length === 0) throw new UsageError(`no staging folder is named\n${USAGE}`);
  return { name: "bundle", version, key, zip: given["--out"], folders };
}

/** Reads the command line. No message repeats an argument: somebody may have pasted a token there. */
export function readArguments(args: string[]): Command {
  const [name, ...rest] = args;
  if (name === "bundle") return readBundleArguments(rest);
  if (name === "key") return { name, key: readFingerprint(rest.length === 1 ? rest[0] : "") };
  if (name !== "upload" && name !== "status" && name !== "drop" && name !== "release") throw new UsageError(`the first argument is no command\n${USAGE}`);
  const words = rest.filter((a) => a !== "--keychain");
  if (words.length !== 1 || words[0]!.startsWith("-")) throw new UsageError(`${name} takes one argument, and --keychain\n${USAGE}`);
  if (name !== "upload" && !isDeploymentId(words[0]!)) throw new UsageError(`${name} takes the deployment id that upload printed\n${USAGE}`);
  return { name, subject: words[0]!, keychain: rest.includes("--keychain") };
}

function isDeploymentId(text: string): boolean {
  return /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(text);
}

/** Holds the token so that it can be sent and not shown: `hide` takes every form of it out of a text. */
class Token {
  readonly #forms: string[];
  readonly #header: string;

  constructor(line: string) {
    const parts = /^([\x21-\x39\x3b-\x7e]{4,200}):([\x21-\x7e]{8,500})$/.exec(line.trim());
    if (!parts) throw new Stop("the Portal token is not of the form <user name>:<password>");
    const encoded = Buffer.from(line.trim()).toString("base64");
    this.#header = `Bearer ${encoded}`;
    this.#forms = [encoded, encoded.replace(/=+$/, ""), line.trim(), parts[2]!, parts[1]!];
  }

  get header(): string {
    return this.#header;
  }

  hide(text: string): string {
    return this.#forms.reduce((left, form) => left.replaceAll(form, "[token]"), text);
  }
}

interface Deployment {
  state: string;
  purls: string[];
  errors: unknown;
}

/** An answer or its lack that may be different a moment later. */
class Unreachable extends Stop {}

/** Central's API: one fixed host, the token in one header, no redirect. */
class Portal {
  constructor(
    private readonly world: World,
    private readonly token: Token,
  ) {}

  private async send(method: "POST" | "DELETE", path: string, limitMs: number, body?: FormData): Promise<string> {
    let answer: Response;
    let text: string;
    try {
      answer = await fetch(this.world.portal + path, {
        method,
        body,
        redirect: "manual",
        headers: { authorization: this.token.header, "user-agent": "framebind-publish-central" },
        signal: AbortSignal.timeout(limitMs),
      });
      text = this.token.hide(printable(await answer.text()));
    } catch {
      // The error is not printed: it may hold the request.
      throw new Unreachable("Maven Central could not be reached, or did not answer in time");
    }
    if (answer.status >= 200 && answer.status < 300) return text;
    if (answer.status >= 300 && answer.status < 400) throw new Stop("Maven Central answered with a redirect, which this tool does not follow");
    if (answer.status === 401 || answer.status === 403) {
      throw new Stop(`Maven Central did not accept the token (status ${answer.status}); make a new one at https://central.sonatype.com/usertoken`);
    }
    const sentence = `Maven Central answered with status ${answer.status}${text.trim() ? `:\n${text}` : ""}`;
    throw answer.status >= 500 || answer.status === 429 ? new Unreachable(sentence) : new Stop(sentence);
  }

  async upload(name: string, bytes: Uint8Array<ArrayBuffer>): Promise<string> {
    const form = new FormData();
    form.append("bundle", new File([bytes], `${name}.zip`, { type: "application/octet-stream" }));
    const query = new URLSearchParams({ name, publishingType: "USER_MANAGED" });
    const id = (await this.send("POST", `/api/v1/publisher/upload?${query}`, UPLOAD_MS, form)).trim();
    if (!isDeploymentId(id)) throw new Stop(`Maven Central took the bundle and its answer holds no deployment id; look at ${DEPLOYMENTS_PAGE}`);
    return id;
  }

  async deployment(id: string): Promise<Deployment> {
    const text = await this.send("POST", `/api/v1/publisher/status?id=${id}`, REQUEST_MS);
    try {
      const read = JSON.parse(text) as { deploymentState?: unknown; purls?: unknown; errors?: unknown };
      if (typeof read.deploymentState !== "string") throw new Error("no state");
      const purls = Array.isArray(read.purls) ? read.purls.filter((p): p is string => typeof p === "string") : [];
      return { state: read.deploymentState, purls, errors: read.errors };
    } catch {
      throw new Unreachable("Maven Central's answer about the deployment could not be read");
    }
  }

  async release(id: string): Promise<void> {
    await this.send("POST", `/api/v1/publisher/deployment/${id}`, REQUEST_MS);
  }

  async drop(id: string): Promise<void> {
    await this.send("DELETE", `/api/v1/publisher/deployment/${id}`, REQUEST_MS);
  }
}

/** Central's errors in full: an object of lists as headings and lines, anything else as JSON. */
export function errorLines(errors: unknown): string[] {
  if (errors === undefined || errors === null) return ["(Central gave no errors)"];
  if (typeof errors === "object" && !Array.isArray(errors)) {
    return Object.entries(errors).flatMap(([about, list]) => [`${about}:`, ...(Array.isArray(list) ? list : [list]).map((e) => `  - ${typeof e === "string" ? e : JSON.stringify(e)}`)]);
  }
  return JSON.stringify(errors, null, 2).split("\n");
}

/** The one version of a deployment's packages, or null when they are not all ours at one version. */
export function releaseVersion(purls: string[]): string | null {
  const versions = new Set<string>();
  for (const purl of purls) {
    const parts = /^pkg:maven\/([^/]+)\/[^@/]+@([^?#]+)/.exec(purl);
    if (!parts || !(parts[1] === NAMESPACE || parts[1]!.startsWith(`${NAMESPACE}.`))) return null;
    versions.add(decodeURIComponent(parts[2]!));
  }
  return versions.size === 1 ? [...versions][0]! : null;
}

/** The commands that talk to Central. */
class Session {
  constructor(
    private readonly world: World,
    private readonly portal: Portal,
    private readonly out: (line: string) => void,
  ) {}

  private show(id: string, deployment: Deployment): void {
    this.out(`Deployment ${id}: ${deployment.state}`);
    for (const purl of deployment.purls) this.out(`  ${purl}`);
    if (deployment.state === "FAILED") for (const line of errorLines(deployment.errors)) this.out(`  ${line}`);
  }

  /** Asks until the deployment is in one of `states`; null when `forMs` is over first. */
  private async waitFor(id: string, states: string[], forMs: number): Promise<Deployment | null> {
    const { clock } = this.world;
    const end = clock.now() + forMs;
    let failed = 0;
    let shown = "";
    while (clock.now() < end) {
      try {
        const deployment = await this.portal.deployment(id);
        failed = 0;
        if (states.includes(deployment.state)) return deployment;
        if (deployment.state !== shown) this.out(`  ${(shown = deployment.state)} ...`);
      } catch (error) {
        if (!(error instanceof Unreachable) || ++failed === MAX_FAILED_POLLS) throw error;
      }
      await clock.sleep(POLL_MS);
    }
    return null;
  }

  async upload(zip: string): Promise<number> {
    let bytes: Buffer<ArrayBuffer>;
    try {
      bytes = readFileSync(zip);
    } catch {
      throw new Stop("the zip could not be read; `bundle` makes it and prints its path");
    }
    if (bytes.subarray(0, 4).toString("latin1") !== "PK\x03\x04") throw new Stop("the file is no zip; `bundle` makes it and prints its path");
    this.out(`Sending ${zip}: ${bytes.length} bytes, SHA-256 ${createHash("sha256").update(bytes).digest("hex")}`);
    const name = basename(zip).replace(/\.zip$/, "").replace(/[^A-Za-z0-9._-]/g, "-");
    let id: string;
    try {
      id = await this.portal.upload(name, bytes);
    } catch (error) {
      if (error instanceof Unreachable) throw new Stop(`${error.message}\nThe bundle may have arrived all the same: look at ${DEPLOYMENTS_PAGE} before you send it again. Nothing is public.`);
      throw error;
    }
    this.out(`Deployment id: ${id}  (write it down: status, drop and release need it)`);
    const deployment = await this.waitFor(id, ["VALIDATED", "FAILED", "PUBLISHING", "PUBLISHED"], VALIDATION_WAIT_MS);
    if (!deployment) throw new Stop(`Central has not finished its checks; ask again later with: status ${id}`);
    this.show(id, deployment);
    if (deployment.state === "FAILED") {
      this.out(`Nothing is public. Correct what Central names, throw this deployment away (drop ${id}), and make and send a new bundle.`);
      return 1;
    }
    if (deployment.state === "VALIDATED") this.out(`Central accepts the bundle. Nothing is public until: release ${id}`);
    return 0;
  }

  async status(id: string): Promise<number> {
    const deployment = await this.portal.deployment(id);
    this.show(id, deployment);
    return deployment.state === "FAILED" ? 1 : 0;
  }

  async drop(id: string): Promise<number> {
    const { state } = await this.portal.deployment(id);
    if (state !== "VALIDATED" && state !== "FAILED") throw new Stop(`the deployment is ${state}; only a VALIDATED or FAILED one can be dropped`);
    await this.portal.drop(id);
    this.out(`Deployment ${id} is dropped. Nothing of it became public.`);
    return 0;
  }

  async release(id: string): Promise<number> {
    const deployment = await this.portal.deployment(id);
    this.show(id, deployment);
    if (deployment.state !== "VALIDATED") throw new Stop(`the deployment is ${deployment.state}; only a VALIDATED one can be released`);
    const version = releaseVersion(deployment.purls);
    if (!version) throw new Stop(`the deployment does not hold packages of ${NAMESPACE} at one version; look at ${DEPLOYMENTS_PAGE}`);
    this.out("\nThis makes these files public for good: a version on Maven Central cannot be changed or deleted.");
    if (this.world.ask(`Type the version, ${version}, to release them: `) !== version) throw new Stop("that is not the version; nothing was released");
    try {
      await this.portal.release(id);
    } catch (error) {
      if (error instanceof Unreachable) throw new Stop(`${error.message}\nThe release may have begun all the same: ask with: status ${id}`);
      throw error;
    }
    const done = await this.waitFor(id, ["PUBLISHED", "FAILED"], PUBLISH_WAIT_MS);
    if (!done) {
      this.out(`Central is still publishing, which is not an error. Ask again with: status ${id}`);
      return 0;
    }
    this.show(id, done);
    return done.state === "FAILED" ? 1 : 0;
  }
}

async function readToken(world: World, keychain: boolean): Promise<Token> {
  if (!keychain) return new Token(await world.readToken());
  const command = [world.security, "find-generic-password", "-a", KEYCHAIN_ACCOUNT, "-s", KEYCHAIN_SERVICE, "-w"];
  let read;
  try {
    read = Bun.spawnSync(command, { stdin: "ignore", stdout: "pipe", stderr: "ignore" });
  } catch {
    throw new Stop("the keychain could not be asked; --keychain works on a Mac only");
  }
  if (read.exitCode !== 0) {
    throw new Stop(
      `the keychain gave no entry ${KEYCHAIN_SERVICE}. To make it, run this and paste <user name>:<password> at its question:\n` +
        `  security add-generic-password -a ${KEYCHAIN_ACCOUNT} -s ${KEYCHAIN_SERVICE} -w`,
    );
  }
  return new Token(read.stdout.toString());
}

/** Whether one server gives the key at this moment, or null when it gives no answer. */
async function hasKey(url: string): Promise<boolean | null> {
  try {
    // A new connection each time, so that another machine behind the name can answer.
    const answer = await fetch(url, { redirect: "manual", keepalive: false, headers: { "user-agent": "framebind-publish-central", "cache-control": "no-cache" }, signal: AbortSignal.timeout(KEY_REQUEST_MS) });
    const text = await answer.text();
    return answer.status === 200 && text.includes("-----BEGIN PGP PUBLIC KEY BLOCK-----");
  } catch {
    return null;
  }
}

/** Says how often each key server gave the key. Exit 0 when at least one gave it every time. */
async function checkKeyServers(world: World, key: string): Promise<number> {
  world.out(`Asking each key server ${KEY_TRIES} times; this takes up to two minutes.`);
  const counts = await Promise.all(
    world.keyServers.map(async ({ name, url }) => {
      const answers: (boolean | null)[] = [];
      for (let i = 0; i < KEY_TRIES; i++) {
        if (i > 0) await world.clock.sleep(KEY_PAUSE_MS);
        answers.push(await hasKey(url(key)));
      }
      const silent = answers.filter((a) => a === null).length;
      return { name, found: answers.filter((a) => a === true).length, silent };
    }),
  );
  world.out("How often each server had the key:");
  for (const { name, found, silent } of counts) world.out(`  ${name}: ${found} of ${KEY_TRIES}${silent > 0 ? ` (${silent} without an answer)` : ""}`);
  const reliable = counts.filter((c) => c.found === KEY_TRIES).map((c) => c.name);
  if (reliable.length > 0) world.out(`${reliable.join(" and ")} had it every time.`);
  else world.out("No server had it every time. Wait before you run upload: Central may ask at a moment when the key is not there, and refuse the signatures.");
  return reliable.length > 0 ? 0 : 1;
}

/** Settings of the environment that would print the request, or send it to a host nobody checked. */
export function unsafeSetting(env: Record<string, string | undefined>): string | null {
  if (env.BUN_CONFIG_VERBOSE_FETCH && !["0", "false"].includes(env.BUN_CONFIG_VERBOSE_FETCH)) return "BUN_CONFIG_VERBOSE_FETCH, which prints requests with their token";
  if (env.NODE_TLS_REJECT_UNAUTHORIZED === "0") return "NODE_TLS_REJECT_UNAUTHORIZED=0, which takes any server for Maven Central";
  return null;
}

/** Runs the tool and answers its exit code; every expected failure is one printed sentence. */
export async function main(args: string[], world: World): Promise<number> {
  let token: Token | undefined;
  const out = (line: string) => world.out(token ? token.hide(line) : line);
  try {
    const command = readArguments(args);
    if (command.name === "bundle") {
      const { version, key, folders } = command;
      await makeBundle({ version, key, folders, zip: command.zip ?? join(world.bundles, `framebind-${version}.zip`), gpg: world.gpg, out });
      return 0;
    }
    const unsafe = unsafeSetting(process.env);
    if (unsafe) throw new Stop(`the environment sets ${unsafe}; unset it first`);
    if (command.name === "key") return await checkKeyServers(world, command.key);
    token = await readToken(world, command.keychain);
    const session = new Session(world, new Portal(world, token), out);
    return await session[command.name](command.subject);
  } catch (error) {
    if (error instanceof UsageError) {
      out(`publish-central: ${error.message}`);
      return 64;
    }
    // An unexpected error is named and not shown: its text or its stack may hold the request.
    out(`publish-central: ${error instanceof Stop ? error.message : `unexpected failure (${error instanceof Error ? error.name : "no error object"})`}`);
    return 1;
  }
}

/** One line typed at a terminal, not shown; or the first line of what is piped in. */
async function tokenFromInput(): Promise<string> {
  const { stdin, stderr } = process;
  if (!stdin.isTTY) return (await Bun.stdin.text()).split("\n")[0] ?? "";
  // The question comes after the switch: what is typed before it would show.
  stdin.setRawMode(true);
  stderr.write("Portal token, <user name>:<password> (it does not show): ");
  try {
    let typed = "";
    for await (const chunk of stdin) {
      for (const char of (chunk as Buffer).toString("utf8")) {
        if (char === "\u0003") throw new Stop("stopped");
        if (char === "\r" || char === "\n") return typed;
        if (char === "\u007f" || char === "\b") typed = typed.slice(0, -1);
        else typed += char;
      }
    }
    return typed;
  } finally {
    stdin.setRawMode(false);
    stderr.write("\n");
  }
}

if (import.meta.main) {
  process.exit(
    await main(process.argv.slice(2), {
      portal: PORTAL,
      keyServers: KEY_SERVERS,
      gpg: "gpg",
      security: "/usr/bin/security",
      bundles: join(import.meta.dir, "../target/central"),
      clock: systemClock,
      out: (line) => console.log(line),
      ask: askTerminal,
      readToken: tokenFromInput,
    }),
  );
}
