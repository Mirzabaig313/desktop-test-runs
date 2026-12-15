use crate::validate::validate_channel_name;
use crate::{
    ContentError, DEFAULT_STALE_AFTER_MS, Field, LiveContent, LockScreen, MAX_CHIP_TEXT_BYTES,
    MAX_COUNTDOWN_MS, MAX_POINTS, MAX_PROGRESS, MAX_SEGMENTS, MAX_STALE_AFTER_MS, MAX_TEXT_BYTES,
    MAX_TITLE_BYTES, MIN_STALE_AFTER_MS, Progress,
};

use super::{journey, point, segments, titled_as};

fn with_progress(progress: Progress) -> LiveContent {
    LiveContent {
        progress,
        ..titled_as("Uploading")
    }
}

#[test]
fn the_largest_progress_is_the_largest_android_int() {
    assert_eq!(i64::from(MAX_PROGRESS), i64::from(i32::MAX));
}

#[test]
fn default_content_with_a_title_is_valid() {
    let content = titled_as("Uploading");
    assert_eq!(content.validate(), Ok(()));
    assert_eq!(content.lock_screen, LockScreen::Hidden);
    assert_eq!(content.stale_after_ms, 120_000);
    assert_eq!(content.stale_after_ms, DEFAULT_STALE_AFTER_MS);
    assert_eq!(content.progress, Progress::None);
}

#[test]
fn default_content_without_a_title_is_refused() {
    assert_eq!(
        LiveContent::default().validate(),
        Err(ContentError::EmptyTitle)
    );
}

#[test]
fn an_empty_title_is_refused_beside_other_fields() {
    let content = LiveContent {
        title: String::new(),
        text: Some("body".to_owned()),
        ..LiveContent::default()
    };
    assert_eq!(content.validate(), Err(ContentError::EmptyTitle));
}

#[test]
fn a_title_at_its_limit_is_accepted() {
    let content = LiveContent {
        title: "a".repeat(MAX_TITLE_BYTES),
        ..LiveContent::default()
    };
    assert_eq!(content.validate(), Ok(()));
}

#[test]
fn title_one_byte_over_is_refused() {
    let content = LiveContent {
        title: "a".repeat(MAX_TITLE_BYTES + 1),
        ..LiveContent::default()
    };
    assert_eq!(content.validate(), Err(ContentError::TooLong(Field::Title)));
}

#[test]
fn text_limits_count_bytes_not_characters() {
    // 32 characters of 3 bytes fill the limit; 33 characters are 33 characters but 99 bytes.
    let at_limit = LiveContent {
        title: "☃".repeat(MAX_TITLE_BYTES / 3),
        ..LiveContent::default()
    };
    assert_eq!(at_limit.validate(), Ok(()));
    let over = LiveContent {
        title: "☃".repeat(MAX_TITLE_BYTES / 3 + 1),
        ..LiveContent::default()
    };
    assert_eq!(over.validate(), Err(ContentError::TooLong(Field::Title)));
}

#[test]
fn text_at_its_limit_is_accepted() {
    let content = LiveContent {
        text: Some("a".repeat(MAX_TEXT_BYTES)),
        ..titled_as("Uploading")
    };
    assert_eq!(content.validate(), Ok(()));
}

#[test]
fn text_one_byte_over_its_limit_is_refused() {
    let content = LiveContent {
        text: Some("a".repeat(MAX_TEXT_BYTES + 1)),
        ..titled_as("Uploading")
    };
    assert_eq!(content.validate(), Err(ContentError::TooLong(Field::Text)));
}

#[test]
fn chip_text_at_its_limit_is_accepted() {
    let content = LiveContent {
        chip_text: Some("a".repeat(MAX_CHIP_TEXT_BYTES)),
        ..titled_as("Uploading")
    };
    assert_eq!(content.validate(), Ok(()));
}

