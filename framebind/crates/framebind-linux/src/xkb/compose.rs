//! The user's compose table and the place in the sequence being typed (`xkb_compose`).
//!
//! The library keeps the place as two offsets into the table, which tell the keys typed so far;
//! [`ComposeKeys::reset`] sets both to 0.

use xkbcommon_dl::{
    XkbCommonCompose, xkb_compose_compile_flags, xkb_compose_feed_result, xkb_compose_state,
    xkb_compose_state_flags, xkb_compose_status, xkb_context, xkbcommon_compose_option,
};

use super::locale::compose_locale;
use crate::owned_object::Owned;
use crate::wayland::keyboard::{ComposeKeys, Fed};

/// A table with its place.
pub(crate) struct XkbCompose {
    library: &'static XkbCommonCompose,
    state: Owned<xkb_compose_state>,
}

impl XkbCompose {
    /// The table of the user's locale, or the user's own (`~/.XCompose`), which the library looks
    /// for; `None` where there is neither, or it does not parse.
    pub(super) fn new(context: &Owned<xkb_context>) -> Option<XkbCompose> {
        let library = xkbcommon_compose_option()?;
        let locale = compose_locale(|name| std::env::var_os(name));
        // SAFETY: the context is live (its owner is borrowed), and `locale` is NUL-terminated and
        // lives past the call, which copies it. The table returned, or null, is the caller's, and
        // `xkb_compose_table_unref` gives it back.
        let table = unsafe {
            Owned::new(
                (library.xkb_compose_table_new_from_locale)(
                    context.as_ptr(),
                    locale.as_ptr(),
                    xkb_compose_compile_flags::XKB_COMPOSE_COMPILE_NO_FLAGS,
                ),
                *library.xkb_compose_table_unref,
            )
        }?;
        // SAFETY: the table is live (`table` owns it), and the state takes a reference of its own,
        // so `table` may go at the end of this function. The state returned, or null, is the
        // caller's, and `xkb_compose_state_unref` gives it back.
        let state = unsafe {
            Owned::new(
                (library.xkb_compose_state_new)(
                    table.as_ptr(),
                    xkb_compose_state_flags::XKB_COMPOSE_STATE_NO_FLAGS,
                ),
                *library.xkb_compose_state_unref,
            )
        }?;
        Some(XkbCompose { library, state })
    }
}

impl ComposeKeys for XkbCompose {
    fn feed(&mut self, symbol: u32) -> Fed {
        // SAFETY: the state is live (`self.state`); any keysym is accepted. Both answers are read
        // as the bindings' enums, so the library has to answer only the values its header
        // declares: the two of the feed and the four of the status, as in the one read (1.7.0). A
        // library that added one would break this; the bindings give no way to read the plain
        // number.
        let (fed, status) = unsafe {
            let fed = (self.library.xkb_compose_state_feed)(self.state.as_ptr(), symbol);
            let status = (self.library.xkb_compose_state_get_status)(self.state.as_ptr());
            (fed, status)
        };
        if fed == xkb_compose_feed_result::XKB_COMPOSE_FEED_IGNORED {
            return Fed::Ignored;
        }
        match status {
            xkb_compose_status::XKB_COMPOSE_NOTHING => Fed::Nothing,
            xkb_compose_status::XKB_COMPOSE_COMPOSING => Fed::Waiting,
            xkb_compose_status::XKB_COMPOSE_COMPOSED => Fed::Composed,
            xkb_compose_status::XKB_COMPOSE_CANCELLED => Fed::Cancelled,
        }
    }

    fn text(&self, into: &mut [u8]) -> usize {
        // SAFETY: the state is live (`self.state`), and `into` has room for its length, past which
        // the library writes nothing; it ends the text with a NUL within it.
        let len = unsafe {
            (self.library.xkb_compose_state_get_utf8)(
                self.state.as_ptr(),
                into.as_mut_ptr().cast(),
                into.len(),
            )
        };
        usize::try_from(len).unwrap_or(0)
    }

    fn reset(&mut self) {
        // SAFETY: the state is live (`self.state`).
        unsafe { (self.library.xkb_compose_state_reset)(self.state.as_ptr()) };
    }
}
