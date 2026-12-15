//! One show in flight and one waiting content per live update, the newest content winning, and
//! the live update's life from `start` to its end.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::plugin::PluginError;
use framebind_core::{BuildCx, effect};
use framebind_test::TestApp;

use super::{Phone, screen, show_of, shown, titled_as, titles};
use crate::wire::{END, END_ALL, SHOW};
use crate::{
    ContentError, LiveContent, LiveState, LiveUpdate, LiveUpdateError, MAX_LIVE_UPDATES, Promotion,
    Refusal, end_all, start,
};

/// The answer "removed" with a promotion byte.
const REMOVED: [u8; 2] = [3, 0];

#[test]
fn the_first_show_is_sent_at_once() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("Upload"))).expect("starts");
    let shows = phone.calls(SHOW);
    assert_eq!(titles(&shows), ["Upload"]);
    assert_eq!(phone.update(|| live.state()), LiveState::Starting);
}

#[test]
fn only_the_last_of_two_updates_is_sent() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    phone
        .update(|| live.update(titled_as("C")))
        .expect("updates");
    let first = phone.calls(SHOW);
    assert_eq!(titles(&first), ["A"], "nothing is sent while a show waits");

    phone.reply(first[0].id, shown(1));
    assert_eq!(titles(&phone.calls(SHOW)), ["A", "C"]);
}

#[test]
fn ten_updates_send_one() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("first"))).expect("starts");
    for n in 0..10 {
        phone
            .update(|| live.update(titled_as(&format!("update {n}"))))
            .expect("updates");
    }
    let first = phone.calls(SHOW);
    phone.reply(first[0].id, shown(1));
    assert_eq!(titles(&phone.calls(SHOW)), ["first", "update 9"]);
}

#[test]
fn an_idle_answer_sends_nothing() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let first = phone.calls(SHOW);
    phone.reply(first[0].id, shown(1));
    assert_eq!(phone.calls(SHOW).len(), 1);

    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    assert_eq!(
        phone.calls(SHOW).len(),
        2,
        "idle, so the update is sent at once"
    );
}

#[test]
fn an_end_during_a_show_stops_later_shows() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    let shows = phone.calls(SHOW);
    let id = show_of(&shows[0]).0;

    live.end();
    phone.deliver();
    let ends = phone.calls(END);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].payload, id.to_le_bytes());

    phone.reply(shows[0].id, shown(1));
    assert_eq!(titles(&phone.calls(SHOW)), ["A"], "B is never sent");
}

#[test]
fn an_answer_after_the_end_changes_nothing() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let shows = phone.calls(SHOW);
    phone.update(end_all);
    phone.reply(shows[0].id, shown(0));
    assert_eq!(phone.update(|| live.state()), LiveState::Ended);
    assert_eq!(phone.calls(SHOW).len(), 1);
}

#[test]
fn a_removed_answer_ends_the_updates() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let shows = phone.calls(SHOW);
    phone.reply(shows[0].id, Ok(REMOVED.to_vec()));
    assert_eq!(phone.update(|| live.state()), LiveState::Removed);
    assert_eq!(
        phone.update(|| live.update(titled_as("B"))),
        Err(LiveUpdateError::Ended)
    );
    assert_eq!(
        phone.update(|| live.update(titled_as(""))),
        Err(LiveUpdateError::Ended),
        "an ended live update answers Ended before it checks the content"
    );
    assert_eq!(phone.calls(SHOW).len(), 1);

    drop(live);
    phone.deliver();
    assert!(
        phone.calls(END).is_empty(),
        "the notification is gone already"
    );
}

#[test]
fn a_shown_answer_sets_the_promotion() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    for (byte, promotion) in [
        (0, Promotion::Promoted),
        (1, Promotion::Requested),
        (2, Promotion::NotAllowed),
        (3, Promotion::Unsupported),
    ] {
        let id = phone.calls(SHOW).last().expect("a show").id;
        phone.reply(id, shown(byte));
        assert_eq!(
            phone.update(|| live.state()),
            LiveState::Shown { promotion }
        );
        phone
            .update(|| live.update(titled_as("next")))
            .expect("updates");
    }
}

#[test]
fn a_fifth_start_waits_for_a_free_slot() {
    let mut phone = Phone::new();
    let mut handles: Vec<LiveUpdate> = (0..MAX_LIVE_UPDATES)
        .map(|n| {
            phone
                .update(|| start(titled_as(&format!("live {n}"))))
                .expect("starts")
        })
        .collect();
    assert!(matches!(
        phone.update(|| start(titled_as("fifth"))),
        Err(LiveUpdateError::TooManyLiveUpdates)
    ));
    assert_eq!(phone.calls(SHOW).len(), MAX_LIVE_UPDATES);

    handles.pop();
    phone.deliver();
    assert!(phone.update(|| start(titled_as("again"))).is_ok());
}

