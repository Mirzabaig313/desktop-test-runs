//! The user's compose table and the place in the sequence being typed (`xkb_compose`).
//!
//! The library keeps the place as two offsets into the table, which tell the keys typed so far;
//! [`ComposeKeys::reset`] sets both to 0.

use std::ffi::CStr;

use xkbcommon_dl::{
    XkbCommonCompose, xkb_compose_compile_flags, xkb_compose_feed_result, xkb_compose_state,
    xkb_compose_state_flags, xkb_compose_status, xkb_context, xkb_keysym_t,
    xkbcommon_compose_option,
};

use crate::owned_object::Owned;
use crate::wayland::keyboard::{
    COMPOSE_CANCELLED, COMPOSE_COMPOSED, COMPOSE_COMPOSING, COMPOSE_FEED_ACCEPTED,
    COMPOSE_FEED_IGNORED, COMPOSE_NOTHING, ComposeKeys, Fed,
};

/// `xkb_compose_state_feed`, with its answer read as the plain number it is.
type FeedFn = unsafe extern "C" fn(*mut xkb_compose_state, xkb_keysym_t) -> u32;
/// `xkb_compose_state_get_status`, the same way.
type StatusFn = unsafe extern "C" fn(*mut xkb_compose_state) -> u32;

/// A table with its place.
pub(crate) struct XkbCompose {
    library: &'static XkbCommonCompose,
    state: Owned<xkb_compose_state>,
    feed: FeedFn,
    status: StatusFn,
}

impl XkbCompose {
    /// The table of `locale`, or the user's own (`~/.XCompose`), which the library looks for;
    /// `None` where there is neither, or it does not parse.
    pub(super) fn new(context: &Owned<xkb_context>, locale: &CStr) -> Option<XkbCompose> {
        let library = xkbcommon_compose_option()?;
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
        // SAFETY: both are the library's functions as the bindings typed them; only the type of
        // the answer changes. The header declares each answer as a C enum whose values are all
        // positive, which C compilers return as an `unsigned int`, the `u32` read here, on the
        // 64-bit Linux targets this builds for; reading the number lets an answer the bindings'
        // Rust enums lack be refused (`Fed::of`) instead of being undefined behaviour.
        let (feed, status) = unsafe {
            (
                std::mem::transmute::<
                    unsafe extern "C" fn(
                        *mut xkb_compose_state,
                        xkb_keysym_t,
                    ) -> xkb_compose_feed_result,
                    FeedFn,
                >(*library.xkb_compose_state_feed),
                std::mem::transmute::<
                    unsafe extern "C" fn(*mut xkb_compose_state) -> xkb_compose_status,
                    StatusFn,
                >(*library.xkb_compose_state_get_status),
            )
        };
        Some(XkbCompose {
            library,
            state,
            feed,
            status,
        })
    }
}

impl ComposeKeys for XkbCompose {
    fn feed(&mut self, symbol: u32) -> Fed {
        // SAFETY: the state is live (`self.state`); any keysym is accepted. Both functions are
        // the library's, read as numbers (`new`).
        let (result, status) = unsafe {
            let result = (self.feed)(self.state.as_ptr(), symbol);
            (result, (self.status)(self.state.as_ptr()))
        };
        Fed::of(result, status)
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

/// The numbers of `wayland::keyboard`, which builds where the bindings do not, against the
/// bindings' own.
const _: () = {
    let pairs = [
        (
            COMPOSE_FEED_IGNORED,
            xkb_compose_feed_result::XKB_COMPOSE_FEED_IGNORED as u32,
        ),
        (
            COMPOSE_FEED_ACCEPTED,
            xkb_compose_feed_result::XKB_COMPOSE_FEED_ACCEPTED as u32,
        ),
        (
            COMPOSE_NOTHING,
            xkb_compose_status::XKB_COMPOSE_NOTHING as u32,
        ),
        (
            COMPOSE_COMPOSING,
            xkb_compose_status::XKB_COMPOSE_COMPOSING as u32,
        ),
        (
            COMPOSE_COMPOSED,
            xkb_compose_status::XKB_COMPOSE_COMPOSED as u32,
        ),
        (
            COMPOSE_CANCELLED,
            xkb_compose_status::XKB_COMPOSE_CANCELLED as u32,
        ),
    ];
    let mut next = 0;
    while next < pairs.len() {
        let (ours, theirs) = pairs[next];
        assert!(ours == theirs, "a compose answer's number is the header's");
        next += 1;
    }
};
