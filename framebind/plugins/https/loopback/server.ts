// The loopback tests' TLS server: Bun's `Bun.serve` on 127.0.0.1, a port the system picks, with
// the certificate and key the test made for this run. It prints `port=<n>` once it listens,
// `stall-seen` once `/stall` has its request and `slow-sent` once `/slow` has sent its first
// chunk. Run by `server.rs`, for the tests of every half, from a temporary folder, never from the
// repository: `bun server.ts <cert.pem> <key.pem> <mode>`. The mode is `serve`;
// `dying`, a server that answers the first request of a connection and closes the connection with
// no answer at a later one, and prints `seen <method> <path> fresh|reused` for each; or `proxy`, a
// CONNECT proxy that prints each request's head as JSON and opens the tunnel, or refuses it for
// the port 1; or `tls-proxy`, the same behind the certificate; or `http2`, a server of HTTP/2 and
// HTTP/1.1 that prints `h2 <method> <path> <connection>` or `h1 <method> <path> <body length>` for
// each request, and resets any HTTP/2 request but a `GET` with `HTTP_1_1_REQUIRED` once it read it;
// or `raw`, a server that writes its answers by hand, ahead of any body it is sent, and then closes:
// bodies whole and cut short, `/flood`, 400 KiB of headers, `/early`, a 401, and an empty 200 to
// anything else.

import { constants, createSecureServer } from "node:http2";

const [certPath, keyPath, mode] = Bun.argv.slice(2);
const hits = new Map<string, number>();

function body(n: number): Uint8Array {
  return new Uint8Array(n).fill(0x61);
}

// A body of n bytes in chunks of up to 64 KiB, with no Content-Length. Each chunk is made when the
// client took the one before.
function chunked(n: number): Response {
  const piece = body(65536);
  let left = n;
  const stream = new ReadableStream({
    async pull(controller) {
      // With the whole body there at once, Bun names its length.
      await Bun.sleep(0);
      const now = Math.min(left, piece.length);
      if (now > 0) controller.enqueue(piece.subarray(0, now));
      left -= now;
      if (left === 0) controller.close();
    },
  });
  return new Response(stream, { headers: { "X-Kept": "kept-value" } });
}

function handle(request: Request, url: URL): Response | Promise<Response> {
  switch (url.pathname) {
    case "/hello":
      return new Response("hello", { headers: { "X-Kept": "kept-value" } });
    case "/echo":
      return request.arrayBuffer().then(
        (sent) =>
          new Response(sent, {
            headers: { "X-Auth": request.headers.get("authorization") ?? "none" },
          }),
      );
    case "/headers":
      return new Response(JSON.stringify([...request.headers]), {
        headers: { "Set-Cookie": "loopback=1; Path=/" },
      });
    case "/upload":
      return request.arrayBuffer().then(
        (sent) => new Response(`${sent.byteLength} ${request.headers.get("expect")}`),
      );
    case "/417":
      return new Response("no", { status: 417 });
    case "/407":
      return new Response("denied", {
        status: 407,
        headers: { "Proxy-Authenticate": 'Digest realm="r", nonce="n", Basic realm="r"' },
      });
    case "/redirect":
      return new Response("redirect-body", { status: 302, headers: { Location: "/hello" } });
    case "/auth":
      return new Response("denied", {
        status: 401,
        headers: { "WWW-Authenticate": 'Basic realm="loopback"' },
      });
    case "/bearer":
      return new Response("denied", {
        status: 401,
        headers: { "WWW-Authenticate": 'Bearer realm="loopback"' },
      });
    case "/count":
      return new Response(String(hits.get(url.searchParams.get("path") ?? "") ?? 0));
    case "/gzip":
      return new Response(Bun.gzipSync(body(65536)), { headers: { "Content-Encoding": "gzip" } });
    case "/big": {
      const length = Number(url.searchParams.get("n"));
      return url.searchParams.has("chunked") ? chunked(length) : new Response(body(length));
    }
    case "/stall":
      console.log("stall-seen");
      return new Promise<Response>(() => {});
    case "/slow": {
      const stream = new ReadableStream({
        start(controller) {
          controller.enqueue(body(1024));
          console.log("slow-sent");
        },
      });
      return new Response(stream);
    }
    default:
      return new Response("not found", { status: 404 });
  }
}

function serve() {
  return Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    // No idle bound of the server's own: the stalled cases end at the client's deadline.
    idleTimeout: 0,
    tls: { cert: Bun.file(certPath), key: Bun.file(keyPath) },
    fetch(request) {
      const url = new URL(request.url);
      hits.set(url.pathname, (hits.get(url.pathname) ?? 0) + 1);
      return handle(request, url);
    },
  });
}

function dying() {
  return Bun.listen<{ requests: number }>({
    hostname: "127.0.0.1",
    port: 0,
    tls: { cert: Bun.file(certPath), key: Bun.file(keyPath) },
    socket: {
      open(socket) {
        socket.data = { requests: 0 };
      },
      data(socket, bytes) {
        const line = bytes.toString().match(/^([A-Z]+ \S+) HTTP/);
        if (!line) return;
        const reused = socket.data.requests++ > 0;
        console.log(`seen ${line[1]} ${reused ? "reused" : "fresh"}`);
        if (reused) socket.end();
        else socket.write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
      },
    },
  });
}

type Tunnel = { up?: { write(b: Uint8Array): number; end(): void } };

