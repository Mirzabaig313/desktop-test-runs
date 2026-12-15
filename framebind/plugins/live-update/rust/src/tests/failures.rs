//! What the plugin does with every `PluginError` and with a reply it cannot read.

use framebind_core::plugin::PluginError;

use super::{Phone, fill_the_inbox, show_of, shown, titled_as, titles};
use crate::wire::{END, END_ALL, SHOW};
use crate::{LiveState, MAX_BUSY_RETRIES, Promotion, Refusal, end_all, start};

/// The number of sends a Busy answer allows: the first and each retry.
const SENDS: usize = 1 + MAX_BUSY_RETRIES as usize;

fn busy() -> Result<Vec<u8>, PluginError> {
    Err(PluginError::Busy)
}

/// The state of a live update whose show the native side answered with `answer`.
fn state_after(answer: Result<Vec<u8>, PluginError>) -> LiveState {
    let mut phone = Phone::new();
    phone.answer_with(move |_| answer.clone());
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone.deliver();
    let state = phone.update(|| live.state());
    drop(live);
    state
}

#[test]
fn every_plugin_error_becomes_a_state() {
    let failed = LiveState::Refused(Refusal::Failed);
    let unavailable = LiveState::Refused(Refusal::Unavailable);
    let cases = [
        (PluginError::Missing, unavailable),
        (PluginError::HostGone, unavailable),
        (PluginError::UnknownMethod, unavailable),
        (PluginError::TooLarge, failed),
        (PluginError::BadMessage, failed),
        (
            PluginError::Plugin {
                code: -1,
                message: "IllegalStateException".to_owned(),
            },
            failed,
        ),
        (
            PluginError::Plugin {
                code: 7,
                message: "other".to_owned(),
            },
            failed,
        ),
        (PluginError::TimedOut, failed),
        (PluginError::Cancelled, failed),
    ];
    for (error, state) in cases {
        assert_eq!(state_after(Err(error.clone())), state, "{error:?}");
    }
}

#[test]
fn a_refusing_answer_becomes_a_refusal() {
    assert_eq!(
        state_after(Ok(vec![1, 2])),
        LiveState::Refused(Refusal::NotificationsOff)
    );
    assert_eq!(
        state_after(Ok(vec![2, 1])),
        LiveState::Refused(Refusal::ChannelOff)
    );
    assert_eq!(state_after(Ok(vec![3, 0])), LiveState::Removed);
    assert_eq!(
        state_after(shown(2)),
        LiveState::Shown {
            promotion: Promotion::NotAllowed
        }
    );
}

#[test]
fn an_unreadable_show_answer_is_a_failure() {
    let failed = LiveState::Refused(Refusal::Failed);
    for bytes in [vec![], vec![0], vec![4, 0], vec![0, 4], vec![0, 0, 0]] {
        assert_eq!(state_after(Ok(bytes.clone())), failed, "{bytes:?}");
    }
}

#[test]
fn a_refusal_drops_the_waiting_content() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    let shows = phone.calls(SHOW);
    phone.reply(shows[0].id, Err(PluginError::Missing));
    assert_eq!(
        phone.update(|| live.state()),
        LiveState::Refused(Refusal::Unavailable)
    );
    assert_eq!(titles(&phone.calls(SHOW)), ["A"]);
}

#[test]
fn an_answer_for_an_unknown_call_changes_nothing() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone.reply(9_999, shown(0));
    assert_eq!(phone.update(|| live.state()), LiveState::Starting);
    assert_eq!(phone.calls(SHOW).len(), 1);
}

#[test]
fn a_busy_show_goes_out_again_unchanged() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let first = phone.calls(SHOW);
    phone.reply(first[0].id, busy());

    let shows = phone.calls(SHOW);
    assert_eq!(shows.len(), 2, "the empty waiting slot is filled again");
    assert_eq!(shows[0].payload, shows[1].payload);
    assert_eq!(phone.update(|| live.state()), LiveState::Starting);
    phone.reply(shows[1].id, shown(1));
    assert_eq!(
        phone.update(|| live.state()),
        LiveState::Shown {
            promotion: Promotion::Requested
        }
    );
}

#[test]
fn a_busy_show_fails_at_the_bound() {
    let mut phone = Phone::new();
    phone.answer_with(|_| busy());
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone.deliver();
    let shows = phone.calls(SHOW);
    assert_eq!(shows.len(), SENDS);
    assert!(shows.iter().all(|sent| sent.payload == shows[0].payload));
    assert_eq!(
        phone.update(|| live.state()),
        LiveState::Refused(Refusal::Failed)
    );
    phone.deliver();
    assert_eq!(phone.calls(SHOW).len(), SENDS, "no send after the last");
}

#[test]
fn newer_content_replaces_a_busy_show() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    let first = phone.calls(SHOW);
    phone.reply(first[0].id, busy());
    assert_eq!(titles(&phone.calls(SHOW)), ["A", "B"]);
}

