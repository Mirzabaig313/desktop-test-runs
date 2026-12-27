//! The `int32_t` codes of the C functions. `framebind_host.h` defines the same names and values;
//! `tests/header.rs` compares the two. The limit of the text queries is here too, so the header
//! test reads it on any target.

/// `FramebindFontEntry::kind`: the font the app's text uses first.
pub const FONT_PRIMARY: i32 = 0;
/// `FramebindFontEntry::kind`: a font for characters the primary font lacks.
pub const FONT_FALLBACK: i32 = 1;
/// `FramebindFontEntry::kind`: the file CoreText gave for the sample character あ in Japanese.
/// Codes 2 to 9 are probes: the shell asks CoreText for one script's font, and the host maps the
/// code to that script's language tag (`fonts::probe_tag`). No other number is a kind.
pub const FONT_PROBE_JAPANESE: i32 = 2;
/// `FramebindFontEntry::kind`: the probe for 个 in Simplified Chinese.
pub const FONT_PROBE_CHINESE_SIMPLIFIED: i32 = 3;
/// `FramebindFontEntry::kind`: the probe for 個 in Traditional Chinese.
pub const FONT_PROBE_CHINESE_TRADITIONAL: i32 = 4;
/// `FramebindFontEntry::kind`: the probe for 個 in Hong Kong Chinese.
pub const FONT_PROBE_CHINESE_HONG_KONG: i32 = 5;
/// `FramebindFontEntry::kind`: the probe for 한 in Korean.
pub const FONT_PROBE_KOREAN: i32 = 6;
/// `FramebindFontEntry::kind`: the probe for ก in Thai.
pub const FONT_PROBE_THAI: i32 = 7;
/// `FramebindFontEntry::kind`: the probe for क in Hindi (Devanagari).
pub const FONT_PROBE_DEVANAGARI: i32 = 8;
/// `FramebindFontEntry::kind`: the probe for the emoji 😀.
pub const FONT_PROBE_EMOJI: i32 = 9;

/// `framebind_log_fn`'s `level`: a line of facts (`fonts=1`, `metal=apple9`).
pub const LOG_INFO: i32 = 0;
/// `framebind_log_fn`'s `level`: a failure kind (`render_error=...`, `panic=...`).
pub const LOG_ERROR: i32 = 1;

/// `framebind_host_touch`'s `phase`: a finger, pen or button went down.
pub const TOUCH_BEGAN: i32 = 0;
/// `framebind_host_touch`'s `phase`: it moved.
pub const TOUCH_MOVED: i32 = 1;
/// `framebind_host_touch`'s `phase`: it went up.
pub const TOUCH_ENDED: i32 = 2;

/// `framebind_host_touch`'s `kind`: a finger (`UITouch.TouchType.direct`).
pub const POINTER_TOUCH: i32 = 0;
/// `framebind_host_touch`'s `kind`: a pen (`.pencil`).
pub const POINTER_PEN: i32 = 1;
/// `framebind_host_touch`'s `kind`: a mouse or trackpad click (`.indirectPointer`).
pub const POINTER_MOUSE: i32 = 2;

/// `framebind_host_scroll`'s `phase`: a wheel notch, applied at once.
pub const SCROLL_STEP: i32 = 0;
/// `framebind_host_scroll`'s `phase`: a trackpad scroll started.
pub const SCROLL_BEGIN: i32 = 1;
/// `framebind_host_scroll`'s `phase`: it moved.
pub const SCROLL_UPDATE: i32 = 2;
/// `framebind_host_scroll`'s `phase`: it ended, with the release velocity.
pub const SCROLL_END: i32 = 3;
/// `framebind_host_scroll`'s `phase`: the system cancelled or failed it. The app gets an end with
/// no velocity, and a Back swipe ends as cancelled.
pub const SCROLL_CANCEL: i32 = 4;
/// `framebind_host_scroll`'s `phase`: two fingers came to rest on the trackpad and have not moved.
/// What glides under the pointer stops. It starts no scroll, so no end or cancel follows it.
pub const SCROLL_TOUCH_DOWN: i32 = 5;

