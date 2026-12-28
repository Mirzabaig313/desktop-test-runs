export type Order = {
  index: number
  customer: string
  city: string
  status: string
  cents: number
}

const FIRST = ['Ada', 'Ben', 'Cleo', 'Dan', 'Eva', 'Finn', 'Gita', 'Hugo', 'Ines', 'Jon', 'Kira', 'Leo', 'Mona', 'Nils', 'Olga', 'Paul']
const LAST = ['Adler', 'Berg', 'Costa', 'Dahl', 'Evans', 'Fuchs', 'Grant', 'Holm', 'Ito', 'Jansen', 'Klein', 'Lopez', 'Meyer', 'Novak', 'Okoye', 'Price']
const CITY = ['Berlin', 'Porto', 'Oslo', 'Lima', 'Kyoto', 'Cairo', 'Quito', 'Turin', 'Ghent', 'Perth', 'Accra', 'Malmo']
const STATUS = ['Paid', 'Open', 'Sent', 'Refunded']
// The names come from shared lists, so a row holds no text of its own.
const CUSTOMERS = Array.from({ length: 256 }, (_, i) => `${FIRST[i % 16]} ${LAST[i >> 4]}`)

// (index + 1) * 2654435761 mod 2^32. The product does not fit a double, so Math.imul keeps the low 32 bits.
export function hash(index: number): number {
  return Math.imul(index + 1, 2654435761) >>> 0
}

export function createOrder(index: number): Order {
  const h = hash(index)
  return {
    index,
    customer: CUSTOMERS[h & 255]!,
    city: CITY[(h >>> 8) % 12]!,
    status: STATUS[(h >>> 12) % 4]!,
    cents: 500 + ((h >>> 16) % 50000),
  }
}

export function createOrders(count: number): Order[] {
  return Array.from({ length: count }, (_, index) => createOrder(index))
}

export function barPercent(bar: number): number {
  return 20 + (hash(bar) % 80)
}

/** The rows whose customer or city holds `query`, by id or by amount (lowest first). */
export function selectOrders(orders: Order[], query: string, byAmount: boolean): Order[] {
  const needle = query.toLowerCase()
  const found = needle
    ? orders.filter(
        (order) =>
          order.customer.toLowerCase().includes(needle) ||
          order.city.toLowerCase().includes(needle),
      )
    : orders
  // toSorted is stable, so equal amounts keep the order of their ids.
  return byAmount ? found.toSorted((a, b) => a.cents - b.cents) : found
}

export function orderId(order: Order): string {
  return `#${100000 + order.index}`
}

export function dollars(cents: number): string {
  const whole = String(Math.floor(cents / 100)).replace(/\B(?=(\d{3})+$)/g, ',')
  return `$${whole}.${String(cents % 100).padStart(2, '0')}`
}
