//! What each failure of a call is to the app, and the sentences of the errors.

use framebind_core::plugin::PluginError;
use framebind_test::TestApp;

use crate::{
    ContentError, Field, Notification, NotificationError, abilities, access, clear, open_settings,
    remove, request_access, schedule, show,
};

use super::{Heard, Phone, id};

#[test]
fn each_failed_call_has_its_error() {
    let failure = PluginError::Plugin {
        code: 7,
        message: "x".into(),
    };
    for (error, expected) in [
        (PluginError::Missing, NotificationError::Unavailable),
        (PluginError::UnknownMethod, NotificationError::Unavailable),
        (PluginError::HostGone, NotificationError::Unavailable),
        (PluginError::Busy, NotificationError::Busy),
        (
            PluginError::BadMessage,
            NotificationError::Plugin(PluginError::BadMessage),
        ),
        (failure.clone(), NotificationError::Plugin(failure)),
    ] {
        let mut phone = Phone::answering(move |_| Err(error.clone()));
        let heard = phone.show(0, Notification::fixed("Done"));
        phone.deliver();
        assert_eq!(heard.take(), [Err(expected)]);
    }
}

#[test]
fn with_no_half_every_call_is_unavailable() {
    let mut app = TestApp::bare();
    let heard = Heard::default();
    app.update(|| {
        let done = || Notification::fixed("Done");
        show(id(0), done(), heard.listener());
        schedule(id(1), 1, done(), heard.listener());
        remove(id(2), heard.listener());
        clear(heard.listener());
        let (a, b, c, d) = (
            heard.listener(),
            heard.listener(),
            heard.listener(),
            heard.listener(),
        );
        access(|reply| a(reply.map(drop)));
        request_access(|reply| b(reply.map(drop)));
        open_settings(|reply| c(reply.map(drop)));
        abilities(|reply| d(reply.map(drop)));
    });
    app.deliver_plugins();
    assert_eq!(heard.take(), vec![Err(NotificationError::Unavailable); 8]);
}

#[test]
fn each_error_is_a_fixed_sentence() {
    let fields = [
        (Field::ChannelId, "channel id"),
        (Field::ChannelName, "channel name"),
        (Field::Title, "title"),
        (Field::Text, "text"),
        (Field::PublicTitle, "public title"),
    ];
    for (field, name) in fields {
        let sentences = [
            (ContentError::Empty(field), "is empty"),
            (ContentError::TooLong(field), "is too long"),
            (
                ContentError::BadCharacter(field),
                "holds a character that is not allowed",
            ),
        ];
        for (error, rest) in sentences {
            let sentence = format!("the {name} {rest}");
            assert_eq!(error.to_string(), sentence);
            assert_eq!(NotificationError::from(error).to_string(), sentence);
        }
    }
    let off = NotificationError::NotificationsOff.to_string();
    for call in ["`access`", "`request_access`", "`open_settings`"] {
        assert!(off.contains(call), "{off}");
    }
    let unavailable = NotificationError::Unavailable.to_string();
    assert!(unavailable.contains("register"), "{unavailable}");
    let failure = PluginError::Plugin {
        code: 7,
        message: "secret".into(),
    };
    let sentence = NotificationError::from(failure).to_string();
    assert_eq!(sentence, "the plugin failed with code 7");
}
