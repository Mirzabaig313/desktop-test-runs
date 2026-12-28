//! The dashboard of `../SPEC.md` in GPUI.

mod data;
mod scenario;
#[cfg(test)]
mod tests;
mod text_input;

use std::time::Instant;

use gpui::{
    App, AsyncWindowContext, Bounds, Context, Div, Entity, FontWeight, Pixels, QuitMode, SharedString, Stateful,
    Subscription, TaskExt, TitlebarOptions, UniformListScrollHandle, WeakEntity, Window,
    WindowBounds, WindowOptions, div, point, prelude::*, px, relative, rgb, size, uniform_list,
};
use gpui_platform::application;

use data::{BARS, Figures, Order, Sort, dollars};
use scenario::{LINGER, Options, Run, SETTLE, Step, mark};
use text_input::{Changed, TextInput};

const SECTIONS: [&str; 3] = ["Overview", "Orders", "Messages"];
const ROW_HEIGHT: Pixels = px(32.);

struct Dashboard {
    section: usize,
    search: Entity<TextInput>,
    sort: Sort,
    orders: Vec<Order>,
    visible: Vec<usize>,
    /// Holds the scroll position of the table, whichever kind it is.
    scroll: UniformListScrollHandle,
    all_rows: bool,
    figures: Figures,
    bars: [u64; BARS],
    _search_changed: Subscription,
}

impl Dashboard {
    fn new(options: Options, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search orders", cx));
        let orders = data::orders(options.rows);
        Self {
            section: 0,
            sort: Sort::Id,
            visible: data::visible(&orders, "", Sort::Id),
            scroll: UniformListScrollHandle::new(),
            all_rows: options.all_rows,
            figures: Figures::of(&orders),
            orders,
            bars: data::bars(),
            _search_changed: cx.subscribe(&search, |this, _, _: &Changed, cx| this.refresh(cx)),
            search,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.visible = data::visible(&self.orders, self.search.read(cx).text(), self.sort);
        cx.notify();
    }

    fn toggle_sort(&mut self, cx: &mut Context<Self>) {
        self.sort = self.sort.toggled();
        self.refresh(cx);
    }

    /// Does one step of a scenario.
    fn step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        match step {
            Step::Nothing => {}
            Step::ScrollTo(top) => {
                self.scroll.0.borrow().base_handle.set_offset(point(px(0.), px(-top)));
                cx.notify();
            }
            Step::ToggleSort => self.toggle_sort(cx),
            Step::ToggleSearch => self.search.update(cx, |search, cx| {
                let text = if search.text().is_empty() { "ada" } else { "" };
                search.set_text(text, window, cx);
            }),
            Step::Tick(t) => {
                self.figures.tick(t);
                data::tick_bar(&mut self.bars, t);
                cx.notify();
            }
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .w(px(200.))
            .h_full()
            .p_3()
            .bg(rgb(0xf2f2f5))
            .children(SECTIONS.iter().enumerate().map(|(i, &name)| {
                div()
                    .id(name)
                    .px_2p5()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .when(self.section == i, |row| row.bg(rgb(0x0a60d0)).text_color(rgb(0xffffff)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.section = i;
                        cx.notify();
                    }))
                    .child(name)
            }))
    }

