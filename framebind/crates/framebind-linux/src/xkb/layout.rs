//! A keymap of the compositor and the state of its modifiers, through `libxkbcommon`.

use std::ffi::{CStr, c_int};
use std::ptr;

use framebind_core::Modifiers;
use xkbcommon_dl::{
    XKB_MOD_NAME_ALT, XKB_MOD_NAME_CTRL, XKB_MOD_NAME_LOGO, XKB_MOD_NAME_SHIFT, XkbCommon, keysyms,
    xkb_context, xkb_context_flags, xkb_keymap, xkb_keymap_compile_flags, xkb_keymap_format,
    xkb_log_level, xkb_state, xkb_state_component, xkbcommon_option,
};

use super::compose::XkbCompose;
use super::locale::compose_locale;
use crate::owned_object::Owned;
use crate::wayland::keyboard::{KeyLayout, ModifierMasks, PressedKey, keys};

/// X keycodes are evdev codes plus 8 (`wl_keyboard.keymap_format`).
const XKB_OVER_EVDEV: u32 = 8;

pub(crate) struct Xkb {
    library: &'static XkbCommon,
    context: Owned<xkb_context>,
}

impl Xkb {
    /// `None` if the library is not installed or lacks a function.
    pub(crate) fn open() -> Option<Xkb> {
        let library = xkbcommon_option()?;
        // The compositor's keymap is self-contained, so files it names are not read.
        let flags = xkb_context_flags::XKB_CONTEXT_NO_DEFAULT_INCLUDES;
        // SAFETY: the call takes no pointer. The caller owns the returned context, and
        // `xkb_context_unref` releases it.
        let context =
            unsafe { Owned::new((library.xkb_context_new)(flags), *library.xkb_context_unref) }?;
        // SAFETY: the context is live. Both calls only set a number in it.
        unsafe {
            (library.xkb_context_set_log_level)(
                context.as_ptr(),
                xkb_log_level::XKB_LOG_LEVEL_CRITICAL,
            );
            (library.xkb_context_set_log_verbosity)(context.as_ptr(), 0);
        }
        Some(Xkb { library, context })
    }

    /// `None` if `text` does not parse.
    pub(crate) fn layout(&self, text: &[u8]) -> Option<XkbLayout> {
        let library = self.library;
        // SAFETY: the context is live. The call reads `text.len()` bytes of `text` and keeps no
        // pointer to them. The caller owns the returned keymap, and `xkb_keymap_unref` releases it.
        let keymap = unsafe {
            Owned::new(
                (library.xkb_keymap_new_from_buffer)(
                    self.context.as_ptr(),
                    text.as_ptr().cast(),
                    text.len(),
                    xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1,
                    xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
                ),
                *library.xkb_keymap_unref,
            )
        }?;
        let state = new_state(library, &keymap)?;
        let unshifted = new_state(library, &keymap)?;
        // SAFETY: the keymap is live and the name is NUL-terminated. A keymap without Shift returns
        // `XKB_MOD_INVALID`, for which `checked_shl` below gives `None`.
        let shift = unsafe {
            (library.xkb_keymap_mod_get_index)(keymap.as_ptr(), XKB_MOD_NAME_SHIFT.as_ptr().cast())
        };
        let mut layout = XkbLayout {
            library,
            state,
            unshifted,
            keymap,
            shift_mask: 1_u32.checked_shl(shift),
            group: 0,
            latin: false,
        };
        layout.decide_latin();
        Some(layout)
    }

    /// The compose table of the user's locale, if there is one.
    pub(crate) fn compose(&self) -> Option<XkbCompose> {
        self.compose_in(&compose_locale(|name| std::env::var_os(name)))
    }

    /// The compose table of `locale`, if there is one.
    pub(super) fn compose_in(&self, locale: &CStr) -> Option<XkbCompose> {
        XkbCompose::new(&self.context, locale)
    }
}

/// A state of `keymap` with no modifier in effect.
fn new_state(library: &'static XkbCommon, keymap: &Owned<xkb_keymap>) -> Option<Owned<xkb_state>> {
    // SAFETY: the keymap is live, and the state takes its own reference to it. The caller owns the
    // returned state, and `xkb_state_unref` releases it.
    unsafe {
        Owned::new(
            (library.xkb_state_new)(keymap.as_ptr()),
            *library.xkb_state_unref,
        )
    }
}

