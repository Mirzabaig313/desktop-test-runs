// Tests of scripts/lab-https-server.ts (the lab's HTTPS measure server) on a free port, with a
// throwaway certificate made here and deleted after, and a picture folder made here that holds a
// symbolic link. The refusals go over a raw TLS socket: fetch and URL tidy `..` and `//` before a
// request leaves, so they would never reach the server's check. Run:
//   bun test scripts/lab-https-server.test.ts
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { connect } from "node:tls";
import { DESKTOP_IMAGES, GALLERY_IMAGES, LARGE_BYTES, SMALL_BYTES, patternBody, pictureFiles, readRegularFile, startLabServer, type LabServer } from "./lab-https-server.ts";

let scratch = "";
let cert = "";
let key = "";
let images = "";
let desktop = "";
let server: LabServer;
const logged: string[] = [];

beforeAll(() => {
  scratch = mkdtempSync(join(tmpdir(), "lab-https-server-test-"));
  cert = join(scratch, "cert.pem");
  key = join(scratch, "key.pem");
  const made = Bun.spawnSync(
    ["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-noenc", "-days", "1", "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost", "-addext", "basicConstraints=critical,CA:FALSE", "-addext", "extendedKeyUsage=serverAuth", "-addext", "keyUsage=critical,digitalSignature", "-keyout", key, "-out", cert],
    { stderr: "pipe" },
  );
  if (made.exitCode !== 0) throw new Error(`openssl failed: ${made.stderr}`);
  chmodSync(key, 0o600);
  images = join(scratch, "images");
  mkdirSync(images);
  copyFileSync(join(GALLERY_IMAGES, "leaf.jpg"), join(images, "leaf.jpg"));
  copyFileSync(join(GALLERY_IMAGES, "puppy.png"), join(images, "puppy.png"));
  desktop = join(scratch, "desktop");
  mkdirSync(desktop);
  copyFileSync(join(DESKTOP_IMAGES, "mountain-lake.jpg"), join(desktop, "mountain-lake.jpg"));
  writeFileSync(join(scratch, "outside.jpg"), "outside the folder");
  symlinkSync(join(scratch, "outside.jpg"), join(images, "link.jpg"));
  mkdirSync(join(images, "folder.jpg"));
  server = startLabServer({ cert, key, images: [images, desktop], port: 0, log: (line) => logged.push(line) });
});

afterAll(() => {
  server?.stop();
  rmSync(scratch, { recursive: true, force: true });
});

/** One raw request over TLS, trusting the test's certificate: the status and the whole answer. */
function raw(requestLine: string, headers = "", host = "localhost"): Promise<{ status: number; head: string; body: Buffer }> {
  return new Promise((resolve, reject) => {
    const socket = connect({ host: "127.0.0.1", port: server.port, servername: "localhost", ca: readFileSync(cert) }, () => {
      socket.write(`${requestLine}\r\nHost: ${host}\r\nConnection: close\r\n${headers}\r\n`);
    });
    const chunks: Buffer[] = [];
    socket.on("data", (c: Buffer) => chunks.push(c));
    socket.on("error", reject);
    socket.on("end", () => {
      const all = Buffer.concat(chunks);
      const split = all.indexOf("\r\n\r\n");
      const head = all.subarray(0, split).toString("latin1");
      resolve({ status: Number(head.split(" ")[1]), head, body: all.subarray(split + 4) });
    });
  });
}

function contentLength(head: string): number {
  const m = /\r\ncontent-length: *(\d+)/i.exec(head);
  return m ? Number(m[1]) : -1;
}

describe("the measure routes", () => {
  for (const [path, size] of [["/1mib", SMALL_BYTES], ["/32mib", LARGE_BYTES]] as const) {
    test(`GET ${path} answers ${size} bytes of the fixed pattern with its Content-Length`, async () => {
      const r = await raw(`GET ${path} HTTP/1.1`);
      expect(r.status).toBe(200);
      expect(contentLength(r.head)).toBe(size);
      expect(r.body.length).toBe(size);
      expect(r.body.equals(patternBody(size))).toBe(true);
    });
  }

  test("the pattern is fixed and not all one byte", () => {
    const body = patternBody(SMALL_BYTES);
    expect(SMALL_BYTES).toBe(1 << 20);
    expect(LARGE_BYTES).toBe(32 << 20);
    expect([body[0], body[1], body[255], body[256]]).toEqual([0, 1, 255, 0]);
  });
});

