//! The entry for the `live_update_show` fuzz target in `fuzz/`: a thin function that takes bytes
//! and runs the crate-private reader of a show, what a platform half written in Rust runs on each
//! one. The module exists only when cargo-fuzz builds with `--cfg fuzzing`, so the stable build
//! never sees it.

use crate::platform::decode::decode_show;
use crate::platform::{PostedContent, PostedLockScreen};
use crate::{
    MAX_CHIP_TEXT_BYTES, MAX_COUNTDOWN_MS, MAX_POINTS, MAX_PROGRESS, MAX_SEGMENTS,
    MAX_STALE_AFTER_MS, MAX_TEXT_BYTES, MAX_TITLE_BYTES, MIN_STALE_AFTER_MS, Progress, wire,
};

/// Reads `bytes` as a `SHOW` request. `fuzz/seed-live-update-vectors.sh` writes the seeds from the
/// `show` lines of `plugins/live-update/wire-vectors.txt`.
///
/// A request that decodes is the bytes the app's half writes for the same content. One whose
/// content also passes the rules is within every limit.
pub fn live_update_show(bytes: &[u8]) {
    let Ok((id, content)) = decode_show(bytes) else {
        return;
    };
    assert_eq!(wire::show_borrowed(id, &content).finish(), bytes);
    if content.validate().is_ok() {
        assert_within_limits(&content);
    }
}

/// Written here on its own, not with the rules' own functions, so a fault in them shows.
fn assert_within_limits(content: &PostedContent<'_>) {
    let public_title = match content.lock_screen {
        PostedLockScreen::ShownUnlessUserHidesContent { public_title } => public_title,
        PostedLockScreen::Hidden | PostedLockScreen::Shown => None,
    };
    let texts = [
        (Some(content.title), MAX_TITLE_BYTES),
        (content.text, MAX_TEXT_BYTES),
        (content.chip_text, MAX_CHIP_TEXT_BYTES),
        (public_title, MAX_TITLE_BYTES),
    ];
    for (text, max_bytes) in texts {
        let text = text.unwrap_or_default();
        assert!(text.len() <= max_bytes);
        assert!(
            !text
                .chars()
                .any(|c| c.is_control() || c == '\u{202E}' || c == '\u{200B}')
        );
    }
    assert!(!content.title.trim().is_empty());
    assert!(
        content
            .countdown_ms
            .is_none_or(|ms| (1..=MAX_COUNTDOWN_MS).contains(&ms))
    );
    assert!((MIN_STALE_AFTER_MS..=MAX_STALE_AFTER_MS).contains(&content.stale_after_ms));
    match &*content.progress {
        Progress::None | Progress::Indeterminate => {}
        Progress::Determinate { value, max } => assert!(value <= max && *max <= MAX_PROGRESS),
        Progress::Journey {
            value,
            segments,
            points,
        } => {
            assert!((1..=MAX_SEGMENTS).contains(&segments.len()) && points.len() <= MAX_POINTS);
            let end: u64 = segments.iter().map(|s| u64::from(s.length)).sum();
            assert!(end <= u64::from(MAX_PROGRESS) && u64::from(*value) <= end);
            assert!(
                points
                    .iter()
                    .all(|p| p.position > 0 && u64::from(p.position) < end)
            );
        }
    }
}
