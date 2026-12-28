//! The `int32_t` codes of the C functions, with the names and values of `framebind_host.h`.

/// `FramebindFontEntry::kind`: the font of the app's text.
pub const FONT_PRIMARY: i32 = 0;
/// A font for characters the primary font lacks.
pub const FONT_FALLBACK: i32 = 1;
/// The font CoreText gave for あ in Japanese. Kinds 2 to 9 are such probes, each for one script.
pub const FONT_PROBE_JAPANESE: i32 = 2;
/// The probe for 个 in Simplified Chinese.
pub const FONT_PROBE_CHINESE_SIMPLIFIED: i32 = 3;
/// The probe for 個 in Traditional Chinese.
pub const FONT_PROBE_CHINESE_TRADITIONAL: i32 = 4;
/// The probe for 個 in Hong Kong Chinese.
pub const FONT_PROBE_CHINESE_HONG_KONG: i32 = 5;
/// The probe for 한 in Korean.
pub const FONT_PROBE_KOREAN: i32 = 6;
/// The probe for ก in Thai.
pub const FONT_PROBE_THAI: i32 = 7;
/// The probe for क in Hindi (Devanagari).
pub const FONT_PROBE_DEVANAGARI: i32 = 8;
/// The probe for the emoji 😀.
pub const FONT_PROBE_EMOJI: i32 = 9;

/// `level` of `framebind_log_fn`: a line of facts, such as `fonts=1`.
pub const LOG_INFO: i32 = 0;
/// A failure, such as `render_error=...`.
pub const LOG_ERROR: i32 = 1;

/// `phase` of `framebind_host_touch`: a finger, pen or button went down.
pub const TOUCH_BEGAN: i32 = 0;
/// It moved.
pub const TOUCH_MOVED: i32 = 1;
/// It went up.
pub const TOUCH_ENDED: i32 = 2;

/// `kind` of `framebind_host_touch`: a finger (`UITouch.TouchType.direct`).
pub const POINTER_TOUCH: i32 = 0;
/// A pen (`.pencil`).
pub const POINTER_PEN: i32 = 1;
/// A mouse or trackpad click (`.indirectPointer`).
pub const POINTER_MOUSE: i32 = 2;

/// `phase` of `framebind_host_scroll`: a wheel notch, applied at once.
pub const SCROLL_STEP: i32 = 0;
/// A trackpad scroll started.
pub const SCROLL_BEGIN: i32 = 1;
/// It moved.
pub const SCROLL_UPDATE: i32 = 2;
/// It ended, with the release velocity.
pub const SCROLL_END: i32 = 3;
/// The system cancelled it. The app gets an end with no velocity, and a Back swipe ends as
/// cancelled.
pub const SCROLL_CANCEL: i32 = 4;
/// Two fingers rest on the trackpad and have not moved. What glides under the pointer stops. No end
/// or cancel follows.
pub const SCROLL_TOUCH_DOWN: i32 = 5;

/// `kind` of `framebind_host_back`: a back gesture started.
pub const BACK_STARTED: i32 = 0;
/// The gesture moved. `fraction` is how far, 0 to 1.
pub const BACK_PROGRESS: i32 = 1;
/// The gesture was abandoned.
pub const BACK_CANCELLED: i32 = 2;
/// Go back now.
pub const BACK_INVOKED: i32 = 3;

/// `edge` of `framebind_host_back`: the left edge.
pub const EDGE_LEFT: i32 = 0;
/// The right edge.
pub const EDGE_RIGHT: i32 = 1;
/// No edge. Any unknown number counts as this one.
pub const EDGE_NONE: i32 = 2;

/// `phase` of `framebind_host_back_swipe`: the left-edge pan began.
pub const SWIPE_BEGIN: i32 = 0;
/// It moved.
pub const SWIPE_MOVE: i32 = 1;
/// It ended, with the release speed.
pub const SWIPE_END: i32 = 2;
/// The system cancelled it.
pub const SWIPE_CANCEL: i32 = 3;