/// `framebind_host_back`'s `kind`: a back gesture started. The same number as
/// `framebind_host`'s `BACK_STARTED`, which the function hands on (`tests/header.rs` compares
/// them).
pub const BACK_STARTED: i32 = 0;
/// `framebind_host_back`'s `kind`: the gesture moved; `fraction` is how far, 0 to 1.
pub const BACK_PROGRESS: i32 = 1;
/// `framebind_host_back`'s `kind`: the gesture was abandoned.
pub const BACK_CANCELLED: i32 = 2;
/// `framebind_host_back`'s `kind`: go back now.
pub const BACK_INVOKED: i32 = 3;

/// `framebind_host_back`'s `edge`: the gesture came from the left edge.
pub const EDGE_LEFT: i32 = 0;
/// `framebind_host_back`'s `edge`: from the right edge.
pub const EDGE_RIGHT: i32 = 1;
/// `framebind_host_back`'s `edge`: from no edge, or one the shell does not name. The host takes
/// any other number as this one too.
pub const EDGE_NONE: i32 = 2;

/// `framebind_host_back_swipe`'s `phase`: the left-edge pan began.
pub const SWIPE_BEGIN: i32 = 0;
/// `framebind_host_back_swipe`'s `phase`: it moved.
pub const SWIPE_MOVE: i32 = 1;
/// `framebind_host_back_swipe`'s `phase`: it ended, with the release speed.
pub const SWIPE_END: i32 = 2;
/// `framebind_host_back_swipe`'s `phase`: the system cancelled or failed it.
pub const SWIPE_CANCEL: i32 = 3;

/// `framebind_host_key`'s `key`: a character key. The `character` argument holds its Unicode
/// scalar (the key's character with Shift applied and no other modifier, from UIKit's
/// `charactersIgnoringModifiers`, which is documented to do that; nobody has read it for `UIKey`
/// on Mac Catalyst: to verify).
pub const KEY_CHARACTER: i32 = 0;
/// `framebind_host_key`'s `key`: Backspace (the key that deletes backwards).
pub const KEY_BACKSPACE: i32 = 1;
/// `framebind_host_key`'s `key`: forward Delete.
pub const KEY_DELETE: i32 = 2;
/// `framebind_host_key`'s `key`: Return or Enter, the keypad's too.
pub const KEY_ENTER: i32 = 3;
/// `framebind_host_key`'s `key`: Tab.
pub const KEY_TAB: i32 = 4;
/// `framebind_host_key`'s `key`: Escape.
pub const KEY_ESCAPE: i32 = 5;
/// `framebind_host_key`'s `key`: the left arrow.
pub const KEY_LEFT: i32 = 6;
/// `framebind_host_key`'s `key`: the right arrow.
pub const KEY_RIGHT: i32 = 7;
/// `framebind_host_key`'s `key`: the up arrow.
pub const KEY_UP: i32 = 8;
/// `framebind_host_key`'s `key`: the down arrow.
pub const KEY_DOWN: i32 = 9;
/// `framebind_host_key`'s `key`: Home.
pub const KEY_HOME: i32 = 10;
/// `framebind_host_key`'s `key`: End.
pub const KEY_END: i32 = 11;
/// `framebind_host_key`'s `key`: the context-menu key.
pub const KEY_CONTEXT_MENU: i32 = 12;
/// `framebind_host_key`'s `key`: Page Up.
pub const KEY_PAGE_UP: i32 = 13;
/// `framebind_host_key`'s `key`: Page Down.
pub const KEY_PAGE_DOWN: i32 = 14;

