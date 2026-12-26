//! Which slot a live update gets, and when it gives it back.

use super::*;

#[test]
fn a_late_start_posts_in_the_four_slots() {
    let desk = Desk::swept();
    for id in 1..=5 {
        desk.posted(id, "ended");
        assert_eq!(desk.end(id).answer(), Ok(Vec::new()));
    }
    let slots: Vec<usize> = desk.screen.posts().iter().map(|post| post.0).collect();
    // The free slot that was used longest ago, so a late post of an ended one finds no newer one.
    assert_eq!(slots, [0, 1, 2, 3, 0]);
}

#[test]
fn a_fifth_live_update_is_refused() {
    let desk = Desk::swept();
    for id in 10..14 {
        desk.posted(id, "a title");
    }
    assert_eq!(
        desk.posted(14, "fifth").answer(),
        Err(PluginError::BadMessage)
    );
    assert_eq!(desk.screen.posts().len(), 4);
    // One in play still updates, in its own slot.
    desk.posted(12, "again");
    assert_eq!(desk.screen.titles()[2], (2, "again".to_owned()));
    // The slot an end frees is used again.
    assert_eq!(desk.end(11).answer(), Ok(Vec::new()));
    desk.posted(14, "fifth");
    assert_eq!(desk.screen.titles()[1], (1, "fifth".to_owned()));
}

#[test]
fn a_removed_live_update_frees_its_slot() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.answer_next_show(Ok(reply(Outcome::Removed)));
    let again = desk.posted(1, "one again");
    assert_eq!(desk.counts().0, 0);
    // What the system ended can be on the lock screen still.
    assert_eq!(desk.screen.titles(), []);
    assert_eq!(desk.screen.take_ends(), [Some(0)]);
    // The app's half sends no end for it, and the answer still waits for its interval.
    assert_eq!(again.try_answer(), None);
    desk.engine.advance(1_000);
    assert_eq!(again.answer(), Ok(vec![3, 3]));
}

#[test]
fn a_first_show_refused_frees_its_slot() {
    for (outcome, byte) in [(Outcome::NotificationsOff, 1), (Outcome::ChannelOff, 2)] {
        let desk = Desk::swept();
        desk.screen.answer_next_show(Ok(reply(outcome)));
        let show = desk.posted(1, "one");
        assert_eq!(desk.counts().0, 0);
        desk.engine.advance(1_000);
        assert_eq!(show.answer(), Ok(vec![byte, 3]));
        assert_eq!(desk.screen.take_ends(), []);
    }
}

#[test]
fn a_later_show_refused_keeps_its_slot() {
    for answer in [
        Ok(reply(Outcome::NotificationsOff)),
        Ok(reply(Outcome::ChannelOff)),
        Err(failure()),
    ] {
        let desk = Desk::swept();
        desk.posted(1, "one");
        desk.screen.answer_next_show(answer);
        desk.posted(1, "refused");
        // The first post is on screen still, until the end that the app's half sends.
        assert_eq!(desk.counts().0, 1);
        assert_eq!(desk.screen.take_ends(), []);
        assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
        assert_eq!(desk.screen.titles(), []);
    }
}

#[test]
fn a_first_show_that_failed_is_ended() {
    let desk = Desk::swept();
    desk.screen.answer_next_show(Err(PluginError::Missing));
    // Answered with the clock still.
    assert_eq!(
        desk.show(1, &titled("one")).answer(),
        Err(PluginError::Missing)
    );
    assert_eq!(desk.screen.take_ends(), [Some(0)]);
    assert_eq!(desk.counts(), (0, 0));
}

#[test]
fn an_unknown_live_update_ends_quietly() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    assert_eq!(desk.end(9).answer(), Ok(Vec::new()));
    assert_eq!(desk.screen.take_ends(), []);
    assert_eq!(desk.screen.titles(), [(0, "one".to_owned())]);
}
