import { style } from 'one'
import * as UI from 'one/ui'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useQuit, writeLine } from '../lib/launch'
import { createLive, tick } from '../lib/live'
import { options } from '../lib/options'
import { createOrders, dollars, selectOrders } from '../lib/orders'
import { runScenario } from '../lib/scenario'
import { BarChart } from './BarChart'
import { MetricCard } from './MetricCard'
import { OrdersTable, type TableHandle } from './OrdersTable'
import { SortButton } from './SortButton'

const page = style({
  display: 'flex',
  height: '100vh',
  colorScheme: 'light',
  backgroundColor: '#fff',
  color: '#1d1d1f',
  fontFamily: 'system-ui',
  fontSize: 13,
})
const sidebar = style({
  display: 'flex',
  flexDirection: 'column',
  gap: 4,
  width: 200,
  flexShrink: 0,
  boxSizing: 'border-box',
  padding: 12,
  backgroundColor: '#f2f2f5',
})
const link = style({ paddingBlock: 6, paddingInline: 10, borderRadius: 6 })
const chosen = style({ backgroundColor: '#0a60d0', color: '#fff' })
const content = style({ display: 'flex', flexDirection: 'column', flex: 1, minWidth: 0 })
const topBar = style({
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'space-between',
  height: 48,
  flexShrink: 0,
  boxSizing: 'border-box',
  paddingInline: 16,
})
const search = {
  width: 280,
  height: 28,
  boxSizing: 'border-box',
  paddingInline: 8,
  border: '1px solid #c7c7cc',
  borderRadius: 6,
  fontSize: 13,
} satisfies One.CSSProperties
const cards = style({ display: 'flex', gap: 12, height: 88, flexShrink: 0, paddingInline: 16 })

const count = (value: number) => String(value).replace(/\B(?=(\d{3})+$)/g, ',')

export default function Dashboard() {
  const [orders] = useState(() => createOrders(options.rows))
  const [query, setQuery] = useState('')
  const [byAmount, setByAmount] = useState(false)
  const [live, setLive] = useState(() => createLive(orders))
  const quit = useRef(useQuit())
  const table = useRef<TableHandle>(null)
  const visible = useMemo(() => selectOrders(orders, query, byAmount), [orders, query, byAmount])
  const toggleSort = useCallback(() => setByAmount((current) => !current), [])

  useEffect(() => {
    // The next frame's callback: the frame with this content has been handed to the system by then.
    const frame = requestAnimationFrame(() => {
      writeLine('first-frame')
      if (!options.run) return
      let y = 0
      runScenario(options.run, {
        scrollBy: (points) => table.current?.scrollTo((y += points)),
        toggleSort,
        search: setQuery,
        tick: () => setLive(tick),
        quit: quit.current,
      })
    })
    return () => cancelAnimationFrame(frame)
  }, [toggleSort])

  return (
    <main {...style(page)}>
      <nav {...style(sidebar)}>
        <span {...style(link, chosen)}>Overview</span>
        <span {...style(link)}>Orders</span>
        <span {...style(link)}>Messages</span>
      </nav>
      <section {...style(content)}>
        <header {...style(topBar)}>
          <UI.Input
            aria-label="Search orders"
            placeholder="Search orders"
            value={query}
            onValueChange={(next) => setQuery(next)}
            style={search}
          />
          <SortButton onPress={toggleSort} />
        </header>
        <div {...style(cards)}>
          <MetricCard label="Orders" value={count(live.orders)} />
          <MetricCard label="Revenue" value={dollars(live.revenue)} />
          <MetricCard label="Customers" value={count(live.customers)} />
          <MetricCard label="Refunds" value={count(live.refunds)} />
        </div>
        <BarChart bars={live.bars} />
        <OrdersTable ref={table} orders={visible} everyRow={options.everyRow} />
      </section>
    </main>
  )
}
