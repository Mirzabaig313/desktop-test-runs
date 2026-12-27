//! What an app writes: the rules of a notification, its ids, and what `Debug` shows.

use crate::{
    CHANNEL, ContentError, Field, Importance, LockScreen, MAX_CHANNELS, MAX_NOTIFICATIONS,
    Notification, NotificationChannel, NotificationError, NotificationId, Place, Tap,
};
use framebind_test::TestApp;
use framebind_test::plugin::{assert_channel_contract, assert_channel_limit};

use super::Phone;
use crate::platform::request::read_show;

const SYNC: NotificationChannel = NotificationChannel::new("sync", "Sync", Importance::Silent);

/// Shows `notification`, and checks that it is refused with `error` and nothing is sent.
#[track_caller]
fn assert_refused(notification: Notification, error: ContentError) {
    let mut phone = Phone::new();
    let heard = phone.show(0, notification);
    phone.deliver();
    assert_eq!(heard.take(), [Err(NotificationError::Content(error))]);
    assert_eq!(phone.calls(), [], "nothing is sent");
}

#[test]
fn an_id_past_23_is_none() {
    assert_eq!(MAX_NOTIFICATIONS, 24);
    for number in 0..24 {
        let id = NotificationId::try_new(number);
        assert_eq!(id, Some(NotificationId::new(number)));
        assert_eq!(id.map(NotificationId::number), Some(number));
    }
    for number in [24, 25, 256, u32::MAX] {
        assert_eq!(NotificationId::try_new(number), None, "{number}");
    }
}

#[test]
#[should_panic(expected = "a notification id is a number from 0 to 23")]
fn new_with_an_id_past_23_panics() {
    let _ = NotificationId::new(24);
}

#[test]
fn a_notification_names_no_place_by_default() {
    assert_eq!(Place::NONE, Place::new(0));
    assert_eq!(Place::default(), Place::NONE);
    assert_eq!(Notification::fixed("Done").posted().place, Place::NONE);
}

#[test]
fn a_notification_is_hidden_by_default() {
    let fixed = Notification::fixed("Done");
    assert_eq!(
        fixed,
        Notification::fixed("Done").lock_screen(LockScreen::Hidden)
    );
    let user = Notification::with_user_text("Done".into(), None);
    assert_eq!(
        user,
        Notification::with_user_text("Done".into(), None).lock_screen(LockScreen::Hidden)
    );
    assert_ne!(
        fixed,
        Notification::fixed("Done").lock_screen(LockScreen::Shown)
    );
}

#[test]
fn every_part_reaches_the_wire() {
    let mut phone = Phone::new();
    let written = || {
        Notification::with_user_text("3 new notes".into(), Some("In the inbox".into()))
            .place(Place::new(7))
            .channel(SYNC)
            .lock_screen(LockScreen::ShownUnlessUserHidesContent {
                public_title: Some("New notes"),
            })
    };
    phone.show(5, written());
    let calls = phone.calls();
    let post = read_show(&calls[0].payload).expect("a show");
    let expected = written();
    assert_eq!(post.id.number(), 5);
    assert_eq!(post.notification, expected.posted());
    assert_eq!(post.notification.title, "3 new notes");
    assert_eq!(post.notification.text, Some("In the inbox"));
    assert_eq!(post.notification.place, Place::new(7));
    assert_eq!(post.notification.channel.id, "sync");
    assert_eq!(post.notification.channel.name, Some("Sync"));
    assert_eq!(post.notification.channel.importance, Importance::Silent);
}

#[test]
fn a_fixed_title_that_shows_nothing_is_refused() {
    for title in ["", " ", "\u{200d}", "\u{2800}\u{fe0f}"] {
        assert_refused(
            Notification::fixed(title),
            ContentError::Empty(Field::Title),
        );
    }
}

#[test]
fn a_users_text_keeps_the_same_rules() {
    let user = |title: &str, text: Option<&str>| {
        Notification::with_user_text(title.into(), text.map(Into::into))
    };
    assert_refused(user("", None), ContentError::Empty(Field::Title));
    assert_refused(
        user(&"t".repeat(97), None),
        ContentError::TooLong(Field::Title),
    );
    assert_refused(
        user("Done", Some(&"x".repeat(193))),
        ContentError::TooLong(Field::Text),
    );
    assert_refused(
        user("a\u{202e}b", None),
        ContentError::BadCharacter(Field::Title),
    );
    assert_refused(
        user("Done", Some("a\nb")),
        ContentError::BadCharacter(Field::Text),
    );
}

