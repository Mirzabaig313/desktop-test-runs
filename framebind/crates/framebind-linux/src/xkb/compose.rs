//! The user's compose table and the state of the current sequence.
//!
//! The state is two offsets into the table, which reveal the keys typed so far.
//! [`ComposeKeys::reset`] clears both.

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

/// `xkb_compose_state_feed` with a plain number as its result.
type FeedFn = unsafe extern "C" fn(*mut xkb_compose_state, xkb_keysym_t) -> u32;
/// `xkb_compose_state_get_status` with a plain number as its result.
type StatusFn = unsafe extern "C" fn(*mut xkb_compose_state) -> u32;

pub(crate) struct XkbCompose {
    library: &'static XkbCommonCompose,
    state: Owned<xkb_compose_state>,
    feed: FeedFn,
    status: StatusFn,
}

impl XkbCompose {
    /// The user's `~/.XCompose` or the table of `locale`. `None` if there is neither or it does not
    /// parse.
    pub(super) fn new(context: &Owned<xkb_context>, locale: &CStr) -> Option<XkbCompose> {
        let library = xkbcommon_compose_option()?;
        // SAFETY: the context is live, and `locale` is NUL-terminated and copied by the call. The
        // caller owns the returned table, and `xkb_compose_table_unref` releases it.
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
        // SAFETY: the table is live, and the state takes its own reference to it. The caller owns
        // the returned state, and `xkb_compose_state_unref` releases it.
        let state = unsafe {
            Owned::new(
                (library.xkb_compose_state_new)(
                    table.as_ptr(),
                    xkb_compose_state_flags::XKB_COMPOSE_STATE_NO_FLAGS,
                ),
                *library.xkb_compose_state_unref,
            )
        }?;
        // SAFETY: only the type of the result changes. The header declares it as a C enum without
        // negative values, which 64-bit Linux compilers return as an `unsigned int`. Read as a
        // `u32`, a value that the bindings' enums lack is refused by `Fed::of` instead of being
        // undefined behaviour.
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
        // SAFETY: the state is live, and any keysym is accepted.
        let (result, status) = unsafe {
            let result = (self.feed)(self.state.as_ptr(), symbol);
            (result, (self.status)(self.state.as_ptr()))
        };
        Fed::of(result, status)
    }

    fn text(&self, into: &mut [u8]) -> usize {
        // SAFETY: the state is live, and the library writes at most `into.len()` bytes, the NUL
        // included.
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
        // SAFETY: the state is live.
        unsafe { (self.library.xkb_compose_state_reset)(self.state.as_ptr()) };
    }
}

/// `wayland::keyboard` also builds where the bindings do not, so its numbers are checked here.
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