#[test]
fn chip_text_one_byte_over_is_refused() {
    let content = LiveContent {
        chip_text: Some("a".repeat(MAX_CHIP_TEXT_BYTES + 1)),
        ..titled_as("Uploading")
    };
    assert_eq!(
        content.validate(),
        Err(ContentError::TooLong(Field::ChipText))
    );
}

#[test]
fn empty_text_and_chip_text_are_accepted() {
    let content = LiveContent {
        text: Some(String::new()),
        chip_text: Some(String::new()),
        ..titled_as("Uploading")
    };
    assert_eq!(content.validate(), Ok(()));
}

#[test]
fn a_public_title_at_its_limit_is_accepted() {
    let content = LiveContent {
        lock_screen: LockScreen::ShownUnlessUserHidesContent {
            public_title: Some("a".repeat(MAX_TITLE_BYTES).leak()),
        },
        ..titled_as("Uploading")
    };
    assert_eq!(content.validate(), Ok(()));
}

#[test]
fn public_title_one_byte_over_is_refused() {
    let content = LiveContent {
        lock_screen: LockScreen::ShownUnlessUserHidesContent {
            public_title: Some("a".repeat(MAX_TITLE_BYTES + 1).leak()),
        },
        ..titled_as("Uploading")
    };
    assert_eq!(
        content.validate(),
        Err(ContentError::TooLong(Field::PublicTitle))
    );
}

#[test]
fn a_lock_screen_needs_no_public_title() {
    for lock_screen in [
        LockScreen::ShownUnlessUserHidesContent { public_title: None },
        LockScreen::Shown,
    ] {
        let content = LiveContent {
            lock_screen,
            ..titled_as("Uploading")
        };
        assert_eq!(content.validate(), Ok(()));
    }
}

#[test]
fn a_channel_name_at_its_limit_is_accepted() {
    assert_eq!(validate_channel_name(&"a".repeat(MAX_TITLE_BYTES)), Ok(()));
}

#[test]
fn channel_name_one_byte_over_is_refused() {
    assert_eq!(
        validate_channel_name(&"a".repeat(MAX_TITLE_BYTES + 1)),
        Err(ContentError::TooLong(Field::ChannelName))
    );
}

#[test]
fn a_determinate_value_over_its_max_is_refused() {
    let content = with_progress(Progress::Determinate {
        value: 101,
        max: 100,
    });
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::Progress))
    );
}

#[test]
fn determinate_value_at_its_max_is_accepted() {
    let content = with_progress(Progress::Determinate {
        value: 100,
        max: 100,
    });
    assert_eq!(content.validate(), Ok(()));
    let empty = with_progress(Progress::Determinate { value: 0, max: 1 });
    assert_eq!(empty.validate(), Ok(()));
}

#[test]
fn a_determinate_max_of_zero_is_refused() {
    let content = with_progress(Progress::Determinate { value: 0, max: 0 });
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::Progress))
    );
}

#[test]
fn a_determinate_max_over_the_limit_is_refused() {
    let at_limit = with_progress(Progress::Determinate {
        value: MAX_PROGRESS,
        max: MAX_PROGRESS,
    });
    assert_eq!(at_limit.validate(), Ok(()));
    let over = with_progress(Progress::Determinate {
        value: 0,
        max: MAX_PROGRESS + 1,
    });
    assert_eq!(
        over.validate(),
        Err(ContentError::OutOfRange(Field::Progress))
    );
}

#[test]
fn a_journey_at_every_limit_is_accepted() {
    // 10 segments of 1 to 10: the bar ends at 55.
    let parts = (1..=MAX_SEGMENTS as u32)
        .map(|length| crate::Segment {
            length,
            color: super::WHITE,
        })
        .collect();
    let points = [1, 2, 30, 54].map(point).to_vec();
    assert_eq!(points.len(), MAX_POINTS);
    assert_eq!(journey(55, parts, points).validate(), Ok(()));
}

#[test]
fn a_journey_with_too_many_segments_is_refused() {
    let content = journey(0, segments(MAX_SEGMENTS + 1, 1), Vec::new());
    assert_eq!(
        content.validate(),
        Err(ContentError::TooManyItems(Field::Segments))
    );
}

