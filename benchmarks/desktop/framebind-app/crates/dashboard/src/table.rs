//! The orders, in a list that builds only the rows near the window or with every row built.

use framebind_core::{Align, BuildCx, Dimension, Edges, ElementId, LayoutStyle, View};
use framebind_widgets::{
    ColorRole, SPACE, Text, column, divider, row, scroll_view, text, virtual_list,
};

use crate::Table;
use crate::boxes::{fixed_width, share, sized};
use crate::orders::money;
use crate::state::State;

const ROW_HEIGHT: f32 = 32.0;

/// The room that a list keeps for its scroll bar on a desktop. The header has no bar.
const SCROLL_BAR: f32 = 12.0;

pub(crate) fn table(state: State, table: Table) -> impl View {
    let rows: Box<dyn View> = match table {
        Table::Virtual => Box::new(rows_in_view(state)),
        Table::All => Box::new(all_rows(state)),
    };
    column((header(), divider(), rows)).grow(1.0)
}

fn header() -> impl View {
    let titles = ["Order", "Customer", "City", "Status", "Amount"];
    order_cells(
        SPACE.l,
        titles.map(|title| text(title).weight(600).color(ColorRole::OnSurfaceMuted)),
    )
}

fn rows_in_view(state: State) -> impl View {
    let shown = state.shown;
    virtual_list(
        move || shown.with(Vec::len),
        ROW_HEIGHT,
        move |index| order_row(state, shown.with(|shown| shown[index])),
    )
    .key(move |index| shown.with(|shown| shown.get(index).copied()))
    .offset(state.offset)
}

fn all_rows(state: State) -> impl View {
    let rows = move |cx: &mut BuildCx| -> ElementId {
        let rows = cx.element();
        let places = move || state.shown.get();
        cx.bind_keyed_children(rows, places, move |cx, &place| {
            order_row(state, place).build(cx)
        });
        rows
    };
    scroll_view((rows,)).offset(state.offset)
}

/// The row of the order at `place` in `state.orders`.
fn order_row(state: State, place: usize) -> impl View {
    state.orders.with(|orders| {
        let order = &orders[place];
        order_cells(
            SPACE.l - SCROLL_BAR,
            [
                text(format!("#{}", order.id)),
                text(order.customer.clone()),
                text(order.city),
                text(order.status),
                text(money(order.cents)),
            ],
        )
    })
}

fn order_cells(room_at_end: f32, cells: [Text; 5]) -> impl View {
    let [id, customer, city, status, amount] = cells.map(|cell| cell.max_lines(1));
    let cells = row((
        fixed_width(110.0, id),
        share(1.0, customer),
        fixed_width(160.0, city),
        fixed_width(140.0, status),
        fixed_width(110.0, column((amount,)).align(Align::End)),
    ));
    let line = LayoutStyle {
        height: Dimension::Dp(ROW_HEIGHT),
        shrink: 0.0,
        padding: Edges {
            start: SPACE.l,
            end: room_at_end,
            ..Edges::ZERO
        },
        ..LayoutStyle::default()
    };
    sized(line, cells.align(Align::Center).grow(1.0))
}