#[test]
fn a_good_answer_resets_the_busy_streak() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    for round in 0..2 {
        for _ in 0..MAX_BUSY_RETRIES {
            let id = phone.calls(SHOW).last().expect("a show").id;
            phone.reply(id, busy());
        }
        let id = phone.calls(SHOW).last().expect("a show").id;
        phone.reply(id, shown(1));
        assert_eq!(
            phone.update(|| live.state()),
            LiveState::Shown {
                promotion: Promotion::Requested
            },
            "round {round}"
        );
        phone
            .update(|| live.update(titled_as("next")))
            .expect("updates");
    }
}

#[test]
fn a_busy_streak_is_bounded_whatever_the_updates() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("first"))).expect("starts");
    for round in 0..4 * SENDS {
        if phone.update(|| live.state()) == LiveState::Refused(Refusal::Failed) {
            break;
        }
        // A new update before each answer gives the retry fresh content every time.
        phone
            .update(|| live.update(titled_as(&format!("round {round}"))))
            .ok();
        let id = phone.calls(SHOW).last().expect("a show").id;
        phone.reply(id, busy());
    }
    assert_eq!(
        phone.update(|| live.state()),
        LiveState::Refused(Refusal::Failed)
    );
    assert_eq!(phone.calls(SHOW).len(), SENDS);
}

#[test]
fn a_busy_show_fails_when_retry_is_refused() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let first = phone.calls(SHOW);
    fill_the_inbox(&mut phone);
    phone.reply(first[0].id, busy());
    assert_eq!(
        phone.update(|| live.state()),
        LiveState::Refused(Refusal::Failed)
    );
}

#[test]
fn a_retry_never_ends_a_live_update() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let first = phone.calls(SHOW);
    phone.reply(first[0].id, busy());
    assert!(phone.calls(END).is_empty());
    assert!(phone.calls(END_ALL).is_empty());
    assert!(phone.update(|| live.update(titled_as("B"))).is_ok());
}

#[test]
fn a_busy_end_stops_at_the_bound() {
    let mut phone = Phone::new();
    phone.answer_with(|method| if method == END { busy() } else { shown(1) });
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone.deliver();
    drop(live);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), SENDS);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), SENDS, "no send after the last");
}

#[test]
fn a_busy_end_all_stops_at_the_bound() {
    let mut phone = Phone::new();
    phone.answer_with(|method| match method {
        SHOW => shown(1),
        _ => busy(),
    });
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone.deliver();
    phone.update(end_all);
    phone.deliver();
    assert_eq!(
        phone.calls(END_ALL).len(),
        1,
        "the end-all is not sent again"
    );
    let ends = phone.calls(END);
    let id = show_of(&phone.calls(SHOW)[0]).0;
    assert_eq!(
        ends.len(),
        MAX_BUSY_RETRIES as usize,
        "the first send was the end-all"
    );
    assert!(ends.iter().all(|sent| sent.payload == id.to_le_bytes()));
    drop(live);
}

#[test]
fn a_retried_end_all_spares_a_newer_update() {
    let mut phone = Phone::new();
    phone.answer_with(|method| match method {
        SHOW => shown(1),
        END_ALL => busy(),
        _ => Ok(vec![]),
    });
    let old = phone.update(|| start(titled_as("A"))).expect("starts");
    phone.deliver();
    let newer = phone
        .update(|| {
            end_all();
            start(titled_as("B"))
        })
        .expect("starts");
    phone.deliver();

    let shows = phone.calls(SHOW);
    let (old_id, new_id) = (show_of(&shows[0]).0, show_of(&shows[1]).0);
    assert_eq!(phone.calls(END_ALL).len(), 1, "a retry would end B too");
    let ends = phone.calls(END);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].payload, old_id.to_le_bytes());
    assert!(ends.iter().all(|sent| sent.payload != new_id.to_le_bytes()));
    assert_eq!(
        phone.update(|| newer.state()),
        LiveState::Shown {
            promotion: Promotion::Requested
        }
    );
    drop((old, newer));
}

#[test]
fn other_end_failures_are_not_retried() {
    for error in [
        PluginError::Missing,
        PluginError::HostGone,
        PluginError::TooLarge,
        PluginError::BadMessage,
        PluginError::UnknownMethod,
        PluginError::TimedOut,
    ] {
        let mut phone = Phone::new();
        let answer = error.clone();
        phone.answer_with(move |method| {
            if method == END {
                Err(answer.clone())
            } else {
                shown(1)
            }
        });
        let live = phone.update(|| start(titled_as("A"))).expect("starts");
        phone.deliver();
        drop(live);
        phone.deliver();
        assert_eq!(phone.calls(END).len(), 1, "{error:?}");
    }
}

#[test]
fn a_busy_end_stops_when_retry_is_refused() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    drop(live);
    phone.deliver();
    let ends = phone.calls(END);
    assert_eq!(ends.len(), 1);
    fill_the_inbox(&mut phone);
    phone.reply(ends[0].id, busy());
    assert_eq!(phone.calls(END).len(), 1, "nothing was queued");
}

#[test]
fn a_busy_show_keeps_its_text() {
    let mut phone = Phone::new();
    let live = phone
        .update(|| start(titled_as("Seen again")))
        .expect("starts");
    let first = phone.calls(SHOW);
    phone.reply(first[0].id, busy());
    let shows = phone.calls(SHOW);
    assert_eq!(show_of(&shows[1]).1.title, "Seen again");
    drop(live);
}
