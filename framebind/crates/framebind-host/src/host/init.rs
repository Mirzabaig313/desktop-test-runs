//! Building the app behind a guard, so a failure to build it is reported as what it is.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::unwind::drop_panic_payload;

#[cfg(doc)]
use super::HostCore;
use super::Log;

/// Runs `init` (normally [`HostCore::new`]), turning a panic into `None` and the fixed
/// `render_error=AppInit` kind on `errors`, with no panic message: a failure to build the app
/// must not be reported as a missing font. The panic's payload is dropped first, with
/// [`drop_panic_payload`], so one whose `Drop` panics does not unwind out of here.
pub fn init_guarded<T>(errors: &Log, init: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(init)) {
        Ok(app) => Some(app),
        Err(payload) => {
            drop_panic_payload(payload);
            errors("render_error=AppInit");
            None
        }
    }
}
