//! The data against `SPEC-VECTORS.md`, whose values come from a script of its own.

use dashboard::{
    Options, Scenario, Table, all_orders, bar_percent, chart_bars, grouped, money, shown_orders,
};

#[test]
fn orders_follow_the_description() {
    let orders = all_orders(1_000_000);
    for (place, id, customer, city, status, amount) in [
        (0, 100_000, "Ben Lopez", "Porto", "Refunded", "$410.03"),
        (1, 100_001, "Cleo Grant", "Malmo", "Refunded", "$159.70"),
        (2, 100_002, "Dan Berg", "Porto", "Sent", "$64.74"),
        (999, 100_999, "Ines Grant", "Malmo", "Open", "$27.27"),
        (
            99_999,
            199_999,
            "Ada Klein",
            "Berlin",
            "Refunded",
            "$266.27",
        ),
        (999_999, 1_099_999, "Ada Evans", "Quito", "Paid", "$151.69"),
    ] {
        let order = &orders[place];
        assert_eq!(order.id, id);
        assert_eq!((order.customer.as_str(), order.city), (customer, city));
        assert_eq!((order.status, money(order.cents)), (status, amount.into()));
    }
}

#[test]
fn bars_follow_the_description() {
    let bars = [
        21, 86, 87, 72, 57, 58, 43, 44, 29, 94, 95, 80, 65, 66, 51, 52, 37, 22, 23, 88, 89, 74, 59,
        60,
    ];
    assert_eq!(chart_bars(), bars);
    assert_eq!([24, 25, 123].map(bar_percent), [45, 30, 48]);
}

#[test]
fn search_and_sort_choose_the_rows() {
    let orders = all_orders(1_000);
    let found = shown_orders(&orders, "ADA", false);
    assert_eq!((found.len(), &found[..3]), (62, &[15, 31, 47][..]));
    assert_eq!(shown_orders(&orders, "", true)[..3], [984, 609, 607]);
    assert_eq!(shown_orders(&orders, "", false)[..3], [0, 1, 2]);
    assert!(shown_orders(&orders, "nobody", false).is_empty());
}

#[test]
fn the_command_line_is_read() {
    let read = |line: &str| Options::parse(line.split_whitespace().map(str::to_owned));
    let options = Options {
        rows: 1_000,
        table: Table::All,
        run: Some(Scenario::Sort),
    };
    assert_eq!(read("--rows 1000 --run sort --table all"), Ok(options));
    for wrong in ["--rows", "--rows many", "--run fly", "--fast yes"] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn numbers_are_grouped() {
    let texts = [0, 999, 1_000, 1_000_000].map(grouped);
    assert_eq!(texts, ["0", "999", "1,000", "1,000,000"]);
}
