/*
 * The C functions the Swift shell calls: the Rust half of the Apple host (crate framebind-apple).
 *
 * Every function runs on the main thread, except framebind_host_abi_version, which may run on any
 * thread; a debug build of the Rust side asserts the thread. Rust checks every value it is given.
 * A bad value, a handle that names no host and a panic all give the function's fallback
 * (false, 0, or the "nothing will come" value named below); a panic is logged as
 * "panic=<function name>". A bool argument is a C bool, which the shell passes as 0 or 1 only, as
 * for every function here that takes one (touch's first, the key's repeat and soft, the text view's held, the page
 * colour's dark).
 *
 * This file is written by hand. tests/header.rs in the Rust crate compares the names declared
 * here with the functions src/ffi/mod.rs exports, and the number below with ABI_VERSION.
 */

#ifndef FRAMEBIND_HOST_H
#define FRAMEBIND_HOST_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The version of these functions. Compare it with framebind_host_abi_version() before any other
 * call, and do not run on a mismatch. */
#define FRAMEBIND_HOST_ABI_VERSION 1

/* FramebindFontEntry.kind: a closed set; any other number refuses the call. 0 is the primary
 * font (exactly one entry), 1 a file of CoreText's cascade list. 2 to 9 are probes: the file
 * CoreText gave for one script's sample character (あ, 个, 個, 個, 한, ก, क, 😀), each with the
 * language the shell asked with. The host maps the code to a language tag, merges entries that
 * name one face, and orders them by the locale given to framebind_host_create; the shell tags,
 * orders and removes nothing. */
#define FRAMEBIND_FONT_PRIMARY 0
#define FRAMEBIND_FONT_FALLBACK 1
#define FRAMEBIND_FONT_PROBE_JAPANESE 2
#define FRAMEBIND_FONT_PROBE_CHINESE_SIMPLIFIED 3
#define FRAMEBIND_FONT_PROBE_CHINESE_TRADITIONAL 4
#define FRAMEBIND_FONT_PROBE_CHINESE_HONG_KONG 5
#define FRAMEBIND_FONT_PROBE_KOREAN 6
#define FRAMEBIND_FONT_PROBE_THAI 7
#define FRAMEBIND_FONT_PROBE_DEVANAGARI 8
#define FRAMEBIND_FONT_PROBE_EMOJI 9

/* framebind_log_fn's level. */
#define FRAMEBIND_LOG_INFO 0
#define FRAMEBIND_LOG_ERROR 1

/* framebind_host_touch's phase. */
#define FRAMEBIND_TOUCH_BEGAN 0
#define FRAMEBIND_TOUCH_MOVED 1
#define FRAMEBIND_TOUCH_ENDED 2

/* framebind_host_touch's kind: a finger, a pen, a mouse or trackpad click. */
#define FRAMEBIND_POINTER_TOUCH 0
#define FRAMEBIND_POINTER_PEN 1
#define FRAMEBIND_POINTER_MOUSE 2

/* framebind_host_scroll's phase: a wheel notch, or a trackpad scroll's begin, update, end and
 * cancel (the recognizer was cancelled or failed), and two fingers that came to rest on the
 * trackpad and have not moved (touch down: it starts no scroll). */
#define FRAMEBIND_SCROLL_STEP 0
#define FRAMEBIND_SCROLL_BEGIN 1
#define FRAMEBIND_SCROLL_UPDATE 2
#define FRAMEBIND_SCROLL_END 3
#define FRAMEBIND_SCROLL_CANCEL 4
#define FRAMEBIND_SCROLL_TOUCH_DOWN 5

/* framebind_host_back's kind: a back gesture started, moved (the fraction is how far, 0 to 1),
 * was abandoned, or is done (go back now). */
#define FRAMEBIND_BACK_STARTED 0
#define FRAMEBIND_BACK_PROGRESS 1
#define FRAMEBIND_BACK_CANCELLED 2
#define FRAMEBIND_BACK_INVOKED 3

/* framebind_host_back's edge: where a back gesture started. */
#define FRAMEBIND_EDGE_LEFT 0
#define FRAMEBIND_EDGE_RIGHT 1
#define FRAMEBIND_EDGE_NONE 2

/* framebind_host_back_swipe's phase: a left-edge pan's begin, move, end and cancel. */
#define FRAMEBIND_SWIPE_BEGIN 0
#define FRAMEBIND_SWIPE_MOVE 1
#define FRAMEBIND_SWIPE_END 2
#define FRAMEBIND_SWIPE_CANCEL 3

/* framebind_host_key's key: a character key (the character argument holds it), Backspace, forward
 * Delete, Return or Enter, Tab, Escape, the four arrows, Home, End, the context-menu key, Page Up
 * and Page Down. */
#define FRAMEBIND_KEY_CHARACTER 0
#define FRAMEBIND_KEY_BACKSPACE 1
#define FRAMEBIND_KEY_DELETE 2
#define FRAMEBIND_KEY_ENTER 3
#define FRAMEBIND_KEY_TAB 4
#define FRAMEBIND_KEY_ESCAPE 5
#define FRAMEBIND_KEY_LEFT 6
#define FRAMEBIND_KEY_RIGHT 7
#define FRAMEBIND_KEY_UP 8
#define FRAMEBIND_KEY_DOWN 9
#define FRAMEBIND_KEY_HOME 10
#define FRAMEBIND_KEY_END 11
#define FRAMEBIND_KEY_CONTEXT_MENU 12
#define FRAMEBIND_KEY_PAGE_UP 13
#define FRAMEBIND_KEY_PAGE_DOWN 14

/* framebind_host_key's modifiers: bits, OR-ed. Caps Lock and the Fn key are not sent. */
#define FRAMEBIND_MOD_SHIFT 1
#define FRAMEBIND_MOD_CONTROL 2
#define FRAMEBIND_MOD_OPTION 4
#define FRAMEBIND_MOD_COMMAND 8

/* framebind_host_key's answer, bits: the app took the key, and a frame is wanted. The same
 * numbers and meaning as Android's KEY_HANDLED and KEY_FRAME. */
#define FRAMEBIND_KEY_HANDLED 1
#define FRAMEBIND_KEY_FRAME 2

/* framebind_host_take_request's kind. The numbers are Android's, which names the same kinds:
 * START_INPUT sets the keyboard up for the field that has the focus; HIDE_KEYBOARD says the focus
 * left the text inputs; SELECTION_CHANGED says the selection or composing range moved; COPY, CLEAR
 * and PASTE are the pasteboard's; SHOW_KEYBOARD says the focused field was tapped again;
 * RESTART_INPUT says the field that had the focus changed its config or its text. 7 and 8 are
 * Android's platform flings, which this host never queues. OPEN_URL opens a link, SHARE_TEXT
 * shows the share sheet with a text (both texts through framebind_host_request_text; Rust drops
 * a link that is empty, past 8,192 bytes, holds a byte outside printable ASCII or a backslash,
 * has a scheme other than https, http, mailto or tel in lower case, or is an https or http link
 * with no host, and a text that is empty, past 65,536 bytes or holds NUL; the shell checks the
 * link again before it opens), HAPTIC plays the FRAMEBIND_HAPTIC_* kind in numbers[0],
 * OPEN_APP_SETTINGS opens the app's settings page on the iPhone; a Mac shell drops it, since
 * macOS has no settings page of an app's own. Unless the library is built for the
 * iPhone device target and framebind_host_set_device said FRAMEBIND_DEVICE_IPHONE, a sensitive
 * COPY never comes (Rust drops it and wipes its text) and neither does any CLEAR_CLIPBOARD, since
 * a clear follows only a sensitive copy. */
