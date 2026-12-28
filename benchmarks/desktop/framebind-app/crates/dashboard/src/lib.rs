//! A dashboard: cards, a chart and a table of orders, with a search and a sort.
//!
//! `SPEC.md` beside the app's folder describes it. The same app exists there in other frameworks.
#![forbid(unsafe_code)]

mod boxes;
mod look;
mod options;
mod orders;
mod overview;
mod run;
mod state;
mod table;

use framebind_core::{Align, BuildCx, ElementId, View, signal};
use framebind_widgets::{
    ButtonVariant, SPACE, SidebarPane, button, column, row, search_field, sidebar, spacer,
    theme_override, window_bar,
};

use boxes::{fixed_height, fixed_width, share};
use look::shared_look;
pub use options::{Options, Scenario, Table};
pub use orders::{BARS, Order, all_orders, bar_percent, chart_bars, grouped, money, shown_orders};
pub use run::Mark;
use state::State;

/// The app's name, and the title of its window.
pub const NAME: &str = "Dashboard";

/// The app as its command line asks for it. It prints the marks and ends by itself.
pub fn app() -> impl View {
    dashboard(
        Options::from_command_line(),
        |mark| println!("{}", mark.name()),
        || std::process::exit(0),
    )
}

/// The app with `on_mark` called at each mark, and `quit` one second after the last.
pub fn dashboard(
    options: Options,
    on_mark: impl Fn(Mark) + 'static,
    quit: impl Fn() + 'static,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        cx.env().dark_override.set(Some(false));
        let state = State::new(options.rows);
        run::start(options.run, state, on_mark, quit);
        column((
            theme_override(shared_look, with_sidebar(state, options.table)),
            // Shows only where the app draws its window's frame, as on GNOME.
            window_bar(NAME),
        ))
        .grow(1.0)
        .build(cx)
    }
}

fn with_sidebar(state: State, table: Table) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let pane = SidebarPane::new(cx, signal(true));
        sidebar(NAME, signal(0), pane, "Hide sidebar", content(state, table))
            .row("Overview", |row| row)
            .row("Orders", |row| row)
            .row("Messages", |row| row)
            .build(cx)
    }
}

fn content(state: State, table: Table) -> impl View {
    column((
        fixed_height(48.0, top_bar(state)),
        fixed_height(88.0, overview::cards(state)),
        fixed_height(160.0, overview::chart(state)),
        share(1.0, table::table(state, table)),
    ))
    .grow(1.0)
}

fn top_bar(state: State) -> impl View {
    let search = search_field(state.query).placeholder("Search orders");
    let sort = button("Sort by amount")
        .variant(ButtonVariant::Tonal)
        .selected(move || state.by_amount.get())
        .on_tap(move || state.by_amount.update(|on| *on = !*on));
    row((fixed_width(280.0, search), spacer(), sort))
        .align(Align::Center)
        .padding_xy(SPACE.l, 0.0)
        .grow(1.0)
}