#[test]
fn a_journey_with_too_many_points_is_refused() {
    let points = [1, 2, 3, 4, 5].map(point).to_vec();
    let content = journey(0, segments(1, 10), points);
    assert_eq!(
        content.validate(),
        Err(ContentError::TooManyItems(Field::Points))
    );
}

#[test]
fn a_journey_with_no_segments_is_refused() {
    let content = journey(0, Vec::new(), Vec::new());
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::Segments))
    );
}

#[test]
fn a_segment_of_length_zero_is_refused() {
    let mut parts = segments(2, 10);
    parts[1].length = 0;
    assert_eq!(
        journey(0, parts, Vec::new()).validate(),
        Err(ContentError::OutOfRange(Field::Segments))
    );
}

#[test]
fn a_point_at_the_start_is_refused() {
    let content = journey(0, segments(1, 10), vec![point(0)]);
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::Points))
    );
}

#[test]
fn a_point_at_the_end_is_refused() {
    let content = journey(0, segments(2, 5), vec![point(10)]);
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::Points))
    );
}

#[test]
fn a_point_past_the_end_is_refused() {
    let content = journey(0, segments(2, 5), vec![point(11)]);
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::Points))
    );
}

#[test]
fn a_point_just_before_the_end_is_accepted() {
    let content = journey(0, segments(2, 5), vec![point(1), point(9)]);
    assert_eq!(content.validate(), Ok(()));
}

#[test]
fn a_journey_end_past_the_limit_is_refused() {
    let mut parts = segments(2, 1);
    parts[0].length = MAX_PROGRESS;
    assert_eq!(
        journey(0, parts, Vec::new()).validate(),
        Err(ContentError::OutOfRange(Field::Progress))
    );
}

#[test]
fn segment_lengths_that_overflow_a_u32_are_refused() {
    // The lengths add up to 1 when the sum wraps in a u32.
    let mut parts = segments(2, 2);
    parts[0].length = u32::MAX;
    assert_eq!(
        journey(0, parts, Vec::new()).validate(),
        Err(ContentError::OutOfRange(Field::Progress))
    );
}

#[test]
fn a_journey_end_at_the_limit_is_accepted() {
    let mut parts = segments(2, 1);
    parts[0].length = MAX_PROGRESS - 1;
    assert_eq!(journey(MAX_PROGRESS, parts, Vec::new()).validate(), Ok(()));
}

#[test]
fn a_journey_value_over_its_end_is_refused() {
    let content = journey(11, segments(1, 10), Vec::new());
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::Progress))
    );
    assert_eq!(journey(10, segments(1, 10), Vec::new()).validate(), Ok(()));
}

#[test]
fn a_countdown_of_zero_is_refused() {
    let content = LiveContent {
        countdown_ms: Some(0),
        ..titled_as("Uploading")
    };
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::Countdown))
    );
}

#[test]
fn a_countdown_over_its_limit_is_refused() {
    let over = LiveContent {
        countdown_ms: Some(MAX_COUNTDOWN_MS + 1),
        ..titled_as("Uploading")
    };
    assert_eq!(
        over.validate(),
        Err(ContentError::OutOfRange(Field::Countdown))
    );
}

#[test]
fn countdowns_within_their_range_are_accepted() {
    for countdown_ms in [1, 600_000, MAX_COUNTDOWN_MS] {
        let content = LiveContent {
            countdown_ms: Some(countdown_ms),
            ..titled_as("Uploading")
        };
        assert_eq!(content.validate(), Ok(()));
    }
}

#[test]
fn a_stale_time_under_its_minimum_is_refused() {
    let content = LiveContent {
        stale_after_ms: MIN_STALE_AFTER_MS - 1,
        ..titled_as("Uploading")
    };
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::StaleAfter))
    );
}