#define FRAMEBIND_REQUEST_START_INPUT 0
#define FRAMEBIND_REQUEST_HIDE_KEYBOARD 1
#define FRAMEBIND_REQUEST_SELECTION_CHANGED 2
#define FRAMEBIND_REQUEST_COPY 3
#define FRAMEBIND_REQUEST_CLEAR_CLIPBOARD 4
#define FRAMEBIND_REQUEST_PASTE 5
#define FRAMEBIND_REQUEST_SHOW_KEYBOARD 6
#define FRAMEBIND_REQUEST_RESTART_INPUT 9
#define FRAMEBIND_REQUEST_OPEN_URL 10
#define FRAMEBIND_REQUEST_SHARE_TEXT 11
#define FRAMEBIND_REQUEST_HAPTIC 12
#define FRAMEBIND_REQUEST_OPEN_APP_SETTINGS 13

/* A HAPTIC request's numbers[0]: Android's numbers, in the order of core's Haptic. */
#define FRAMEBIND_HAPTIC_TAP 0
#define FRAMEBIND_HAPTIC_LONG_PRESS 1
#define FRAMEBIND_HAPTIC_SELECTION 2
#define FRAMEBIND_HAPTIC_TOGGLE_ON 3
#define FRAMEBIND_HAPTIC_TOGGLE_OFF 4
#define FRAMEBIND_HAPTIC_CONFIRM 5
#define FRAMEBIND_HAPTIC_REJECT 6
#define FRAMEBIND_HAPTIC_THRESHOLD 7

/* FramebindRequest.flags, a bit: on a START_INPUT or RESTART_INPUT, the editor's traits differ from
 * the last ones a start or restart carried. A restart reloads the keyboard only then. */
#define FRAMEBIND_REQUEST_TRAITS_CHANGED 1

/* FramebindEditorInfo.keyboard: the default layout, an email address, a web address, digits and
 * punctuation (a keyboard that has a Return key), ASCII only (a secret's). */
#define FRAMEBIND_KEYBOARD_DEFAULT 0
#define FRAMEBIND_KEYBOARD_EMAIL 1
#define FRAMEBIND_KEYBOARD_URL 2
#define FRAMEBIND_KEYBOARD_NUMBERS 3
#define FRAMEBIND_KEYBOARD_ASCII 4

/* FramebindEditorInfo.return_key, and the a of a FRAMEBIND_EDIT_ACTION. */
#define FRAMEBIND_RETURN_DEFAULT 0
#define FRAMEBIND_RETURN_DONE 1
#define FRAMEBIND_RETURN_NEXT 2
#define FRAMEBIND_RETURN_GO 3
#define FRAMEBIND_RETURN_SEARCH 4
#define FRAMEBIND_RETURN_SEND 5

/* FramebindEditorInfo.capitalize. */
#define FRAMEBIND_CAPITALIZE_NONE 0
#define FRAMEBIND_CAPITALIZE_SENTENCES 1
#define FRAMEBIND_CAPITALIZE_WORDS 2

/* FramebindEditorInfo.flags, bits. SECURE: the field holds a secret, masked or revealed (set
 * isSecureTextEntry; a reveal changes no trait). NO_SUGGESTIONS: no suggestions, correction or
 * smart punctuation. MULTILINE: Return types a newline. NO_WRITING_TOOLS: Writing Tools are off.
 * Every secret field has the last one and NO_SUGGESTIONS, and so has a field that allows no copy. */
#define FRAMEBIND_EDITOR_SECURE 1
#define FRAMEBIND_EDITOR_NO_SUGGESTIONS 2
#define FRAMEBIND_EDITOR_MULTILINE 4
#define FRAMEBIND_EDITOR_NO_WRITING_TOOLS 8

/* framebind_host_content_type's answers: what the focused field's text is, for textContentType. NONE
 * is a field with no autofill hint: set nil. */
#define FRAMEBIND_CONTENT_NONE 0
#define FRAMEBIND_CONTENT_USERNAME 1
#define FRAMEBIND_CONTENT_PASSWORD 2
#define FRAMEBIND_CONTENT_NEW_PASSWORD 3
#define FRAMEBIND_CONTENT_ONE_TIME_CODE 4
#define FRAMEBIND_CONTENT_EMAIL 5
#define FRAMEBIND_CONTENT_NAME 6
#define FRAMEBIND_CONTENT_GIVEN_NAME 7
#define FRAMEBIND_CONTENT_FAMILY_NAME 8
#define FRAMEBIND_CONTENT_PHONE 9
#define FRAMEBIND_CONTENT_STREET_ADDRESS 10
#define FRAMEBIND_CONTENT_CITY 11
#define FRAMEBIND_CONTENT_POSTAL_CODE 12
#define FRAMEBIND_CONTENT_COUNTRY 13

/* framebind_host_ime_edit's op, Android's numbers. COMMIT inserts text in place of the composition
 * or selection (a is the cursor, Android's newCursorPosition: 1 puts the caret after the text);
 * COMPOSE sets the composing text (a is the cursor; empty text cancels the composition);
 * FINISH_COMPOSING keeps the text and ends the composition; SET_SELECTION selects a to b, in
 * UTF-16 units, in order; BEGIN_BATCH and END_BATCH bracket edits; ACTION is the Return key's
 * action (a is a FRAMEBIND_RETURN_*); MENU is a menu action (a is a FRAMEBIND_MENU_*); RESET is a
 * new keyboard connection. 2, 4 and 5 are Android's region and surrounding deletes, which UIKit
 * never sends: refused. */
#define FRAMEBIND_EDIT_COMMIT 0
#define FRAMEBIND_EDIT_COMPOSE 1
#define FRAMEBIND_EDIT_FINISH_COMPOSING 3
#define FRAMEBIND_EDIT_SET_SELECTION 6
#define FRAMEBIND_EDIT_BEGIN_BATCH 7
#define FRAMEBIND_EDIT_END_BATCH 8
#define FRAMEBIND_EDIT_ACTION 9
#define FRAMEBIND_EDIT_MENU 10
#define FRAMEBIND_EDIT_RESET 11

/* FRAMEBIND_EDIT_MENU's a. */
#define FRAMEBIND_MENU_CUT 0
#define FRAMEBIND_MENU_COPY 1
#define FRAMEBIND_MENU_PASTE 2
#define FRAMEBIND_MENU_SELECT_ALL 3

/* framebind_host_menu_enabled's answer, bits: the items of a menu bar that do something now. The
 * first four are 1 << FRAMEBIND_MENU_*; SIDEBAR is Control-Command-S, which hides and shows a
 * sidebar; BACK is Command-[. */
#define FRAMEBIND_MENU_ENABLED_CUT 1
#define FRAMEBIND_MENU_ENABLED_COPY 2
#define FRAMEBIND_MENU_ENABLED_PASTE 4
#define FRAMEBIND_MENU_ENABLED_SELECT_ALL 8
#define FRAMEBIND_MENU_ENABLED_SIDEBAR 16
#define FRAMEBIND_MENU_ENABLED_BACK 32

/* framebind_host_set_device's device: anything but an iPhone or iPad running its own build (Mac
 * Catalyst, an iPhone app on a Mac through "Designed for iPhone" or PlayCover or on visionOS, the
 * simulator, the Mac), or an iPhone or iPad running its own build. Any other number refuses the
 * call. */
#define FRAMEBIND_DEVICE_OTHER 0
#define FRAMEBIND_DEVICE_IPHONE 1

/* framebind_host_lab_tick's answer: the host has no lab run and the caller's timer ends, no frame
 * is wanted, or a fling started and a frame is wanted. */
#define FRAMEBIND_LAB_OFF -1
#define FRAMEBIND_LAB_REST 0
#define FRAMEBIND_LAB_FRAME 1

/* framebind_host_cover's event: the scene is no longer active, it entered the background
 * (framebind_host_enter_background follows), it became active, or a frame was asked for. */
#define FRAMEBIND_COVER_EVENT_INACTIVE 0
#define FRAMEBIND_COVER_EVENT_BACKGROUND 1
#define FRAMEBIND_COVER_EVENT_ACTIVE 2
#define FRAMEBIND_COVER_EVENT_FRAME 3