/// A keymap and its modifiers.
pub(crate) struct XkbLayout {
    library: &'static XkbCommon,
    state: Owned<xkb_state>,
    /// The state without Shift, which shows whether Shift changed a key's symbol.
    unshifted: Owned<xkb_state>,
    keymap: Owned<xkb_keymap>,
    /// `None` if the keymap has no Shift.
    shift_mask: Option<u32>,
    /// The index of the active layout.
    group: u32,
    /// Whether the active layout is Latin (`keys::holds_latin_letters`).
    latin: bool,
}

impl XkbLayout {
    /// Whether the modifier `name` is in effect. `name` ends with a NUL.
    fn has(&self, name: &'static [u8]) -> bool {
        debug_assert_eq!(name.last(), Some(&0));
        // SAFETY: the state is live, and `name` is one of the bindings' NUL-terminated names.
        let active: c_int = unsafe {
            (self.library.xkb_state_mod_name_is_active)(
                self.state.as_ptr(),
                name.as_ptr().cast(),
                xkb_state_component::XKB_STATE_MODS_EFFECTIVE,
            )
        };
        active > 0
    }

    fn effective_group(&self) -> u32 {
        // SAFETY: the state is live, and the call only reads a number from it.
        unsafe {
            (self.library.xkb_state_serialize_layout)(
                self.state.as_ptr(),
                xkb_state_component::XKB_STATE_LAYOUT_EFFECTIVE,
            )
        }
    }

    /// Checks the 26 letter keys. Needed once per keymap and per change of the layout.
    fn decide_latin(&mut self) {
        self.group = self.effective_group();
        self.latin = keys::holds_latin_letters(|code| {
            let keycode = code.checked_add(XKB_OVER_EVDEV)?;
            self.character(self.base_symbol(keycode))
        });
    }

    /// The keysym of a key, or `NoSymbol`.
    fn symbol_in(&self, state: &Owned<xkb_state>, keycode: u32) -> u32 {
        // SAFETY: the state is live. A keycode the keymap does not have gives no symbol.
        unsafe { (self.library.xkb_state_key_get_one_sym)(state.as_ptr(), keycode) }
    }

    /// The keysym of a key without modifiers, or `NoSymbol`.
    fn base_symbol(&self, keycode: u32) -> u32 {
        let mut symbols: *const u32 = ptr::null();
        // SAFETY: the state and the keymap are live, and any keycode and layout are accepted. The
        // second call sets `symbols` to null or to as many keysyms as it returns. They live as long
        // as the keymap and are read at once.
        unsafe {
            let layout = (self.library.xkb_state_key_get_layout)(self.state.as_ptr(), keycode);
            let count = (self.library.xkb_keymap_key_get_syms_by_level)(
                self.keymap.as_ptr(),
                keycode,
                layout,
                0,
                &mut symbols,
            );
            if count == 1 && !symbols.is_null() {
                *symbols
            } else {
                keysyms::NoSymbol
            }
        }
    }

    fn character(&self, symbol: u32) -> Option<char> {
        // SAFETY: the function takes and returns a number, and accepts any.
        let character = unsafe { (self.library.xkb_keysym_to_utf32)(symbol) };
        char::from_u32(character).filter(|character| *character != '\0')
    }
}

impl KeyLayout for XkbLayout {
    fn set_modifiers(&mut self, masks: ModifierMasks) {
        let ModifierMasks {
            depressed,
            latched,
            locked,
            group,
        } = masks;
        let no_shift = !self.shift_mask.unwrap_or(0);
        for (state, keep) in [(&self.state, u32::MAX), (&self.unshifted, no_shift)] {
            // SAFETY: the state is live. The library ignores bits of unknown modifiers and wraps
            // the layout into range.
            unsafe {
                (self.library.xkb_state_update_mask)(
                    state.as_ptr(),
                    depressed & keep,
                    latched & keep,
                    locked & keep,
                    0,
                    0,
                    group,
                );
            }
        }
        if self.effective_group() != self.group {
            self.decide_latin();
        }
    }

