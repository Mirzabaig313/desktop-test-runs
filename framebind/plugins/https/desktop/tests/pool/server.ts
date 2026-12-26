// The probe's TLS server on 127.0.0.1: `bun server.ts <cert.pem> <key.pem>`. It counts every request
// by its connection and closes a connection at a named point of a request.
//
// Commands on its standard input, one a line:
//   new        listens on one more port and prints `port <n>`: WinHTTP keeps connections by port, so a
//              new port starts with none
//   fin, hard  closes every connection, with TLS's and TCP's own end or at once; then `done`
//   mark <x>   prints `mark <x>`: every line before it was printed before the command came
//
// It prints, for request number <i> (from 0) on connection <c>:
//   head <c> <i> <method> <path>    its headers are here
//   whole <c> <i> <method> <path>   its whole body is here too
//   close <c>
//
// Paths: `/ok` answers 2 bytes, `/big?n=<bytes>` that many. `/die-head`, `/die-half` and `/die-whole`
// close the connection with no answer after the headers, after half of the body and after all of it.

const [certPath, keyPath] = Bun.argv.slice(2);

type State = {
  id: number;
  requests: number;
  head: Buffer;
  // The bytes of the running request's body that are still to come; -1 while its headers are.
  left: number;
  length: number;
  method: string;
  path: string;
  out: Uint8Array;
  // Closed from here: what still comes in is not read.
  isDead: boolean;
};
type Socket = {
  data: State;
  write(bytes: Uint8Array): number;
  end(): void;
  terminate(): void;
};

let connections = 0;
const open = new Set<Socket>();
const say = (line: string) => console.log(line);

function flush(socket: Socket) {
  const { out } = socket.data;
  if (out.length > 0) socket.data.out = out.subarray(Math.max(0, socket.write(out)));
}

function die(socket: Socket) {
  socket.data.isDead = true;
  socket.end();
}

function answer(socket: Socket) {
  const { id, path, method } = socket.data;
  say(`whole ${id} ${socket.data.requests} ${method} ${path}`);
  socket.data.requests += 1;
  socket.data.left = -1;
  if (path === "/die-whole") return die(socket);
  const length = path.startsWith("/big") ? Number(path.split("n=")[1]) : 2;
  const head = `HTTP/1.1 200 OK\r\nContent-Length: ${length}\r\n\r\n`;
  socket.data.out = Buffer.concat([Buffer.from(head), Buffer.alloc(length, 0x61)]);
  flush(socket);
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
    [state.method, state.path] = text.split(" ");
    state.length = Number(text.match(/\r\ncontent-length: *(\d+)/i)?.[1] ?? 0);
    state.left = state.length;
    say(`head ${state.id} ${state.requests} ${state.method} ${state.path}`);
    if (state.path === "/die-head") return die(socket);
    if (state.length === 0) return answer(socket);
    if (rest.length > 0) take(socket, rest);
    return;
  }
  state.left -= bytes.length;
  if (state.path === "/die-half" && state.left <= state.length / 2) return die(socket);
  if (state.left <= 0) answer(socket);
}

function listen() {
  const server = Bun.listen<State>({
    hostname: "127.0.0.1",
    port: 0,
    tls: { cert: Bun.file(certPath), key: Bun.file(keyPath) },
    socket: {
      open(socket) {
        connections += 1;
        socket.data = {
          id: connections,
          requests: 0,
          head: Buffer.alloc(0),
          left: -1,
          length: 0,
          method: "",
          path: "",
          out: new Uint8Array(),
          isDead: false,
        };
        open.add(socket as unknown as Socket);
      },
      data(socket, bytes) {
        take(socket as unknown as Socket, Buffer.from(bytes));
      },
      drain(socket) {
        flush(socket as unknown as Socket);
      },
      close(socket) {
        open.delete(socket as unknown as Socket);
        say(`close ${socket.data.id}`);
      },
      error() {},
    },
  });
  say(`port ${server.port}`);
}

for await (const line of console) {
  const command = line.trim();
  if (command === "new") listen();
  else if (command.startsWith("mark ")) say(command);
  else if (command === "fin" || command === "hard") {
    for (const socket of [...open]) {
      if (command === "fin") socket.end();
      else socket.terminate();
    }
    say("done");
  }
}