/* framebind_host_cover's answer, bits. */
#define FRAMEBIND_COVER_UP 1
#define FRAMEBIND_COVER_ATTACH 2
#define FRAMEBIND_COVER_CAPTURED 4

/* framebind_host_set_density's code: fingers (the large controls, as on an iPhone), or a window
 * used with a mouse or a trackpad (the small controls, as in a Mac window). Any other number
 * refuses the call. */
#define FRAMEBIND_DENSITY_TOUCH 0
#define FRAMEBIND_DENSITY_COMPACT 1

/* framebind_host_set_display's flags, bits, OR-ed: Reduce Transparency, Increase Contrast (iOS's
 * Darker System Colors) and Low Power Mode, each on when its bit is set. Any other bit refuses the
 * call. */
#define FRAMEBIND_DISPLAY_REDUCE_TRANSPARENCY 1
#define FRAMEBIND_DISPLAY_INCREASE_CONTRAST 2
#define FRAMEBIND_DISPLAY_POWER_SAVING 4

/* framebind_host_cursor's answer: the arrow, a beam over text, a pointing hand, resize arrows over
 * a vertical edge and over a horizontal edge, and a barred circle. A cursor this list does not
 * name is the arrow. */
#define FRAMEBIND_CURSOR_DEFAULT 0
#define FRAMEBIND_CURSOR_TEXT 1
#define FRAMEBIND_CURSOR_POINTER 2
#define FRAMEBIND_CURSOR_RESIZE_HORIZONTAL 3
#define FRAMEBIND_CURSOR_RESIZE_VERTICAL 4
#define FRAMEBIND_CURSOR_NOT_ALLOWED 5

/* The most font entries framebind_host_create takes. */
#define FRAMEBIND_MAX_FONT_ENTRIES 64

/* The largest side of a layer, in physical pixels. A side of 0 or above it is refused. */
#define FRAMEBIND_MAX_SURFACE_SIDE_PX 16384

/* The display scales framebind_host_config takes, in physical pixels per point. */
#define FRAMEBIND_MIN_DISPLAY_SCALE 0.25
#define FRAMEBIND_MAX_DISPLAY_SCALE 16.0

/* The most UTF-16 units of a range framebind_host_ime_text answers (one more when the range starts
 * inside a surrogate pair). A longer range answers its first FRAMEBIND_MAX_IME_QUERY_UNITS units.
 * Android's MAX_QUERY_UNITS is the same number and clamps the same way. */
#define FRAMEBIND_MAX_IME_QUERY_UNITS 32768

/* The most UTF-16 units of a text the shell hands to Rust (framebind_host_ime_edit's and
 * framebind_host_paste's): 1 MiB of UTF-16. A longer text is refused whole, never cut. Rust's
 * MAX_TEXT_UNITS (framebind-host's utf16 module) and Android's Clipboard.MAX_PASTE_UNITS are the
 * same number. */
#define FRAMEBIND_MAX_TEXT_UNITS 524288

#ifdef __cplusplus
#define FRAMEBIND_STATIC_ASSERT(condition, message) static_assert(condition, message)
#define FRAMEBIND_ALIGNOF(type) alignof(type)
#else
#define FRAMEBIND_STATIC_ASSERT(condition, message) _Static_assert(condition, message)
#define FRAMEBIND_ALIGNOF(type) _Alignof(type)
#endif

/* A host, by number: a handle from Rust's table, never an address. 0 is "no host". */
typedef int64_t framebind_host_t;

/* One font face. path and postscript_name are UTF-8, not NUL-terminated, and borrowed for the
 * call. postscript_name names the face inside a collection file (.ttc), as CoreText gives it;
 * it may be null with length 0, and the file's first face is meant then. Entries for one face
 * must carry the same name, or none, to be taken as one. Exactly one entry is the primary font. */
typedef struct {
    const uint8_t *path;
    size_t path_len;
    const uint8_t *postscript_name;
    size_t postscript_name_len;
    int32_t kind;
} FramebindFontEntry;

/* One platform request. numbers: for START_INPUT, RESTART_INPUT and SELECTION_CHANGED the
 * selection's start and end, then the composing range's start and end (-1 and -1 without one), in
 * UTF-16 units; for COPY 1 when the text is sensitive, then its serial; for CLEAR_CLIPBOARD 0, then
 * the serial of the copy to clear; for HAPTIC its kind; 0 for the rest. text_units is the length
 * of a COPY's, an OPEN_URL's or a SHARE_TEXT's text (framebind_host_request_text gives it), 0 for
 * the rest. A request of a field that holds a secret is a
 * secret's own: Rust prints it nowhere. */
typedef struct {
    int32_t kind;
    uint32_t flags;
    int64_t numbers[4];
    size_t text_units;
} FramebindRequest;

/* What the focused field asks of the keyboard and where its selection is. Offsets are UTF-16
 * units; composing_start and composing_end are -1 and -1 without a composing range; len_utf16 is
 * the text's length. */
typedef struct {
    int32_t keyboard;
    int32_t return_key;
    int32_t capitalize;
    uint32_t flags;
    int64_t selection_start;
    int64_t selection_end;
    int64_t composing_start;
    int64_t composing_end;
    int64_t len_utf16;
} FramebindEditorInfo;

/* A box in window pixels: its left and top edges, its width and its height. */
typedef struct {
    float x;
    float y;
    float w;
    float h;
} FramebindRect;

/* The Rust side lays out these types as this file does, on a 64-bit target. A compiler that
 * lays them out otherwise stops here. */
FRAMEBIND_STATIC_ASSERT(sizeof(framebind_host_t) == 8, "framebind_host_t is 8 bytes");
FRAMEBIND_STATIC_ASSERT(sizeof(bool) == 1, "bool is 1 byte");
FRAMEBIND_STATIC_ASSERT(sizeof(FramebindFontEntry) == 40, "FramebindFontEntry is 40 bytes");
FRAMEBIND_STATIC_ASSERT(FRAMEBIND_ALIGNOF(FramebindFontEntry) == 8,
                        "FramebindFontEntry aligns to 8");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindFontEntry, kind) == 32, "kind is at byte 32");
FRAMEBIND_STATIC_ASSERT(sizeof(FramebindRequest) == 48, "FramebindRequest is 48 bytes");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindRequest, flags) == 4, "flags is at byte 4");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindRequest, numbers) == 8, "numbers is at byte 8");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindRequest, text_units) == 40, "text_units is at byte 40");
FRAMEBIND_STATIC_ASSERT(sizeof(FramebindEditorInfo) == 56, "FramebindEditorInfo is 56 bytes");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindEditorInfo, flags) == 12, "flags is at byte 12");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindEditorInfo, selection_start) == 16,
                        "selection_start is at byte 16");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindEditorInfo, composing_start) == 32,
                        "composing_start is at byte 32");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindEditorInfo, len_utf16) == 48, "len_utf16 is at byte 48");
FRAMEBIND_STATIC_ASSERT(sizeof(FramebindRect) == 16, "FramebindRect is 16 bytes");
FRAMEBIND_STATIC_ASSERT(FRAMEBIND_ALIGNOF(FramebindRect) == 4, "FramebindRect aligns to 4");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindRect, y) == 4, "y is at byte 4");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindRect, w) == 8, "w is at byte 8");
FRAMEBIND_STATIC_ASSERT(offsetof(FramebindRect, h) == 12, "h is at byte 12");

/* Where Rust's log lines go: fixed words and numbers, as UTF-8 that is not NUL-terminated and is
 * valid for the call only. It may be called from any thread. */
typedef void (*framebind_log_fn)(int32_t level, const uint8_t *utf8, size_t len);

