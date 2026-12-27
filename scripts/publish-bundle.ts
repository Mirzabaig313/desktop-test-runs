// The bundle for Maven Central: reads the staging repositories that Gradle's signed publish wrote,
// checks every file against what Central asks for (https://central.sonatype.org/publish/requirements/)
// and packs them into one zip in the Maven repository layout. No network, no token. Used by
// scripts/publish-central.ts, which has the command line and the tests.
import { createHash } from "node:crypto";
import { lstatSync, mkdirSync, readFileSync, readdirSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { crc32, deflateRawSync } from "node:zlib";
import { Stop, printable, run } from "./publish-support.ts";

/** The namespace Central has verified for us; a group is this or starts with it and a dot. */
export const NAMESPACE = "dev.framebind";
/** The most bytes Central takes for one bundle (its upload page says 1 GB). */
const MAX_BUNDLE_BYTES = 1_000_000_000;
const REQUIRED_CHECKSUMS = ["md5", "sha1"];
const CHECKSUMS = [...REQUIRED_CHECKSUMS, "sha256", "sha512"];

export interface BundleRequest {
  folders: string[];
  version: string;
  /** The release key's fingerprint, in upper case. */
  key: string;
  zip: string;
  gpg: string;
  out(line: string): void;
}

interface StagedFile {
  /** Its place in the Maven layout, with `/`. */
  path: string;
  disk: string;
  /** Read once: every check and the zip use these. */
  bytes: Buffer;
}

/** One artifact at one version: a folder of the layout. */
interface Component {
  group: string;
  artifact: string;
  files: Map<string, StagedFile>;
}

function isInNamespace(group: string): boolean {
  return group === NAMESPACE || group.startsWith(`${NAMESPACE}.`);
}

function filesBelow(folder: string, prefix = ""): StagedFile[] {
  let names: string[];
  try {
    names = readdirSync(folder).sort();
  } catch {
    throw new Stop(`${folder} is not a folder that can be read; did the signed publish run?`);
  }
  return names.flatMap((name) => {
    const disk = join(folder, name);
    const path = prefix + name;
    if (!/^[A-Za-z0-9._-]+$/.test(name)) throw new Stop(`${printable(disk)}: a name that has no place in a Maven repository`);
    const kind = lstatSync(disk);
    if (kind.isDirectory()) return filesBelow(disk, `${path}/`);
    if (!kind.isFile()) throw new Stop(`${disk} is a link or no regular file`);
    return [{ path, disk, bytes: readFileSync(disk) }];
  });
}

/** The components of the staging folders; everything that does not belong in the bundle stops here. */
function readComponents(folders: string[], version: string): Component[] {
  const components = new Map<string, Component>();
  for (const folder of folders) {
    let found = 0;
    for (const file of filesBelow(resolve(folder))) {
      const parts = file.path.split("/");
      const name = parts.at(-1)!;
      // The repository's own list of versions, which Central writes itself.
      if (/^maven-metadata\.xml(\.[a-z0-9]+)*$/.test(name)) continue;
      if (parts.length < 4) throw new Stop(`${file.disk}: not in the layout <group>/<artifact>/<version>/<file>`);
      const [artifact, fileVersion] = parts.slice(-3, -1) as [string, string];
      const group = parts.slice(0, -3).join(".");
      if (!isInNamespace(group)) throw new Stop(`${file.disk}: the group ${group} is not ${NAMESPACE}`);
      if (fileVersion.toUpperCase().endsWith("SNAPSHOT")) throw new Stop(`${file.disk}: a SNAPSHOT version cannot go to Maven Central`);
      if (fileVersion !== version) throw new Stop(`${file.disk}: version ${fileVersion}, and this bundle is ${version}`);
      if (!name.startsWith(`${artifact}-${version}`)) throw new Stop(`${file.disk}: a file name that does not start with ${artifact}-${version}`);
      const key = `${group}:${artifact}`;
      const component = components.get(key) ?? { group, artifact, files: new Map() };
      if (component.files.has(name)) throw new Stop(`${file.path} is in more than one of the folders`);
      component.files.set(name, file);
      components.set(key, component);
      found++;
    }
    if (found === 0) throw new Stop(`${folder} holds no artifact; did the signed publish run?`);
  }
  return [...components.values()].sort((a, b) => (`${a.group}:${a.artifact}` < `${b.group}:${b.artifact}` ? -1 : 1));
}

/** An XML element: its text and its children in order. */
interface Element {
  name: string;
  text: string;
  children: Element[];
}

const ENTITIES: Record<string, string> = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };

