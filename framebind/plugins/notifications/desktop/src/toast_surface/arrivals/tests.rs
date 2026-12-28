use super::*;

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

fn id(number: u32) -> NotificationId {
    NotificationId::new(number)
}

/// What a show of the id 1 waits, right after a removal at 10 s found this.
fn left_after(own_due_ms: Option<u64>, found: &[(u64, bool)]) -> Duration {
    let start = Instant::now();
    let mut arrivals = Arrivals::default();
    if let Some(due) = own_due_ms {
        arrivals.is_scheduled(id(1), start + ms(due));
    }
    let found: Vec<Waiting> = found
        .iter()
        .map(|(due, is_refused)| Waiting {
            id: id(1),
            due: start + ms(*due),
            is_refused: *is_refused,
        })
        .collect();
    let now = start + ms(10_000);
    arrivals.note(&[id(1)], &found, now);
    arrivals.left(id(1), now)
}

#[test]
fn one_that_is_removed_in_time_is_not_waited_for() {
    assert_eq!(left_after(Some(10_101), &[(10_101, false)]), ms(0));
    assert_eq!(left_after(None, &[(70_000, false)]), ms(0));
    assert_eq!(left_after(None, &[]), ms(0));
}

#[test]
fn one_removed_as_it_comes_is_waited_for() {
    assert_eq!(left_after(Some(10_100), &[(10_100, false)]), ms(1_100));
    assert_eq!(left_after(None, &[(10_000, false)]), ms(1_000));
    assert_eq!(left_after(None, &[(9_400, false)]), ms(400));
}

#[test]
fn one_that_left_the_schedule_is_waited_for() {
    assert_eq!(left_after(Some(9_900), &[]), ms(900));
    assert_eq!(left_after(Some(9_000), &[]), ms(0), "it is there");
    assert_eq!(left_after(Some(2_000), &[]), ms(0));
    // The machine's clock was set again, so it came sooner than this run's own count.
    assert_eq!(left_after(Some(70_000), &[]), ms(1_100));
}

#[test]
fn one_that_windows_keeps_is_waited_for() {
    assert_eq!(left_after(None, &[(70_000, true)]), ms(1_100));
    assert_eq!(left_after(None, &[(10_050, true)]), ms(1_050));
}

/// Windows kept it at 10 s, and it left the schedule by itself at 70 s.
#[test]
fn one_that_windows_kept_is_known_later() {
    let start = Instant::now();
    let kept = Waiting {
        id: id(1),
        due: start + ms(70_000),
        is_refused: true,
    };
    let mut arrivals = Arrivals::default();
    arrivals.is_scheduled(id(1), kept.due);
    arrivals.note(&[id(1)], &[kept], start + ms(10_000));
    let now = start + ms(70_200);
    arrivals.note(&[id(1)], &[], now);
    assert_eq!(arrivals.left(id(1), now), ms(800));
}

#[test]
fn each_id_waits_for_its_own() {
    let now = Instant::now();
    let mut arrivals = Arrivals::default();
    arrivals.is_scheduled(id(1), now);
    arrivals.is_scheduled(id(2), now);
    arrivals.note(&[id(1)], &[], now);
    assert_eq!(arrivals.left(id(1), now), ms(1_000));
    assert_eq!(arrivals.left(id(2), now), ms(0));
    // A look that finds nothing new leaves the wait as it is.
    arrivals.note(&[id(1)], &[], now + ms(300));
    assert_eq!(arrivals.left(id(1), now + ms(300)), ms(700));
}
