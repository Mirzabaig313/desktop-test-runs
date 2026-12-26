//! When a notification is gone for certain, and what shows while the app is in front.

use std::sync::Arc;
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_plugin_live_update::platform::{PostedContent, PostedLockScreen, Removal};

use super::{Notice, NoticeId, Notifier, Posts, presentation};
use crate::tests::fake::{Asked, FakeCenter};
use crate::tests::{LONG, RUN};

const LIST: usize = 1 << 3;
const LIST_AND_BANNER: usize = LIST | 1 << 4;

fn notifier(center: &Arc<FakeCenter>, posts: &Arc<Posts>, wait: Duration) -> Notifier {
    Notifier::new(Arc::clone(center) as _, Arc::clone(posts)).with_wait(wait)
}

fn fakes() -> (Arc<FakeCenter>, Arc<Posts>) {
    (Arc::new(FakeCenter::new()), Arc::new(Posts::new(RUN)))
}

fn list(center: &FakeCenter, id: NoticeId) {
    center.read(|state| state.list.push(id));
}

/// A post in `slot` that nothing ended.
fn post(posts: &Posts, slot: usize) -> NoticeId {
    posts.begin(slot, posts.ends(slot)).expect("a post")
}

fn end(notifier: &Notifier, slots: &[usize]) -> Result<Removal, PluginError> {
    notifier.begin_end(slots).finish()
}

#[test]
fn a_listed_post_that_goes_is_done() {
    let (center, posts) = fakes();
    let id = post(&posts, 1);
    list(&center, id);
    assert_eq!(
        end(&notifier(&center, &posts, LONG), &[1]),
        Ok(Removal::Done)
    );
    assert!(center.read(|state| state.list.is_empty()));
    assert_eq!(presentation(&posts, Some(id), true), 0, "nor in front");
}

#[test]
fn a_post_not_listed_is_asked_for() {
    let (center, posts) = fakes();
    let notifier = notifier(&center, &posts, LONG);
    post(&posts, 1);
    assert_eq!(end(&notifier, &[0]), Ok(Removal::Done), "another slot");
    assert_eq!(end(&notifier, &[0, 1]), Ok(Removal::Asked));
    assert_eq!(end(&notifier, &[1]), Ok(Removal::Done), "the second end");
    // The system takes the post only now, and delivers it later still.
    posts.landed(1);
    assert_eq!(end(&notifier, &[1]), Ok(Removal::Asked));
}

#[test]
fn an_older_post_proves_nothing_of_a_newer() {
    let (center, posts) = fakes();
    let old = post(&posts, 1);
    post(&posts, 1);
    list(&center, old);
    let end = end(&notifier(&center, &posts, LONG), &[1]);
    assert_eq!(end, Ok(Removal::Asked));
}

#[test]
fn what_an_earlier_run_left_goes() {
    let (center, posts) = fakes();
    list(
        &center,
        NoticeId {
            slot: 3,
            run: RUN + 1,
            number: 70,
        },
    );
    let end = end(&notifier(&center, &posts, LONG), &[0, 1, 2, 3]);
    assert_eq!(end, Ok(Removal::Done));
    assert!(center.read(|state| state.list.is_empty()));
}

#[test]
fn a_slow_removal_is_waited_for() {
    let (center, posts) = fakes();
    list(&center, post(&posts, 1));
    list(&center, post(&posts, 2));
    center.read(|state| state.removals_ignored = 2);
    assert_eq!(
        end(&notifier(&center, &posts, LONG), &[1]),
        Ok(Removal::Done)
    );
    assert_eq!(center.read(|state| state.removed.len()), 3, "asked again");
    assert_eq!(center.read(|state| state.list.len()), 1, "the other stays");
}

#[test]
fn a_notification_that_stays_is_an_error() {
    let (center, posts) = fakes();
    list(&center, post(&posts, 1));
    center.read(|state| state.removals_ignored = usize::MAX);
    assert!(end(&notifier(&center, &posts, Duration::ZERO), &[1]).is_err());
}

#[test]
fn a_silent_list_still_gets_the_removal() {
    let (center, posts) = fakes();
    center.read(|state| state.holds = Some(Asked::List));
    assert!(end(&notifier(&center, &posts, Duration::ZERO), &[1]).is_err());
    assert_eq!(center.read(|state| state.removed.clone()), [[1]]);
}

#[test]
fn only_a_running_live_update_shows_in_front() {
    let posts = Posts::new(RUN);
    let id = post(&posts, 1);
    assert_eq!(presentation(&posts, Some(id), true), LIST_AND_BANNER);
    assert_eq!(presentation(&posts, Some(id), false), LIST);
    assert_eq!(presentation(&posts, None, true), 0, "not this crate's");
    let no_number = NoticeId { number: 0, ..id };
    assert_eq!(presentation(&posts, Some(no_number), true), 0);
    posts.end(&[1]);
    assert_eq!(presentation(&posts, Some(id), true), 0, "it ended");
    let next = post(&posts, 1);
    assert_eq!(presentation(&posts, Some(id), true), 0, "still over");
    assert_eq!(presentation(&posts, Some(next), true), LIST_AND_BANNER);
}

/// The engine gives a hidden live update's title only; the notice does not rely on it.
#[test]
fn a_hidden_notice_drops_its_text() {
    let id = NoticeId {
        slot: 0,
        run: RUN,
        number: 1,
    };
    let mut content = PostedContent::new("T");
    content.text = Some("B");
    assert_eq!(Notice::of(id, true, &content).body, None);
    content.lock_screen = PostedLockScreen::Shown;
    assert_eq!(Notice::of(id, true, &content).body, Some("B"));
}

/// A post of a killed run, or of a second instance, has numbers of its own.
#[test]
fn another_runs_post_proves_nothing() {
    let (center, posts) = fakes();
    let id = post(&posts, 1);
    let other = NoticeId {
        run: RUN + 1,
        number: 70,
        ..id
    };
    list(&center, other);
    assert_eq!(
        end(&notifier(&center, &posts, LONG), &[1]),
        Ok(Removal::Asked)
    );
    assert_eq!(presentation(&posts, Some(other), true), 0, "nor in front");
}

#[test]
fn an_end_refuses_the_post_behind_it() {
    let posts = Posts::new(RUN);
    let (own, other) = (posts.ends(1), posts.ends(2));
    posts.end(&[1]);
    assert_eq!(posts.begin(1, own), None);
    assert!(posts.begin(2, other).is_some(), "another slot");
    assert!(posts.begin(1, posts.ends(1)).is_some(), "a later show");
}

#[test]
fn a_removal_is_asked_for_before_any_wait() {
    let (center, posts) = fakes();
    let notifier = notifier(&center, &posts, LONG);
    let ending = notifier.begin_end(&[1]);
    assert_eq!(center.read(|state| state.removed.clone()), [[1]]);
    assert_eq!(ending.finish(), Ok(Removal::Done));
}