/// `framebind_host_key`'s `modifiers`: a bit for Shift.
pub const MOD_SHIFT: i32 = 1;
/// `framebind_host_key`'s `modifiers`: a bit for Control.
pub const MOD_CONTROL: i32 = 2;
/// `framebind_host_key`'s `modifiers`: a bit for Option.
pub const MOD_OPTION: i32 = 4;
/// `framebind_host_key`'s `modifiers`: a bit for Command.
pub const MOD_COMMAND: i32 = 8;

/// `framebind_host_key`'s answer, a bit: the app took the key. Without it the shell passes the
/// press on to UIKit. The same number and meaning as Android's `KEY_HANDLED` (`framebind-android`'s
/// `ime` module; `RustBridge.KEY_HANDLED` in Kotlin).
pub const KEY_HANDLED: i32 = 1;
/// `framebind_host_key`'s answer, a bit: a frame is wanted. The same as Android's `KEY_FRAME`.
pub const KEY_FRAME: i32 = 2;

/// `FramebindRequest::kind`: a field has the focus; set up the keyboard for it. The numbers of
/// the request kinds are Android's, so the two hosts' docs name the same kinds.
pub const REQUEST_START_INPUT: i32 = 0;
/// `FramebindRequest::kind`: the focus left the text inputs.
pub const REQUEST_HIDE_KEYBOARD: i32 = 1;
/// `FramebindRequest::kind`: the focused field's selection or composing range moved.
pub const REQUEST_SELECTION_CHANGED: i32 = 2;
/// `FramebindRequest::kind`: put a text on the pasteboard (`text_units` is its length).
pub const REQUEST_COPY: i32 = 3;
/// `FramebindRequest::kind`: clear the pasteboard if it still holds the copy with this serial.
pub const REQUEST_CLEAR_CLIPBOARD: i32 = 4;
/// `FramebindRequest::kind`: read the pasteboard and hand its text to the app.
pub const REQUEST_PASTE: i32 = 5;
/// `FramebindRequest::kind`: the focused field was tapped again; show the keyboard.
pub const REQUEST_SHOW_KEYBOARD: i32 = 6;
/// `FramebindRequest::kind`: the field that had the focus changed its config or its text;
/// restart input, and show no keyboard. Kinds 7 and 8 are Android's platform flings, which this
/// host never queues.
pub const REQUEST_RESTART_INPUT: i32 = 9;
/// `FramebindRequest::kind`: open a link (`text_units` is its length; Rust checked it with
/// `ime`'s link rule, and the shell checks its scheme again).
pub const REQUEST_OPEN_URL: i32 = 10;
/// `FramebindRequest::kind`: show the share sheet with a text (`text_units` is its length).
pub const REQUEST_SHARE_TEXT: i32 = 11;
/// `FramebindRequest::kind`: play a haptic, its kind (`HAPTIC_*`) the first number.
pub const REQUEST_HAPTIC: i32 = 12;
/// `FramebindRequest::kind`: open the app's own page of the system settings.
pub const REQUEST_OPEN_APP_SETTINGS: i32 = 13;

/// A `REQUEST_HAPTIC`'s first number, one per `framebind_core::Haptic` in its order: Android's
/// `HAPTIC_*` numbers (`framebind-android`'s `ime::request`).
pub const HAPTIC_TAP: i64 = 0;
/// A long press was recognised.
pub const HAPTIC_LONG_PRESS: i64 = 1;
/// The selection moved to another item.
pub const HAPTIC_SELECTION: i64 = 2;
/// A switch turned on.
pub const HAPTIC_TOGGLE_ON: i64 = 3;
/// A switch turned off.
pub const HAPTIC_TOGGLE_OFF: i64 = 4;
/// An action finished as asked.
pub const HAPTIC_CONFIRM: i64 = 5;
/// An action was refused or failed.
pub const HAPTIC_REJECT: i64 = 6;
/// A drag crossed the point where its action fires.
pub const HAPTIC_THRESHOLD: i64 = 7;

/// `FramebindRequest::flags`, a bit: the editor's traits differ from the last ones a start or
/// restart request carried, so the shell reloads the keyboard for a restart.
pub const REQUEST_TRAITS_CHANGED: u32 = 1;

