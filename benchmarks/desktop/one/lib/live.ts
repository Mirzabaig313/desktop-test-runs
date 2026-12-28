import { barPercent, createOrder, type Order } from './orders'

/** The four numbers and the bars. `tick` is one step of the `live` scenario. */
export type Live = {
  step: number
  orders: number
  revenue: number
  customers: number
  refunds: number
  bars: readonly number[]
}

export function createLive(orders: readonly Order[]): Live {
  return {
    step: 0,
    orders: orders.length,
    revenue: orders.reduce((sum, order) => sum + order.cents, 0),
    customers: new Set(orders.map((order) => order.customer)).size,
    refunds: orders.filter((order) => order.status === 'Refunded').length,
    bars: Array.from({ length: 24 }, (_, bar) => barPercent(bar)),
  }
}

export function tick(live: Live): Live {
  const { step, bars } = live
  return {
    step: step + 1,
    orders: live.orders + 1,
    revenue: live.revenue + createOrder(step).cents,
    customers: live.customers + 1,
    refunds: live.refunds + 1,
    bars: bars.with(step % bars.length, barPercent(bars.length + step)),
  }
}
