// scripts/publish-crates.ts with the real cargo: a small workspace of four crates goes to a stand-in
// registry on this machine. It shows what the stub of publish-crates.test.ts takes for granted: cargo's
// words around a 429, that a package made alone is the one made with the others, and that packaging
// still works once some of the crates are in the index. It builds the four crates, so it runs only when
// asked for:
//   PUBLISH_CRATES_REAL_CARGO=1 bun test scripts/publish-crates-cargo.test.ts
import { afterAll, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { indexPath, main } from "./publish-crates.ts";

const MARKER = "cio-marker-token-77ab";
const scratch = mkdtempSync(join(tmpdir(), "publish-crates-cargo-"));
const work = join(scratch, "work");
const index = new Map<string, string[]>();
const crates = new Map<string, Buffer>();
const uploads: string[] = [];
let refuseNext = false;
let failOn = "";
let now = Date.now();

interface SentDependency {
  name: string;
  version_req: string;
  [key: string]: unknown;
}

/** Cargo's upload: a length and JSON, a length and the package. The index line is made as crates.io makes it. */
function take(body: Buffer): Response {
  const size = body.readUInt32LE(0);
  const sent = JSON.parse(body.toString("utf8", 4, 4 + size)) as { name: string; vers: string; deps: SentDependency[]; features: unknown };
  const error = (status: number, detail: string) => Response.json({ errors: [{ detail }] }, { status });
  if (sent.name === failOn) return error(503, "Service unavailable");
  if (refuseNext) {
    refuseNext = false;
    const time = new Date(now + 600_000).toUTCString();
    return error(429, `You have published too many new crates in a short period of time. Please try again after ${time} and see https://crates.io/docs/rate-limits for more details.`);
  }
  const bytes = body.subarray(8 + size);
  const deps = sent.deps.map(({ version_req, explicit_name_in_toml: _, ...rest }) => ({ ...rest, req: version_req, registry: null }));
  const line = { name: sent.name, vers: sent.vers, deps, features: sent.features, cksum: createHash("sha256").update(bytes).digest("hex"), yanked: false };
  index.set(indexPath(sent.name), [JSON.stringify(line)]);
  crates.set(`${sent.name}/${sent.vers}`, bytes);
  uploads.push(sent.name);
  refuseNext = uploads.length === 2;
  return Response.json({ warnings: { invalid_categories: [], invalid_badges: [], other: [] } });
}

const server: Bun.Server<undefined> = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  async fetch(request): Promise<Response> {
    const path = new URL(request.url).pathname;
    if (path === "/api/v1/crates/new") return take(Buffer.from(await request.arrayBuffer()));
    if (path === "/index/config.json") return Response.json({ dl: `${server.url}dl/{crate}/{version}`, api: server.url.origin });
    if (path.endsWith("/owners")) return Response.json({ users: [{ login: "me" }] });
    const download = crates.get(path.slice("/dl/".length));
    if (download) return new Response(download);
    const lines = index.get(path.slice("/index/".length));
    return lines ? new Response(lines.join("\n")) : new Response("", { status: 404 });
  },
});

afterAll(() => {
  server.stop(true);
  rmSync(scratch, { recursive: true, force: true });
});

function write(file: string, text: string): void {
  mkdirSync(join(work, file, ".."), { recursive: true });
  writeFileSync(join(work, file), text);
}

function writeCrate(name: string, dependencies: string, publish = '["standin"]'): void {
  write(`${name}/Cargo.toml`, `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2024"\ndescription = "x"\nlicense = "MIT"\npublish = ${publish}\n${dependencies}`);
  write(`${name}/src/lib.rs`, "//! A crate.\n");
}

const on = (name: string) => `${name} = { path = "../${name}", version = "=0.1.0", registry = "standin" }\n`;

/**
 * A cargo that knows the stand-in as `standin` and cannot reach crates.io with a token: its home is
 * empty, and the tool's `crates-io` becomes `standin` on the way in and `publish` is cleared on the way out.
 */
function writeCargo(): string {
  const file = join(scratch, "cargo");
  const real = Bun.spawnSync(["rustup", "which", "cargo"]).stdout.toString().trim();
  writeFileSync(
    file,
    `#!/bin/bash
set -o pipefail
unset CARGO_REGISTRY_TOKEN
export CARGO_HOME="${scratch}/home" CARGO_TARGET_DIR="${scratch}/target" CARGO_REGISTRIES_STANDIN_TOKEN=${MARKER}
export CARGO_REGISTRIES_STANDIN_INDEX="sparse+http://127.0.0.1:${server.port}/index/" PATH="${join(real, "..")}:$PATH"
args=(); for a in "$@"; do args+=("\${a/#crates-io/standin}"); done
if [ "$1" = metadata ]; then "${real}" "\${args[@]}" | sed 's/"publish":\\["standin"\\]/"publish":null/g'; else exec "${real}" "\${args[@]}"; fi
`,
  );
  chmodSync(file, 0o755);
  return file;
}

test.skipIf(!process.env.PUBLISH_CRATES_REAL_CARGO)(
  "a real cargo publishes four crates through a 429 and a stop in the middle",
  async () => {
    write("Cargo.toml", '[workspace]\nresolver = "3"\nmembers = ["one", "two", "three", "four", "hidden"]\n');
    write(".gitignore", "target\n");
    writeCrate("one", "");
    writeCrate("two", `[dependencies]\n${on("one")}`);
    writeCrate("three", `[build-dependencies]\n${on("two")}[dev-dependencies]\nhidden = { path = "../hidden" }\n`);
    write("three/build.rs", "fn main() {}\n");
    writeCrate("four", `[dependencies]\n${on("one")}${on("three")}`);
    writeCrate("hidden", `[dependencies]\n${on("three")}`, "false");
    const cargo = writeCargo();
    const must = (command: string[]) => {
      const ran = Bun.spawnSync(command, { cwd: work });
      if (ran.exitCode !== 0) throw new Error(`${command.join(" ")}: ${ran.stderr}`);
    };
    must([cargo, "generate-lockfile"]);
    const git = ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
    for (const args of [["init", "-q"], ["add", "."], ["commit", "-qm", "all"]]) must([...git, ...args]);

    const commit = Bun.spawnSync(["git", "rev-parse", "HEAD"], { cwd: work }).stdout.toString().trim();
    const lines: string[] = [];
    const run = () =>
      main(["--commit", commit, "--upload", "--owner", "me"], {
        root: work,
        cargo,
        git: "git",
        index: `${server.url.origin}/index`,
        site: server.url.origin,
        clock: {
          now: () => now,
          sleep: async (ms) => {
            now += ms;
          },
        },
        out: (line) => lines.push(line),
        ask: () => "0.1.0",
      });
    failOn = "four";
    const first = await run();
    const stopped = lines.join("\n");
    console.log(stopped);
    expect(uploads).toEqual(["one", "two", "three"]);
    expect(first).toBe(1);
    expect(stopped).toContain("crates.io's limit is reached; waiting until");
    expect(stopped).toContain("four was not published");
    failOn = "";
    lines.length = 0;
    const second = await run();
    console.log(`\n--- started again ---\n${lines.join("\n")}`);
    expect(second).toBe(0);
    expect(uploads).toEqual(["one", "two", "three", "four"]);
    expect(lines.join("\n")).toContain("three 0.1.0  (there already, same content)");
    expect(stopped + lines.join("\n")).not.toContain(MARKER);
  },
  300_000,
);
