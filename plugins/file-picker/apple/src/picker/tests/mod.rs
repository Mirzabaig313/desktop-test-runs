//! The parts of the picker that need no screen, on this Mac: the uniform types, the ends a system
//! callback tells, and the coordinated read of real files. The picker itself is opened by hand
//! (`tests/panel/main.rs`).

use objc2::rc::Retained;
use objc2::{AnyThread, msg_send};
use objc2_foundation::{NSArray, NSString, NSURL};

use super::content_type::offered;
use super::{ShownAnswer, guarded, text_of};
use crate::outcome::{Outcome, OutcomeWait, new_pick};

mod file;
#[cfg(target_os = "ios")]
#[path = "uikit.rs"]
pub(crate) mod system;
#[cfg(target_os = "macos")]
#[path = "appkit.rs"]
mod system;

/// A shown picker's answer, and the wait it ends.
fn shown_answer() -> (ShownAnswer, OutcomeWait) {
    let (wait, answer, _refusal) = new_pick();
    (ShownAnswer { pick: 0, answer }, wait)
}

fn is_closed(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Closed)
}

fn is_failed(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Failed(_))
}

/// The identifiers of the uniform types offered for `types`.
fn identifiers(types: &[&str]) -> Vec<String> {
    let types: Vec<String> = types.iter().map(|text| (*text).to_owned()).collect();
    offered(&types)
        .iter()
        .map(|known| known.identifier())
        .collect()
}

#[test]
fn each_type_is_offered_as_its_uniform_type() {
    assert_eq!(
        identifiers(&["image/png", "application/pdf", "text/plain"]),
        ["public.png", "com.adobe.pdf", "public.plain-text"]
    );
    assert_eq!(
        identifiers(&["image/*", "audio/*", "video/*", "text/*"]),
        [
            "public.image",
            "public.audio",
            "public.movie",
            "public.text"
        ]
    );
}

#[test]
fn every_type_of_a_mime_type_is_offered() {
    let offered = identifiers(&["audio/mpeg"]);
    assert!(offered.contains(&"public.mp3".to_owned()), "{offered:?}");
    assert!(offered.len() > 1, "{offered:?}");
}

#[test]
fn an_unknown_type_offers_every_file() {
    let every_file: [&str; 0] = [];
    for types in [
        &["application/x-framebind-none", "image/png"][..],
        &["image/png", "application/x-framebind-none"],
        &["font/*", "image/png"],
        &["image/png", "*/*"],
        &["application/*"],
        &[],
    ] {
        assert_eq!(identifiers(types), every_file, "{types:?}");
    }
}

#[test]
fn a_text_with_no_utf8_form_is_none() {
    assert_eq!(
        text_of(&NSString::from_str("résumé")).as_deref(),
        Some(&"résumé".to_owned())
    );
    let half_pair = [0xd800_u16];
    // SAFETY: `initWithCharacters:length:` copies that many UTF-16 units
    // (`Foundation/NSString.h:945`).
    let broken: Retained<NSString> = unsafe {
        msg_send![NSString::alloc(), initWithCharacters: half_pair.as_ptr(), length: 1_usize]
    };
    assert!(text_of(&broken).is_none());
}

#[test]
fn no_picked_url_is_a_failure() {
    let (answer, wait) = shown_answer();
    answer.picked(&NSArray::<NSURL>::new());
    drop(answer);
    assert!(is_failed(&wait.wait()));
}

#[test]
fn a_picker_that_went_away_is_closed() {
    let (answer, wait) = shown_answer();
    drop(answer);
    assert!(is_closed(&wait.wait()));
}

#[test]
fn a_panic_stays_inside_and_ends_the_pick() {
    let (wait, answer, _refusal) = new_pick();
    let ran = guarded(move || {
        assert!(!answer.is_wanted(), "a block's fault");
    });
    assert!(ran.is_none());
    assert!(is_failed(&wait.wait()));
}