/// `key` of `framebind_host_key`: a character key. `character` is its Unicode scalar with Shift
/// applied and no other modifier.
pub const KEY_CHARACTER: i32 = 0;
/// Backspace, which deletes backwards.
pub const KEY_BACKSPACE: i32 = 1;
/// Forward Delete.
pub const KEY_DELETE: i32 = 2;
/// Return, or Enter on the keypad.
pub const KEY_ENTER: i32 = 3;
/// Tab.
pub const KEY_TAB: i32 = 4;
/// Escape.
pub const KEY_ESCAPE: i32 = 5;
/// The left arrow.
pub const KEY_LEFT: i32 = 6;
/// The right arrow.
pub const KEY_RIGHT: i32 = 7;
/// The up arrow.
pub const KEY_UP: i32 = 8;
/// The down arrow.
pub const KEY_DOWN: i32 = 9;
/// Home.
pub const KEY_HOME: i32 = 10;
/// End.
pub const KEY_END: i32 = 11;
/// The context-menu key.
pub const KEY_CONTEXT_MENU: i32 = 12;
/// Page Up.
pub const KEY_PAGE_UP: i32 = 13;
/// Page Down.
pub const KEY_PAGE_DOWN: i32 = 14;

/// A bit of `modifiers` of `framebind_host_key`: Shift.
pub const MOD_SHIFT: i32 = 1;
/// Control.
pub const MOD_CONTROL: i32 = 2;
/// Option.
pub const MOD_OPTION: i32 = 4;
/// Command.
pub const MOD_COMMAND: i32 = 8;

/// A bit of `framebind_host_key`'s answer: the app took the key. Without it the shell passes the
/// press on to the system.
pub const KEY_HANDLED: i32 = 1;
/// A frame is wanted.
pub const KEY_FRAME: i32 = 2;

/// `FramebindRequest::kind`: a field has the focus. Set up the keyboard for it. The kinds have the
/// numbers of `framebind-android`.
pub const REQUEST_START_INPUT: i32 = 0;
/// The focus left the text inputs.
pub const REQUEST_HIDE_KEYBOARD: i32 = 1;
/// The focused field's selection or composing range moved.
pub const REQUEST_SELECTION_CHANGED: i32 = 2;
/// Put a text of `text_units` units on the pasteboard.
pub const REQUEST_COPY: i32 = 3;
/// Clear the pasteboard if it still holds the copy with this serial.
pub const REQUEST_CLEAR_CLIPBOARD: i32 = 4;
/// Read the pasteboard and hand its text to the app.
pub const REQUEST_PASTE: i32 = 5;
/// The focused field was tapped again. Show the keyboard.
pub const REQUEST_SHOW_KEYBOARD: i32 = 6;
/// The focused field changed its config or its text. Restart input and show no keyboard. Kinds 7
/// and 8 are Android's platform flings, which this host never sends.
pub const REQUEST_RESTART_INPUT: i32 = 9;
/// Open a link of `text_units` units. Rust checked it, and the shell checks its scheme again.
pub const REQUEST_OPEN_URL: i32 = 10;
/// Show the share sheet with a text of `text_units` units.
pub const REQUEST_SHARE_TEXT: i32 = 11;
/// Play the haptic of the first number, a `HAPTIC_*` code.
pub const REQUEST_HAPTIC: i32 = 12;
/// Open the app's page of the system settings.
pub const REQUEST_OPEN_APP_SETTINGS: i32 = 13;

/// The first number of a `REQUEST_HAPTIC`: a tap. The codes have the numbers of
/// `framebind-android`.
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

/// A bit of `FramebindRequest::flags`: the editor's traits differ from those of the last start or
/// restart, so the shell reloads the keyboard for a restart.
pub const REQUEST_TRAITS_CHANGED: u32 = 1;

/// `FramebindEditorInfo::keyboard`: the default layout.
pub const KEYBOARD_DEFAULT: i32 = 0;
/// An email address (`.emailAddress`).
pub const KEYBOARD_EMAIL: i32 = 1;
/// A web address (`.URL`).
pub const KEYBOARD_URL: i32 = 2;
/// Digits and punctuation (`.numbersAndPunctuation`, which has a Return key).
pub const KEYBOARD_NUMBERS: i32 = 3;
/// ASCII only (`.asciiCapable`), for a secret.
pub const KEYBOARD_ASCII: i32 = 4;

