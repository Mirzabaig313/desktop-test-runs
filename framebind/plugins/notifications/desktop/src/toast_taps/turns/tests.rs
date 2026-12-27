use super::*;

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

fn tap(id: u32) -> Option<Tapped> {
    Some((NotificationId::new(id), Place::new(id)))
}

#[test]
fn a_first_tap_has_its_turn_at_once() {
    let mut turns = Turns::default();
    assert_eq!(turns.left(ms(0)), None, "nobody asked");
    turns.ask(tap(1));
    assert_eq!(turns.left(ms(0)), Some(ms(0)));
    assert_eq!(turns.begin(ms(0)), tap(1));
    assert_eq!(turns.left(ms(0)), None);
}

#[test]
fn of_many_taps_the_newest_has_the_turn() {
    let mut turns = Turns::default();
    turns.ask(tap(1));
    turns.begin(ms(1_000));
    for id in 2..10 {
        turns.ask(tap(id));
    }
    assert_eq!(turns.left(ms(1_000)), Some(ms(250)));
    assert_eq!(turns.left(ms(1_249)), Some(ms(1)));
    assert_eq!(turns.left(ms(1_250)), Some(ms(0)));
    assert_eq!(turns.begin(ms(1_250)), tap(9));
    assert_eq!(turns.left(ms(9_999)), None);
}

#[test]
fn a_tap_with_no_numbers_takes_nobodys_place() {
    let mut turns = Turns::default();
    turns.ask(tap(1));
    turns.ask(None);
    assert_eq!(turns.begin(ms(0)), tap(1));
    turns.ask(None);
    assert_eq!(turns.left(ms(300)), Some(ms(0)), "the window is asked for");
    assert_eq!(turns.begin(ms(300)), None);
}