/* The wake hook, called with the handle it was set for. Called from any thread, never under a
 * lock of the host's, at most once per delivery for each kind of waiting work; a shell treats an
 * extra call as harmless. It posts one framebind_host_deliver for host to the main queue and
 * returns. It must not unwind, and must not call a framebind_host_* function on the calling
 * thread. */
typedef void (*framebind_wake_fn)(framebind_host_t host);

/* The accessibility hook, called with the context framebind_host_accessibility_attach was given
 * when an element queued an action or an assistive technology started or stopped. Called on the
 * main thread only, from inside a framebind_host_* function or an element's method, at most once
 * per framebind_host_accessibility_flush and once more when a flush came during a question. It
 * posts one framebind_host_accessibility_flush to the main queue and returns. It must not unwind,
 * and must not call a framebind_host_* function before it returns. */
typedef void (*framebind_accessibility_hook_fn)(void *context);

/* The version of these functions in the Rust library. Any thread. */
uint32_t framebind_host_abi_version(void);

/* Starts the host: reads and checks the fonts, builds the app. Returns the host's handle, or 0
 * when it did not start (the reason is a fixed line on log). fonts points to n entries (null
 * when n is 0), exactly one of them the primary; locale is UTF-8 of at most 64 bytes (null when
 * locale_len is 0). Everything but log is borrowed for the call.
 *
 * A fallback entry whose path is outside the font folders is left out, and the number left out is
 * logged as "fonts_skipped=<n>"; a primary entry with such a path, or any entry that is
 * malformed (an unknown kind among them), refuses the call. The log also gets "fonts=1" (the
 * primary, read at once) and "fonts_chain=<n>" (the fallback faces after duplicates merged, read
 * when text first needs them, on a thread of the host's).
 *
 * log may be null, and then this host logs nothing itself. A log that is not null must stay
 * callable, from any thread, for the rest of the process: the host's threads hold it, and so
 * does a process-wide copy that receives the lines no host can claim (a panic's, and the refusal
 * of a destroy). That copy is the log of the latest call of this function that passed one; a
 * null log leaves it as it is. */
framebind_host_t framebind_host_create(const FramebindFontEntry *fonts, size_t n,
                                       const uint8_t *locale, size_t locale_len,
                                       framebind_log_fn log);

/* Framebind's own lab: this function and framebind_host_lab_tick are in the library only when the Rust
 * crate was built with its feature "lab"; without it a program that calls one does not link.
 *
 * framebind_host_create with a lab value, for a measure of a release build: lab is the text after
 * the launch argument --lab, at most 91 bytes, borrowed for the call. It is key=value pairs joined
 * by commas and may choose the page the app starts on (open=list) and turn the frame report on or
 * off (report=0), nothing else. The app starts whatever the value is. A value that is null, empty,
 * too long, not printable ASCII, or holds any other key or value is refused whole and logs
 * "lab_error=BadValue"; an app that did not ask for lab starts does not read it and logs nothing. */
framebind_host_t framebind_host_create_lab(const FramebindFontEntry *fonts, size_t n,
                                           const uint8_t *locale, size_t locale_len,
                                           const uint8_t *lab, size_t lab_len,
                                           framebind_log_fn log);

/* The lab's too (above). One tick of the caller's timer on a host started with a lab value, at time_ns on the clock of
 * framebind_host_frame. Writes one line of numbers to the host's log: "lab at_ms=<n> cpu_us=<n>
 * footprint_bytes=<n> frames=<n> longest_us=<n> over_12500us=<n> over_25000us=<n> flings=<n>". A
 * run that flings its page (open=list_flings) makes its next fling after the line while the app is
 * shown. Returns a FRAMEBIND_LAB_* code; FRAMEBIND_LAB_OFF, with nothing logged, for a host with no
 * lab run and a handle that names no host. */
int32_t framebind_host_lab_tick(framebind_host_t host, int64_t time_ns);

/* Stops the host and frees it. Call it before the view that owns the layer is released, and
 * after the last call that uses the handle returns: the render thread's reference to the layer
 * ends here. A handle that names no host (0, an already destroyed one, one made on another
 * thread) frees nothing; a non-zero one logs "render_error=DestroyWrongThread", and a destroy
 * from inside a call that holds the host logs "render_error=DestroyInUse" and frees nothing. */
void framebind_host_destroy(framebind_host_t host);

/* Starts drawing into layer, a CAMetalLayer, at w_px by h_px physical pixels (each from 1 to
 * FRAMEBIND_MAX_SURFACE_SIDE_PX). Rust retains the layer. The layer must stay alive until
 * framebind_host_detach_layer or framebind_host_destroy returns. Returns false when the layer is
 * null, is not a CAMetalLayer, the size is out of range, the app is in the background
 * (framebind_host_enter_background), or Metal cannot start; Metal's reason and a wrong object's are
 * a fixed line.
 *
 * A second call replaces the first layer: it is let go before the new one starts. A call refused
 * for a null layer, a size, a handle or the background changes nothing, and the first layer keeps drawing; a
 * call refused because the object is not a CAMetalLayer or Metal cannot start leaves no layer
 * attached. */
bool framebind_host_attach_layer(framebind_host_t host, void *layer, uint32_t w_px,
                                 uint32_t h_px);

/* The layer's size changed to w_px by h_px. False when no layer is attached or the size is out
 * of range. */
bool framebind_host_resize(framebind_host_t host, uint32_t w_px, uint32_t h_px);

/* Stops drawing and lets go of the layer. Returns after the render thread has dropped it. */
void framebind_host_detach_layer(framebind_host_t host);

/* The number of the last frame handed to the renderer. */
uint64_t framebind_host_submitted_frames(framebind_host_t host);

/* The number of the newest frame committed to the GPU with its present, displayed or not.
 * UINT64_MAX when no frame will come (no layer, or the
 * renderer stopped), so nothing waits for one; also for a handle that names no host. */
uint64_t framebind_host_presented_frames(framebind_host_t host);

/* Whether the page is dark (for the status bar, and the layer's colour until the first present),
 * from the last frame's background; before the first frame, the dark setting
 * framebind_host_config last took. */
bool framebind_host_page_dark(framebind_host_t host);

/* The colour of the page for the dark (true) or light theme: red in the top byte, then green, blue
 * and alpha in the low byte, so 0xF7F7FAFF is opaque (247, 247, 250). When the last frame's page
 * was of that theme (by its luma), it is that frame's page colour; otherwise what the app gave for
 * that theme and the density framebind_host_set_density last set (white, or black for dark, when
 * it gave none). Send the density before reading it, so the colour is the one the first frame
 * draws. Read it to colour the layer where no
 * frame covers it (at start, and behind a resize), and again after each frame, since a change of
 * the app's look changes it. 0 for a handle that names no host. Allocates nothing. */
uint32_t framebind_host_page_color(framebind_host_t host, bool dark);

/* What the shell runs on: device is a FRAMEBIND_DEVICE_* code. Send it once, right after create:
 * IPHONE when ProcessInfo says the app is neither a Mac Catalyst app, an iOS app on a Mac nor (iOS
 * 26.1 and later) an iOS app on visionOS, and it is no simulator build; OTHER otherwise. Only a library built for the iPhone device target and told IPHONE hands a sensitive
 * COPY to the shell; a host not told is not an iPhone. Returns true when taken; false for a code
 * not named here, for every call after the first one taken, and for a handle that names no host
 * (nothing changes). Allocates nothing. */
bool framebind_host_set_device(framebind_host_t host, int32_t device);

/* How close together the app sets its controls: code is a FRAMEBIND_DENSITY_* code. Send it before
 * the first frame, and again when the window's idiom changes. Returns true when it changed, and the
 * caller then asks for a frame. Returns false for no change, for a code not named here (nothing
 * changes) and for a handle that names no host. */
bool framebind_host_set_density(framebind_host_t host, int32_t code);

