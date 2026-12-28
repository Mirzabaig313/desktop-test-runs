use std::sync::Arc;

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::*;

const VIRTUAL: Options = Options { rows: 1_000, run: None, all_rows: false };

fn open(options: Options, cx: &mut TestAppContext) -> (Entity<Dashboard>, &mut VisualTestContext) {
    cx.update(text_input::bind_keys);
    cx.add_window_view(|_, cx| Dashboard::new(options, cx))
}

#[gpui::test]
fn sorting_goes_by_amount_and_back(cx: &mut TestAppContext) {
    let (dashboard, cx) = open(VIRTUAL, cx);
    for expected in [[984, 609, 607], [0, 1, 2]] {
        dashboard.update_in(cx, |this, window, cx| this.step(Step::ToggleSort, window, cx));
        dashboard.read_with(cx, |this, _| assert_eq!(this.visible[..3], expected));
    }
}

#[gpui::test]
fn a_scenario_searches_through_the_fields_own_state(cx: &mut TestAppContext) {
    let (dashboard, cx) = open(VIRTUAL, cx);
    for (text, found) in [("ada", 62), ("", 1_000)] {
        dashboard.update_in(cx, |this, window, cx| this.step(Step::ToggleSearch, window, cx));
        cx.run_until_parked();
        dashboard.read_with(cx, |this, cx| {
            assert_eq!(this.search.read(cx).text(), text);
            assert_eq!(this.visible.len(), found);
        });
    }
}

#[gpui::test]
fn typing_in_the_field_filters_the_table(cx: &mut TestAppContext) {
    let (dashboard, cx) = open(VIRTUAL, cx);
    cx.simulate_click(point(px(300.), px(24.)), Modifiers::none());
    cx.simulate_input("ADA");
    dashboard.read_with(cx, |this, _| assert_eq!(this.visible.len(), 62));
    cx.simulate_keystrokes("cmd-a backspace");
    dashboard.read_with(cx, |this, _| assert_eq!(this.visible.len(), 1_000));
}

#[gpui::test]
fn a_scenario_scrolls_both_kinds_of_table(cx: &mut TestAppContext) {
    for all_rows in [false, true] {
        let (dashboard, cx) = open(Options { all_rows, ..VIRTUAL }, cx);
        dashboard.update_in(cx, |this, window, cx| this.step(Step::ScrollTo(1_200.), window, cx));
        cx.run_until_parked();
        dashboard.read_with(cx, |this, _| {
            let handle = this.scroll.0.borrow().base_handle.clone();
            assert_eq!(handle.offset().y, px(-1_200.), "all_rows {all_rows}");
            assert!(handle.max_offset().y > px(30_000.), "all_rows {all_rows}");
        });
    }
}

/// Draws the window off screen with Metal: `DASHBOARD_PICTURES=<folder> cargo test pictures`.
#[test]
fn pictures() {
    let Some(folder) = std::env::var_os("DASHBOARD_PICTURES") else { return };
    let mut cx = gpui::HeadlessAppContext::with_platform(
        Arc::new(gpui_platform_apple::AppleTextSystem::new()),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let steps = [Step::Nothing, Step::ScrollTo(1_200.), Step::ToggleSort, Step::ToggleSearch];
    for all_rows in [false, true] {
        let window = cx
            .open_window(size(px(1200.), px(800.)), |_, cx| {
                cx.new(|cx| Dashboard::new(Options { all_rows, ..VIRTUAL }, cx))
            })
            .unwrap();
        for (i, step) in steps.into_iter().enumerate() {
            cx.update(|cx| window.update(cx, |this, window, cx| this.step(step, window, cx))).unwrap();
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
            let kind = if all_rows { "all" } else { "virtual" };
            let path = std::path::Path::new(&folder).join(format!("gpui-{kind}-{i}.png"));
            cx.capture_screenshot(window.into()).unwrap().save(path).unwrap();
        }
    }
}