/// `FramebindEditorInfo::keyboard`: the default layout.
pub const KEYBOARD_DEFAULT: i32 = 0;
/// `FramebindEditorInfo::keyboard`: an email address (`.emailAddress`).
pub const KEYBOARD_EMAIL: i32 = 1;
/// `FramebindEditorInfo::keyboard`: a web address (`.URL`).
pub const KEYBOARD_URL: i32 = 2;
/// `FramebindEditorInfo::keyboard`: digits and punctuation (`.numbersAndPunctuation`, which has
/// a Return key).
pub const KEYBOARD_NUMBERS: i32 = 3;
/// `FramebindEditorInfo::keyboard`: ASCII only (`.asciiCapable`), a secret's.
pub const KEYBOARD_ASCII: i32 = 4;

/// `FramebindEditorInfo::return_key`: the default Return key.
pub const RETURN_DEFAULT: i32 = 0;
/// `FramebindEditorInfo::return_key`, and the `a` of an `EDIT_ACTION`: Done.
pub const RETURN_DONE: i32 = 1;
/// `FramebindEditorInfo::return_key`: Next.
pub const RETURN_NEXT: i32 = 2;
/// `FramebindEditorInfo::return_key`: Go.
pub const RETURN_GO: i32 = 3;
/// `FramebindEditorInfo::return_key`: Search.
pub const RETURN_SEARCH: i32 = 4;
/// `FramebindEditorInfo::return_key`: Send.
pub const RETURN_SEND: i32 = 5;

/// `FramebindEditorInfo::capitalize`: no automatic capitals.
pub const CAPITALIZE_NONE: i32 = 0;
/// `FramebindEditorInfo::capitalize`: the first letter of each sentence.
pub const CAPITALIZE_SENTENCES: i32 = 1;
/// `FramebindEditorInfo::capitalize`: the first letter of each word.
pub const CAPITALIZE_WORDS: i32 = 2;

/// `FramebindEditorInfo::flags`, a bit: the field holds a secret (`isSecureTextEntry`), masked or
/// revealed.
pub const EDITOR_SECURE: u32 = 1;
/// `FramebindEditorInfo::flags`, a bit: no suggestions, correction or smart punctuation.
pub const EDITOR_NO_SUGGESTIONS: u32 = 2;
/// `FramebindEditorInfo::flags`, a bit: the field has several lines, so Return types a newline.
pub const EDITOR_MULTILINE: u32 = 4;
/// `FramebindEditorInfo::flags`, a bit: Writing Tools are off (every secret field).
pub const EDITOR_NO_WRITING_TOOLS: u32 = 8;

/// What `framebind_host_content_type` answers for a field with no autofill hint: the shell sets
/// `textContentType` to `nil`.
pub const CONTENT_NONE: i32 = 0;
/// `framebind_host_content_type`: the name the user signs in with (`.username`).
pub const CONTENT_USERNAME: i32 = 1;
/// `framebind_host_content_type`: the password of an account the user has (`.password`).
pub const CONTENT_PASSWORD: i32 = 2;
/// `framebind_host_content_type`: a password the user makes now (`.newPassword`).
pub const CONTENT_NEW_PASSWORD: i32 = 3;
/// `framebind_host_content_type`: a code sent for one sign-in (`.oneTimeCode`).
pub const CONTENT_ONE_TIME_CODE: i32 = 4;
/// `framebind_host_content_type`: an email address that is not the sign-in name (`.emailAddress`).
pub const CONTENT_EMAIL: i32 = 5;
/// `framebind_host_content_type`: the full name (`.name`).
pub const CONTENT_NAME: i32 = 6;
/// `framebind_host_content_type`: the given name (`.givenName`).
pub const CONTENT_GIVEN_NAME: i32 = 7;
/// `framebind_host_content_type`: the family name (`.familyName`).
pub const CONTENT_FAMILY_NAME: i32 = 8;
/// `framebind_host_content_type`: a phone number (`.telephoneNumber`).
pub const CONTENT_PHONE: i32 = 9;
/// `framebind_host_content_type`: a street address (`.fullStreetAddress`).
pub const CONTENT_STREET_ADDRESS: i32 = 10;
/// `framebind_host_content_type`: a city or town (`.addressCity`).
pub const CONTENT_CITY: i32 = 11;
/// `framebind_host_content_type`: a postal code (`.postalCode`).
pub const CONTENT_POSTAL_CODE: i32 = 12;
/// `framebind_host_content_type`: a country (`.countryName`).
pub const CONTENT_COUNTRY: i32 = 13;

