// The server of the tests that count what arrives (`once.rs`), a TLS server on 127.0.0.1 and, where
// there is one, on ::1. `localhost` names ::1 first, and a Windows that has no fast fallback waits
// about half a second at a closed port of it for each connection:
// `bun server.ts <cert.pem> <key.pem> once`. It notes each request by its connection, and its path
// says what the connection does after:
//
//   /ok            answers and stays open
//   /last          answers, and closes when the next request comes, with no answer to that one
//   /closes?ms=<n> answers, and closes n ms later
//   /drops?ms=<n>  the same, with a reset
//   /408           answers a 408 and closes: a client may send the request again after one
//   /die-head, /die-half, /die-whole
//                  closes with no answer after the headers, half of the body or all of it
//   /log           answers what it noted since the last `/log`, a line each, and notes nothing of
//                  itself: `head <connection> <index> <method> <target>` for a request's headers,
//                  and `whole ...` once its whole body is there

const [certPath, keyPath] = Bun.argv.slice(2);

type State = {
  id: number;
  // The requests it had before the running one.
  index: number;
  head: Buffer;
  length: number;
  // What is still to come of the running request's body; -1 while its headers are.
  left: number;
  method: string;
  target: string;
  isLast: boolean;
  isDead: boolean;
  out: Uint8Array;
};
type Socket = {
  data: State;
  write(bytes: Uint8Array): number;
  end(): void;
  terminate(): void;
};

let connections = 0;
let log: string[] = [];

function note(what: string, { id, index, method, target }: State) {
  if (target !== "/log") log.push(`${what} ${id} ${index} ${method} ${target}`);
}

function flush(socket: Socket) {
  const { out } = socket.data;
  if (out.length > 0) socket.data.out = out.subarray(Math.max(0, socket.write(out)));
}

function die(socket: Socket) {
  socket.data.isDead = true;
  socket.end();
}

function answer(socket: Socket) {
  const state = socket.data;
  note("whole", state);
  state.index += 1;
  state.left = -1;
  const url = new URL(state.target, "https://localhost");
  if (url.pathname === "/die-whole") return die(socket);
  let body = "ok";
  if (url.pathname === "/log") {
    body = log.join("\n");
    log = [];
  }
  state.isLast = url.pathname === "/last";
  const bytes = Buffer.from(body);
  const isLate = url.pathname === "/408";
  const status = isLate ? "408 Request Timeout\r\nConnection: close" : "200 OK";
  const head = `HTTP/1.1 ${status}\r\nContent-Length: ${bytes.length}\r\n\r\n`;
  state.out = Buffer.concat([Buffer.from(head), bytes]);
  flush(socket);
  if (isLate) die(socket);
  const after = Number(url.searchParams.get("ms") ?? 0);
  if (url.pathname === "/closes") setTimeout(() => die(socket), after);
  if (url.pathname === "/drops") setTimeout(() => socket.terminate(), after);
}

function take(socket: Socket, bytes: Buffer) {
  const state = socket.data;
  if (state.isDead) return;
  if (state.left < 0) {
    state.head = Buffer.concat([state.head, bytes]);
    const end = state.head.indexOf("\r\n\r\n");
    if (end < 0) return;
    const text = state.head.subarray(0, end).toString();
    const rest = state.head.subarray(end + 4);
    state.head = Buffer.alloc(0);
    [state.method, state.target] = text.split(" ");
    state.length = Number(text.match(/\r\ncontent-length: *(\d+)/i)?.[1] ?? 0);
    state.left = state.length;
    note("head", state);
    if (state.isLast || state.target.startsWith("/die-head")) return die(socket);
    if (state.length === 0) return answer(socket);
    if (rest.length > 0) take(socket, rest);
    return;
  }
  state.left -= bytes.length;
  if (state.target.startsWith("/die-half") && state.left <= state.length / 2) return die(socket);
  if (state.left <= 0) answer(socket);
}

const listen = (hostname: string, port: number) => Bun.listen<State>({
  hostname,
  port,
  tls: { cert: Bun.file(certPath), key: Bun.file(keyPath) },
  socket: {
    open(socket) {
      connections += 1;
      socket.data = {
        id: connections,
        index: 0,
        head: Buffer.alloc(0),
        length: 0,
        left: -1,
        method: "",
        target: "",
        isLast: false,
        isDead: false,
        out: new Uint8Array(),
      };
    },
    data(socket, bytes) {
      take(socket as unknown as Socket, Buffer.from(bytes));
    },
    drain(socket) {
      flush(socket as unknown as Socket);
    },
    error() {},
  },
});
const { port } = listen("127.0.0.1", 0);
try {
  listen("::1", port);
} catch {
  // No IPv6 here, or the port is taken there.
}
console.log(`port=${port}`);
