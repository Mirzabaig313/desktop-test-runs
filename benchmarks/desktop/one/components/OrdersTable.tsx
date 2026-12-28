import { style, type VirtualListHandle } from 'one'
import * as UI from 'one/ui'
import { memo, useImperativeHandle, useRef, type ComponentRef, type Ref } from 'react'
import { dollars, orderId, type Order } from '../lib/orders'

export type TableHandle = { scrollTo(y: number): void }

const table = style({ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 })
const rows = { flex: 1, minHeight: 0 } satisfies One.CSSProperties
const line = style({
  display: 'flex',
  alignItems: 'center',
  height: 32,
  flexShrink: 0,
  boxSizing: 'border-box',
  paddingInline: 16,
})
const header = style({ borderBottom: '1px solid #dcdce0', color: '#6e6e73', fontWeight: 600 })
const id = style({ width: 110, flexShrink: 0 })
const customer = style({ flex: 1 })
const city = style({ width: 160, flexShrink: 0 })
const status = style({ width: 140, flexShrink: 0 })
const amount = style({ width: 110, flexShrink: 0, textAlign: 'right' })

const orderKey = (order: Order) => order.index
const orderType = () => 'order'
const renderOrder = (order: Order) => <OrderRow order={order} />

const OrderRow = memo(function OrderRow({ order }: { order: Order }) {
  return (
    <div {...style(line)}>
      <span {...style(id)}>{orderId(order)}</span>
      <span {...style(customer)}>{order.customer}</span>
      <span {...style(city)}>{order.city}</span>
      <span {...style(status)}>{order.status}</span>
      <span {...style(amount)}>{dollars(order.cents)}</span>
    </div>
  )
})

export const OrdersTable = memo(function OrdersTable({
  orders,
  everyRow,
  ref,
}: {
  orders: readonly Order[]
  everyRow: boolean
  ref: Ref<TableHandle>
}) {
  const list = useRef<VirtualListHandle>(null)
  const scroll = useRef<ComponentRef<typeof UI.Scroll>>(null)
  useImperativeHandle(
    ref,
    () => ({
      scrollTo(y) {
        list.current?.scrollTo({ y, animated: false })
        scroll.current?.scrollTo({ x: 0, y, animated: false })
      },
    }),
    [],
  )

  return (
    <div {...style(table)}>
      <div {...style(line, header)}>
        <span {...style(id)}>Order</span>
        <span {...style(customer)}>Customer</span>
        <span {...style(city)}>City</span>
        <span {...style(status)}>Status</span>
        <span {...style(amount)}>Amount</span>
      </div>
      {everyRow ? (
        <UI.Scroll ref={scroll} style={rows}>
          {orders.map((order) => (
            <OrderRow key={order.index} order={order} />
          ))}
        </UI.Scroll>
      ) : (
        <UI.VirtualList
          ref={list}
          items={orders}
          itemKey={orderKey}
          itemType={orderType}
          renderItem={renderOrder}
          estimatedRowHeight={32}
          style={rows}
        />
      )}
    </div>
  )
})
