import { style } from 'one'
import { memo } from 'react'

const chart = style({
  display: 'flex',
  alignItems: 'flex-end',
  gap: 6,
  height: 160,
  flexShrink: 0,
  boxSizing: 'border-box',
  paddingBlock: 12,
  paddingInline: 16,
})
const column = style({ flex: 1, borderRadius: 3, backgroundColor: '#0a60d0' })

export const BarChart = memo(function BarChart({ bars }: { bars: readonly number[] }) {
  return (
    <div {...style(chart)}>
      {bars.map((percent, bar) => (
        <Bar key={bar} percent={percent} />
      ))}
    </div>
  )
})

const Bar = memo(function Bar({ percent }: { percent: number }) {
  return <div {...style(column)} style={{ height: `${percent}%` }} />
})
