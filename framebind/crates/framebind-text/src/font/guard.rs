//! Building the shaper's face for a font's bytes without letting a panic out.

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::unwind::drop_panic_payload;

/// Whether rustybuzz builds a face of face `index` of `bytes`. A panic inside it counts as no.
///
/// rustybuzz 0.20.1 reads every `GSUB` and `GPOS` lookup when it builds a face, and does
/// arithmetic on their coverage tables that a malformed table overflows (a range that ends
/// below its start: `hb/set_digest.rs`). A build with overflow checks (`android-dev`, and
/// tests) panics there; a release build wraps and does not, so the bytes of a font from outside
/// could crash only a debug APK. A pre-check of the tables would have to walk every lookup
/// type and every place a coverage table hangs, and this covers every such panic while the face
/// is built, in whichever table, until rustybuzz is removed (R-OSS-4).
///
/// rustybuzz no longer reads a loaded font outside this check: harfrust shapes, and read-fonts
/// reads the tables, inside the font model's own panic boundary (`probe.rs`). With the check
/// off (2026-12-12), the backwards `GSUB` and `GPOS` ranges open and shape at 100 to 900 with
/// no panic in harfrust, read-fonts, ttf-parser or swash; only a rustybuzz face panics. The
/// check still refuses what ttf-parser's face parse panics on when the pre-pass's counts let
/// it through, since rustybuzz builds a ttf-parser face first.
///
/// `AssertUnwindSafe` is sound here: what crosses the boundary is a shared borrow of the bytes
/// and a number, nothing is mutated through them, and the face under construction is local to
/// the closure and dropped by the unwind, so nothing half-built is kept. With `panic = "abort"`
/// in a profile, `catch_unwind` catches nothing and such a font ends the process; no profile
/// sets it.
pub(super) fn shaper_face_builds(bytes: &[u8], index: u32) -> bool {
    match catch_unwind(AssertUnwindSafe(|| {
        rustybuzz::Face::from_slice(bytes, index).is_some()
    })) {
        Ok(built) => built,
        Err(payload) => {
            drop_panic_payload(payload);
            false
        }
    }
}
