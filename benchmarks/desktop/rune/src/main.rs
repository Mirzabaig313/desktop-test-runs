//! The dashboard of `../SPEC.md` in Rune, with the components of rune-kit.

mod data;
mod scenario;
#[cfg(test)]
mod tests;

use std::borrow::Cow;

use rune::{App, AppSpec, Color, ColorScheme, Cx, El, ScrollSpec, TextEdit, TextStyle, Tx, col, row, text};
use rune_kit::shell::{Sidebar, SidebarRow};
use rune_kit::{
    BarChart, Button, Card, Cell, Kit, SortDir, Table, TableColumn, TableState, TableStyle, TextInput,
};

use data::{BARS, Figures, Order, Sort, dollars};
use scenario::{LINGER, Options, Run, SETTLE, Step, mark};

const SECTIONS: [&str; 3] = ["Overview", "Orders", "Messages"];
/// The scroll viewport inside the kit's table, whose key is `table` unless it is set.
const TABLE_VIEWPORT: &str = "table/viewport";
const ALL_ROWS_VIEWPORT: &str = "all-rows";
const ROW_HEIGHT: f32 = 32.0;

struct Dashboard {
    section: usize,
    search: TextEdit,
    sort: Sort,
    orders: Vec<Order>,
    visible: Vec<usize>,
    /// Counts the changes of `visible`, so that the table asks for its rows' ids only then.
    version: u64,
    table: TableState,
    all_rows: bool,
    figures: Figures,
    bars: [u64; BARS],
    script: Option<Script>,
}

/// Where the running scenario is, driven by `poll`.
struct Script {
    run: Run,
    phase: Phase,
    /// When the next thing is due, in seconds on the window's clock.
    due: f64,
}

#[derive(Clone, Copy)]
enum Phase {
    Settling,
    Step { n: u32, began: f64 },
    Ended,
}

impl Dashboard {
    fn new(options: Options) -> Self {
        let orders = data::orders(options.rows);
        Self {
            section: 0,
            search: TextEdit::new(""),
            sort: Sort::Id,
            visible: data::visible(&orders, "", Sort::Id),
            version: 0,
            table: TableState::new(),
            all_rows: options.all_rows,
            figures: Figures::of(&orders),
            orders,
            bars: data::bars(),
            script: None,
        }
    }

    fn refresh(&mut self) {
        self.visible = data::visible(&self.orders, &self.search.text, self.sort);
        self.version += 1;
    }

    fn sort_by(&mut self, sort: Sort) {
        self.sort = sort;
        match sort {
            Sort::Id => self.table.clear_sort(),
            Sort::Amount => self.table.set_sort("amount", SortDir::Ascending),
        }
        self.refresh();
    }

    /// Does one step of a scenario; true when the view has to run again.
    fn step(&mut self, step: Step, tx: &mut Tx) -> bool {
        match step {
            Step::Nothing => return false,
            Step::ScrollTo(top) => {
                let viewport = if self.all_rows { ALL_ROWS_VIEWPORT } else { TABLE_VIEWPORT };
                tx.scroll_to_instant(viewport, 0.0, top);
                return false;
            }
            Step::ToggleSort => self.sort_by(self.sort.toggled()),
            Step::ToggleSearch => {
                self.search.replace_text(if self.search.text.is_empty() { "ada" } else { "" });
                self.refresh();
            }
            Step::Tick(t) => {
                self.figures.tick(t);
                data::tick_bar(&mut self.bars, t);
            }
        }
        true
    }
}

