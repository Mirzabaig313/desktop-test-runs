use super::*;

#[test]
fn rows_match_the_vectors() {
    let expected = [
        (0, 2_654_435_761, "#100000", "Ben Lopez", "Porto", "Refunded", 41_003, "$410.03"),
        (1, 1_013_904_226, "#100001", "Cleo Grant", "Malmo", "Refunded", 15_970, "$159.70"),
        (2, 3_668_339_987, "#100002", "Dan Berg", "Porto", "Sent", 6_474, "$64.74"),
        (999, 145_972_072, "#100999", "Ines Grant", "Malmo", "Open", 2_727, "$27.27"),
        (99_999, 1_712_305_312, "#199999", "Ada Klein", "Berlin", "Refunded", 26_627, "$266.27"),
        (999_999, 4_238_151_232, "#1099999", "Ada Evans", "Quito", "Paid", 15_169, "$151.69"),
    ];
    for (i, h, id, customer, city, status, cents, shown) in expected {
        let order = Order::new(i);
        assert_eq!(hash(i as u64), h);
        assert_eq!((&*order.id, &*order.customer), (id, customer));
        assert_eq!((order.city, order.status, order.cents), (city, status, cents));
        assert_eq!(dollars(order.cents), shown);
    }
}

#[test]
fn bars_match_the_vectors() {
    let expected = [
        21, 86, 87, 72, 57, 58, 43, 44, 29, 94, 95, 80, 65, 66, 51, 52, 37, 22, 23, 88, 89, 74,
        59, 60,
    ];
    assert_eq!(bars(), expected);
}

#[test]
fn search_and_sort_match_the_vectors() {
    for (rows, found, lowest, highest) in
        [(1_000, 62, [984, 609, 607], 50_487), (100_000, 6_250, [8_736, 59_285, 10_945], 50_498)]
    {
        let orders = orders(rows);
        for query in ["ada", "ADA"] {
            let shown = visible(&orders, query, Sort::Id);
            assert_eq!((shown.len(), &shown[..3]), (found, &[15, 31, 47][..]));
        }
        let sorted = visible(&orders, "", Sort::Amount);
        assert_eq!(sorted.len(), rows);
        assert_eq!(sorted[..3], lowest);
        assert_eq!(orders[sorted[rows - 1]].cents, highest);
    }
}

#[test]
fn search_finds_cities_and_can_find_nothing() {
    let orders = orders(1_000);
    let shown = visible(&orders, "PORTO", Sort::Id);
    assert!(!shown.is_empty() && shown.iter().all(|&i| orders[i].city == "Porto"));
    assert!(visible(&orders, "a query longer than any name or city", Sort::Id).is_empty());
}

#[test]
fn large_numbers_get_commas() {
    assert_eq!(thousands(999), "999");
    assert_eq!(thousands(1_000_000), "1,000,000");
    assert_eq!(dollars(123_456_789), "$1,234,567.89");
}

#[test]
fn the_cards_start_with_values_from_the_rows() {
    let numbers = |rows| Figures::of(&orders(rows)).cards().map(|(_, number)| number);
    assert_eq!(numbers(1_000), ["1,000", "$214,181.79", "256", "248"]);
    assert_eq!(numbers(100)[2], "100");
    let names: std::collections::HashSet<_> =
        orders(256).into_iter().map(|order| order.customer).collect();
    assert_eq!(names.len(), 256);
}

#[test]
fn a_live_tick_changes_every_number_and_one_bar() {
    let mut figures = Figures::of(&orders(1_000));
    figures.tick(0);
    figures.tick(1);
    let numbers = figures.cards().map(|(_, number)| number);
    assert_eq!(numbers, ["1,002", "$214,751.52", "258", "250"]);

    let mut now = bars();
    for t in 0..100 {
        let old = now;
        tick_bar(&mut now, t);
        assert_eq!(old.iter().zip(&now).filter(|(a, b)| a != b).count(), 1);
        assert_eq!(now[t as usize % BARS], 20 + hash(24 + u64::from(t)) % 80);
    }
}
