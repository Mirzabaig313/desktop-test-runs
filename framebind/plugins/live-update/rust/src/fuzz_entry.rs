//! Entry point of the `live_update_show` fuzz target in `fuzz/`. Built only with `--cfg fuzzing`.

use crate::platform::decode::{decode_channel_name, decode_end, decode_show, read_channel_name};
use crate::platform::{PostedContent, PostedLockScreen};
use crate::{
    MAX_CHIP_TEXT_BYTES, MAX_COUNTDOWN_MS, MAX_POINTS, MAX_PROGRESS, MAX_SEGMENTS,
    MAX_STALE_AFTER_MS, MAX_TEXT_BYTES, MAX_TITLE_BYTES, MIN_STALE_AFTER_MS, Progress, wire,
};

/// Reads `bytes` as a `SHOW`, as an `END` and as a request with a channel's name. A request that decodes
/// has to be the bytes that the app's half writes for the same content. One whose content also passes
/// the rules is within every limit. `fuzz/seed-live-update-vectors.sh` writes the seeds.
pub fn live_update_show(bytes: &[u8]) {
    if let Ok(id) = decode_end(bytes) {
        assert_eq!(wire::end(id), bytes);
    }
    if read_channel_name(bytes).is_ok() {
        let name = decode_channel_name(bytes).expect("it was read");
        assert_eq!(wire::channel_name(name).finish(), bytes);
        assert!(!name.is_empty());
        assert_is_shown_text(name, MAX_TITLE_BYTES);
    }
    let Ok((id, content)) = decode_show(bytes) else {
        return;
    };
    assert_eq!(wire::show_borrowed(id, &content).finish(), bytes);
    if content.validate().is_ok() {
        assert_within_limits(&content);
    }
}

fn assert_is_shown_text(text: &str, max_bytes: usize) {
    assert!(text.len() <= max_bytes);
    let is_refused = |c: char| c.is_control() || c == '\u{202E}' || c == '\u{200B}';
    assert!(!text.chars().any(is_refused));
}

/// Does not use the rules' own functions, so a fault in them shows.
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
        assert_is_shown_text(text.unwrap_or_default(), max_bytes);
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