/// `FramebindEditorInfo::return_key`: the default Return key.
pub const RETURN_DEFAULT: i32 = 0;
/// Done.
pub const RETURN_DONE: i32 = 1;
/// Next.
pub const RETURN_NEXT: i32 = 2;
/// Go.
pub const RETURN_GO: i32 = 3;
/// Search.
pub const RETURN_SEARCH: i32 = 4;
/// Send.
pub const RETURN_SEND: i32 = 5;

/// `FramebindEditorInfo::capitalize`: no automatic capitals.
pub const CAPITALIZE_NONE: i32 = 0;
/// The first letter of each sentence.
pub const CAPITALIZE_SENTENCES: i32 = 1;
/// The first letter of each word.
pub const CAPITALIZE_WORDS: i32 = 2;

/// A bit of `FramebindEditorInfo::flags`: the field holds a secret (`isSecureTextEntry`), masked or
/// revealed.
pub const EDITOR_SECURE: u32 = 1;
/// No suggestions, correction or smart punctuation.
pub const EDITOR_NO_SUGGESTIONS: u32 = 2;
/// The field has several lines, so Return types a newline.
pub const EDITOR_MULTILINE: u32 = 4;
/// Writing Tools are off, as in every secret field.
pub const EDITOR_NO_WRITING_TOOLS: u32 = 8;

/// `framebind_host_content_type`'s answer for a field with no autofill hint: `textContentType` is
/// `nil`.
pub const CONTENT_NONE: i32 = 0;
/// The name the user signs in with (`.username`).
pub const CONTENT_USERNAME: i32 = 1;
/// The password of an account the user has (`.password`).
pub const CONTENT_PASSWORD: i32 = 2;
/// A password the user makes now (`.newPassword`).
pub const CONTENT_NEW_PASSWORD: i32 = 3;
/// A code sent for one sign-in (`.oneTimeCode`).
pub const CONTENT_ONE_TIME_CODE: i32 = 4;
/// An email address that is not the sign-in name (`.emailAddress`).
pub const CONTENT_EMAIL: i32 = 5;
/// The full name (`.name`).
pub const CONTENT_NAME: i32 = 6;
/// The given name (`.givenName`).
pub const CONTENT_GIVEN_NAME: i32 = 7;
/// The family name (`.familyName`).
pub const CONTENT_FAMILY_NAME: i32 = 8;
/// A phone number (`.telephoneNumber`).
pub const CONTENT_PHONE: i32 = 9;
/// A street address (`.fullStreetAddress`).
pub const CONTENT_STREET_ADDRESS: i32 = 10;
/// A city or town (`.addressCity`).
pub const CONTENT_CITY: i32 = 11;
/// A postal code (`.postalCode`).
pub const CONTENT_POSTAL_CODE: i32 = 12;
/// A country (`.countryName`).
pub const CONTENT_COUNTRY: i32 = 13;

/// `op` of `framebind_host_ime_edit`: insert text in place of the composition or selection. `a` is
/// the cursor as Android's `newCursorPosition`. The ops have the numbers of `framebind-android`.
pub const EDIT_COMMIT: i32 = 0;
/// Set the composing text. `a` is the cursor.
pub const EDIT_COMPOSE: i32 = 1;
/// Keep the text and end the composition. Ops 2, 4 and 5 are Android's region and surrounding
/// deletes, which are refused here.
pub const EDIT_FINISH_COMPOSING: i32 = 3;
/// Select `a` to `b`, in UTF-16 units, in order.
pub const EDIT_SET_SELECTION: i32 = 6;
/// A batch of edits begins.
pub const EDIT_BEGIN_BATCH: i32 = 7;
/// The batch ends.
pub const EDIT_END_BATCH: i32 = 8;
/// The Return key's action. `a` is a `RETURN_*` code.
pub const EDIT_ACTION: i32 = 9;
/// A menu action. `a` is a `MENU_*` code.
pub const EDIT_MENU: i32 = 10;
/// A new keyboard connection: finish composing and close any open batch.
pub const EDIT_RESET: i32 = 11;

/// `a` of an `EDIT_MENU`: cut.
pub const MENU_CUT: i32 = 0;
/// Copy.
pub const MENU_COPY: i32 = 1;
/// Paste.
pub const MENU_PASTE: i32 = 2;
/// Select all.
pub const MENU_SELECT_ALL: i32 = 3;

