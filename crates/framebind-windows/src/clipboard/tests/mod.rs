//! The clipboard's decisions, with the numbers Windows reports; the formats, the paste's
//! checks and the timer's wait; the requests the input keeps.

use framebind_core::{PlatformRequest, SENSITIVE_CLIP_MS};
use framebind_host::clip_policy::ClipDecision;
use framebind_host::testing::heap;
use framebind_test::free_spy::watch;

use super::requests::ClipRequests;
use super::*;

mod app;
mod service;
#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the other app's clipboard calls")]
mod win32;

const OURS: isize = 0x1234;
const OTHER: isize = 0x9999;
const COPIED_NS: i64 = 1_000;
const EXPIRY_NS: i64 = COPIED_NS + SENSITIVE_CLIP_MS as i64 * 1_000_000;

/// A clipboard with our sensitive clip of serial 1, reported as sequence number 7.
fn with_a_secret() -> Clipboard {
    let mut clipboard = Clipboard::new(OURS);
    let copied = clipboard.copied(1, true, ownership(true, OURS, 7), COPIED_NS);
    assert_eq!(copied, Copied::Kept);
    clipboard
}

#[test]
fn a_closed_clipboard_has_no_owner() {
    assert_eq!(ownership(false, OURS, 7), None);
    // GetClipboardSequenceNumber answers 0 when it may not read the clipboard.
    assert_eq!(ownership(true, OURS, 0), None);
    assert!(ownership(true, 0, 7).is_some(), "no owner is an answer");
}

#[test]
fn our_expired_clip_is_cleared() {
    let mut clipboard = with_a_secret();
    assert_eq!(clipboard.policy.deadline_ns(), Some(EXPIRY_NS));
    let now = ownership(true, OURS, 7);
    assert_eq!(
        clipboard.policy.expired(EXPIRY_NS - 1, now),
        ClipDecision::Leave
    );
    assert_eq!(
        clipboard.policy.expired(EXPIRY_NS, now),
        ClipDecision::Clear
    );
}

#[test]
fn another_windows_clip_is_left() {
    for now in [ownership(true, OTHER, 7), ownership(true, OURS, 8)] {
        let mut clipboard = with_a_secret();
        assert_eq!(
            clipboard.policy.expired(EXPIRY_NS, now),
            ClipDecision::Leave
        );
        assert!(!clipboard.policy.is_pending());
    }
}

#[test]
fn a_secret_we_cannot_recognise_is_refused() {
    // Another window took the clipboard, or its number could not be read: no later clear could
    // tell the clip from another app's.
    for report in [ownership(true, OTHER, 7), ownership(true, OURS, 0)] {
        let mut clipboard = with_a_secret();
        let copied = clipboard.copied(2, true, report, COPIED_NS);
        assert_eq!(copied, Copied::Refused);
        assert!(!clipboard.policy.is_pending());
    }
}

#[test]
fn a_plain_copy_needs_no_recognising() {
    let mut clipboard = with_a_secret();
    assert_eq!(clipboard.copied(2, false, None, COPIED_NS), Copied::Kept);
    assert!(!clipboard.policy.is_pending(), "the secret's clip is gone");
}

#[test]
fn losing_the_clipboard_ends_the_wait() {
    let mut clipboard = with_a_secret();
    assert_eq!(
        clipboard.message(WM_DESTROYCLIPBOARD, 0),
        Some(ClipboardStep::Lost)
    );
    assert_eq!(clipboard.policy.deadline_ns(), None);
}

#[test]
fn a_paste_elsewhere_renders_only_text() {
    let mut clipboard = with_a_secret();
    assert_eq!(
        clipboard.message(WM_RENDERFORMAT, 13),
        Some(ClipboardStep::RenderText)
    );
    // CF_TEXT, CF_BITMAP, no format, and a number no format has.
    for format in [1, 2, 0, 0x1_000D, usize::MAX] {
        assert_eq!(
            clipboard.message(WM_RENDERFORMAT, format),
            Some(ClipboardStep::RenderNothing)
        );
    }
}