/* The display settings the system holds: flags is the OR of the FRAMEBIND_DISPLAY_* bits that are
 * on, so a bit that is not set turns that setting off. Returns true when one changed, and the
 * caller then asks for a frame. Returns false for no change, for a bit not named here (no setting
 * changes, not even a named bit beside it) and for a handle that names no host. */
bool framebind_host_set_display(framebind_host_t host, uint32_t flags);

/* Whether the system says that the screen is recorded, mirrored or shared. A host starts with false.
 * Send it before the first frame and on each change. From the return on, no frame that is made shows a
 * secret while it is true, unless the app chose to hide nothing. Returns true when it changed: the
 * caller then asks framebind_host_cover, which may cover the whole app, and draws a frame at once. True
 * too after a panic in the app's code. Returns false for no change and for a handle that names no host. */
bool framebind_host_set_captured(framebind_host_t host, bool captured);

/* Whether the app's window looks like the one the user works in, which a look follows as the
 * system's own materials do: on the Mac, whether it is the app's key or main window. A host starts
 * with true. Send it once the window is ordered front, and when either changes; an iPhone never
 * sends it. Returns true when it changed, and the caller then asks for a frame. Returns false for
 * no change and for a handle that names no host. */
bool framebind_host_set_window_active(framebind_host_t host, bool active);

/* Whether the app's window has the keyboard, which a look's controls and a text field's caret
 * follow as the system's own do: on the Mac, whether it is the key window. Behind a sheet or a
 * panel it is false while framebind_host_set_window_active stays true. A host starts with true. Send
 * it with that call; an iPhone never sends it. Returns true when it changed, and the caller then
 * asks for a frame. Returns false for no change and for a handle that names no host. */
bool framebind_host_set_window_focused(framebind_host_t host, bool focused);

/* One frame at now_ns, nanoseconds on a monotonic clock (not negative). Returns true when the
 * app wants another frame. */
bool framebind_host_frame(framebind_host_t host, int64_t now_ns);

/* Sets host's wake hook. wake stays callable from any thread for the rest of the process: a
 * value sent just before the host's end may still call it once after framebind_host_destroy,
 * and the delivery it posts then finds no host. When a wake is owed already (a value sent while
 * the app was built), wake is called once before this returns. Returns false for a NULL wake and
 * for a handle that names no host. A second call replaces the hook. */
bool framebind_host_set_wake(framebind_host_t host, framebind_wake_fn wake);

/* Runs the plugin replies and events, the channel values and the pictures waiting for the main
 * thread, with or without a layer. Returns true when something ran and frames come (a layer
 * draws and the app is shown): the caller then asks for a frame. Without a layer the delivery
 * runs and returns false; hidden, it returns false too, unless the app keeps its text in the
 * background, whose frames go on while hidden. */
bool framebind_host_deliver(framebind_host_t host);

/* One touch of a finger, pen or mouse. phase is a FRAMEBIND_TOUCH_* code and kind a
 * FRAMEBIND_POINTER_* code. id is the touch's number, 0 to 31, the same from its began to its
 * ended; a touch that is down keeps its number, so two touches never share one. x_px and y_px
 * are in physical pixels from the layer's top left. time_ns is the touch's own time in
 * nanoseconds on the clock framebind_host_frame takes; a moved touch the system batched is sent
 * as one call per sample, oldest first, each with its own time. first is true for a began while
 * no other touch is down: it ends whatever gesture the last one left open.
 *
 * Returns true when the app wants a frame. Returns false, and changes nothing, for a phase, kind
 * or id outside these ranges, for a began or a moved at a position that is not finite, and for a
 * handle that names no host. An ended touch is taken whatever its position, so a press always
 * ends; at a position that is not finite it taps nothing. */
bool framebind_host_touch(framebind_host_t host, int32_t phase, int32_t id, int32_t kind,
                          float x_px, float y_px, int64_t time_ns, bool first);

/* The pointer is at x_px, y_px (physical pixels from the layer's top left) with no button down: a
 * mouse or a trackpad over the window. Send it as the pointer enters and moves (UIKit: a hover
 * recognizer's began and changed; AppKit: the tracking area's mouseEntered and mouseMoved), with
 * time_ns on the clock framebind_host_frame takes (the time goes the way a touch's does: forwards
 * only, and a time that is not positive keeps the last one). Returns true when the app wants a
 * frame. Returns false, and changes nothing, for a position that is not finite and for a handle
 * that names no host. */
bool framebind_host_hover(framebind_host_t host, float x_px, float y_px, int64_t time_ns);

/* The pointer left the window, or is gone (UIKit: a hover recognizer's ended or cancelled;
 * AppKit: mouseExited). Returns true when the app wants a frame. */
bool framebind_host_hover_end(framebind_host_t host);

/* The cursor the element under the pointer asks for, a FRAMEBIND_CURSOR_* code. Read it after each
 * framebind_host_hover and after each frame, since a layout change moves what is under a pointer
 * that did not move. FRAMEBIND_CURSOR_DEFAULT before any hover, after framebind_host_hover_end and
 * for a handle that names no host. Allocates nothing. */
int32_t framebind_host_cursor(framebind_host_t host);

/* A secondary click at x_px, y_px (physical pixels from the layer's top left): the right button of a
 * mouse, two fingers on a trackpad, or a Control-click. Call it once, as the button goes down (as
 * AppKit opens its context menus), and send nothing for the button's way up. The nearest element
 * under the point that answers a secondary click runs its handler: a text field takes the focus,
 * selects the word there and opens its menu at the point. time_ns is on the clock
 * framebind_host_frame takes (the time goes the way a touch's does). Never send a secondary click
 * as a touch. While the primary button is down the app does nothing for it.
 *
 * Returns true when the app wants a frame. Returns false, and changes nothing, for a position that
 * is not finite, while a Back swipe runs, and for a handle that names no host. */
bool framebind_host_secondary_click(framebind_host_t host, float x_px, float y_px,
                                    int64_t time_ns);

/* The items of a menu bar that do something now, as FRAMEBIND_MENU_ENABLED_* bits. Read it when the
 * menu is shown or a key matches an item, and disable the rest. While a text field has the focus the
 * first four are the field's: Cut and Copy need a selection, and a field that holds a secret has
 * neither on this host (its copies are refused), a read-only field neither Cut nor Paste, and a
 * field that allows no copy neither Cut nor Copy. Send such an item with FRAMEBIND_EDIT_MENU. While
 * no field has the focus they are the app's own shortcuts of Control with X, C, V and A: send such
 * an item with framebind_host_key, as Command with the letter. SIDEBAR is sent with
 * framebind_host_key too, as Control and Command with s, and BACK as Command with [. PASTE says nothing of the pasteboard: the
 * host cannot read it, and the shell does not to find out.
 *
 * 0 while an input method composes and for a handle that names no host. Changes nothing and
 * allocates nothing. */
uint32_t framebind_host_menu_enabled(framebind_host_t host);

/* Ends every gesture at time_ns: the system took the touches away or the window lost the focus.
 * No tap fires and no fling starts. Returns true when the app wants a frame. */
bool framebind_host_cancel_touches(framebind_host_t host, int64_t time_ns);

