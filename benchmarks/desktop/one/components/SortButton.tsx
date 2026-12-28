import * as UI from 'one/ui'

export function SortButton({ onPress }: { onPress: () => void }) {
  return <UI.Button onClick={onPress}>Sort by amount</UI.Button>
}