#[test]
fn a_gone_clip_renders_nothing() {
    let mut clipboard = with_a_secret();
    clipboard.message(WM_DESTROYCLIPBOARD, 0);
    assert_eq!(
        clipboard.message(WM_RENDERFORMAT, 13),
        Some(ClipboardStep::RenderNothing)
    );
}

#[test]
fn the_last_render_closes_the_clip() {
    let mut clipboard = with_a_secret();
    assert_eq!(
        clipboard.message(WM_RENDERALLFORMATS, 0),
        Some(ClipboardStep::Close)
    );
    let now = ownership(true, OURS, 7);
    assert_eq!(clipboard.policy.exiting(now), ClipDecision::Clear);
}

#[test]
fn another_message_is_no_clipboard_step() {
    let mut clipboard = with_a_secret();
    for msg in [0, WM_RENDERFORMAT - 1, WM_DESTROYCLIPBOARD + 1, u32::MAX] {
        assert_eq!(clipboard.message(msg, 13), None);
    }
    assert!(clipboard.policy.is_pending());
}

#[test]
fn a_secret_s_formats_come_before_its_text() {
    assert_eq!(
        formats(true),
        [
            Format::ExcludeFromMonitors,
            Format::NoHistory,
            Format::NoCloud,
            Format::TextLater,
        ]
    );
    assert_eq!(formats(false), [Format::Text]);
}

#[test]
fn the_text_ends_with_its_nul() {
    let (count, units) = text_units("a\u{1F602}".as_bytes()).expect("UTF-8");
    let units: Vec<u16> = units.collect();
    assert_eq!(units, [0x61, 0xD83D, 0xDE02, 0]);
    assert_eq!(count, units.len());
    assert!(text_units(&[0xFF]).is_none(), "not UTF-8");
}

#[test]
fn an_oversized_block_is_not_read() {
    assert_eq!(paste_units(MAX_PASTE_BLOCK_BYTES), Some(MAX_TEXT_UNITS + 1));
    let past = MAX_PASTE_BLOCK_BYTES + BLOCK_SLACK_BYTES + 1;
    assert_eq!(paste_units(past), None);
    assert_eq!(paste_units(usize::MAX), None);
    assert_eq!(paste_units(5), Some(2), "an odd last byte is no unit");
}

#[test]
fn a_full_block_with_globalsize_s_slack_is_read() {
    // `GlobalSize` may report more than the block was asked for.
    let slack = MAX_PASTE_BLOCK_BYTES + BLOCK_SLACK_BYTES;
    assert_eq!(paste_units(slack), Some(slack / 2));
    let mut units = vec![0x61_u16; MAX_TEXT_UNITS];
    units.resize(slack / 2, 0);
    let text = paste_text(&units).expect("the largest text there is");
    assert_eq!(text.len(), MAX_TEXT_UNITS);
}

#[test]
fn a_failed_globalsize_is_a_failed_read() {
    // `GlobalSize` answers 0 when it fails: no paste at all, not an empty one.
    assert_eq!(paste_units(0), None);
}

#[test]
fn only_a_sent_destroy_is_windows_own() {
    assert!(destroy_is_real(true, 0), "inside our own empty");
    assert!(destroy_is_real(false, ISMEX_SEND), "another thread's empty");
    // ISMEX_SEND with ISMEX_REPLIED (8): the sender is still the other thread's empty.
    assert!(destroy_is_real(false, ISMEX_SEND | 8));
    assert!(!destroy_is_real(false, 0), "posted");
    // ISMEX_NOTIFY (2) and ISMEX_CALLBACK (4) without ISMEX_SEND.
    assert!(!destroy_is_real(false, 2));
    assert!(!destroy_is_real(false, 4));
}

#[test]
fn a_busy_clear_waits_longer_each_try() {
    assert_eq!(next_retry_ms(None), 100);
    assert_eq!(next_retry_ms(Some(100)), 200);
    assert_eq!(next_retry_ms(Some(3_200)), 5_000);
    assert_eq!(next_retry_ms(Some(5_000)), 5_000);
    assert_eq!(next_retry_ms(Some(u32::MAX)), 5_000);
}

