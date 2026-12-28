import { writeLine } from './launch'
import type { ScenarioName } from './options'

export type Steps = {
  scrollBy(points: number): void
  toggleSort(): void
  search(text: string): void
  tick(): void
  quit(): void
}

/** Runs one scenario of SPEC.md one second from now, writes the marks and leaves one second after `end`. */
export function runScenario(name: ScenarioName, steps: Steps): void {
  setTimeout(() => begin(name, steps), 1000)
}

function begin(name: ScenarioName, steps: Steps): void {
  writeLine('begin')
  switch (name) {
    case 'rest':
      setTimeout(() => end(steps), 10_000)
      break
    case 'scroll':
      repeat(steps, 625, 16, (step) => steps.scrollBy(step < 313 ? 24 : -24))
      break
    case 'sort':
      repeat(steps, 20, 250, () => steps.toggleSort())
      break
    case 'search':
      repeat(steps, 20, 250, (step) => steps.search(step % 2 === 0 ? 'ada' : ''))
      break
    case 'live':
      repeat(steps, 100, 100, () => steps.tick())
      break
  }
}

/** Calls `act` at fixed times from now, so that a slow step does not move the later ones. */
function repeat(steps: Steps, count: number, milliseconds: number, act: (step: number) => void): void {
  const start = performance.now()
  const next = (step: number) => {
    if (step === count) return end(steps)
    const due = start + milliseconds * (step + 1)
    setTimeout(() => {
      act(step)
      next(step + 1)
    }, Math.max(0, due - performance.now()))
  }
  next(0)
}

function end(steps: Steps): void {
  writeLine('end')
  setTimeout(steps.quit, 1000)
}
