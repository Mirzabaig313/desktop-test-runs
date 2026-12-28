import { macOS } from 'one/macos'

export function SortButton({ onPress }: { onPress: () => void }) {
  return <macOS.Button title="Sort by amount" onPress={onPress} />
}
