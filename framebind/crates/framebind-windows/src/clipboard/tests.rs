//! The clipboard's decisions, with the numbers Windows reports.

use framebind_core::SENSITIVE_CLIP_MS;
use framebind_host::clip_policy::ClipDecision;

use super::*;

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