/// Runs at the start of every frame and does what the scenario has due by then.
fn poll(s: &mut Dashboard, clock: f64, tx: &mut Tx) -> bool {
    let Some(mut script) = s.script.take() else { return false };
    let mut changed = false;
    while script.due <= clock {
        let (steps, every) = script.run.plan();
        match script.phase {
            Phase::Settling => {
                mark("begin");
                script.phase = Phase::Step { n: 0, began: clock };
            }
            Phase::Step { n, began } if n < steps => {
                changed |= s.step(script.run.step(n), tx);
                script.phase = Phase::Step { n: n + 1, began };
                script.due = began + every.as_secs_f64() * f64::from(n + 1);
            }
            Phase::Step { .. } => {
                mark("end");
                script.phase = Phase::Ended;
                script.due = clock + LINGER.as_secs_f64();
            }
            Phase::Ended => {
                tx.quit();
                return changed;
            }
        }
    }
    tx.wake_at(script.due);
    s.script = Some(script);
    changed
}

/// The kit's neutral theme with the colours that all versions of the dashboard share.
fn theme() -> Kit {
    let mut k = Kit::neutral(false);
    k.c.page = Color::srgb(0xffffff);
    k.c.bg_deep = Color::srgb(0xf2f2f5);
    k.c.bg_accent = Color::srgb(0x0a60d0);
    k.c.border_weak = Color::srgb(0xdcdce0);
    k.c.text_base = Color::srgb(0x1d1d1f);
    k.c.text_muted = Color::srgb(0x6e6e73);
    k
}

fn sidebar(s: &Dashboard, k: &Kit) -> El {
    let sections = SECTIONS.iter().enumerate().fold(
        Sidebar::new().label("Sections").inset(12.0).row_gap(4.0),
        |sidebar, (i, &name)| {
            let row = SidebarRow::new(name)
                .height(32.0)
                .selected(s.section == i)
                .on_select(move |s: &mut Dashboard, _| s.section = i);
            sidebar.child(row.build(k).key(name))
        },
    );
    col().key("sidebar").w(200.0).h_full().pt(12.0).fill(k.c.bg_deep).child(sections.build(k))
}

fn top_bar(s: &Dashboard, k: &Kit) -> El {
    let search = TextInput::new(&s.search)
        .placeholder("Search orders")
        .on_edit(|s: &mut Dashboard| &mut s.search)
        .on_change(|s: &mut Dashboard, _| s.refresh())
        .build(k)
        .key("search");
    let sort = Button::new("Sort by amount")
        .on_press(|s: &mut Dashboard| s.sort_by(s.sort.toggled()))
        .build(k)
        .key("sort");
    row()
        .key("top-bar")
        .w_full()
        .h(48.0)
        .px(16.0)
        .center_y()
        .justify_between()
        .child(search)
        .child(sort)
}

fn cards(s: &Dashboard, k: &Kit) -> El {
    let number_font = TextStyle { size: 22.0, line_height: 30.0, ..k.ty.ui_medium };
    s.figures.cards().into_iter().fold(
        row().key("cards").w_full().h(88.0).px(16.0).gap(12.0),
        |cards, (label, number)| {
            let card = Card::new()
                .accent(k.c.page.alpha(0.0))
                .child(text(label).font(k.ty.ui).color(k.c.text_muted))
                .child(text(number).font(number_font).color(k.c.text_base));
            let card = card.build(k).key(label).border(1.0, k.c.border_weak).radius(8.0);
            cards.child(card.grow(1.0).h_full())
        },
    )
}

fn chart(s: &Dashboard, k: &Kit) -> El {
    let bars = s.bars.iter().enumerate().map(|(i, &percent)| (i.to_string(), percent as f32));
    let chart = BarChart::new("chart")
        .label("Orders by hour")
        .bars(bars)
        .range(0.0, 100.0)
        .height(116.0)
        .color(k.c.bg_accent)
        .build(k);
    col().key("chart-area").w_full().h(160.0).px(16.0).pt(16.0).child(chart)
}

fn order_columns() -> [TableColumn; 5] {
    [
        TableColumn::new("id", "Order").width(110.0).sortable(),
        TableColumn::new("customer", "Customer").flex(1.0),
        TableColumn::new("city", "City").width(160.0),
        TableColumn::new("status", "Status").width(150.0),
        TableColumn::new("amount", "Amount").width(120.0).align(rune::Align::End).sortable(),
    ]
}

