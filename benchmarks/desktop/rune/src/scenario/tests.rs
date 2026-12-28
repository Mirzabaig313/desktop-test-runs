use super::*;

fn parse(line: &str) -> Result<Options, String> {
    Options::parse(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
}

#[test]
fn the_command_line_is_read_and_checked() {
    let all = parse("--rows 100000 --run live --table all").unwrap();
    assert_eq!(all, Options { rows: 100_000, run: Some(Run::Live), all_rows: true });
    assert_eq!(parse("").unwrap(), Options { rows: 1_000, run: None, all_rows: false });
    for wrong in ["--rows", "--rows -1", "--run dance", "--table some", "--size 3"] {
        assert!(parse(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn the_plans_last_as_long_as_the_spec_says() {
    for (run, seconds) in
        [(Run::Rest, 10), (Run::Scroll, 10), (Run::Sort, 5), (Run::Search, 5), (Run::Live, 10)]
    {
        let (steps, every) = run.plan();
        assert_eq!(every * steps, Duration::from_secs(seconds), "{run:?}");
    }
}

#[test]
fn scrolling_moves_by_24_points_and_ends_at_the_top() {
    let (steps, _) = Run::Scroll.plan();
    let tops: Vec<f32> = (0..steps)
        .map(|n| match Run::Scroll.step(n) {
            Step::ScrollTo(top) => top,
            other => panic!("step {n} is {other:?}"),
        })
        .collect();
    assert_eq!((tops[0], tops[311], tops[312], tops[624]), (24.0, 7_488.0, 7_488.0, 0.0));
    assert!(tops.windows(2).all(|pair| (pair[0] - pair[1]).abs() <= SCROLL_BY));
}