/** Reads the small part of XML a POM uses; a document type or anything unclosed is refused. */
export function readXml(text: string): Element {
  const top: Element = { name: "", text: "", children: [] };
  const open = [top];
  const token = /<!--[\s\S]*?-->|<\?[\s\S]*?\?>|<(\/?)([A-Za-z_][\w.:-]*)((?:\s+[\w.:-]+\s*=\s*(?:"[^"<]*"|'[^'<]*'))*)\s*(\/?)>|([^<]+)/y;
  while (token.lastIndex < text.length) {
    const match = token.exec(text);
    if (!match) throw new Error("not well-formed");
    const [, closing, name, , empty, words] = match;
    const parent = open.at(-1)!;
    if (words !== undefined) parent.text += words.replace(/&(\w+);/g, (whole, entity: string) => ENTITIES[entity] ?? whole);
    else if (closing) {
      if (open.length === 1 || parent.name !== name) throw new Error("not well-formed");
      open.pop();
    } else if (name) {
      const element: Element = { name, text: "", children: [] };
      parent.children.push(element);
      if (!empty) open.push(element);
    }
  }
  if (open.length !== 1 || top.children.length !== 1 || top.text.trim() !== "") throw new Error("not well-formed");
  return top.children[0]!;
}

function childrenAt(element: Element, ...path: string[]): Element[] {
  return path.reduce((found, name) => found.flatMap((e) => e.children.filter((c) => c.name === name)), [element]);
}

function textAt(element: Element, ...path: string[]): string {
  return childrenAt(element, ...path)[0]?.text.trim() ?? "";
}

/** What is wrong with a POM, one line each, by Central's list of required fields. */
export function pomProblems(text: string, group: string, artifact: string, version: string): string[] {
  let project: Element;
  try {
    project = readXml(text);
  } catch {
    return ["is not XML this tool can read"];
  }
  if (project.name !== "project") return ["has no <project>"];
  const problems: string[] = [];
  for (const [field, wanted] of Object.entries({ groupId: group, artifactId: artifact, version })) {
    if (textAt(project, field) !== wanted) problems.push(`<${field}> is not ${wanted}`);
  }
  for (const field of ["name", "description", "url"]) if (!textAt(project, field)) problems.push(`has no <${field}>`);
  const licences = childrenAt(project, "licenses", "license");
  if (licences.length === 0 || licences.some((l) => !textAt(l, "name") || !textAt(l, "url"))) problems.push("has no <license> with a name and a url, or one without them");
  const developers = childrenAt(project, "developers", "developer");
  if (developers.length === 0 || developers.some((d) => !textAt(d, "name"))) problems.push("has no <developer> with a name, or one without it");
  for (const field of ["connection", "developerConnection", "url"]) if (!textAt(project, "scm", field)) problems.push(`has no <${field}> in <scm>`);
  const managed = childrenAt(project, "dependencyManagement").length > 0;
  for (const dependency of childrenAt(project, "dependencies", "dependency")) {
    const name = `${textAt(dependency, "groupId")}:${textAt(dependency, "artifactId")}`;
    const wanted = textAt(dependency, "version");
    if (!wanted && !managed) problems.push(`names no version for its dependency ${name}`);
    if (wanted.endsWith("-SNAPSHOT")) problems.push(`depends on a SNAPSHOT version of ${name}`);
  }
  return problems;
}

/** The files a component must have: its POM, and beside anything but a POM its sources and javadoc. */
function componentProblems(component: Component, version: string): string[] {
  const base = `${component.artifact}-${version}`;
  const pom = component.files.get(`${base}.pom`);
  if (!pom) return [`${base}.pom is missing`];
  const text = pom.bytes.toString("utf8");
  const problems = pomProblems(text, component.group, component.artifact, version).map((p) => `${base}.pom ${p}`);
  if (problems.some((p) => p.includes("is not XML"))) return problems;
  const packaging = textAt(readXml(text), "packaging") || "jar";
  if (packaging !== "pom") {
    for (const name of [`${base}.${packaging}`, `${base}-sources.jar`, `${base}-javadoc.jar`]) {
      if (!component.files.has(name)) problems.push(`${name} is missing`);
    }
  }
  return problems;
}

/** The checksum files beside one file: the two Central needs are there, and each one is right. */
function checksumProblems(component: Component, name: string, bytes: Buffer): string[] {
  return CHECKSUMS.flatMap((kind) => {
    const file = component.files.get(`${name}.${kind}`);
    if (!file) return REQUIRED_CHECKSUMS.includes(kind) ? [`${name}.${kind} is missing`] : [];
    const wanted = createHash(kind).update(bytes).digest("hex");
    return file.bytes.toString("utf8").trim().toLowerCase() === wanted ? [] : [`${name}.${kind} is not the checksum of the file`];
  });
}

/** What is wrong with a signature, or null: `gpg --verify` read through its status lines. */
export function signatureProblem(status: string, exitCode: number, key: string): string | null {
  const lines = status.split("\n").filter((l) => l.startsWith("[GNUPG:] ")).map((l) => l.slice(9).split(" "));
  const has = (word: string) => lines.some((l) => l[0] === word);
  if (has("NO_PUBKEY")) return "is signed by a key that is not in your keyring";
  if (has("BADSIG")) return "is not the signature of the file";
  if (has("REVKEYSIG")) return "is made with a revoked key";
  if (has("EXPKEYSIG") || has("EXPSIG")) return "is made with an expired key, or has expired";
  const valid = lines.filter((l) => l[0] === "VALIDSIG");
  if (exitCode !== 0 || !has("GOODSIG") || valid.length !== 1) return "could not be verified by gpg";
  const [, signer, ...rest] = valid[0]!;
  const primary = rest.at(-1) ?? "";
  if (primary !== key) return `is made with the key ${primary}, not with ${key}`;
  // Central's GPG page: "Maven and Nexus Repository Manager can only verify against a primary key."
  if (signer !== primary) return "is made with a signing subkey, and Maven Central can only check the primary key";
  return null;
}

async function gpgProblem(request: BundleRequest, component: Component, name: string): Promise<string[]> {
  const file = component.files.get(name)!;
  const signature = component.files.get(`${name}.asc`);
  if (!signature) return [`${name}.asc is missing: the file is not signed`];
  const command = [request.gpg, "--batch", "--no-auto-key-retrieve", "--status-fd", "1", "--verify", signature.disk, file.disk];
  const ran = await run(command, { cwd: dirname(signature.disk) });
  const problem = signatureProblem(ran.stdout, ran.code, request.key);
  if (problem) return [`${name}.asc ${problem}`];
  // gpg read both from the disk again: what it checked must be what goes into the zip.
  const isSame = [file, signature].every((f) => readFileSync(f.disk).equals(f.bytes));
  return isSame ? [] : [`${name} changed while it was checked`];
}

/** The files Central is sent for one component: each file, its signature and its checksums. */
async function checkComponent(request: BundleRequest, component: Component): Promise<{ entries: ZipEntry[]; problems: string[] }> {
  const problems = componentProblems(component, request.version);
  const entries: ZipEntry[] = [];
  const isBeside = (name: string) => /\.(asc|md5|sha1|sha256|sha512)$/.test(name);
  for (const name of [...component.files.keys()].filter((n) => !isBeside(n)).sort()) {
    const { path, bytes } = component.files.get(name)!;
    if (bytes.length === 0) problems.push(`${name} is empty`);
    problems.push(...checksumProblems(component, name, bytes), ...(await gpgProblem(request, component, name)));
    entries.push({ path, bytes });
    for (const kind of ["asc", ...CHECKSUMS]) {
      const beside = component.files.get(`${name}.${kind}`);
      if (beside) entries.push({ path: beside.path, bytes: beside.bytes });
    }
  }
  for (const name of component.files.keys()) {
    const of = name.replace(/(\.(asc|md5|sha1|sha256|sha512))+$/, "");
    if (isBeside(name) && !component.files.has(of)) problems.push(`${name} stands beside no file`);
  }
  return { entries, problems: problems.map((p) => `${component.group}:${component.artifact}: ${p}`) };
}

export interface ZipEntry {
  path: string;
  bytes: Buffer;
}

/** The fixed fields a file's own header and the list at the end share. The date is 1980-01-01. */
function zipFields(entry: ZipEntry, packed: Buffer, method: number): Buffer {
  const fields = Buffer.alloc(26);
  fields.writeUInt16LE(20, 0);
  fields.writeUInt16LE(method, 4);
  fields.writeUInt16LE((1 << 5) | 1, 8);
  fields.writeUInt32LE(crc32(entry.bytes), 10);
  fields.writeUInt32LE(packed.length, 14);
  fields.writeUInt32LE(entry.bytes.length, 18);
  fields.writeUInt16LE(entry.path.length, 22);
  return fields;
}

/** A zip of `entries`; the same entries give the same bytes. */
export function makeZip(entries: ZipEntry[]): Buffer {
  const parts: Buffer[] = [];
  const list: Buffer[] = [];
  let at = 0;
  for (const entry of entries) {
    const small = deflateRawSync(entry.bytes);
    const packed = small.length < entry.bytes.length ? small : entry.bytes;
    const fields = zipFields(entry, packed, packed === small ? 8 : 0);
    const path = Buffer.from(entry.path, "ascii");
    const header = [Buffer.from("PK\x03\x04", "latin1"), fields, path, packed];
    const place = Buffer.alloc(14);
    place.writeUInt32LE(at, 10);
    list.push(Buffer.from("PK\x01\x02\x14\x00", "latin1"), fields, place, path);
    parts.push(...header);
    at += header.reduce((sum, b) => sum + b.length, 0);
    if (at > MAX_BUNDLE_BYTES) throw new Stop("the bundle is over 1 GB, the most Maven Central takes");
  }
  const end = Buffer.alloc(22);
  end.write("PK\x05\x06", "latin1");
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(list.reduce((sum, b) => sum + b.length, 0), 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...parts, ...list, end]);
}

/** Says which of our own artifacts a POM needs that are not in this bundle. */
function missingSiblings(components: Component[], version: string): string[] {
  const here = new Set(components.map((c) => `${c.group}:${c.artifact}`));
  const missing = new Set<string>();
  for (const component of components) {
    const pom = readXml(component.files.get(`${component.artifact}-${version}.pom`)!.bytes.toString("utf8"));
    for (const dependency of childrenAt(pom, "dependencies", "dependency")) {
      const group = textAt(dependency, "groupId");
      const name = `${group}:${textAt(dependency, "artifactId")}`;
      if (isInNamespace(group) && !here.has(name)) missing.add(`${name}:${textAt(dependency, "version")}`);
    }
  }
  return [...missing].sort();
}

/** Checks everything, then writes the zip; with one problem anywhere there is no zip. */
export async function makeBundle(request: BundleRequest): Promise<void> {
  const { out, version } = request;
  const components = readComponents(request.folders, version);
  const entries: ZipEntry[] = [];
  const problems: string[] = [];
  for (const component of components) {
    const checked = await checkComponent(request, component);
    entries.push(...checked.entries);
    problems.push(...checked.problems);
  }
  if (problems.length > 0) throw new Stop(`no bundle was written; ${problems.length} problems:\n${problems.map((p) => `  ${p}`).join("\n")}`);

  const zip = makeZip(entries);
  // Written beside its place first, so a stop in the middle leaves no half bundle.
  mkdirSync(dirname(request.zip), { recursive: true });
  writeFileSync(`${request.zip}.part`, zip);
  renameSync(`${request.zip}.part`, request.zip);
  for (const entry of entries) out(`${String(entry.bytes.length).padStart(11)}  ${entry.path}`);
  out("");
  for (const c of components) out(`${c.group}:${c.artifact}:${version}`);
  out(`Every file is signed by ${request.key}, every checksum is right and every POM has the fields Central asks for.`);
  for (const name of missingSiblings(components, version)) out(`Note: ${name} is needed by a POM here and is not in this bundle. It has to be on Maven Central already.`);
  out(`${request.zip}: ${entries.length} files, ${zip.length} bytes, SHA-256 ${createHash("sha256").update(zip).digest("hex")}`);
}
