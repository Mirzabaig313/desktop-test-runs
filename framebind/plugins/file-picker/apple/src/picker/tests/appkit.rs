//! What each response of the panel means.

use super::super::system::end;
use super::{is_closed, is_failed, shown_answer};

#[test]
fn each_response_has_its_end() {
    // `NSModalResponseCancel`, `NSModalResponseAbort`, an unknown one, and `NSModalResponseOK` from
    // a panel that is gone.
    for (response, closes) in [(0, true), (-1001, false), (7, false), (1, false)] {
        let (answer, wait) = shown_answer();
        end(&answer, response, None);
        drop(answer);
        let outcome = wait.wait();
        assert_eq!(is_closed(&outcome), closes, "{response}");
        assert_eq!(is_failed(&outcome), !closes, "{response}");
    }
}