/* One wheel notch or one phase of a two-finger trackpad scroll. phase is a FRAMEBIND_SCROLL_*
 * code. x_px and y_px are the pointer's position in physical pixels from the layer's top left.
 * dx_px and dy_px are the scroll in physical pixels, the way the content moves: a positive dy_px
 * moves it down, as a drag does, and the shell sends the system's own signs (UIKit's, or AppKit's
 * scrollingDelta values, which already follow the natural scrolling setting) and inverts nothing. vx
 * and vy are the release velocity in physical pixels per second for an end, and 0 for the other
 * phases. time_ns is on the clock framebind_host_frame takes.
 *
 * A step is one wheel notch. A begin carries the trackpad scroll's first move: it picks the axis
 * and tells a view which way the scroll goes (a view at its edge passes it outwards), and it is
 * not applied; the first move is sent again as the next update. A cancel (UIKit: the recognizer
 * was cancelled or failed; AppKit: a cancelled phase, or the window stopped being key or was
 * hidden) ends a scroll the app holds as an end with no velocity, whatever vx and vy
 * say, and ends a Back swipe as cancelled; send it only after a begin.
 *
 * A begin that moves more across than down and to the right may be a Back swipe, when trackpad
 * Back is on (framebind_host_trackpad_back) and the app can go back. The host offers it to the
 * app's scroll views first, with their own direction: when one takes it, the scroll is theirs.
 * When none does, the gesture is a Back swipe: the host holds the sum of the updates and sends
 * the app the started, progress (the sum over the layer's width, 0 to 1) and invoked or
 * cancelled events of framebind_host_back_swipe, with the same rule for the end (half the width,
 * or 500 points per second to the right). The updates and the end of that swipe do not reach the
 * app's scroll views. A begin while a swipe runs cancels the swipe first.
 *
 * A touch down (AppKit's mayBegin) says that the fingers rest on the trackpad and have not moved.
 * What glides under the pointer stops, as a finger on glass stops it: the scroll view that a new
 * scroll there would go to, along each axis. It starts no scroll, so send no end or cancel for it;
 * a begin follows when the fingers move. It changes nothing while a finger or the mouse's button is
 * down, and wants no frame when nothing moved.
 *
 * Returns true when the app wants a frame. Returns false, and changes nothing, for a phase
 * outside these codes, for any value that is not finite (whatever the phase), for a begin, update
 * or end of a Back swipe with a value that is not finite in dp at the host's scale, and for a
 * handle that names no host. */
bool framebind_host_scroll(framebind_host_t host, int32_t phase, float x_px, float y_px,
                           float dx_px, float dy_px, float vx, float vy, int64_t time_ns);

/* When the app next needs a frame for a timer or a sleeping ticker, in nanoseconds on the clock
 * framebind_host_frame takes: -1 for none. -1 also when nothing can be drawn (no layer, or the
 * app is hidden) and for a handle that names no host. A time in the past means "now". */
int64_t framebind_host_next_deadline_ns(framebind_host_t host);

/* The app is shown (true) or hidden (false). Hiding with a layer attached draws one frame at the
 * last frame's time with secret text masked, then wipes what the app showed. Hidden, the app
 * draws nothing: a frame is refused (false) and framebind_host_next_deadline_ns gives -1.
 * On iOS and Mac Catalyst, hiding returns once the render thread has cleared what the app showed
 * on the GPU, or has ended, or after 1 s. It keeps the layer: call it from sceneDidEnterBackground
 * in Mac Catalyst, and framebind_host_enter_background on an iPhone.
 * Showing ends either one; the caller then attaches a layer if none is, and asks for a frame. After
 * framebind_host_enter_background that is a new layer, and the old one, which may hold an old frame, is
 * out of the window before this is called with true. The first frames into it are drawn in full, one
 * after the other, until the renderer would have found out that the system refused the first. */
void framebind_host_foreground(framebind_host_t host, bool foreground);

/* The app enters the background on an iPhone; call it from sceneDidEnterBackground, once the cover is
 * up (framebind_host_cover). The system refuses the app's GPU work once that has returned, so this
 * hides the app as framebind_host_foreground(host, false) does (the masked frame, then the clears; at
 * most 1 s of waiting for them) and then lets go of the layer as framebind_host_detach_layer does. Its
 * waits for the GPU end 3 s after the call began. After it no layer is attached and nothing is drawn
 * until framebind_host_foreground(host, true); a value for the app still runs its handler, and what it
 * changes is drawn on the return.
 *
 * Returns false when the cover is up until framebind_host_foreground(host, true) also for an app that
 * opted out, as framebind_host_cover says then: the page showed a secret as it left or lost one too late
 * to be off the screen, one that the masked frame was the first to draw included, or the masked frame was
 * not completed in time or the renderer had stopped, so the layer may still show an earlier frame. True
 * otherwise: the masked frame was committed and the GPU completed it, or no layer was attached; whether it
 * was displayed is not known, and an iPhone takes its picture of the app before it is. False also for a
 * handle that names no host. */
bool framebind_host_enter_background(framebind_host_t host);

/* The privacy cover, an opaque view over the app that the caller owns. event is a
 * FRAMEBIND_COVER_EVENT_* code for what the scene did; always is false for an app that opted out of the
 * cover. Returns FRAMEBIND_COVER_* bits. UP: show the cover now, else hide it. It is up while the scene
 * is not active. With always false it is up only from the BACKGROUND event until
 * framebind_host_foreground(host, true), and only when the page shows a secret then or showed one since
 * the INACTIVE event (a secret field, masked or not, sensitive text, what the app marked, none of them while
 * a plain shape stands in its place for a capture), or lost one
 * before that event so late that the screen may show it still (less than 1 s before, or by a frame that is
 * not committed), or as framebind_host_enter_background says. It is up in either case while the screen is
 * captured (framebind_host_set_captured) in an app that hides all of itself then, and CAPTURED says so: the
 * caller may say why on it. A capture that starts while it is up keeps it up until the frames without the
 * secrets show, for at most a second while the renderer draws: framebind_host_frame then asks for the next
 * frame by itself. It is up too while the renderer has stopped and the layer holds a secret of before the
 * capture. ATTACH: the renderer
 * stopped or did not start; attach the layer again and ask for a frame (at most one attach is asked for
 * and made after each ACTIVE event). An unknown event changes nothing. UP alone for a handle that names
 * no host. */
int32_t framebind_host_cover(framebind_host_t host, int32_t event, bool always);

/* The display scale (physical pixels per point, FRAMEBIND_MIN_DISPLAY_SCALE to
 * FRAMEBIND_MAX_DISPLAY_SCALE), the user's font scale (above 0),
 * the font weight adjustment (bold text is 300) and whether the system is dark. False, with
 * nothing changed, for a scale or a font scale out of range; true when something changed. */
bool framebind_host_config(framebind_host_t host, float scale, float font_scale,
                           int32_t weight_adjustment, bool dark);

/* The window's safe area in physical pixels: the sides the system's bars cover (on Mac Catalyst
 * the title bar, on an iPhone the status bar and the home indicator). The app pads its pages by
 * it. A negative side counts as 0 and a side above 65536 is capped. Returns true when the insets
 * changed, and the caller then asks for a frame; false for no change and for a handle that names
 * no host. */
bool framebind_host_insets(framebind_host_t host, int32_t left_px, int32_t top_px,
                           int32_t right_px, int32_t bottom_px);

/* One back event. kind is a FRAMEBIND_BACK_* code, fraction the gesture's progress (read for
 * FRAMEBIND_BACK_PROGRESS only; 0 to 1, and a value above 1 or below 0 is clamped) and edge a
 * FRAMEBIND_EDGE_* code (read for FRAMEBIND_BACK_STARTED only; a number not named here is
 * FRAMEBIND_EDGE_NONE, so a newer system's edge does not lose the gesture, as on Android).
 *
 * Returns true when the app handled it, and the caller then asks for a frame. Returns false for
 * a kind not named here, a progress that is not finite, a back no page handles (the platform's
 * turn) and a handle that names no host. A started or invoked back first cancels the touch in
 * progress, so a press left on a page that is going does not tap it. */
bool framebind_host_back(framebind_host_t host, int32_t kind, float fraction, int32_t edge);

/* Whether a back now would be handled by the app (a page to pop). Read it after every call into
 * the host and after every frame, and enable the back gestures only while it is true. Allocates
 * nothing. False for a handle that names no host. */
bool framebind_host_can_go_back(framebind_host_t host);

