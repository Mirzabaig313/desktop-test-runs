use rune::{Env, Runtime};

use super::*;

fn runtime(all_rows: bool) -> Runtime<Dashboard> {
    let options = Options { rows: 1_000, run: None, all_rows };
    let env = Env { system_dark: false, scale: 1.0 };
    let mut rt = app(options).headless_runtime((1200.0, 800.0), env);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<Dashboard>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn the_button_sorts_by_amount_and_back() {
    let mut rt = runtime(false);
    for expected in [[984, 609, 607], [0, 1, 2]] {
        let (x, y) = rt.find("sort").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(rt.state.visible[..3], expected);
    }
}

#[test]
fn a_scenario_searches_through_the_fields_own_state() {
    let mut rt = runtime(false);
    for (text, found) in [("ada", 62), ("", 1_000)] {
        rt.update(|s, tx| {
            s.step(Step::ToggleSearch, tx);
        });
        settle(&mut rt);
        assert_eq!((rt.state.search.text.as_str(), rt.state.visible.len()), (text, found));
    }
}

#[test]
fn a_scenario_scrolls_both_kinds_of_table() {
    for all_rows in [false, true] {
        let mut rt = runtime(all_rows);
        // Row 40 is below the window until the table has moved by 1,200 points.
        rt.update(|s, tx| {
            s.step(Step::ScrollTo(1_200.0), tx);
        });
        settle(&mut rt);
        let top = rt.presented("#100040").expect("row 40 is laid out").0[1];
        assert!((320.0..500.0).contains(&top), "all_rows {all_rows}: {top}");
    }
}