/// `framebind_host_ime_edit`'s `op`: insert text in place of the composition or selection;
/// `a` is the cursor (Android's `newCursorPosition`). The edit ops are Android's numbers.
pub const EDIT_COMMIT: i32 = 0;
/// `op`: set the composing text; `a` is the cursor.
pub const EDIT_COMPOSE: i32 = 1;
/// `op`: keep the text and end the composition. Ops 2, 4 and 5 are Android's region and
/// surrounding deletes, which UIKit never sends: refused.
pub const EDIT_FINISH_COMPOSING: i32 = 3;
/// `op`: select `a` to `b`, in UTF-16 units, in order.
pub const EDIT_SET_SELECTION: i32 = 6;
/// `op`: a batch of edits begins.
pub const EDIT_BEGIN_BATCH: i32 = 7;
/// `op`: the batch ends.
pub const EDIT_END_BATCH: i32 = 8;
/// `op`: the Return key's action; `a` is a `RETURN_*` code.
pub const EDIT_ACTION: i32 = 9;
/// `op`: a menu action; `a` is a `MENU_*` code.
pub const EDIT_MENU: i32 = 10;
/// `op`: a new keyboard connection: finish composing and close any open batch.
pub const EDIT_RESET: i32 = 11;

/// `EDIT_MENU`'s `a`: cut.
pub const MENU_CUT: i32 = 0;
/// `EDIT_MENU`'s `a`: copy.
pub const MENU_COPY: i32 = 1;
/// `EDIT_MENU`'s `a`: paste.
pub const MENU_PASTE: i32 = 2;
/// `EDIT_MENU`'s `a`: select all.
pub const MENU_SELECT_ALL: i32 = 3;

/// `framebind_host_menu_enabled`'s answer, a bit: the Cut item of a menu bar does something now.
/// The first four bits are `1 << MENU_*`.
pub const MENU_ENABLED_CUT: u32 = 1;
/// `framebind_host_menu_enabled`'s answer, a bit: Copy does something now.
pub const MENU_ENABLED_COPY: u32 = 2;
/// `framebind_host_menu_enabled`'s answer, a bit: Paste does something now, when the pasteboard
/// holds a text (nothing reads the pasteboard to find out).
pub const MENU_ENABLED_PASTE: u32 = 4;
/// `framebind_host_menu_enabled`'s answer, a bit: Select All does something now.
pub const MENU_ENABLED_SELECT_ALL: u32 = 8;
/// `framebind_host_menu_enabled`'s answer, a bit: a sidebar that can be hidden and shown is on
/// screen, so Control-Command-S does something now.
pub const MENU_ENABLED_SIDEBAR: u32 = 16;
/// `framebind_host_menu_enabled`'s answer, a bit: the app can go back, so Command-[ does something
/// now.
pub const MENU_ENABLED_BACK: u32 = 32;

/// `framebind_host_set_device`'s `device`: anything but an iPhone or iPad running its own build:
/// Mac Catalyst, an iPhone app on a Mac ("Designed for iPhone", PlayCover) or on visionOS, the
/// simulator, the Mac.
pub const DEVICE_OTHER: i32 = 0;
/// `framebind_host_set_device`'s `device`: an iPhone or iPad running its own build, the one place
/// a sensitive copy may reach the pasteboard. No other number is a device.
pub const DEVICE_IPHONE: i32 = 1;