/* One phase of a left-edge pan. phase is a FRAMEBIND_SWIPE_* code. dx_px is the move since the
 * last call in physical pixels, to the right positive; vx_px_per_s is the release speed in
 * physical pixels per second, read for an end. The host holds the sum of the moves: it sends the
 * app a started event at a begin when the app can go back, a progress (the sum over the layer's
 * width, 0 to 1) at each move, and at an end an invoked event when the sum is at least half the
 * width or the release speed to the right is at least 500 points per second, and a cancelled
 * event otherwise. A cancel ends the swipe as cancelled, whatever the sum. A begin while a swipe
 * runs cancels the old swipe first. Detaching the layer cancels a running swipe.
 *
 * Returns true when the app handled the event the phase made, and the caller then asks for a
 * frame. Returns false, and changes nothing, for a phase not named here, for a begin, move or
 * end with a value that is not finite or not finite in dp at the host's scale (a cancel reads no
 * value), for a move or an end with no
 * swipe running, for a begin when the app cannot go back and no swipe runs, for a handle that
 * names no host, and for every phase but a cancel while no layer is attached (the width is 0). */
bool framebind_host_back_swipe(framebind_host_t host, int32_t phase, float dx_px,
                               float vx_px_per_s);

/* Whether a two-finger horizontal swipe on a trackpad may go back (see framebind_host_scroll). Off
 * when a host is made. The Mac Catalyst shell turns it on once at connect and never off; the native
 * Mac shell turns it on and off to follow the user's "Swipe between pages" setting, read before
 * each trackpad scroll's begin; the iPhone shell never calls it. Nothing else changes, and a
 * handle that names no host changes nothing. */
void framebind_host_trackpad_back(framebind_host_t host, bool on);

/* One hardware key press. key is a FRAMEBIND_KEY_* code. character is the key's Unicode scalar,
 * for FRAMEBIND_KEY_CHARACTER only (the key's character with Shift applied and no other modifier,
 * from charactersIgnoringModifiers: UIKit's UIKey, which is documented to do that, though nobody
 * has read it for UIKey on Mac Catalyst: to verify; AppKit's NSEvent), and 0 for every other code.
 * modifiers is the OR of the FRAMEBIND_MOD_* bits held. repeat is true for a repeat of a key
 * already down (a held Enter or Space clicks once, arrows and Backspace act on each repeat; a
 * repeat of a back key does not go back again). The UIKit shell sends false, since UIKit is
 * documented to send pressesBegan once for a held key; the AppKit shell sends NSEvent's
 * isARepeat. soft is true for a key the text system makes (a soft Backspace from deleteBackward)
 * and only then: it is false for a press from the keyboard.
 *
 * Returns the answer's bits: FRAMEBIND_KEY_HANDLED when the app took the key (the shell then does
 * not pass the press on to UIKit or AppKit), FRAMEBIND_KEY_FRAME when a frame is wanted. Rust decides the
 * route; the shell maps and sends:
 *  - while a text field holds marked text (an input method composes), every hardware key is
 *    passed on (answer 0), so the input method keeps Escape, the arrows, Return and Space; a soft
 *    key is still the app's;
 *  - while a text field has the focus, a character with no Command or Control is passed on (the
 *    text system types it through insertText) when framebind_host_text_view said the text input
 *    view holds the keyboard, and the app's own to type when it did not; Escape is passed on in
 *    both cases (the field keeps the focus);
 *    every other key goes to the app first, and a key the app takes is not passed on, so
 *    deleteBackward and insertText("\n") do not follow it;
 *  - Command with A, C, X or V is the app's menu shortcut (Control with the letter), except
 *    Command-V while the text input view holds a focused field (framebind_host_text_view said
 *    true), which is passed on so the shell's paste action (UIKit's paste(_:), the AppKit host
 *    view's paste(_:)) reads the pasteboard; Option with
 *    Left or Right moves by word; Command with Left or Right goes to the line's ends and with Up
 *    or Down to the text's ends; Shift is kept for those;
 *  - with no field focused, Escape the app does not take goes back (an invoked back) when the app
 *    can go back; Command with [ goes back in a field too; each answers HANDLED then and 0 on the
 *    root page, and a repeat of either answers 0;
 *  - Option with another key, Control combinations and other Command combinations are passed on.
 *
 * Returns 0, with nothing changed, for a key or a modifier bit not named here, a character that
 * is not a Unicode scalar or is a control character, a character with a code other than
 * FRAMEBIND_KEY_CHARACTER, soft with anything but FRAMEBIND_KEY_BACKSPACE and no modifier, and a
 * handle that names no host. */
int32_t framebind_host_key(framebind_host_t host, int32_t key, uint32_t character,
                           int32_t modifiers, bool repeat, bool soft);

/* The shell tells whether its text input is held: on UIKit, whether its text input view (the one
 * that adopts UITextInput) is first responder; on AppKit, whether the host view, which is the
 * NSTextInputClient, holds the text input for a focused field. While a field has the focus and it
 * is not held, a character key is the app's to type (framebind_host_key then answers HANDLED for
 * it); while it is, the text system types the character through insertText and framebind_host_key
 * passes it on. false until the first call;
 * ignored for a handle that names no host. */
void framebind_host_text_view(framebind_host_t host, bool held);

/* Takes the oldest platform request into *out and returns true; false when none waits, for a
 * null or misaligned out (nothing is taken then) and for a handle that names no host. Call it
 * after every call into the host and after every frame, until it answers false. The call
 * allocates nothing when no request waits. A COPY's, OPEN_URL's or SHARE_TEXT's text is not in
 * the request: fetch it with framebind_host_request_text right after this call, since the next
 * call wipes it. */
bool framebind_host_take_request(framebind_host_t host, FramebindRequest *out);

/* The text of the COPY, OPEN_URL or SHARE_TEXT request taken last, as UTF-16 into out, which
 * holds capacity units: returns the units written, after which Rust's copy is wiped. Returns -1,
 * with out unwritten, when no text is held, for a null or misaligned out with a capacity above 0, when capacity is below the
 * text's length (the copy stays, so call again with room), and for a handle that names no host.
 * The held copy is also wiped when the next request is taken and when the host is destroyed. The
 * caller zeroes its buffer (memset_s) once it has made its string. */
int64_t framebind_host_request_text(framebind_host_t host, uint16_t *out, size_t capacity);

/* The pasteboard's text, after a PASTE request: units points to len UTF-16 units (null with len 0
 * is the empty text, which changes nothing). Returns true when the focused field took it (as much
 * of it as fits), and then a frame is wanted. Returns false, with nothing changed, without a
 * focused field, for a read-only field, for a text that is null with a len above 0, above
 * FRAMEBIND_MAX_TEXT_UNITS units, misaligned or not valid UTF-16 (a lone surrogate), and for a
 * handle that names no host. Read the pasteboard only for a PASTE request. Rust wipes its decoded
 * copy; the caller zeroes the array it made for units (memset_s) once the call returns. */
bool framebind_host_paste(framebind_host_t host, const uint16_t *units, size_t len);

/* The pasteboard took the COPY request with serial (numbers[1]): a cut's text goes now, when its
 * field kept the focus, the text and the selection. Call it only once the pasteboard took the
 * text: a copy never confirmed deletes nothing. Returns true when a field changed, and then a
 * frame is wanted; false for a serial no cut waits for, a negative serial (nothing changes) and a
 * handle that names no host. */
bool framebind_host_copied(framebind_host_t host, int64_t serial);

/* What the focused field asks of the keyboard, and where its selection is, into *out. false
 * without a focused field, for a null or misaligned out and for a handle that names no host. A
 * secret field's answers do not depend on its text. Allocates nothing. */
bool framebind_host_editor_info(framebind_host_t host, FramebindEditorInfo *out);

