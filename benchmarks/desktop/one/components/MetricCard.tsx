import { style } from 'one'
import { memo } from 'react'

const card = style({
  display: 'flex',
  flexDirection: 'column',
  justifyContent: 'center',
  gap: 4,
  flex: 1,
  border: '1px solid #dcdce0',
  borderRadius: 8,
  paddingInline: 14,
})
const caption = style({ color: '#6e6e73' })
const number = style({ fontSize: 22, lineHeight: '28px', fontWeight: 600 })

export const MetricCard = memo(function MetricCard({ label, value }: { label: string; value: string }) {
  return (
    <div {...style(card)}>
      <span {...style(caption)}>{label}</span>
      <span {...style(number)}>{value}</span>
    </div>
  )
})
