// Off the Mac (the headless tests) there are no arguments: the app opens at rest and does not run a scenario.
export const launchArguments: readonly string[] = []

export function writeLine(text: string): void {
  console.log(text)
}

export function useQuit(): () => void {
  return () => {}
}