/* What the focused field's text is, for textContentType: a FRAMEBIND_CONTENT_*. The app gives it as
 * an autofill hint. FRAMEBIND_CONTENT_NONE for a field with none, without a focused field and for a
 * handle that names no host. A START_INPUT or RESTART_INPUT has TRAITS_CHANGED when it changed.
 * Allocates nothing. */
int32_t framebind_host_content_type(framebind_host_t host);

/* One edit from the text system. op is a FRAMEBIND_EDIT_* code; units points to len UTF-16 units,
 * the text of a COMMIT or COMPOSE (null with len 0 is the empty text: a deletion, or a composition
 * cancelled); a and b are the op's numbers. Returns true when a frame is wanted (a field took the
 * edit). Returns false, with nothing changed, for an op not named here, an action or menu code not
 * named here, a negative offset, a reversed selection, a cursor outside int32_t, a text that is
 * null with a len above 0, above 524288 units, misaligned or not valid UTF-16 (a lone
 * surrogate), a missing text for a COMMIT or COMPOSE, an edit with no focused field and a handle
 * that names no host. The caller zeroes the array it made for units (memset_s) once the call
 * returns. */
bool framebind_host_ime_edit(framebind_host_t host, int32_t op, const uint16_t *units, size_t len,
                             int64_t a, int64_t b);

/* One text from the text system in place of a range, as one batch. op is FRAMEBIND_EDIT_COMMIT or
 * FRAMEBIND_EDIT_COMPOSE; units points to len UTF-16 units, its text (null with len 0 is the empty
 * text); the caret goes after it. start and end are the range it replaces, in UTF-16 units, or -1
 * and -1 for the composition or the selection; a composition that is not the range ends first and
 * keeps its text. select_start and select_end are the part of a composed text to select, counted
 * from its start, or -1 and -1. All of it goes to the field that has the focus when the call
 * begins: when one step makes the app move the focus, the rest is dropped, so no text goes on into
 * the next field. Use this and not a FRAMEBIND_EDIT_SET_SELECTION with an edit after it. Returns
 * true when a frame is wanted. Returns false, with nothing changed, for any other op, a negative
 * offset but for -1 and -1, a reversed range, a selection with a COMMIT or past the text's end, a
 * text framebind_host_ime_edit refuses, no focused field and a handle that names no host. The
 * caller zeroes the array it made for units (memset_s) once the call returns. */
bool framebind_host_ime_replace(framebind_host_t host, int32_t op, const uint16_t *units, size_t len,
                                int64_t start, int64_t end, int64_t select_start,
                                int64_t select_end);

/* The focused field's text of the UTF-16 range start..end, as UTF-16 into out, which holds
 * capacity units: returns the units written. A range longer than FRAMEBIND_MAX_IME_QUERY_UNITS
 * answers its first FRAMEBIND_MAX_IME_QUERY_UNITS units; offsets past the text are held to it; a
 * start on the second half of a surrogate pair moves back to the pair's first half. So a capacity
 * of the range's length up to that cap, plus one, always holds the answer. A field that holds a
 * secret answers a bullet (U+2022) per unit, masked or revealed. Returns -1, with out unwritten,
 * without a focused field, for a negative offset, an end before start, a null or misaligned out
 * with a capacity above 0, a capacity below the answer, and a handle that names no host. Rust's
 * copy is wiped once written or refused; the caller zeroes its buffer (memset_s) once it has made
 * its string. */
int64_t framebind_host_ime_text(framebind_host_t host, int64_t start, int64_t end, uint16_t *out,
                                size_t capacity);

/* The box of the focused field's UTF-16 range start..end in window pixels, into *out: the part of
 * the range on its first line as the last frame drew it, or the caret's box for an empty range;
 * offsets past the text are held to it. A field that holds a secret answers its row with x 0 and
 * w 0, the same for any text and range. Returns false, with out unwritten, without a focused field
 * or before its first paint, for a negative offset, an end before start, a null or misaligned out
 * and a handle that names no host. Allocates nothing. */
bool framebind_host_ime_rect(framebind_host_t host, int64_t start, int64_t end, FramebindRect *out);

/* The UTF-16 offset in the focused field nearest to the window point (x_px, y_px), in pixels. A
 * field that holds a secret answers the end of its selection for any point. Returns -1 without a
 * focused field or before its first paint, for a point that is not finite, and for a handle that
 * names no host. Allocates nothing. */
int64_t framebind_host_ime_offset_at(framebind_host_t host, float x_px, float y_px);

/* Connects the app's accessibility tree to view, the UIView that draws the host, or on the native
 * Mac the NSView. view is null or a live Objective-C object; the host keeps its address and no reference, so the caller keeps the
 * view until framebind_host_destroy returns. hook and context stay callable until then too, and no
 * hook call comes after it; context is handed back and never read, and may be null. Returns false,
 * with nothing kept, for a null view or hook, an object that is not such a view, a second attach,
 * and a handle that names no host. */
bool framebind_host_accessibility_attach(framebind_host_t host, void *view,
                                         framebind_accessibility_hook_fn hook, void *context);

/* Whether an assistive technology runs now (VoiceOver, Switch Control): the caller asks the system
 * once the layer is attached and when one starts or stops, and says true again on a return to the
 * foreground while one runs, since the move to the background drops the tree.
 * The first running one asks, through the hook, for the flush that builds the tree; when none
 * runs the flush drops the tree and the elements. Nothing before the attach, and nothing for a
 * handle that names no host. */
void framebind_host_accessibility_appear(framebind_host_t host, bool running);

/* The view's accessibilityElements, on the native Mac its accessibilityChildren: an NSArray the caller does not own (+0, valid until the
 * current autorelease pool drains). The first question builds the tree, whatever asked. NULL
 * before the attach, for a handle that names no host, and while another framebind_host_* function
 * runs for this host (the system asking from inside one): the next question is answered. No
 * framebind_host_accessibility_flush is needed after it. */
void *framebind_host_accessibility_elements(framebind_host_t host);

/* The view's accessibilityHitTest at (x_pt, y_pt) in the view's points, from its top left (AppKit
 * asks with a point of the screen from its bottom left): an element the caller does not own (+0, as above), or the view given to the attach when the whole page is one element. NULL
 * where no element is, for a point that is not finite, and in the cases of
 * framebind_host_accessibility_elements. */
void *framebind_host_accessibility_hit_test(framebind_host_t host, double x_pt, double y_pt);

/* The element the app's focus is on, for the Mac's accessibilityFocusedUIElement of the view: an
 * element the caller does not own (+0, as above), or the view given to the attach while the focus
 * is on nothing. Until a tree is dropped (30 s unasked, a turn-off, a hide or a lock while on) it
 * builds no tree: NULL until framebind_host_accessibility_elements or a hit test was asked, or an
 * assistive technology ran, and in the cases of framebind_host_accessibility_elements. After a
 * drop it builds the tree again. On a NULL the caller gives its superclass's answer. */
void *framebind_host_accessibility_focused(framebind_host_t host);

/* Runs the actions the elements queued, builds or drops the tree as
 * framebind_host_accessibility_appear asked, brings the tree up to date, and posts the
 * system's notifications; it may ask the view or an element while they are posted. The caller calls it
 * after every call into the host and every frame, before it takes the platform requests, so a
 * field an action focuses gets its keyboard in the same turn. Returns true when an action ran, one
 * that panicked included, and the caller then asks for a frame. Returns false with nothing to do
 * (nothing is allocated then), while a question runs (the hook is called when it ends), before the
 * attach, and for a handle that names no host. */
bool framebind_host_accessibility_flush(framebind_host_t host);

/* Writes "trees=<n> assistive=<0|1>" to the host's log: the accessibility trees built so far, and
 * assistive as given. For the check run, which reads that nothing is built at rest. Nothing for a
 * handle that names no host. */
void framebind_host_accessibility_report(framebind_host_t host, bool assistive);

#ifdef __cplusplus
}
#endif

#endif /* FRAMEBIND_HOST_H */