describe("the picture route", () => {
  for (const name of ["leaf.jpg", "puppy.png"]) {
    test(`GET /images/${name} answers the file with its Content-Length and type`, async () => {
      const r = await raw(`GET /images/${name} HTTP/1.1`);
      const file = readFileSync(join(images, name));
      expect(r.status).toBe(200);
      expect(contentLength(r.head)).toBe(file.length);
      expect(r.body.equals(file)).toBe(true);
      expect(r.head.toLowerCase()).toContain(name.endsWith(".png") ? "content-type: image/png" : "content-type: image/jpeg");
    });
  }

  test("GET /images/mountain-lake.jpg answers the desktop gallery's copy", async () => {
    const r = await raw("GET /images/mountain-lake.jpg HTTP/1.1");
    expect(r.status).toBe(200);
    expect(r.body.equals(readFileSync(join(desktop, "mountain-lake.jpg")))).toBe(true);
  });

  test("the desktop's folder holds four photos, none under a name of the gallery's folder", () => {
    const names = [...pictureFiles(DESKTOP_IMAGES).keys()];
    expect(names.length).toBe(4);
    expect(names.filter((name) => pictureFiles(GALLERY_IMAGES).has(name))).toEqual([]);
  });

  test("the gallery's folder holds the 36 photos, and only pictures are served from it", () => {
    const names = pictureFiles(GALLERY_IMAGES);
    expect(names.size).toBe(36);
    expect(names.has("SOURCES.txt")).toBe(false);
    expect(names.has("mountain-lake.heic")).toBe(true);
    expect(readdirSync(GALLERY_IMAGES).length).toBe(37);
  });

  const refusals: [string, string][] = [
    ["a missing file", "GET /images/missing.jpg HTTP/1.1"],
    ["a climb out of the folder", "GET /images/../outside.jpg HTTP/1.1"],
    ["an encoded climb", "GET /images/%2e%2e/outside.jpg HTTP/1.1"],
    ["an encoded slash", "GET /images/..%2Foutside.jpg HTTP/1.1"],
    ["an absolute path", "GET //etc/passwd HTTP/1.1"],
    ["an absolute path in the folder", "GET /images//etc/passwd HTTP/1.1"],
    ["a symbolic link", "GET /images/link.jpg HTTP/1.1"],
    ["a folder", "GET /images/folder.jpg HTTP/1.1"],
    ["a file that is not a picture", "GET /images/SOURCES.txt HTTP/1.1"],
    ["the folder itself", "GET /images/ HTTP/1.1"],
    ["a query", "GET /images/leaf.jpg?x=1 HTTP/1.1"],
    ["another route", "GET /2mib HTTP/1.1"],
  ];
  for (const [what, line] of refusals) {
    test(`refuses ${what} with a 404 and no file`, async () => {
      const r = await raw(line);
      expect(r.status).toBe(404);
      expect(contentLength(r.head)).toBe(0);
      expect(r.body.length).toBe(0);
    });
  }

  test("refuses a Host that makes no address with an empty 400, logged like any other", async () => {
    logged.length = 0;
    const r = await raw("GET /images/leaf.jpg HTTP/1.1", "", "a b[");
    expect(r.status).toBe(400);
    expect(contentLength(r.head)).toBe(0);
    expect(r.body.length).toBe(0);
    expect(logged).toEqual(["400 GET (bad address)"]);
  });

  test("a climb inside the server's own paths reaches only what those paths serve", async () => {
    // Bun resolves the dots before the server sees the path.
    const r = await raw("GET /images/x/%2e%2e/leaf.jpg HTTP/1.1");
    expect(r.status).toBe(200);
    expect(r.body.equals(readFileSync(join(images, "leaf.jpg")))).toBe(true);
  });

  for (const method of ["POST", "PUT", "DELETE", "HEAD", "OPTIONS"]) {
    for (const path of ["/images/leaf.jpg", "/1mib"]) {
      test(`refuses ${method} ${path} with a 405`, async () => {
        const r = await raw(`${method} ${path} HTTP/1.1`, method === "POST" || method === "PUT" ? "Content-Length: 0\r\n" : "");
        expect(r.status).toBe(405);
        expect(r.head.toLowerCase()).toContain("allow: get");
      });
    }
  }
});

describe("the log", () => {
  test("holds the status and the path only, never a header or a body", async () => {
    logged.length = 0;
    await raw("GET /images/leaf.jpg HTTP/1.1", "Authorization: secret-token\r\nX-Note: header-value\r\n");
    await raw("POST /1mib HTTP/1.1", "Content-Length: 9\r\n");
    expect(logged).toEqual(["200 GET /images/leaf.jpg", "405 POST /1mib"]);
    expect(logged.join("\n")).not.toContain("secret-token");
    expect(logged.join("\n")).not.toContain("header-value");
  });

  test("keeps a hostile path to printable characters and a bounded length", async () => {
    logged.length = 0;
    await raw(`GET /images/${"a".repeat(500)}%0Aforged HTTP/1.1`);
    expect(logged.length).toBe(1);
    expect(logged[0]).not.toContain("\n");
    expect(logged[0].length).toBeLessThanOrEqual(220);
  });
});

describe("the files read at the start", () => {
  test("a link is refused by the open itself, not by a look before it", () => {
    expect(() => readRegularFile(join(images, "link.jpg"))).toThrow("ELOOP");
    expect(() => readRegularFile(join(images, "folder.jpg"))).toThrow("not a regular file");
    expect(readRegularFile(join(images, "leaf.jpg")).equals(readFileSync(join(images, "leaf.jpg")))).toBe(true);
  });
});

describe("the key file", () => {
  test("a key others can read is refused before the server starts", () => {
    const loose = join(scratch, "loose-key.pem");
    copyFileSync(key, loose);
    chmodSync(loose, 0o644);
    expect(() => startLabServer({ cert, key: loose, images: [images], port: 0, log: () => {} })).toThrow("mode 600");
  });
});
