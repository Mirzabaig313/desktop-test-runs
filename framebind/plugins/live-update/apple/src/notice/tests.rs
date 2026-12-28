//! What a hidden live update posts, and what the center's delegate is told about one.

use framebind_core::plugin::{HALF_FAILED_CODE, PluginError};
use framebind_notice_center::{Names, NoticeError, Removal as Answer};
use framebind_plugin_live_update::platform::{PostedContent, PostedLockScreen, Removal};

use super::{NAMES, error, notice_of, removal};

/// The engine gives a hidden live update's title only; the notice does not rely on it.
#[test]
fn a_hidden_notice_drops_its_text() {
    let mut content = PostedContent::new("T");
    content.text = Some("B");
    assert_eq!(notice_of(&content).text, None);
    content.lock_screen = PostedLockScreen::Shown;
    assert_eq!(notice_of(&content).text, Some("B"));
}

/// An end reaches what an earlier version left by its name alone.
#[test]
fn the_names_never_change() {
    let expected = Names::new("dev.framebind.live_update.", 4);
    assert_eq!(NAMES, expected);
}

/// An app that reads these has read them since the plugin's first version.
#[test]
fn each_failure_keeps_its_answer() {
    assert_eq!(error(NoticeError::NoCenter), PluginError::Missing);
    assert_eq!(error(NoticeError::Closing), PluginError::HostGone);
    for (failure, expected) in [
        (
            NoticeError::NoAnswer,
            "no answer from notification services",
        ),
        (NoticeError::Removed, "the live update ended"),
        (NoticeError::NotPosted, "the notification was not posted"),
        (NoticeError::NotRemoved, "the notification was not removed"),
    ] {
        let expected = PluginError::Plugin {
            code: HALF_FAILED_CODE,
            message: expected.to_owned(),
        };
        assert_eq!(error(failure), expected);
    }
}

/// The engine makes the second removal and the retry from these.
#[test]
fn only_a_gone_notification_counts_as_done() {
    assert_eq!(removal(Ok(Answer::Done)), Ok(Removal::Done));
    assert_eq!(removal(Ok(Answer::Asked)), Ok(Removal::Asked));
    for failure in [NoticeError::NotRemoved, NoticeError::NoAnswer] {
        assert_eq!(removal(Err(failure)), Err(error(failure)));
    }
}
