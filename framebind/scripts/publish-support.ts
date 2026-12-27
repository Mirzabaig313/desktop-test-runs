// What scripts/publish-crates.ts and scripts/publish-central.ts share: the two kinds of expected
// failure, text from outside made safe to print, questions on the terminal, and running a program.
// Tests: bun test scripts/publish-crates.test.ts scripts/publish-central.test.ts
import { closeSync, openSync, readSync, writeSync } from "node:fs";

/** An expected failure: its message is a sentence for the person at the terminal. Exit code 1. */
export class Stop extends Error {}

/** A command line the tool does not take. Its message never repeats an argument. Exit code 64. */
export class UsageError extends Error {}

/** The clock a tool reads and waits on; a test passes one of its own. */
export interface Clock {
  now(): number;
  sleep(ms: number): Promise<void>;
}

export const systemClock: Clock = { now: () => Date.now(), sleep: (ms) => Bun.sleep(ms) };

/** `text` without the control characters that move a terminal's cursor or change its colours. */
export function printable(text: string): string {
  // eslint-disable-next-line no-control-regex
  return text.replace(/\u001b\[[0-9;?]*[ -/]*[@-~]/g, "").replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, "");
}

/** `2026-12-31 14:05` in the machine's own time zone. */
export function localTime(ms: number): string {
  const d = new Date(ms);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`;
}

/** Asks on the terminal itself, so piped input can never answer. */
export function askTerminal(question: string): string {
  let fd: number;
  try {
    fd = openSync("/dev/tty", "r+");
  } catch {
    throw new Stop("this step asks for a typed answer and there is no terminal; run it in a terminal window");
  }
  try {
    writeSync(fd, question);
    const bytes: number[] = [];
    const one = new Uint8Array(1);
    while (bytes.length < 1000 && readSync(fd, one, 0, 1, null) === 1 && one[0] !== 10) bytes.push(one[0]!);
    return Buffer.from(bytes).toString("utf8").trim();
  } finally {
    closeSync(fd);
  }
}

/** How a program ended and what it printed. */
export interface Ran {
  code: number;
  stdout: string;
  /** Standard output and error together, in the order read. */
  output: string;
}

/**
 * Runs a program and keeps what it prints; `showLine` also gets each line as it comes. `without` names
 * environment variables the program does not get.
 */
export async function run(command: string[], options: { cwd: string; showLine?: (line: string) => void; without?: string[] }): Promise<Ran> {
  const env = { ...process.env };
  for (const name of options.without ?? []) delete env[name];
  let child;
  try {
    child = Bun.spawn(command, { cwd: options.cwd, env, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  } catch {
    throw new Stop(`${command[0]} could not be started; is it installed and on the PATH?`);
  }
  const pieces: string[] = [];
  let stdout = "";
  const read = async (stream: ReadableStream<Uint8Array>, isStdout: boolean) => {
    const decoder = new TextDecoder();
    let begun = "";
    for await (const chunk of stream) {
      const text = decoder.decode(chunk, { stream: true });
      pieces.push(text);
      if (isStdout) stdout += text;
      const lines = (begun + text).split("\n");
      begun = lines.pop()!;
      for (const line of lines) options.showLine?.(line);
    }
    if (begun) options.showLine?.(begun);
  };
  await Promise.all([read(child.stdout, true), read(child.stderr, false)]);
  return { code: await child.exited, stdout, output: pieces.join("") };
}
