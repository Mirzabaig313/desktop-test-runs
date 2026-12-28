import { expect, open, test } from 'one/test'
import { barPercent, createOrder, createOrders, dollars, orderId, selectOrders } from '../lib/orders'

// The values of SPEC-VECTORS.md.
test('rows', () => {
  const shown = [0, 1, 2, 999, 99_999, 999_999].map((index) => {
    const order = createOrder(index)
    return [orderId(order), order.customer, order.city, order.status, dollars(order.cents)].join(' | ')
  })
  expect(shown).toEqual([
    '#100000 | Ben Lopez | Porto | Refunded | $410.03',
    '#100001 | Cleo Grant | Malmo | Refunded | $159.70',
    '#100002 | Dan Berg | Porto | Sent | $64.74',
    '#100999 | Ines Grant | Malmo | Open | $27.27',
    '#199999 | Ada Klein | Berlin | Refunded | $266.27',
    '#1099999 | Ada Evans | Quito | Paid | $151.69',
  ])
})

test('bars', () => {
  expect(Array.from({ length: 24 }, (_, bar) => barPercent(bar))).toEqual([
    21, 86, 87, 72, 57, 58, 43, 44, 29, 94, 95, 80, 65, 66, 51, 52, 37, 22, 23, 88, 89, 74, 59, 60,
  ])
})

const cases = [
  { rows: 1000, found: 62, lowest: [984, 609, 607], highest: 50487 },
  { rows: 100_000, found: 6250, lowest: [8736, 59285, 10945], highest: 50498 },
]
for (const { rows, found, lowest, highest } of cases) {
  test(`search and sort of ${rows} rows`, () => {
    const orders = createOrders(rows)
    const ada = selectOrders(orders, 'ada', false)
    expect(ada.length).toBe(found)
    expect(ada.slice(0, 3).map((order) => order.index)).toEqual([15, 31, 47])
    expect(selectOrders(orders, 'ADA', false).length).toBe(found)
    expect(selectOrders(orders, 'nobody', false).length).toBe(0)
    const sorted = selectOrders(orders, '', true)
    expect(sorted.slice(0, 3).map((order) => order.index)).toEqual(lowest)
    expect(sorted.at(-1)!.cents).toBe(highest)
    expect(orders[0]!.index).toBe(0)
  })
}

test('the search field and the button change the table', async () => {
  const app = await open({ path: '/', width: 1200, height: 800 })
  await expect(app.getByText('Ben Lopez')).toExist()
  await app.getByRole('textbox', { name: 'Search orders' }).fill('ada')
  await expect(app.getByText('#100015')).toExist()
  await expect(app.getByText('Ben Lopez')).toHaveCount(0)
  await app.getByRole('textbox', { name: 'Search orders' }).fill('')
  await app.getByRole('button', { name: 'Sort by amount' }).tap()
  await expect(app.getByText('#100984')).toExist()
})