    fn modifiers(&self) -> Modifiers {
        Modifiers {
            shift: self.has(XKB_MOD_NAME_SHIFT),
            ctrl: self.has(XKB_MOD_NAME_CTRL),
            alt: self.has(XKB_MOD_NAME_ALT),
            meta: self.has(XKB_MOD_NAME_LOGO),
        }
    }

    /// Takes characters from the keysyms. `xkb_state_key_get_utf8` would turn Ctrl with a letter
    /// into a control character, which no shortcut matches.
    fn key(&self, code: u32) -> Option<PressedKey> {
        let keycode = code.checked_add(XKB_OVER_EVDEV)?;
        let symbol = self.symbol_in(&self.state, keycode);
        if symbol == keysyms::NoSymbol {
            return None;
        }
        // SAFETY: the keymap is live. A keycode it does not have does not repeat.
        let repeats =
            unsafe { (self.library.xkb_keymap_key_repeats)(self.keymap.as_ptr(), keycode) };
        let shift_used =
            self.has(XKB_MOD_NAME_SHIFT) && self.symbol_in(&self.unshifted, keycode) != symbol;
        Some(PressedKey {
            symbol,
            character: self.character(symbol),
            base: self.character(self.base_symbol(keycode)),
            repeats: repeats > 0,
            latin: self.latin,
            shift_used,
        })
    }
}

/// `keys` also builds where the bindings do not, so its numbers are checked here.
const _: () = {
    let pairs = [
        (keys::ISO_LEVEL3_SHIFT, keysyms::ISO_Level3_Shift),
        (keys::ISO_LEFT_TAB, keysyms::ISO_Left_Tab),
        (keys::ISO_ENTER, keysyms::ISO_Enter),
        (keys::DEAD_GRAVE, keysyms::dead_grave),
        (keys::DEAD_ACUTE, keysyms::dead_acute),
        (keys::DEAD_CIRCUMFLEX, keysyms::dead_circumflex),
        (keys::DEAD_CURRENCY, keysyms::dead_currency),
        (keys::DEAD_GREEK, keysyms::dead_greek),
        (keys::BACKSPACE, keysyms::BackSpace),
        (keys::TAB, keysyms::Tab),
        (keys::RETURN, keysyms::Return),
        (keys::ESCAPE, keysyms::Escape),
        (keys::MULTI_KEY, keysyms::Multi_key),
        (keys::HOME, keysyms::Home),
        (keys::LEFT, keysyms::Left),
        (keys::UP, keysyms::Up),
        (keys::RIGHT, keysyms::Right),
        (keys::DOWN, keysyms::Down),
        (keys::PRIOR, keysyms::Prior),
        (keys::NEXT, keysyms::Next),
        (keys::END, keysyms::End),
        (keys::INSERT, keysyms::Insert),
        (keys::MENU, keysyms::Menu),
        (keys::KP_SPACE, keysyms::KP_Space),
        (keys::KP_TAB, keysyms::KP_Tab),
        (keys::KP_ENTER, keysyms::KP_Enter),
        (keys::KP_HOME, keysyms::KP_Home),
        (keys::KP_LEFT, keysyms::KP_Left),
        (keys::KP_UP, keysyms::KP_Up),
        (keys::KP_RIGHT, keysyms::KP_Right),
        (keys::KP_DOWN, keysyms::KP_Down),
        (keys::KP_PRIOR, keysyms::KP_Prior),
        (keys::KP_NEXT, keysyms::KP_Next),
        (keys::KP_END, keysyms::KP_End),
        (keys::KP_INSERT, keysyms::KP_Insert),
        (keys::KP_DELETE, keysyms::KP_Delete),
        (keys::KP_0, keysyms::KP_0),
        (keys::KP_EQUAL, keysyms::KP_Equal),
        (keys::F1, keysyms::F1),
        (keys::F10, keysyms::F10),
        (keys::F24, keysyms::F24),
        (keys::SHIFT_L, keysyms::Shift_L),
        (keys::CONTROL_L, keysyms::Control_L),
        (keys::ALT_L, keysyms::Alt_L),
        (keys::DELETE, keysyms::Delete),
    ];
    let mut next = 0;
    while next < pairs.len() {
        let (ours, theirs) = pairs[next];
        assert!(ours == theirs, "a keysym's number is the header's");
        next += 1;
    }
};
