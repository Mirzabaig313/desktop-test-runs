import { useWindow } from 'one/desktop'
import { FileHandle, ProcessInfo } from 'one/macos/Foundation'

export const launchArguments: readonly string[] = ProcessInfo.processInfo.arguments.slice(1)

// `console.log` of a release app does not go to standard output, so the marks use Foundation's handle, unbuffered.
export function writeLine(text: string): void {
  FileHandle.standardOutput.write(new TextEncoder().encode(`${text}\n`).slice().buffer)
}

// Closing the only window ends the app (`lastWindowClosed` in routes/_desktop.ts). `quitApp()` from a timer hangs in
// One 3.27.1: AppKit waits for an answer that comes from a promise on the same, blocked thread.
export function useQuit(): () => void {
  const window = useWindow()
  return () => void window.close()
}