#[test]
fn bad_content_takes_no_slot_and_sends_nothing() {
    let mut phone = Phone::new();
    for _ in 0..=MAX_LIVE_UPDATES {
        assert!(matches!(
            phone.update(|| start(LiveContent::default())),
            Err(LiveUpdateError::Content(ContentError::EmptyTitle))
        ));
    }
    assert!(phone.calls(SHOW).is_empty());
    let live = phone.update(|| start(titled_as("A"))).expect("starts");

    assert!(matches!(
        phone.update(|| live.update(titled_as(""))),
        Err(LiveUpdateError::Content(ContentError::EmptyTitle))
    ));
    phone
        .update(|| live.update(titled_as("kept")))
        .expect("updates");
    assert!(matches!(
        phone.update(|| live.update(titled_as(""))),
        Err(LiveUpdateError::Content(ContentError::EmptyTitle))
    ));
    let first = phone.calls(SHOW);
    phone.reply(first[0].id, shown(1));
    assert_eq!(
        titles(&phone.calls(SHOW)),
        ["A", "kept"],
        "a refused update replaces nothing"
    );
}

#[test]
fn a_dropped_handle_sends_an_end_later() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let shows = phone.calls(SHOW);
    phone.reply(shows[0].id, shown(1));
    let id = show_of(&shows[0]).0;

    drop(live);
    assert!(phone.calls(END).is_empty(), "the drop sends nothing itself");
    phone.deliver();
    let ends = phone.calls(END);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].payload, id.to_le_bytes());
}

#[test]
fn end_all_sends_one_end_and_no_show() {
    let mut phone = Phone::new();
    let first = phone.update(|| start(titled_as("A"))).expect("starts");
    let second = phone.update(|| start(titled_as("B"))).expect("starts");
    phone
        .update(|| first.update(titled_as("A2")))
        .expect("updates");
    let shows = phone.calls(SHOW);

    phone.update(end_all);
    assert_eq!(phone.calls(END_ALL).len(), 1);
    for show in &shows {
        phone.reply(show.id, shown(1));
    }
    assert_eq!(phone.calls(SHOW).len(), 2, "A2 is never sent");
    for live in [&first, &second] {
        assert_eq!(phone.update(|| live.state()), LiveState::Ended);
        assert_eq!(
            phone.update(|| live.update(titled_as("late"))),
            Err(LiveUpdateError::Ended)
        );
    }

    drop((first, second));
    phone.deliver();
    assert!(phone.calls(END).is_empty(), "end-all already ended them");
    assert_eq!(phone.calls(END_ALL).len(), 1);
}

#[test]
fn an_ended_update_keeps_its_slot() {
    let mut phone = Phone::new();
    let handles: Vec<LiveUpdate> = (0..MAX_LIVE_UPDATES)
        .map(|_| phone.update(|| start(titled_as("A"))).expect("starts"))
        .collect();
    phone.update(end_all);
    assert!(matches!(
        phone.update(|| start(titled_as("B"))),
        Err(LiveUpdateError::TooManyLiveUpdates)
    ));
    drop(handles);
    phone.deliver();
    assert!(phone.update(|| start(titled_as("B"))).is_ok());
}

#[test]
fn a_refused_update_keeps_its_slot() {
    let mut phone = Phone::new();
    phone.answer_with(|_| Ok(vec![1, 3]));
    let handles: Vec<LiveUpdate> = (0..MAX_LIVE_UPDATES)
        .map(|_| phone.update(|| start(titled_as("A"))).expect("starts"))
        .collect();
    phone.deliver();
    for live in &handles {
        assert_eq!(
            phone.update(|| live.state()),
            LiveState::Refused(Refusal::NotificationsOff)
        );
        assert_eq!(
            phone.update(|| live.update(titled_as("B"))),
            Err(LiveUpdateError::Ended)
        );
    }
    assert!(matches!(
        phone.update(|| start(titled_as("C"))),
        Err(LiveUpdateError::TooManyLiveUpdates)
    ));
    assert_eq!(
        phone.calls(SHOW).len(),
        MAX_LIVE_UPDATES,
        "no show after a refusal"
    );
}

#[test]
fn every_live_update_has_its_own_id() {
    let mut phone = Phone::new();
    let first = phone.update(|| start(titled_as("A"))).expect("starts");
    let second = phone.update(|| start(titled_as("B"))).expect("starts");
    drop(first);
    phone.deliver();
    let third = phone.update(|| start(titled_as("C"))).expect("starts");
    let ids: Vec<u32> = phone.calls(SHOW).iter().map(|s| show_of(s).0).collect();
    assert_eq!(ids.len(), 3);
    assert!(
        ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2],
        "{ids:?}"
    );
    drop((second, third));
}