fn cell_text(order: &Order, column: &str) -> String {
    match column {
        "id" => order.id.clone(),
        "customer" => order.customer.clone(),
        "city" => order.city.to_owned(),
        "status" => order.status.to_owned(),
        _ => dollars(order.cents),
    }
}

fn orders_table(s: &Dashboard, k: &Kit) -> Table<Dashboard> {
    let table = Table::new(
        |s: &Dashboard| &s.table,
        |s: &mut Dashboard| &mut s.table,
        |s: &Dashboard| s.visible.len(),
        |s: &Dashboard, i| Cow::Borrowed(s.orders[s.visible[i]].id.as_str()),
    )
    .name("Orders")
    .style(TableStyle { row_height: ROW_HEIGHT, font: k.ty.ui, ..TableStyle::from_kit(k) })
    .version(s.version)
    .cell(|s: &Dashboard, i, column| Cell::text(cell_text(&s.orders[s.visible[i]], column)))
    .on_sort(|s: &mut Dashboard, column, _, _| {
        s.sort_by(if column == "amount" { Sort::Amount } else { Sort::Id });
    });
    order_columns().into_iter().fold(table, Table::column)
}

/// `--table all`: the kit's header over rows the app draws itself, every one an element.
fn all_rows(s: &Dashboard, k: &Kit) -> El {
    let columns = orders_table(s, k).visible_columns(s);
    let rows = s.visible.iter().fold(col().w_full(), |rows, &i| {
        let order = &s.orders[i];
        let line = row().key(order.id.as_str()).w_full().h(ROW_HEIGHT).center_y();
        rows.child(columns.iter().fold(line, |cells, column| {
            let words = text(cell_text(order, column.id()))
                .font(k.ty.ui)
                .color(k.c.text_base)
                .align(column.alignment())
                .grow(1.0)
                .truncate();
            let cell = row().px(10.0).child(words);
            cells.child(column.size_el(cell, s.table.column_width(column.id())))
        }))
    });
    let viewport = col()
        .key(ALL_ROWS_VIEWPORT)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(rows);
    col().w_full().child(orders_table(s, k).header(s, k)).child(viewport)
}

fn view(s: &Dashboard, _: &mut Cx<Dashboard>) -> El {
    let k = theme();
    let table = if s.all_rows { all_rows(s, &k) } else { orders_table(s, &k).build(s, &k) };
    let main = col()
        .key("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(top_bar(s, &k))
        .child(cards(s, &k))
        .child(chart(s, &k))
        .child(col().w_full().grow(1.0).min_h(0.0).px(6.0).child(table.grow(1.0).min_h(0.0)));
    row().w_full().h_full().fill(k.c.page).child(sidebar(s, &k)).child(main)
}

fn app(options: Options) -> App<Dashboard> {
    let spec = AppSpec {
        families: ("system-ui", "ui-monospace"),
        poll: Some(poll),
        ..AppSpec::without_init("Dashboard", (1200.0, 800.0), view)
    };
    spec.with_init(move || Dashboard::new(options)).color_scheme(ColorScheme::Light)
}

fn main() {
    let options = Options::parse(rune::extra_args()).unwrap_or_else(|error| {
        eprintln!("dashboard: {error}");
        std::process::exit(2);
    });
    // As "Launching fast" in Rune's README says.
    rune::prewarm_gpu();
    let app = app(options);
    let handle = app.handle();
    // `on_ready` runs once the first frame has been handed to the system.
    app.on_ready(move |_| {
        mark("first-frame");
        let Some(run) = options.run else { return };
        handle.update(move |s, tx| {
            let due = tx.clock() + SETTLE.as_secs_f64();
            s.script = Some(Script { run, phase: Phase::Settling, due });
            tx.wake_at(due);
        });
    })
    .run();
}