#[test]
fn a_paste_stops_at_its_nul() {
    let text = paste_text(&[0x61, 0x62, 0, 0x63]).expect("valid");
    assert_eq!(*text, [0x61, 0x62]);
    let text = paste_text(&[0x61]).expect("no NUL: all of it");
    assert_eq!(*text, [0x61]);
}

#[test]
fn a_lone_surrogate_is_refused() {
    assert!(paste_text(&[0x61, 0xD83D, 0]).is_none());
    assert!(paste_text(&[0xDE02, 0x61]).is_none());
}

#[test]
fn too_many_units_are_refused() {
    let units = vec![0x61; MAX_TEXT_UNITS + 1];
    assert!(paste_text(&units).is_none());
    assert!(paste_text(&units[..MAX_TEXT_UNITS]).is_some());
}

#[test]
fn the_timer_rounds_up() {
    assert_eq!(timer_delay_ms(1_000_000_001, 0), 1_001);
    assert_eq!(timer_delay_ms(2_000_000, 0), 2);
    assert_eq!(timer_delay_ms(0, 5), 0, "passed: at once");
    assert_eq!(timer_delay_ms(i64::MAX, i64::MIN), i32::MAX.cast_unsigned());
}

fn copy_request(text: &str, serial: u64) -> PlatformRequest {
    PlatformRequest::Copy {
        text: text.to_owned(),
        sensitive: true,
        serial,
    }
}

#[test]
fn a_newer_copy_wipes_the_older() {
    const MARKER: &str = "older-copy-marker";
    let mut requests = ClipRequests::default();
    // The app's request is made inside the watch: keeping it must free no unwiped copy.
    let (kept, freed) = watch(MARKER, || {
        assert!(requests.take(copy_request(MARKER, 1), None).is_none());
        requests.take(copy_request("newer", 2), None)
    });
    assert!(kept.is_none());
    assert_eq!(freed, 0, "wiped before it was freed");
    assert_eq!(requests.copy.as_ref().map(|copy| copy.serial), Some(2));
    let ((), freed) = watch(MARKER, || drop(requests));
    assert_eq!(freed, 0);
}

#[test]
fn other_requests_are_handed_back() {
    let mut requests = ClipRequests::default();
    let back = requests.take(PlatformRequest::ShowKeyboard, None);
    assert!(matches!(back, Some(PlatformRequest::ShowKeyboard)));
    assert!(requests.is_empty());
    assert!(requests.take(PlatformRequest::Paste, None).is_none());
    assert!(
        requests
            .take(PlatformRequest::ClearClipboard { serial: 3 }, None)
            .is_none()
    );
    assert_eq!((requests.paste, requests.clear), (Some(None), Some(3)));
}

#[test]
fn keeping_a_request_allocates_nothing() {
    let mut requests = ClipRequests::default();
    let copy = copy_request("text", 1);
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        assert!(requests.take(copy, None).is_none());
        assert!(requests.take(PlatformRequest::Paste, None).is_none());
    });
    // The copy's text is freed with the requests, not here.
    assert_eq!(ops, 0);
}

#[test]
fn a_closed_copy_keeps_the_number_after_its_close() {
    let mut clipboard = with_a_secret();
    clipboard.closed(ownership(true, OURS, 8));
    assert_eq!(
        clipboard
            .policy
            .expired(EXPIRY_NS, ownership(true, OURS, 8)),
        ClipDecision::Clear
    );
}

#[test]
fn a_closed_copy_under_another_owner_waits_no_more() {
    let mut clipboard = with_a_secret();
    clipboard.closed(ownership(true, OTHER, 8));
    assert!(!clipboard.policy.is_pending());
}

#[test]
fn an_unreadable_close_changes_nothing() {
    let mut clipboard = with_a_secret();
    clipboard.closed(None);
    assert_eq!(
        clipboard
            .policy
            .expired(EXPIRY_NS, ownership(true, OURS, 7)),
        ClipDecision::Clear
    );
}