/// A bit of `framebind_host_menu_enabled`'s answer: Cut does something now. The first four bits are
/// `1 << MENU_*`.
pub const MENU_ENABLED_CUT: u32 = 1;
/// Copy does something now.
pub const MENU_ENABLED_COPY: u32 = 2;
/// Paste does something now if the pasteboard holds a text. The host does not read it to find out.
pub const MENU_ENABLED_PASTE: u32 = 4;
/// Select All does something now.
pub const MENU_ENABLED_SELECT_ALL: u32 = 8;
/// A sidebar that can be hidden and shown is on screen, for Control-Command-S.
pub const MENU_ENABLED_SIDEBAR: u32 = 16;
/// The app can go back, for Command-[.
pub const MENU_ENABLED_BACK: u32 = 32;

/// `device` of `framebind_host_set_device`: anything but an iPhone or iPad running its own build. A
/// Mac or visionOS that runs an iPhone app, Mac Catalyst and the simulator are here too.
pub const DEVICE_OTHER: i32 = 0;
/// An iPhone or iPad running its own build, the only place where a sensitive copy may reach the
/// pasteboard.
pub const DEVICE_IPHONE: i32 = 1;

/// `framebind_host_lab_tick`'s answer: this host has no lab run, and the shell's timer ends.
pub const LAB_OFF: i32 = -1;
/// No frame is wanted.
pub const LAB_REST: i32 = 0;
/// A fling started and a frame is wanted.
pub const LAB_FRAME: i32 = 1;

/// `code` of `framebind_host_set_density`: large controls for fingers.
pub const DENSITY_TOUCH: i32 = 0;
/// Small controls, for a window used with a mouse or a trackpad.
pub const DENSITY_COMPACT: i32 = 1;

/// A bit of `flags` of `framebind_host_set_display`: Reduce Transparency is on.
pub const DISPLAY_REDUCE_TRANSPARENCY: u32 = 1;
/// Increase Contrast is on (iOS's Darker System Colors).
pub const DISPLAY_INCREASE_CONTRAST: u32 = 2;
/// Low Power Mode is on.
pub const DISPLAY_POWER_SAVING: u32 = 4;
/// Reduce Motion is on.
pub const DISPLAY_REDUCE_MOTION: u32 = 8;

/// `framebind_host_cursor`'s answer: the ordinary arrow. Also for a cursor with no code here.
pub const CURSOR_DEFAULT: i32 = 0;
/// A beam, over text that can be selected or edited.
pub const CURSOR_TEXT: i32 = 1;
/// A pointing hand.
pub const CURSOR_POINTER: i32 = 2;
/// Left and right arrows, over a vertical edge.
pub const CURSOR_RESIZE_HORIZONTAL: i32 = 3;
/// Up and down arrows, over a horizontal edge.
pub const CURSOR_RESIZE_VERTICAL: i32 = 4;
/// A barred circle, over what cannot be used now.
pub const CURSOR_NOT_ALLOWED: i32 = 5;

/// Most UTF-16 units of a range that `framebind_host_ime_text` answers, one more when the range
/// starts inside a surrogate pair. A longer range is cut to its start.
pub const MAX_IME_QUERY_UNITS: usize = 32 * 1024;

/// `event` of `framebind_host_cover`: the scene is no longer active.
pub const COVER_EVENT_INACTIVE: i32 = 0;
/// The scene entered the background. `framebind_host_enter_background` follows.
pub const COVER_EVENT_BACKGROUND: i32 = 1;
/// The scene became active.
pub const COVER_EVENT_ACTIVE: i32 = 2;
/// A frame was asked for, whether or not it drew.
pub const COVER_EVENT_FRAME: i32 = 3;

/// A bit of `framebind_host_cover`'s answer: the privacy cover is up.
pub const COVER_UP: i32 = 1;
/// The renderer stopped or did not start, and the shell attaches the layer again.
pub const COVER_ATTACH: i32 = 2;
/// The screen is captured and the app hides all of itself, which the cover may say.
pub const COVER_CAPTURED: i32 = 4;
