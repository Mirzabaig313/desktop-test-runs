// The HTTPS server of compare.sh's measurements, on 127.0.0.1:8443. A phone reaches it through `adb
// reverse tcp:8443 tcp:8443`.
//   GET /1mib, GET /32mib    1 MiB and 32 MiB of a fixed byte pattern
//   GET /images/<file>       a photo of the gallery's or the desktop gallery's assets/images/
//
// Another path is a 404, another method a 405 and a Host that makes no address a 400, each with an
// empty body. The pictures are read into memory at the start and served by exact name, so no
// request opens a file. Bun resolves `.` and `..` (`%2e` too) before the server sees the path. The
// log holds a request's status, method and path, never a header or a body.
//
// Usage: bun scripts/lab-https-server.ts <cert.pem> <key.pem>
// The certificate is a throwaway one. A key file that others can read is refused:
//   openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -noenc -days 1 \
//     -subj /CN=localhost -addext subjectAltName=DNS:localhost \
//     -addext basicConstraints=critical,CA:FALSE -addext extendedKeyUsage=serverAuth \
//     -addext keyUsage=critical,digitalSignature -keyout <key> -out <cert>
import { closeSync, constants, fstatSync, lstatSync, openSync, readFileSync, readdirSync } from "node:fs";
import { extname, join } from "node:path";

/** The desktop gallery's HEIF photos. */
export const DESKTOP_IMAGES = join(import.meta.dir, "../crates/framebind-gallery-desktop/assets/images");
export const GALLERY_IMAGES = join(import.meta.dir, "../android/gallery/src/main/assets/images");

export const SMALL_BYTES = 1 << 20;
export const LARGE_BYTES = 32 << 20;

const HOST = "127.0.0.1";
const PORT = 8443;
/** In characters. */
const MAX_LOGGED_PATH = 200;

const TYPES: Record<string, string> = {
  ".jpg": "image/jpeg",
  ".png": "image/png",
  ".webp": "image/webp",
  ".heic": "image/heic",
};

/** Byte i is i mod 256. */
export function patternBody(size: number): Uint8Array {
  const body = new Uint8Array(size);
  for (let i = 0; i < size; i++) body[i] = i & 0xff;
  return body;
}

/** Reads a regular file through one open that follows no link. */
export function readRegularFile(file: string): Buffer {
  const fd = openSync(file, constants.O_RDONLY | constants.O_NOFOLLOW);
  try {
    if (!fstatSync(fd).isFile()) throw new Error("not a regular file");
    return readFileSync(fd);
  } finally {
    closeSync(fd);
  }
}

/** Reads the key and refuses one that others can read, through one open. */
function readKey(file: string): string {
  const fd = openSync(file, constants.O_RDONLY);
  try {
    if ((fstatSync(fd).mode & 0o077) !== 0) {
      throw new Error("the key file must be mode 600: others can read it");
    }
    return readFileSync(fd, "utf8");
  } finally {
    closeSync(fd);
  }
}

/** The regular picture files of `folder` by name. No links. */
export function pictureFiles(folder: string): Map<string, Uint8Array> {
  const files = new Map<string, Uint8Array>();
  for (const name of readdirSync(folder)) {
    if (!(extname(name) in TYPES) || !/^[a-z0-9][a-z0-9.-]*$/.test(name)) continue;
    const file = join(folder, name);
    if (!lstatSync(file).isFile()) continue;
    files.set(name, readRegularFile(file));
  }
  return files;
}

export type LabServer = { port: number; stop: () => void };

export type LabOptions = {
  cert: string;
  key: string;
  /** No two folders may hold a file of one name. */
  images: string[];
  port: number;
  log: (line: string) => void;
};

function loggedPath(path: string): string {
  return path.replace(/[^\x21-\x7e]/g, "?").slice(0, MAX_LOGGED_PATH);
}

/** Port 0 takes a free port. */
export function startLabServer(options: LabOptions): LabServer {
  const key = readKey(options.key);
  const routes = new Map<string, { body: Uint8Array; type: string }>([
    ["/1mib", { body: patternBody(SMALL_BYTES), type: "application/octet-stream" }],
    ["/32mib", { body: patternBody(LARGE_BYTES), type: "application/octet-stream" }],
  ]);
  for (const [name, body] of options.images.flatMap((folder) => [...pictureFiles(folder)])) {
    routes.set(`/images/${name}`, { body, type: TYPES[extname(name)] });
  }
  const server = Bun.serve({
    hostname: HOST,
    port: options.port,
    tls: { cert: readFileSync(options.cert, "utf8"), key },
    fetch(req) {
      const url = URL.parse(req.url);
      if (url === null) {
        options.log(`400 ${req.method} (bad address)`);
        return new Response(null, { status: 400, headers: { "Content-Length": "0" } });
      }
      const route = url.search === "" ? routes.get(url.pathname) : undefined;
      let response: Response;
      if (req.method !== "GET") {
        response = new Response(null, { status: 405, headers: { Allow: "GET", "Content-Length": "0" } });
      } else if (route === undefined) {
        response = new Response(null, { status: 404, headers: { "Content-Length": "0" } });
      } else {
        response = new Response(route.body, {
          headers: { "Content-Type": route.type, "Content-Length": String(route.body.length), "Cache-Control": "no-store" },
        });
      }
      options.log(`${response.status} ${req.method} ${loggedPath(url.pathname)}`);
      return response;
    },
  });
  return { port: server.port ?? options.port, stop: () => server.stop(true) };
}

if (import.meta.main) {
  const [cert, key] = Bun.argv.slice(2);
  if (!cert || !key || Bun.argv.length !== 4) {
    console.error("usage: bun scripts/lab-https-server.ts <cert.pem> <key.pem>");
    process.exit(64);
  }
  startLabServer({ cert, key, images: [GALLERY_IMAGES, DESKTOP_IMAGES], port: PORT, log: (line) => console.log(line) });
  console.log(`listening on https://localhost:${PORT}`);
}
