import { launchArguments } from './launch'

export type ScenarioName = 'rest' | 'scroll' | 'sort' | 'search' | 'live'

const NAMES: readonly string[] = ['rest', 'scroll', 'sort', 'search', 'live']

function option(name: string): string | undefined {
  const at = launchArguments.indexOf(name)
  return at < 0 ? undefined : launchArguments[at + 1]
}

const run = option('--run')

export const options = {
  rows: Number(option('--rows') ?? 1000),
  everyRow: option('--table') === 'all',
  run: run && NAMES.includes(run) ? (run as ScenarioName) : undefined,
}
