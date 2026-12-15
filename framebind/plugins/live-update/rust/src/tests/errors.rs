use std::error::Error;

use crate::{
    ContentError, Field, LiveContent, LiveUpdateError, LockScreen, Point, Progress, Segment,
};

use super::WHITE;

const SECRET: &str = "hunter2-xyzzy";
const SECRET_TITLE: &str = "title-hunter2-xyzzy";

const FIELDS: [Field; 10] = [
    Field::Title,
    Field::Text,
    Field::ChipText,
    Field::PublicTitle,
    Field::ChannelName,
    Field::Progress,
    Field::Segments,
    Field::Points,
    Field::Countdown,
    Field::StaleAfter,
];

fn every_content_error() -> Vec<ContentError> {
    let mut all = vec![ContentError::EmptyTitle];
    for field in FIELDS {
        all.push(ContentError::TooLong(field));
        all.push(ContentError::TooManyItems(field));
        all.push(ContentError::OutOfRange(field));
        all.push(ContentError::BadCharacter(field));
    }
    all
}

#[test]
fn content_errors_print_fixed_sentences() {
    assert_eq!(ContentError::EmptyTitle.to_string(), "the title is empty");
    assert_eq!(
        ContentError::TooLong(Field::ChipText).to_string(),
        "the chip text is too long"
    );
    assert_eq!(
        ContentError::TooManyItems(Field::Segments).to_string(),
        "there are too many segments"
    );
    assert_eq!(
        ContentError::OutOfRange(Field::StaleAfter).to_string(),
        "the stale-after time is out of range"
    );
    assert_eq!(
        ContentError::BadCharacter(Field::PublicTitle).to_string(),
        "the public title holds a character that is not allowed"
    );
}

#[test]
fn a_refused_text_is_in_no_error_output() {
    let refused = LiveContent {
        title: format!("{SECRET_TITLE}\n"),
        ..LiveContent::default()
    };
    let error = refused.validate().expect_err("a line feed is refused");
    for shown in [error.to_string(), format!("{error:?}")] {
        assert!(!shown.contains(SECRET), "{shown}");
    }
    let too_long = LiveContent {
        title: format!("{SECRET}{}", "a".repeat(100)),
        ..LiveContent::default()
    };
    let error = too_long.validate().expect_err("over the limit");
    for shown in [error.to_string(), format!("{error:?}")] {
        assert!(!shown.contains(SECRET), "{shown}");
    }
}

#[test]
fn live_update_errors_print_fixed_sentences() {
    for error in every_content_error() {
        let wrapped = LiveUpdateError::from(error);
        assert_eq!(wrapped, LiveUpdateError::Content(error));
        assert_eq!(wrapped.to_string(), error.to_string());
    }
    assert_eq!(
        LiveUpdateError::TooManyLiveUpdates.to_string(),
        "too many live updates are running"
    );
    assert_eq!(
        LiveUpdateError::Ended.to_string(),
        "the live update has ended"
    );
}

#[test]
fn the_errors_implement_the_error_trait() {
    fn is_error<E: Error + Send + Sync + 'static>(_: &E) {}
    is_error(&ContentError::EmptyTitle);
    is_error(&LiveUpdateError::Ended);
}

fn all_texts_content() -> LiveContent {
    LiveContent {
        title: SECRET_TITLE.to_owned(),
        text: Some(format!("text-{SECRET}")),
        chip_text: Some(format!("chip-{SECRET}")),
        progress: Progress::Journey {
            value: 123_456_789,
            segments: vec![Segment {
                length: 987_654_321,
                color: WHITE,
            }],
            points: vec![Point {
                position: 555_555_555,
                color: WHITE,
            }],
        },
        countdown_ms: Some(424_242),
        lock_screen: LockScreen::ShownUnlessUserHidesContent {
            public_title: Some("public-hunter2-xyzzy"),
        },
        ..LiveContent::default()
    }
}

#[test]
fn content_debug_prints_lengths_and_no_text() {
    let content = all_texts_content();
    let plain = format!("{content:?}");
    let pretty = format!("{content:#?}");
    for shown in [plain.as_str(), pretty.as_str()] {
        for hidden in [SECRET, "123456789", "987654321", "555555555", "424242"] {
            assert!(!shown.contains(hidden), "{hidden} in {shown}");
        }
    }
    assert!(plain.contains("title_len: 19"), "{plain}");
    assert!(plain.contains("text_len: Some(18)"), "{plain}");
    assert!(plain.contains("chip_text_len: Some(18)"), "{plain}");
    assert!(plain.contains("segments: 1"), "{plain}");
    assert!(plain.contains("points: 1"), "{plain}");
    assert!(plain.contains("public_title_len: Some(20)"), "{plain}");
}

#[test]
fn progress_and_lock_screen_debug_print_no_values() {
    assert_eq!(
        format!(
            "{:?}",
            Progress::Determinate {
                value: 4242,
                max: 9999
            }
        ),
        "Determinate"
    );
    assert_eq!(format!("{:?}", Progress::None), "None");
    assert_eq!(format!("{:?}", Progress::Indeterminate), "Indeterminate");
    let lock = LockScreen::ShownUnlessUserHidesContent {
        public_title: Some("public-hunter2-xyzzy"),
    };
    assert!(!format!("{lock:?}").contains(SECRET));
    assert_eq!(format!("{:?}", LockScreen::Hidden), "Hidden");
    assert_eq!(format!("{:?}", LockScreen::Shown), "Shown");
}

#[test]
fn segment_and_point_debug_print_no_values() {
    let segment = Segment {
        length: 987_654_321,
        color: WHITE,
    };
    let point = Point {
        position: 555_555_555,
        color: WHITE,
    };
    for shown in [format!("{segment:?}"), format!("{point:?}")] {
        for hidden in ["987654321", "555555555", "255"] {
            assert!(!shown.contains(hidden), "{hidden} in {shown}");
        }
    }
}
