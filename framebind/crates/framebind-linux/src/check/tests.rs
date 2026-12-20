use super::*;

#[test]
fn the_cpu_ticks_are_utime_plus_stime() {
    // `comm` may hold spaces and parentheses: the fields are read after the last `)`.
    let stat = b"4242 (a (b) c) S 1 4242 4242 0 -1 4194560 1200 0 3 0 17 5 0 0 20 0 3 0 99 \
                 1000 200 18446744073709551615\n";
    assert_eq!(cpu_ticks(stat), Some(22));
}

#[test]
fn a_malformed_stat_line_is_refused() {
    assert_eq!(cpu_ticks(b""), None);
    assert_eq!(
        cpu_ticks(b"4242 (gallery S 1"),
        None,
        "no closing parenthesis"
    );
    assert_eq!(cpu_ticks(b"4242 (gallery) S 1 2 3"), None, "too few fields");
    assert_eq!(
        cpu_ticks(b"4242 (g) S 1 1 1 0 -1 0 0 0 0 0 x 5 0"),
        None,
        "a field that is not a number"
    );
    assert_eq!(
        cpu_ticks(b"4242 (g) S 1 1 1 0 -1 0 0 0 0 0 18446744073709551615 5 0"),
        None,
        "a sum past u64"
    );
}