#[test]
fn with_no_native_side_the_state_is_unavailable() {
    // An app that never got a native side: its calls are answered `Missing`.
    let mut bare = TestApp::new(|| |cx: &mut BuildCx| cx.element());
    let live = bare.update(|| start(titled_as("A"))).expect("starts");
    assert_eq!(bare.update(|| live.state()), LiveState::Starting);
    bare.app_mut().deliver_plugin();
    assert_eq!(
        bare.update(|| live.state()),
        LiveState::Refused(Refusal::Unavailable)
    );
}

#[test]
fn a_show_outlives_the_screen_that_made_it() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    let live = phone
        .update(|| screen.run(|| start(titled_as("A"))))
        .expect("starts");
    let shows = phone.calls(SHOW);
    phone.update(|| screen.dispose());

    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    phone.reply(shows[0].id, shown(1));
    assert_eq!(titles(&phone.calls(SHOW)), ["A", "B"]);
    assert_eq!(
        phone.update(|| live.state()),
        LiveState::Shown {
            promotion: Promotion::Requested
        }
    );
}

#[test]
fn a_screen_start_outlives_the_screen() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    let first = phone
        .update(|| screen.run(|| start(titled_as("A"))))
        .expect("starts");
    phone.update(|| screen.dispose());
    let second = phone.update(|| start(titled_as("B"))).expect("starts");
    phone
        .update(|| second.update(titled_as("C")))
        .expect("updates");
    assert_eq!(phone.update(|| first.state()), LiveState::Starting);
    assert_eq!(titles(&phone.calls(SHOW)), ["A", "B"]);
}

#[test]
fn the_state_is_a_tracked_read() {
    let mut phone = Phone::new();
    let live = Rc::new(phone.update(|| start(titled_as("A"))).expect("starts"));
    let seen: Rc<RefCell<Vec<LiveState>>> = Rc::default();
    let (reader, log) = (Rc::clone(&live), Rc::clone(&seen));
    phone.update(|| effect(move || log.borrow_mut().push(reader.state())));
    let shows = phone.calls(SHOW);
    phone.reply(shows[0].id, shown(0));
    assert_eq!(
        *seen.borrow(),
        [
            LiveState::Starting,
            LiveState::Shown {
                promotion: Promotion::Promoted
            }
        ]
    );
}

#[test]
fn a_waiting_update_asks_for_no_frame() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    phone.deliver();
    phone.app.assert_at_rest();
    phone.app.assert_steady();

    let shows = phone.calls(SHOW);
    phone.reply(shows[0].id, shown(1));
    phone.app.assert_at_rest();
    assert!(
        phone.app.app().next_deadline_ns().is_none(),
        "the plugin sets no timer"
    );
}

#[test]
fn a_released_live_update_frees_its_reactive_nodes() {
    let mut phone = Phone::new();
    phone.answer_with(|method| if method == SHOW { shown(1) } else { Ok(vec![]) });
    let cycle = |phone: &mut Phone| {
        let live = phone.update(|| start(titled_as("A"))).expect("starts");
        phone.deliver();
        drop(live);
        phone.deliver();
    };
    // The first cycle makes the plugin's scope and its receiver.
    cycle(&mut phone);
    let before = phone.app.counts().live_reactive_nodes;
    for _ in 0..3 {
        cycle(&mut phone);
    }
    assert_eq!(phone.app.counts().live_reactive_nodes, before);
}

#[test]
fn a_refused_update_sends_no_end() {
    let cases: [(Result<Vec<u8>, PluginError>, usize); 4] = [
        (Ok(vec![1, 3]), 0),
        (Ok(vec![2, 1]), 0),
        (Err(PluginError::Missing), 0),
        (Err(PluginError::BadMessage), 1),
    ];
    for (answer, ends) in cases {
        let mut phone = Phone::new();
        let shown_answer = answer.clone();
        phone.answer_with(move |method| {
            if method == SHOW {
                shown_answer.clone()
            } else {
                Ok(vec![])
            }
        });
        let live = phone.update(|| start(titled_as("A"))).expect("starts");
        phone.deliver();
        drop(live);
        phone.deliver();
        assert_eq!(phone.calls(END).len(), ends, "{answer:?}");
    }
}

#[test]
fn a_shown_then_refused_update_sends_its_end() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let first = phone.calls(SHOW)[0].id;
    phone.reply(first, shown(1));
    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    let second = phone.calls(SHOW)[1].id;
    phone.reply(second, Ok(vec![1, 3]));
    drop(live);
    phone.deliver();
    assert_eq!(
        phone.calls(END).len(),
        1,
        "the first show may still be posted"
    );
}
