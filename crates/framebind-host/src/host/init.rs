use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::unwind::drop_panic_payload;

#[cfg(doc)]
use super::HostCore;
use super::Log;

/// Runs `init`, normally [`HostCore::new`]. After a panic it logs `render_error=AppInit`, without
/// the message, and returns `None`.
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