/// `framebind_host_lab_tick`'s answer: this host has no lab run, so the shell's timer ends.
pub const LAB_OFF: i32 = -1;
/// `framebind_host_lab_tick`'s answer: no frame is wanted.
pub const LAB_REST: i32 = 0;
/// `framebind_host_lab_tick`'s answer: a fling started, and a frame is wanted.
pub const LAB_FRAME: i32 = 1;

/// `framebind_host_set_density`'s `code`: fingers, as on an iPhone. The controls are the large
/// ones.
pub const DENSITY_TOUCH: i32 = 0;
/// `framebind_host_set_density`'s `code`: a window used with a mouse or a trackpad, as a Mac
/// window is. The controls are the small ones. No other number is a density.
pub const DENSITY_COMPACT: i32 = 1;

/// `framebind_host_set_display`'s `flags`, a bit: the user turned Reduce Transparency on.
pub const DISPLAY_REDUCE_TRANSPARENCY: u32 = 1;
/// `framebind_host_set_display`'s `flags`, a bit: the user turned Increase Contrast on (iOS's
/// Darker System Colors).
pub const DISPLAY_INCREASE_CONTRAST: u32 = 2;
/// `framebind_host_set_display`'s `flags`, a bit: Low Power Mode is on.
pub const DISPLAY_POWER_SAVING: u32 = 4;

/// `framebind_host_cursor`'s answer: the platform's ordinary arrow.
pub const CURSOR_DEFAULT: i32 = 0;
/// `framebind_host_cursor`'s answer: a beam over text that can be selected or edited.
pub const CURSOR_TEXT: i32 = 1;
/// `framebind_host_cursor`'s answer: a pointing hand.
pub const CURSOR_POINTER: i32 = 2;
/// `framebind_host_cursor`'s answer: left and right arrows, over a vertical edge.
pub const CURSOR_RESIZE_HORIZONTAL: i32 = 3;
/// `framebind_host_cursor`'s answer: up and down arrows, over a horizontal edge.
pub const CURSOR_RESIZE_VERTICAL: i32 = 4;
/// `framebind_host_cursor`'s answer: a barred circle, over what cannot be used now. A cursor this
/// list does not name answers [`CURSOR_DEFAULT`].
pub const CURSOR_NOT_ALLOWED: i32 = 5;

/// The most UTF-16 units of a range `framebind_host_ime_text` answers: 32 Ki units (64 KiB), one
/// more when the range starts inside a surrogate pair. A longer range is clamped to its first
/// `MAX_IME_QUERY_UNITS` units, so `text(in:)` gets the start of a huge range. The twin of
/// Android's `MAX_QUERY_UNITS` (`framebind-android`'s `ime` module), which clamps a keyboard's
/// query the same way; `framebind_host.h` names it `FRAMEBIND_MAX_IME_QUERY_UNITS`.
pub const MAX_IME_QUERY_UNITS: usize = 32 * 1024;

/// `framebind_host_cover`'s event: the scene is no longer active.
pub const COVER_EVENT_INACTIVE: i32 = 0;
/// The scene entered the background; `framebind_host_enter_background` follows.
pub const COVER_EVENT_BACKGROUND: i32 = 1;
/// The scene became active.
pub const COVER_EVENT_ACTIVE: i32 = 2;
/// A frame was asked for, whether or not it drew.
pub const COVER_EVENT_FRAME: i32 = 3;

/// `framebind_host_cover`'s answer, a bit: the privacy cover is up.
pub const COVER_UP: i32 = 1;
/// A bit: the renderer stopped or did not start, and the caller attaches the layer again.
pub const COVER_ATTACH: i32 = 2;
/// A bit: the screen is captured and the app hides all of itself, so the cover may say so.
pub const COVER_CAPTURED: i32 = 4;