#[test]
fn a_public_title_keeps_the_text_rules() {
    assert_refused(
        Notification::fixed("Done").lock_screen(LockScreen::ShownUnlessUserHidesContent {
            public_title: Some("a\u{200b}b"),
        }),
        ContentError::BadCharacter(Field::PublicTitle),
    );
}

#[test]
fn a_public_title_that_shows_nothing_is_refused() {
    for title in ["", " \u{200d}"] {
        assert_refused(
            Notification::fixed("Done").lock_screen(LockScreen::ShownUnlessUserHidesContent {
                public_title: Some(title),
            }),
            ContentError::Empty(Field::PublicTitle),
        );
    }
}

#[test]
fn a_limit_counts_bytes() {
    let long = "é".repeat(49);
    let title = Notification::with_user_text(long, None);
    assert_refused(title, ContentError::TooLong(Field::Title));
}

#[test]
fn a_channels_bad_id_or_name_is_refused() {
    let with = |id, name| {
        Notification::fixed("Done").channel(NotificationChannel::new(id, name, Importance::Normal))
    };
    assert_refused(with("", "Sync"), ContentError::Empty(Field::ChannelId));
    assert_refused(
        with("Sync", "Sync"),
        ContentError::BadCharacter(Field::ChannelId),
    );
    assert_refused(
        with("abcdefghijklmnopqrstuvwxyz0123456", "Sync"),
        ContentError::TooLong(Field::ChannelId),
    );
    assert_refused(with("sync", " "), ContentError::Empty(Field::ChannelName));
}

#[test]
fn a_ninth_channel_is_refused() {
    const IDS: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];
    assert_eq!(
        IDS.len(),
        MAX_CHANNELS,
        "with the default one, one too many"
    );
    let with = |id| {
        Notification::fixed("Done").channel(NotificationChannel::new(id, "N", Importance::Normal))
    };
    let mut phone = Phone::answering(|_| Ok(vec![0]));
    for (last, id) in IDS.iter().enumerate() {
        let heard = phone.show(0, with(id));
        phone.deliver();
        let expected = if last == 7 {
            Err(NotificationError::TooManyChannels)
        } else {
            Ok(())
        };
        assert_eq!(heard.take(), [expected], "{id}");
    }
    assert_eq!(phone.calls().len(), 7);
    let known = [Notification::fixed("Done"), with("a"), with("default")];
    for notification in known {
        let heard = phone.show(0, notification);
        phone.deliver();
        assert_eq!(heard.take(), [Ok(())], "a channel in use still works");
    }
}

#[test]
fn debug_prints_lengths_only() {
    let secret = "zqx";
    let notification = Notification::with_user_text(secret.into(), Some(secret.repeat(2)))
        .place(Place::new(9))
        .channel(NotificationChannel::new("zqx", "zqx", Importance::Urgent))
        .lock_screen(LockScreen::ShownUnlessUserHidesContent {
            public_title: Some("zqx"),
        });
    let printed = format!("{notification:?}");
    assert_eq!(
        printed,
        "Notification { channel_id_len: 3, channel_name_len: Some(3), importance: Urgent, \
         title_len: 3, text_len: Some(6), place: 9, lock_screen: 1, public_title_len: Some(3) }"
    );
    assert!(!format!("{:?}", notification.posted()).contains(secret));
    let channel = NotificationChannel::new("zqx", "zqx", Importance::Urgent);
    assert_eq!(
        format!("{channel:?}"),
        "NotificationChannel { id_len: 3, name_len: Some(3), importance: Urgent }"
    );
    let tap = Tap::new(NotificationId::new(3), Place::new(9));
    assert_eq!(
        format!("{tap:?}"),
        "Tap { id: NotificationId(3), place: Place(9) }"
    );
}

#[test]
fn the_channel_is_the_declared_one() {
    assert_eq!(CHANNEL.name(), "framebind.notifications");
    assert!(CHANNEL.is_sensitive());
    assert_eq!(CHANNEL.message_limit(), 1_024);
    assert_channel_contract(CHANNEL, include_str!("../../Cargo.toml"));
    assert_channel_limit(&mut TestApp::bare(), CHANNEL, crate::wire::SHOW);
}