#[test]
fn a_stale_time_over_its_maximum_is_refused() {
    let content = LiveContent {
        stale_after_ms: MAX_STALE_AFTER_MS + 1,
        ..titled_as("Uploading")
    };
    assert_eq!(
        content.validate(),
        Err(ContentError::OutOfRange(Field::StaleAfter))
    );
}

#[test]
fn stale_times_at_both_limits_are_accepted() {
    for stale_after_ms in [MIN_STALE_AFTER_MS, MAX_STALE_AFTER_MS] {
        let content = LiveContent {
            stale_after_ms,
            ..titled_as("Uploading")
        };
        assert_eq!(content.validate(), Ok(()));
    }
}

#[test]
fn a_blank_or_joiner_only_title_is_refused() {
    for title in [
        "   ",
        "\u{00A0}",
        "\u{3000}\u{2003}",
        "\u{200D}\u{200C}",
        " \u{200D} ",
    ] {
        let content = LiveContent {
            title: title.to_owned(),
            ..LiveContent::default()
        };
        assert_eq!(
            content.validate(),
            Err(ContentError::EmptyTitle),
            "{title:?}"
        );
    }
}

/// Characters that show nothing, though a text may hold them: tag characters, variation
/// selectors, the Mongolian vowel separator, the combining grapheme joiner, the invisible
/// operators and the Braille blank.
const BLANK: &[char] = &[
    '\u{E0000}',
    '\u{E0020}',
    '\u{E007F}',
    '\u{FE00}',
    '\u{FE0F}',
    '\u{E0100}',
    '\u{E01EF}',
    '\u{180E}',
    '\u{034F}',
    '\u{2061}',
    '\u{2062}',
    '\u{2063}',
    '\u{2064}',
    '\u{2800}',
];

#[test]
fn a_title_of_blank_characters_only_is_refused() {
    for &c in BLANK {
        for title in [
            format!("{c}"),
            format!(" {c}\u{200D}{c} "),
            format!("{c}{c}{c}"),
        ] {
            let content = LiveContent {
                title: title.clone(),
                ..LiveContent::default()
            };
            assert_eq!(
                content.validate(),
                Err(ContentError::EmptyTitle),
                "U+{:04X} in {title:?}",
                u32::from(c)
            );
        }
    }
}

#[test]
fn blank_characters_are_accepted_around_a_visible_one() {
    for &c in BLANK {
        for title in [format!("{c}a"), format!("a{c}"), format!("a{c}b")] {
            let content = LiveContent {
                title,
                text: Some(format!("{c}")),
                chip_text: Some(format!("{c}")),
                ..LiveContent::default()
            };
            assert_eq!(content.validate(), Ok(()), "U+{:04X}", u32::from(c));
        }
    }
}

#[test]
fn emoji_with_variation_selectors_and_tags_are_accepted() {
    let heart = "\u{2764}\u{FE0F}";
    let england = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";
    for title in [heart, england, "\u{1F44D}\u{1F3FD}"] {
        let content = LiveContent {
            title: title.to_owned(),
            ..LiveContent::default()
        };
        assert_eq!(content.validate(), Ok(()), "{title:?}");
    }
}

#[test]
fn a_title_with_one_visible_character_is_accepted() {
    for title in [" a ", "\u{00A0}.\u{00A0}", "\u{200D}\u{1F600}", "\u{2603}"] {
        let content = LiveContent {
            title: title.to_owned(),
            ..LiveContent::default()
        };
        assert_eq!(content.validate(), Ok(()), "{title:?}");
    }
}

#[test]
fn an_empty_channel_name_is_refused() {
    assert_eq!(
        validate_channel_name(""),
        Err(ContentError::OutOfRange(Field::ChannelName))
    );
    assert_eq!(validate_channel_name("a"), Ok(()));
}

#[test]
fn an_empty_public_title_is_accepted() {
    let content = LiveContent {
        lock_screen: LockScreen::ShownUnlessUserHidesContent {
            public_title: Some(""),
        },
        ..titled_as("Uploading")
    };
    assert_eq!(content.validate(), Ok(()));
}
