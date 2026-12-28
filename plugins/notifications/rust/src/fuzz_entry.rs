//! Entry point of the `notifications_show` fuzz target in `fuzz/`. Built only with `--cfg fuzzing`.

use crate::platform::request::{
    UncheckedPost, decode_schedule, decode_show, read_remove, read_schedule, read_show,
};
use crate::platform::{PostedLockScreen, PostedNotification};
use crate::{
    MAX_CHANNEL_ID_BYTES, MAX_NOTIFICATIONS, MAX_SCHEDULE_AHEAD_MS, MAX_TEXT_BYTES,
    MAX_TITLE_BYTES, NotificationId, wire,
};

/// Reads `bytes` as a `SHOW`, as a `SCHEDULE` and as a `REMOVE` request. A request that decodes has
/// to be the bytes that the app's half writes for the same notification. One that also passes the
/// rules is within every limit, and what a system that cannot hide it gets has no hidden text.
/// `fuzz/seed-notifications-vectors.sh` writes the seeds.
pub fn notifications_show(bytes: &[u8]) {
    if let Ok(id) = read_remove(bytes) {
        assert_eq!(wire::remove(id), bytes);
    }
    let show = decode_show(bytes).ok();
    let schedule = decode_schedule(bytes).ok();
    for post in [&show, &schedule].into_iter().flatten() {
        assert_is_written_back(post, bytes);
    }
    for post in [read_show(bytes), read_schedule(bytes)]
        .into_iter()
        .flatten()
    {
        assert!(post.id.number() < MAX_NOTIFICATIONS);
        assert!(
            post.after_ms
                .is_none_or(|ms| (1..=MAX_SCHEDULE_AHEAD_MS).contains(&ms))
        );
        assert_within_limits(&post.notification);
        assert_keeps_a_hidden_text(&post.notification);
    }
}

fn assert_is_written_back(post: &UncheckedPost<'_>, bytes: &[u8]) {
    let Some(id) = NotificationId::try_new(post.number) else {
        return;
    };
    let written = match post.after_ms {
        None => wire::show(id, &post.notification),
        Some(after_ms) => wire::schedule(id, after_ms, &post.notification),
    };
    assert_eq!(written.finish(), bytes);
}

fn assert_keeps_a_hidden_text(notification: &PostedNotification<'_>) {
    let is_hidden = notification.lock_screen == PostedLockScreen::Hidden;
    let given = notification.without_hidden_text();
    assert_eq!(given.title, notification.title);
    assert_eq!(given.text, notification.text.filter(|_| !is_hidden));
}

/// Does not use the rules' own functions, so a fault in them shows.
fn assert_within_limits(notification: &PostedNotification<'_>) {
    let public_title = match notification.lock_screen {
        PostedLockScreen::ShownUnlessUserHidesContent { public_title } => public_title,
        PostedLockScreen::Hidden | PostedLockScreen::Shown => None,
    };
    let texts = [
        (Some(notification.title), MAX_TITLE_BYTES),
        (notification.text, MAX_TEXT_BYTES),
        (notification.channel.name, MAX_TITLE_BYTES),
        (public_title, MAX_TITLE_BYTES),
    ];
    for (text, max_bytes) in texts {
        let text = text.unwrap_or_default();
        assert!(text.len() <= max_bytes);
        let is_refused = |c: char| c.is_control() || c == '\u{202E}' || c == '\u{200B}';
        assert!(!text.chars().any(is_refused));
    }
    let titles = [
        Some(notification.title),
        notification.channel.name,
        public_title,
    ];
    assert!(titles.into_iter().flatten().all(|t| !t.trim().is_empty()));
    let id = notification.channel.id;
    assert!((1..=MAX_CHANNEL_ID_BYTES).contains(&id.len()));
    assert!(
        id.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    );
    assert!(notification.channel.name.is_some() || id == "default");
}