    fn render_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(48.))
            .px_4()
            .child(self.search.clone())
            .child(
                div()
                    .id("sort")
                    .px_3()
                    .py_1()
                    .border_1()
                    .border_color(rgb(0xc7c7cc))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(0xf2f2f5)))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sort(cx)))
                    .child("Sort by amount"),
            )
    }

    fn render_cards(&self) -> impl IntoElement {
        div().flex().flex_none().gap_3().h(px(88.)).px_4().children(
            self.figures.cards().map(|(label, number)| {
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .justify_center()
                    .gap_1()
                    .px_3p5()
                    .border_1()
                    .border_color(rgb(0xdcdce0))
                    .rounded_lg()
                    .child(div().text_color(rgb(0x6e6e73)).child(label))
                    .child(
                        div()
                            .text_size(px(22.))
                            .line_height(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(number),
                    )
            }),
        )
    }

    fn render_chart(&self) -> impl IntoElement {
        div().flex().flex_none().items_end().gap_1p5().h(px(160.)).px_4().py_3().children(
            self.bars.map(|percent| {
                div().flex_1().h(relative(percent as f32 / 100.)).rounded(px(3.)).bg(rgb(0x0a60d0))
            }),
        )
    }

    fn render_table(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let header = table_line(["Order", "Customer", "City", "Status", "Amount"].map(Into::into))
            .text_color(rgb(0x6e6e73))
            .font_weight(FontWeight::SEMIBOLD)
            .border_b_1()
            .border_color(rgb(0xdcdce0));
        let rows = if self.all_rows {
            div()
                .id("orders")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll.0.borrow().base_handle)
                .children(self.visible.iter().map(|&i| order_row(&self.orders[i])))
                .into_any_element()
        } else {
            uniform_list(
                "orders",
                self.visible.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                    this.visible[range].iter().map(|&i| order_row(&this.orders[i])).collect()
                }),
            )
            .flex_1()
            .min_h_0()
            .track_scroll(&self.scroll)
            .into_any_element()
        };
        div().flex().flex_col().flex_1().min_h_0().child(header).child(rows)
    }
}

fn order_row(order: &Order) -> Stateful<Div> {
    table_line([
        order.id.clone(),
        order.customer.clone(),
        order.city.into(),
        order.status.into(),
        dollars(order.cents).into(),
    ])
    .id(order.id.clone())
    .hover(|style| style.bg(rgb(0xf2f2f5)))
}

fn table_line([id, customer, city, status, amount]: [SharedString; 5]) -> Div {
    let cell = |text| div().flex_none().truncate().child(text);
    div()
        .flex()
        .flex_none()
        .items_center()
        .w_full()
        .h(ROW_HEIGHT)
        .px_4()
        .child(cell(id).w(px(110.)))
        .child(cell(customer).flex_1())
        .child(cell(city).w(px(160.)))
        .child(cell(status).w(px(140.)))
        .child(cell(amount).w(px(110.)).text_right())
}

impl Render for Dashboard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x1d1d1f))
            .text_size(px(13.))
            .line_height(px(20.))
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.render_top_bar(cx))
                    .child(self.render_cards())
                    .child(self.render_chart())
                    .child(self.render_table(cx)),
            )
    }
}

/// Reports the first frame, plays the scenario if there is one, and quits.
async fn play(
    dashboard: WeakEntity<Dashboard>,
    run: Option<Run>,
    cx: &mut AsyncWindowContext,
) -> gpui::Result<()> {
    mark("first-frame");
    let Some(run) = run else { return Ok(()) };
    let timer = cx.background_executor().clone();
    timer.timer(SETTLE).await;

    mark("begin");
    let began = Instant::now();
    let (steps, every) = run.plan();
    for n in 0..steps {
        dashboard.update_in(cx, |dashboard, window, cx| dashboard.step(run.step(n), window, cx))?;
        timer.timer((every * (n + 1)).saturating_sub(began.elapsed())).await;
    }
    mark("end");

    timer.timer(LINGER).await;
    cx.update(|_, cx| cx.quit())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = Options::parse(&args).unwrap_or_else(|error| {
        eprintln!("dashboard: {error}");
        std::process::exit(2);
    });
    application().with_quit_mode(QuitMode::LastWindowClosed).run(move |cx: &mut App| {
        text_input::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Dashboard".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let dashboard = cx.new(|cx| Dashboard::new(options, cx));
                dashboard.update(cx, |_, cx| {
                    // The callback runs at the start of the first frame. The task it spawns has
                    // its turn once that frame has been drawn and handed to the system.
                    cx.on_next_frame(window, move |_, window, cx| {
                        cx.spawn_in(window, async move |this, cx| play(this, options.run, cx).await)
                            .detach_and_log_err(cx);
                    });
                });
                dashboard
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
