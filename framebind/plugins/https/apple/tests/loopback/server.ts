// The loopback tests' TLS server: Bun's `Bun.serve` on 127.0.0.1, a port the system picks, with
// the certificate and key the test made for this run. It prints `port=<n>` once it listens,
// `stall-seen` once `/stall` has its request and `slow-sent` once `/slow` has sent its first
// chunk. Run by `server.rs` from a temporary folder,
// never from the repository: `bun server.ts <cert.pem> <key.pem>`.

const [certPath, keyPath] = Bun.argv.slice(2);
const hits = new Map<string, number>();

function body(n: number): Uint8Array {
  return new Uint8Array(n).fill(0x61);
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
    case "/big":
      return new Response(body(Number(url.searchParams.get("n"))));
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

const server = Bun.serve({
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

console.log(`port=${server.port}`);