function proxy(tls?: object) {
  return Bun.listen<Tunnel>({
    tls: tls as undefined,
    hostname: "127.0.0.1",
    port: 0,
    socket: {
      open(socket) {
        socket.data = {};
      },
      async data(socket, bytes) {
        if (socket.data.up) {
          socket.data.up.write(bytes);
          return;
        }
        const head = bytes.toString();
        console.log(JSON.stringify(head));
        const port = Number(head.match(/^CONNECT [^:]+:(\d+)/)?.[1]);
        if (port === 1) {
          socket.write("HTTP/1.1 407 No\r\nX-Kept: proxy\r\nContent-Length: 5\r\n\r\nproxy");
          return;
        }
        socket.data.up = await Bun.connect({
          hostname: "127.0.0.1",
          port,
          socket: {
            data(_, down) {
              socket.write(down);
            },
            close() {
              socket.end();
            },
          },
        });
        socket.write("HTTP/1.1 200 Connected\r\nX-Kept: proxy\r\nX-Proxy: proxy\r\n\r\n");
      },
      close(socket) {
        socket.data.up?.end();
      },
    },
  });
}

function tlsProxy() {
  return proxy({ cert: Bun.file(certPath), key: Bun.file(keyPath) });
}

async function http2() {
  const connections = new Map<unknown, number>();
  const server = createSecureServer({
    cert: await Bun.file(certPath).text(),
    key: await Bun.file(keyPath).text(),
    allowHTTP1: true,
  });
  server.on("session", (session) => connections.set(session, connections.size + 1));
  server.on("stream", (stream, headers) => {
    const [method, target] = [headers[":method"], headers[":path"] ?? ""];
    console.log(`h2 ${method} ${target} ${connections.get(stream.session)}`);
    stream.on("error", () => {});
    if (method !== "GET") {
      stream.resume();
      stream.on("end", () => stream.close(constants.NGHTTP2_HTTP_1_1_REQUIRED));
      return;
    }
    const url = new URL(target, "https://localhost");
    if (url.pathname === "/stall") return;
    stream.respond({ ":status": 200, "x-kept": "kept-value" });
    if (url.pathname === "/slow") stream.write(body(1024));
    else stream.end(Buffer.from(body(Number(url.searchParams.get("n") ?? 5))));
  });
  server.on("request", (request, response) => {
    if (request.httpVersion === "2.0") return;
    let length = 0;
    request.on("data", (chunk) => (length += chunk.length));
    request.on("end", () => {
      console.log(`h1 ${request.method} ${request.url} ${length}`);
      response.end("one");
    });
  });
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", listening));
  return { port: (server.address() as { port: number }).port };
}

function raw() {
  const ok = (headers: string, sent: string | Uint8Array) =>
    Buffer.concat([Buffer.from(`HTTP/1.1 200 OK\r\n${headers}\r\n\r\n`), Buffer.from(sent)]);
  const small = Bun.gzipSync(Buffer.from("{}"));
  // No two bytes in a row alike, so half of it packed is about half of it unpacked.
  const long = Bun.gzipSync(crypto.getRandomValues(new Uint8Array(20_000)));
  const packed = (body: Uint8Array) => `Content-Encoding: gzip\r\nContent-Length: ${body.length}`;
  const answers: Record<string, Uint8Array> = {
    "/short": ok("Content-Length: 10", "short"),
    "/chunked": ok("Transfer-Encoding: chunked", "5\r\nwhole\r\n0\r\n\r\n"),
    "/chunked-short": ok("Transfer-Encoding: chunked", "5\r\nshort\r\n"),
    "/gzip": ok(packed(small), small),
    "/gzip-short": ok(packed(long), long.subarray(0, long.length / 2)),
    "/br-short": ok("Content-Encoding: br\r\nContent-Length: 10", "short"),
    "/open": ok("Connection: close", "whole"),
    "/open-short": ok("Connection: close", "short"),
    "/flood": ok(`X-Flood: ${"a".repeat(1012)}\r\n`.repeat(400) + "X-End: 1", ""),
    "/early": Buffer.from("HTTP/1.1 401 Expired\r\nContent-Length: 2\r\n\r\nno"),
  };
  type Answering = {
    data: { rest: Uint8Array; isCut: boolean };
    write(b: Uint8Array): number;
    end(): void;
    terminate(): void;
  };
  // A socket takes as much as its buffer holds; the rest goes when it drains.
  function flush(socket: Answering) {
    if (socket.data.rest.length === 0) return;
    socket.data.rest = socket.data.rest.subarray(socket.write(socket.data.rest));
    if (socket.data.rest.length > 0) return;
    // Cut: the connection goes with no word of TLS that this is the end, once the bytes are there.
    if (socket.data.isCut) setTimeout(() => socket.terminate(), 200);
    else socket.end();
  }
  return Bun.listen<Answering["data"]>({
    hostname: "127.0.0.1",
    port: 0,
    tls: { cert: Bun.file(certPath), key: Bun.file(keyPath) },
    socket: {
      open(socket) {
        socket.data = { rest: new Uint8Array(), isCut: false };
      },
      data(socket, bytes) {
        const path = bytes.toString().match(/^[A-Z]+ (\S+) HTTP/)?.[1];
        if (!path) return;
        socket.data = {
          rest: answers[path] ?? ok("Content-Length: 0", ""),
          isCut: path === "/open-short",
        };
        flush(socket);
      },
      drain: flush,
    },
  });
}

const modes = { serve, dying, raw, proxy: () => proxy(), "tls-proxy": tlsProxy, http2 };
const server = await modes[mode as keyof typeof modes]();
console.log(`port=${server.port}`);
