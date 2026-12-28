//! What the screen shows and the widgets change.

use framebind_core::{EditBuffer, Memo, Signal, memo, signal};

use crate::orders::{BARS, Order, all_orders, chart_bars, shown_orders};

/// The numbers on the four cards.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Totals {
    pub orders: u64,
    pub revenue_cents: u64,
    pub customers: u64,
    pub refunds: u64,
}

impl Totals {
    fn of(orders: &[Order]) -> Totals {
        let is_refund = |order: &&Order| order.status == "Refunded";
        Totals {
            orders: orders.len() as u64,
            revenue_cents: orders.iter().map(|order| order.cents).sum(),
            // There are 256 names, and the first 256 orders have one each.
            customers: orders.len().min(256) as u64,
            refunds: orders.iter().filter(is_refund).count() as u64,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct State {
    pub orders: Signal<Vec<Order>>,
    pub query: Signal<EditBuffer>,
    pub by_amount: Signal<bool>,
    /// The places in `orders` of the rows in the table.
    pub shown: Memo<Vec<usize>>,
    /// How far the table is scrolled, in dp.
    pub offset: Signal<f32>,
    pub totals: Signal<Totals>,
    pub bars: Signal<[u64; BARS]>,
}

impl State {
    pub(crate) fn new(rows: usize) -> State {
        let all = all_orders(rows);
        let totals = signal(Totals::of(&all));
        let orders = signal(all);
        let query = signal(EditBuffer::new(""));
        let by_amount = signal(false);
        let shown = memo(move || {
            let by_amount = by_amount.get();
            query.with(|query| orders.with(|all| shown_orders(all, query.text(), by_amount)))
        });
        State {
            orders,
            query,
            by_amount,
            shown,
            offset: signal(0.0),
            totals,
            bars: signal(chart_bars()),
        }
    }
}
