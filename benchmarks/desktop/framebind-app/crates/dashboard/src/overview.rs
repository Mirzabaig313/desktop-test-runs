//! The four cards and the bar chart.

use framebind_core::{
    BuildCx, Dimension, ElementId, Justify, LayoutStyle, PaintRect, Role, Semantics, View,
};
use framebind_widgets::{ColorRole, SPACE, TypeRole, card, row, text, theme_source};

use crate::boxes::share;
use crate::orders::{BARS, grouped, money};
use crate::state::State;

pub(crate) fn cards(state: State) -> impl View {
    let totals = state.totals;
    row((
        number("Orders", move || grouped(totals.get().orders)),
        number("Revenue", move || money(totals.get().revenue_cents)),
        number("Customers", move || grouped(totals.get().customers)),
        number("Refunds", move || grouped(totals.get().refunds)),
    ))
    .gap(SPACE.m)
    .padding_xy(SPACE.l, 0.0)
    .grow(1.0)
}

fn number(label: &'static str, value: impl Fn() -> String + 'static) -> impl View {
    let words = (
        text(label).color(ColorRole::OnSurfaceMuted),
        text(value)
            .style(TypeRole::Number)
            .weight(600)
            .name(label)
            .max_lines(1),
    );
    let card = card(words)
        .gap(SPACE.xs)
        .padding_xy(14.0, 0.0)
        .justify(Justify::Center)
        .grow(1.0);
    share(1.0, card)
}

/// The room between two bars.
const GAP: f32 = 6.0;

/// One bar for each entry of `state.bars`, on a canvas.
pub(crate) fn chart(state: State) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let theme = theme_source(cx);
        let fill = LayoutStyle {
            height: Dimension::Percent(100.0),
            ..LayoutStyle::default()
        };
        let chart = cx.canvas(fill, move |painter| {
            let color = theme.get().colors.primary;
            let (width, height) = painter.size();
            let (width, height) = (width - 2.0 * SPACE.l, height - 2.0 * SPACE.m);
            let bar_width = (width + GAP) / BARS as f32 - GAP;
            for (bar, percent) in state.bars.get().into_iter().enumerate() {
                let bar_height = height * percent as f32 / 100.0;
                let left = SPACE.l + bar as f32 * (bar_width + GAP);
                let top = SPACE.m + height - bar_height;
                let rect = PaintRect::new(left, top, bar_width, bar_height);
                painter.fill_rect(rect, [3.0; 4], color);
            }
        });
        cx.bind_semantics(chart, || Semantics {
            role: Role::Image,
            label: Some("Orders of each hour".to_owned()),
            ..Semantics::default()
        });
        chart
    }
}
