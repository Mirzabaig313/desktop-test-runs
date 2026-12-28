/* The C functions the Swift shell calls. The Rust half is the crate framebind-apple, and the
 * crate's tests compare both sides, so change them together.
 *
 * Call every function on the main thread, except framebind_host_abi_version. Rust checks every
 * argument and refuses a bad value and a handle that names no host. It catches and logs its own
 * panics. All three give the function's fallback: false, 0, NULL or the value named below. "A frame
 * is wanted" means that the shell calls framebind_host_frame at the next display tick.
 *
 * Pointers are borrowed for the call unless a comment says otherwise. Positions and sizes are
 * physical pixels from the layer's top left. Times are nanoseconds on one monotonic clock, the one
 * of the display link's timestamps. */

#ifndef FRAMEBIND_HOST_H
#define FRAMEBIND_HOST_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Compare it with framebind_host_abi_version() before any other call, and stop on a mismatch. */
#define FRAMEBIND_HOST_ABI_VERSION 1

/* FramebindFontEntry.kind. FALLBACK is a file of CoreText's cascade list. A PROBE is the file
 * CoreText gave for a sample character of that script. The host merges entries that name one face
 * and orders them by the locale. */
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

/* framebind_host_touch's kind. MOUSE is a click of a mouse or a trackpad. */
#define FRAMEBIND_POINTER_TOUCH 0
#define FRAMEBIND_POINTER_PEN 1
#define FRAMEBIND_POINTER_MOUSE 2

/* framebind_host_scroll's phase. STEP is a wheel notch, TOUCH_DOWN two fingers that rest on the
 * trackpad and have not moved, and the others are one trackpad scroll. */
#define FRAMEBIND_SCROLL_STEP 0
#define FRAMEBIND_SCROLL_BEGIN 1
#define FRAMEBIND_SCROLL_UPDATE 2
#define FRAMEBIND_SCROLL_END 3
#define FRAMEBIND_SCROLL_CANCEL 4
#define FRAMEBIND_SCROLL_TOUCH_DOWN 5

/* framebind_host_back's kind. INVOKED means go back now. */
#define FRAMEBIND_BACK_STARTED 0
#define FRAMEBIND_BACK_PROGRESS 1
#define FRAMEBIND_BACK_CANCELLED 2
#define FRAMEBIND_BACK_INVOKED 3

/* framebind_host_back's edge: where a back gesture started. */
#define FRAMEBIND_EDGE_LEFT 0
#define FRAMEBIND_EDGE_RIGHT 1
#define FRAMEBIND_EDGE_NONE 2

/* framebind_host_back_swipe's phase. */
#define FRAMEBIND_SWIPE_BEGIN 0
#define FRAMEBIND_SWIPE_MOVE 1
#define FRAMEBIND_SWIPE_END 2
#define FRAMEBIND_SWIPE_CANCEL 3

/* framebind_host_key's key. CHARACTER is a key whose character is in the character argument. */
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

/* framebind_host_key's modifiers, OR-ed. Caps Lock and Fn are not sent. */
#define FRAMEBIND_MOD_SHIFT 1
#define FRAMEBIND_MOD_CONTROL 2
#define FRAMEBIND_MOD_OPTION 4
#define FRAMEBIND_MOD_COMMAND 8

/* framebind_host_key's answer, bits: the app took the key, and a frame is wanted. */
#define FRAMEBIND_KEY_HANDLED 1
#define FRAMEBIND_KEY_FRAME 2

/* framebind_host_take_request's kind. 7 and 8 belong to Android and never come here.
 *
 * - START_INPUT: a field has the focus, set the keyboard up for it.
 * - HIDE_KEYBOARD: no field has the focus any more.
 * - SELECTION_CHANGED: the selection or the composing range moved.
 * - COPY, CLEAR_CLIPBOARD, PASTE: for the pasteboard. A sensitive COPY and its CLEAR_CLIPBOARD
 *   come only in a build for the iPhone that framebind_host_set_device was told runs on one.
 *   Elsewhere Rust drops them.
 * - SHOW_KEYBOARD: the focused field was tapped again.
 * - RESTART_INPUT: the focused field changed its settings or its text.
 * - OPEN_URL, SHARE_TEXT: framebind_host_request_text has the text. Rust drops a link that is
 *   not https, http, mailto or tel, and the shell checks it again before it opens.
 * - HAPTIC: numbers[0] is a FRAMEBIND_HAPTIC_* code.
 * - OPEN_APP_SETTINGS: open the app's settings page. A Mac app has none and ignores it. */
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

/* A HAPTIC request's numbers[0]. */
#define FRAMEBIND_HAPTIC_TAP 0
#define FRAMEBIND_HAPTIC_LONG_PRESS 1
#define FRAMEBIND_HAPTIC_SELECTION 2
#define FRAMEBIND_HAPTIC_TOGGLE_ON 3
#define FRAMEBIND_HAPTIC_TOGGLE_OFF 4
#define FRAMEBIND_HAPTIC_CONFIRM 5
#define FRAMEBIND_HAPTIC_REJECT 6
#define FRAMEBIND_HAPTIC_THRESHOLD 7

/* FramebindRequest.flags, on START_INPUT and RESTART_INPUT: the field asks for another keyboard
 * than the last one did. A restart reloads the keyboard only then. */
#define FRAMEBIND_REQUEST_TRAITS_CHANGED 1

/* FramebindEditorInfo.keyboard. NUMBERS has digits, punctuation and a Return key. ASCII is what
 * every secret field asks for. */
#define FRAMEBIND_KEYBOARD_DEFAULT 0
#define FRAMEBIND_KEYBOARD_EMAIL 1
#define FRAMEBIND_KEYBOARD_URL 2
#define FRAMEBIND_KEYBOARD_NUMBERS 3
#define FRAMEBIND_KEYBOARD_ASCII 4

/* FramebindEditorInfo.return_key, and a of a FRAMEBIND_EDIT_ACTION. */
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

/* FramebindEditorInfo.flags, bits. SECURE: the field holds a secret, masked or revealed.
 * NO_SUGGESTIONS: no suggestions, correction or smart punctuation. MULTILINE: Return types a
 * newline. A secret field and a field that allows no copy have NO_SUGGESTIONS and
 * NO_WRITING_TOOLS. */
#define FRAMEBIND_EDITOR_SECURE 1
#define FRAMEBIND_EDITOR_NO_SUGGESTIONS 2
#define FRAMEBIND_EDITOR_MULTILINE 4
#define FRAMEBIND_EDITOR_NO_WRITING_TOOLS 8

/* framebind_host_content_type's answer, for textContentType. NONE is a field without an autofill
 * hint: set nil. */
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

/* framebind_host_ime_edit's op. 2, 4 and 5 belong to Android and are refused.
 *
 * - COMMIT inserts the text in place of the composition or the selection. a is the cursor, where
 *   1 puts the caret after the text.
 * - COMPOSE sets the composing text, with a as for COMMIT. An empty text cancels the
 *   composition.
 * - FINISH_COMPOSING ends the composition and keeps its text.
 * - SET_SELECTION selects a to b, in UTF-16 units.
 * - BEGIN_BATCH and END_BATCH bracket edits.
 * - ACTION is the Return key's action, with a FRAMEBIND_RETURN_* code in a.
 * - MENU is a menu action, with a FRAMEBIND_MENU_* code in a.
 * - RESET is a new keyboard connection. It ends the composition and the batch. */
#define FRAMEBIND_EDIT_COMMIT 0
#define FRAMEBIND_EDIT_COMPOSE 1
#define FRAMEBIND_EDIT_FINISH_COMPOSING 3
#define FRAMEBIND_EDIT_SET_SELECTION 6
#define FRAMEBIND_EDIT_BEGIN_BATCH 7
#define FRAMEBIND_EDIT_END_BATCH 8
#define FRAMEBIND_EDIT_ACTION 9
#define FRAMEBIND_EDIT_MENU 10
#define FRAMEBIND_EDIT_RESET 11

/* a of a FRAMEBIND_EDIT_MENU. */
#define FRAMEBIND_MENU_CUT 0
#define FRAMEBIND_MENU_COPY 1
#define FRAMEBIND_MENU_PASTE 2
#define FRAMEBIND_MENU_SELECT_ALL 3

/* framebind_host_menu_enabled's answer, bits. SIDEBAR is Control-Command-S, BACK is Command-[. */
#define FRAMEBIND_MENU_ENABLED_CUT 1
#define FRAMEBIND_MENU_ENABLED_COPY 2
#define FRAMEBIND_MENU_ENABLED_PASTE 4
#define FRAMEBIND_MENU_ENABLED_SELECT_ALL 8
#define FRAMEBIND_MENU_ENABLED_SIDEBAR 16
#define FRAMEBIND_MENU_ENABLED_BACK 32

/* framebind_host_set_device's device. IPHONE is an iPhone or iPad that runs its own build. OTHER is
 * everything else: the Mac, Mac Catalyst, the simulator, and an iPhone app on a Mac or on
 * visionOS. */
#define FRAMEBIND_DEVICE_OTHER 0
#define FRAMEBIND_DEVICE_IPHONE 1

/* framebind_host_lab_tick's answer: the host has no lab run and the timer ends, no frame is wanted,
 * or a frame is wanted. */
#define FRAMEBIND_LAB_OFF -1
#define FRAMEBIND_LAB_REST 0
#define FRAMEBIND_LAB_FRAME 1

/* framebind_host_cover's event. BACKGROUND comes just before framebind_host_enter_background, and
 * FRAME after each frame. */
#define FRAMEBIND_COVER_EVENT_INACTIVE 0
#define FRAMEBIND_COVER_EVENT_BACKGROUND 1
#define FRAMEBIND_COVER_EVENT_ACTIVE 2
#define FRAMEBIND_COVER_EVENT_FRAME 3

/* framebind_host_cover's answer, bits. */
#define FRAMEBIND_COVER_UP 1
#define FRAMEBIND_COVER_ATTACH 2
#define FRAMEBIND_COVER_CAPTURED 4

/* framebind_host_set_density's code: large controls for fingers, or small ones for a pointer. */
#define FRAMEBIND_DENSITY_TOUCH 0
#define FRAMEBIND_DENSITY_COMPACT 1

/* framebind_host_set_display's flags, bits. INCREASE_CONTRAST is iOS's Darker System Colors. */
#define FRAMEBIND_DISPLAY_REDUCE_TRANSPARENCY 1
#define FRAMEBIND_DISPLAY_INCREASE_CONTRAST 2
#define FRAMEBIND_DISPLAY_POWER_SAVING 4
#define FRAMEBIND_DISPLAY_REDUCE_MOTION 8

/* framebind_host_cursor's answer. RESIZE_HORIZONTAL is for a vertical edge and RESIZE_VERTICAL for
 * a horizontal one. Show the arrow for an unknown code. */
#define FRAMEBIND_CURSOR_DEFAULT 0
#define FRAMEBIND_CURSOR_TEXT 1
#define FRAMEBIND_CURSOR_POINTER 2
#define FRAMEBIND_CURSOR_RESIZE_HORIZONTAL 3
#define FRAMEBIND_CURSOR_RESIZE_VERTICAL 4
#define FRAMEBIND_CURSOR_NOT_ALLOWED 5

/* The most font entries framebind_host_create takes. */
#define FRAMEBIND_MAX_FONT_ENTRIES 64

/* The largest side of a layer, in physical pixels. */
#define FRAMEBIND_MAX_SURFACE_SIDE_PX 16384

/* The display scales framebind_host_config takes, in physical pixels per point. */
#define FRAMEBIND_MIN_DISPLAY_SCALE 0.25
#define FRAMEBIND_MAX_DISPLAY_SCALE 16.0

/* The most UTF-16 units framebind_host_ime_text answers, and one more when the range starts inside
 * a surrogate pair. */
#define FRAMEBIND_MAX_IME_QUERY_UNITS 32768

/* The most UTF-16 units of a text the shell hands to Rust. A longer text is refused, not cut. */
#define FRAMEBIND_MAX_TEXT_UNITS 524288

#ifdef __cplusplus
#define FRAMEBIND_STATIC_ASSERT(condition, message) static_assert(condition, message)
#define FRAMEBIND_ALIGNOF(type) alignof(type)
#else
#define FRAMEBIND_STATIC_ASSERT(condition, message) _Static_assert(condition, message)
#define FRAMEBIND_ALIGNOF(type) _Alignof(type)
#endif

/* A host, by number. It is never an address, and 0 is no host. */
typedef int64_t framebind_host_t;

/* One font face. path and postscript_name are UTF-8 without a NUL. postscript_name picks the face
 * inside a collection file (.ttc). It may be null with length 0, which means the first face. */
typedef struct {
    const uint8_t *path;
    size_t path_len;
    const uint8_t *postscript_name;
    size_t postscript_name_len;
    int32_t kind;
} FramebindFontEntry;

/* One platform request. text_units is the length of the text of a COPY, an OPEN_URL or a
 * SHARE_TEXT, and 0 for the rest.
 *
 * numbers, 0 where not named: for START_INPUT, RESTART_INPUT and SELECTION_CHANGED the selection's
 * start and end and the composing range's start and end, in UTF-16 units, with -1 and -1 for no
 * composing range. For COPY 1 when the text is sensitive, then the serial. For CLEAR_CLIPBOARD 0,
 * then the serial of the copy to clear. For HAPTIC the code. */
typedef struct {
    int32_t kind;
    uint32_t flags;
    int64_t numbers[4];
    size_t text_units;
} FramebindRequest;

/* What the focused field asks of the keyboard, and its selection. Offsets are UTF-16 units. The
 * composing range is -1 and -1 when there is none. */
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

/* A box in physical pixels, from the window's top left. */
typedef struct {
    float x;
    float y;
    float w;
    float h;
} FramebindRect;

/* The Rust side has the same layout, on a 64-bit target. */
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

/* Takes Rust's log lines, which hold fixed words and numbers only. utf8 has no NUL and is valid for
 * the call. Rust calls it from any thread. */
typedef void (*framebind_log_fn)(int32_t level, const uint8_t *utf8, size_t len);

/* Called from any thread when work waits for the main thread. Post one framebind_host_deliver for
 * host to the main queue and return. Do not call a framebind_host_* function from it. */
typedef void (*framebind_wake_fn)(framebind_host_t host);

/* Called on the main thread, from inside a framebind_host_* function or an element's method. Post
 * one framebind_host_accessibility_flush to the main queue and return. Do not call a
 * framebind_host_* function from it. */
typedef void (*framebind_accessibility_hook_fn)(void *context);

/* The version of these functions in the Rust library. Any thread may call it. */
uint32_t framebind_host_abi_version(void);

/* Builds the app and returns the host's handle, or 0 when it did not start, with the reason on log.
 *
 * fonts has exactly one primary entry. A fallback outside the system's font folders is left out,
 * and any other bad entry refuses the call. locale is a language tag of at most 64 bytes.
 *
 * log may be null. Rust keeps it for the rest of the process and calls it from any thread. */
framebind_host_t framebind_host_create(const FramebindFontEntry *fonts, size_t n,
                                       const uint8_t *locale, size_t locale_len,
                                       framebind_log_fn log);

/* Only in a library built with the feature "lab", for measuring Framebind itself.
 *
 * Does what framebind_host_create does, with the text after the launch argument --lab: key=value
 * pairs with commas between them, such as open=list,report=0. A bad value is logged and ignored. */
framebind_host_t framebind_host_create_lab(const FramebindFontEntry *fonts, size_t n,
                                           const uint8_t *locale, size_t locale_len,
                                           const uint8_t *lab, size_t lab_len,
                                           framebind_log_fn log);

/* Only with the feature "lab". Logs one line with the CPU time, the memory and the frames so far,
 * and starts the next fling of a run that has one. Returns a FRAMEBIND_LAB_* code. */
int32_t framebind_host_lab_tick(framebind_host_t host, int64_t time_ns);

/* Stops the host and frees it. Call it before the view that owns the layer is released. A call for
 * an unknown host, or from inside another call for this host, frees nothing and is logged.
 *
 * On a Mac it first runs the app's last code: the app moves to the background, can save, and its
 * plugins close. The waits for that take up to about 2.5 seconds, and the app's own handlers have
 * no limit. The wake hook can be called until it returns. */
void framebind_host_destroy(framebind_host_t host);

/* Starts drawing into layer, a CAMetalLayer, in place of an earlier one. Rust retains it until
 * framebind_host_detach_layer, framebind_host_enter_background or framebind_host_destroy, and the
 * caller keeps its own reference until then too.
 *
 * Returns false for a size out of range, in the background, for an object of another class and when
 * Metal does not start. After the last two no layer is attached. */
bool framebind_host_attach_layer(framebind_host_t host, void *layer, uint32_t w_px,
                                 uint32_t h_px);

/* The layer's new size. False without a layer and for a size out of range. */
bool framebind_host_resize(framebind_host_t host, uint32_t w_px, uint32_t h_px);

/* Stops drawing and lets go of the layer. Returns after the render thread has dropped it. */
void framebind_host_detach_layer(framebind_host_t host);

/* The number of the last frame handed to the renderer. */
uint64_t framebind_host_submitted_frames(framebind_host_t host);

/* The number of the newest frame committed to the GPU, displayed or not. UINT64_MAX when no frame
 * will come, without a layer or after the renderer stopped. */
uint64_t framebind_host_presented_frames(framebind_host_t host);

/* Whether the page is dark: from the last frame, or from framebind_host_config before the first. */
bool framebind_host_page_dark(framebind_host_t host);

/* The page's colour in the dark or the light theme, as 0xRRGGBBAA. Colour the layer with it where
 * no frame covers it, and read it again after each frame. Set the density first, since the colour
 * can depend on it. 0 for no host. */
uint32_t framebind_host_page_color(framebind_host_t host, bool dark);

/* What the shell runs on, a FRAMEBIND_DEVICE_* code. Call it once, right after create. Rust hands
 * sensitive copies to the shell on an iPhone only. False for every call after the first one
 * taken. */
bool framebind_host_set_device(framebind_host_t host, int32_t device);

/* How close together the app sets its controls, a FRAMEBIND_DENSITY_* code. Call it before the
 * first frame and when the window's idiom changes. Returns true when a frame is wanted. */
bool framebind_host_set_density(framebind_host_t host, int32_t code);

/* The FRAMEBIND_DISPLAY_* settings that are on. A missing bit turns its setting off, and an unknown
 * bit refuses the call. Returns true when a frame is wanted. */
bool framebind_host_set_display(framebind_host_t host, uint32_t flags);

/* Whether the system says that the screen is recorded, mirrored or shared. A host starts with
 * false. Call it before the first frame and on each change. While it is true no new frame shows a
 * secret, unless the app chose to hide nothing.
 *
 * Returns true when it changed. Then ask framebind_host_cover and draw a frame at once. */
bool framebind_host_set_captured(framebind_host_t host, bool captured);

/* Whether the window looks active: on the Mac, whether it is the key or the main window. A host
 * starts with true, and an iPhone never calls it. Returns true when a frame is wanted. */
bool framebind_host_set_window_active(framebind_host_t host, bool active);

/* Whether the window has the keyboard: on the Mac, whether it is the key window. Controls and a
 * field's caret follow it. Behind a sheet it is false while the window still looks active. A host
 * starts with true, and an iPhone never calls it. Returns true when a frame is wanted. */
bool framebind_host_set_window_focused(framebind_host_t host, bool focused);

/* Draws one frame at now_ns. Returns true when another one is wanted. */
bool framebind_host_frame(framebind_host_t host, int64_t now_ns);

/* Sets the wake hook, in place of an earlier one. Rust may call it from any thread, for the rest of
 * the process, and once more after framebind_host_destroy. When work already waits, it is called
 * once before this returns. False for a null wake. */
bool framebind_host_set_wake(framebind_host_t host, framebind_wake_fn wake);

/* Runs what waits for the main thread: replies and events of plugins, values from other threads and
 * decoded pictures. Returns true when a frame is wanted. */
bool framebind_host_deliver(framebind_host_t host);

/* One touch of a finger, a pen or a mouse. phase is a FRAMEBIND_TOUCH_* code and kind a
 * FRAMEBIND_POINTER_* code. id is 0 to 31 and stays the same from began to ended. first is true for
 * a began while no other touch is down. Send each sample of a batched move, oldest first.
 *
 * Returns true when a frame is wanted. A position that is not finite is refused, except for an
 * ended touch, which then taps nothing. */
bool framebind_host_touch(framebind_host_t host, int32_t phase, int32_t id, int32_t kind,
                          float x_px, float y_px, int64_t time_ns, bool first);

/* The pointer is at this position with no button down. Returns true when a frame is wanted. */
bool framebind_host_hover(framebind_host_t host, float x_px, float y_px, int64_t time_ns);

/* The pointer left the window. Returns true when a frame is wanted. */
bool framebind_host_hover_end(framebind_host_t host);

/* The cursor for the element under the pointer, a FRAMEBIND_CURSOR_* code. Read it after each hover
 * and each frame, since the layout can move under a pointer that rests. */
int32_t framebind_host_cursor(framebind_host_t host);

/* A right click, a click with two fingers or a Control-click. Call it once, as the button goes
 * down, and send no touch for it. A text field selects the word there and opens its menu. Returns
 * true when a frame is wanted. It does nothing while the primary button is down or a Back swipe
 * runs. */
bool framebind_host_secondary_click(framebind_host_t host, float x_px, float y_px,
                                    int64_t time_ns);

/* The menu items that do something now, as FRAMEBIND_MENU_ENABLED_* bits. Read it when a menu
 * opens or a key matches an item, and disable the rest.
 *
 * With a focused field, send Cut, Copy, Paste and Select All as FRAMEBIND_EDIT_MENU. A secret
 * field has no Cut, and Copy only on an iPhone while the secret is shown. Without one they are the app's shortcuts: send them with
 * framebind_host_key as Command and the letter, as SIDEBAR and BACK always are. PASTE does not say
 * whether the pasteboard has a text.
 *
 * 0 while an input method composes. */
uint32_t framebind_host_menu_enabled(framebind_host_t host);

/* Ends every gesture without a tap or a fling: the system took the touches away or the window lost
 * the focus. Returns true when a frame is wanted. */
bool framebind_host_cancel_touches(framebind_host_t host, int64_t time_ns);

/* One wheel notch or one phase of a trackpad scroll, a FRAMEBIND_SCROLL_* code. dx_px and dy_px are
 * the way the content moves, so a positive dy_px moves it down. Pass the system's signs on as they
 * are. vx and vy are the release velocity in pixels per second for an END, and 0 otherwise.
 *
 * A BEGIN picks the axis with the scroll's first move and does not apply it: send that move again
 * as the first UPDATE. A CANCEL ends the scroll without a fling. A TOUCH_DOWN stops what glides
 * under the pointer and needs no end.
 *
 * With framebind_host_trackpad_back on and a page to go back to, a BEGIN to the right that no
 * scroll view takes starts a Back swipe. Send the same phases for it.
 *
 * Returns true when a frame is wanted. */
bool framebind_host_scroll(framebind_host_t host, int32_t phase, float x_px, float y_px,
                           float dx_px, float dy_px, float vx, float vy, int64_t time_ns);

/* When the app next needs a frame for a timer or an animation, or -1 for never. -1 also without a
 * layer and while the app is hidden. A time in the past means now. */
int64_t framebind_host_next_deadline_ns(framebind_host_t host);

/* Shows or hides the app. Hidden, it draws nothing and has no deadline. Hiding wipes what the app
 * showed, waits at most 1 s for the GPU and keeps the layer. An iPhone hides with
 * framebind_host_enter_background instead.
 *
 * After framebind_host_enter_background, take the old layer out of the window before the call with
 * true, since it may hold an old frame, and then attach a new one. */
void framebind_host_foreground(framebind_host_t host, bool foreground);

/* An iPhone's move to the background, where the system refuses GPU work. Call it from
 * sceneDidEnterBackground, after framebind_host_cover. It draws a frame with the secrets masked,
 * clears what the app showed and lets go of the layer. It can take about 3 s.
 *
 * Returns false when the privacy cover has to be up until the return, also in an app that opted
 * out: a secret was on the page or had just left it, or the masked frame did not complete. */
bool framebind_host_enter_background(framebind_host_t host);

/* What the privacy cover does, an opaque view over the app that the shell owns. event is a
 * FRAMEBIND_COVER_EVENT_* code. always is false for an app that opted out of the cover while its
 * scene is inactive. Returns FRAMEBIND_COVER_* bits, and UP for no host.
 *
 * - UP: show the cover, else hide it. With always false it is up only in the background, when the
 *   page shows a secret or has just shown one. In every app it is up while a capture runs and the
 *   app hides all of itself then, and while a secret from before a capture may still show.
 * - CAPTURED: it is up because of the capture, and the shell may say so on it.
 * - ATTACH: the renderer stopped. Attach the layer again and ask for a frame. */
int32_t framebind_host_cover(framebind_host_t host, int32_t event, bool always);

/* The display scale in physical pixels per point, the user's font scale, the change of the font
 * weight (300 for bold text) and whether the system is dark. Returns true when a frame is wanted,
 * and false with nothing changed for a scale out of range. */
bool framebind_host_config(framebind_host_t host, float scale, float font_scale,
                           int32_t weight_adjustment, bool dark);

/* The window's safe area. A negative side counts as 0. Returns true when a frame is wanted. */
bool framebind_host_insets(framebind_host_t host, int32_t left_px, int32_t top_px,
                           int32_t right_px, int32_t bottom_px);

/* Where the soft keyboard is, in physical pixels down from the view's top. Send it on each change
 * of the keyboard and of the view's place. All 0 is no keyboard. It counts only when it reaches the
 * screen's bottom, so not one that floats. What it covers of the view replaces a smaller bottom of
 * the safe area. Returns true when a frame is wanted. */
bool framebind_host_keyboard(framebind_host_t host, float view_height_px, float screen_bottom_px,
                             float keyboard_top_px, float keyboard_bottom_px);

/* One back event. kind is a FRAMEBIND_BACK_* code, fraction the progress from 0 to 1 of a PROGRESS,
 * and edge a FRAMEBIND_EDGE_* code for a STARTED. Returns true when the app handled it, and a frame
 * is wanted. When it is false, the back is the platform's. */
bool framebind_host_back(framebind_host_t host, int32_t kind, float fraction, int32_t edge);

/* Whether the app would handle a back now. Read it after every call and every frame, and enable the
 * back gestures only while it is true. */
bool framebind_host_can_go_back(framebind_host_t host);

/* One phase of a pan from the left edge, a FRAMEBIND_SWIPE_* code. dx_px is the move since the last
 * call, positive to the right, and vx_px_per_s the release speed for an END. The app goes back when
 * the pan ends past half the layer's width or at 500 points per second or more to the right.
 *
 * Returns true when the app handled the event, and a frame is wanted. */
bool framebind_host_back_swipe(framebind_host_t host, int32_t phase, float dx_px,
                               float vx_px_per_s);

/* Whether a horizontal swipe with two fingers on a trackpad may go back. Off in a new host. */
void framebind_host_trackpad_back(framebind_host_t host, bool on);

/* One key press. key is a FRAMEBIND_KEY_* code. character is the Unicode scalar of a CHARACTER,
 * with Shift applied and no other modifier, and 0 for every other key. modifiers are
 * FRAMEBIND_MOD_* bits. repeat is true for the repeats of a held key. soft is true only for a
 * Backspace that the text system makes.
 *
 * Returns FRAMEBIND_KEY_HANDLED and FRAMEBIND_KEY_FRAME bits. Without HANDLED, pass the press on to
 * the system. That is the answer for every hardware key while an input method composes, for Escape
 * in a field, for a plain character and Command-V while the text input holds the keyboard for a
 * field, and for the system's own shortcuts. */
int32_t framebind_host_key(framebind_host_t host, int32_t key, uint32_t character,
                           int32_t modifiers, bool repeat, bool soft);

/* Whether the shell's text input holds the keyboard for the focused field. While it does, the text
 * system types the characters. Otherwise framebind_host_key does. False until the first call. */
void framebind_host_text_view(framebind_host_t host, bool held);

/* Moves the oldest platform request into *out and returns true, or returns false when none waits.
 * Call it after every call into the host and every frame, until it answers false. */
bool framebind_host_take_request(framebind_host_t host, FramebindRequest *out);

/* Writes the text of the COPY, OPEN_URL or SHARE_TEXT taken last into out as UTF-16, wipes Rust's
 * copy and returns the units written. capacity is the room in units. Call it before the next
 * framebind_host_take_request, which wipes the text too.
 *
 * -1 when there is no text, and when capacity is too small, which keeps the text. The caller wipes
 * its buffer. */
int64_t framebind_host_request_text(framebind_host_t host, uint16_t *out, size_t capacity);

/* The pasteboard's text, after a PASTE request. Returns true when the focused field took it, and a
 * frame is wanted. A read-only field and a text that is too long or not valid UTF-16 change
 * nothing. Rust wipes its copy, and the caller wipes units. */
bool framebind_host_paste(framebind_host_t host, const uint16_t *units, size_t len);

/* The pasteboard took the COPY with this serial, so a cut deletes its text now. Without this call
 * it deletes nothing. Returns true when a frame is wanted. */
bool framebind_host_copied(framebind_host_t host, int64_t serial);

/* Writes what the focused field asks of the keyboard, and its selection, into *out. False without a
 * focused field. */
bool framebind_host_editor_info(framebind_host_t host, FramebindEditorInfo *out);

/* What the focused field's text is, a FRAMEBIND_CONTENT_* code. A START_INPUT or RESTART_INPUT has
 * TRAITS_CHANGED when it changed. */
int32_t framebind_host_content_type(framebind_host_t host);

/* One edit from the text system. op is a FRAMEBIND_EDIT_* code, a and b its numbers, and units the
 * text of a COMMIT or a COMPOSE. units may be null with len 0. Returns true when a frame is wanted.
 * The caller wipes units. */
bool framebind_host_ime_edit(framebind_host_t host, int32_t op, const uint16_t *units, size_t len,
                             int64_t a, int64_t b);

/* Replaces a range with one text, as one batch. op is FRAMEBIND_EDIT_COMMIT or
 * FRAMEBIND_EDIT_COMPOSE. start and end are the range, or -1 and -1 for the composition or the
 * selection. select_start and select_end are the part of a composed text to select, from its start,
 * or -1 and -1. Offsets are UTF-16 units.
 *
 * All of it goes to the field that has the focus when the call begins. When the app moves the focus
 * on the way, the rest is dropped. Use this instead of a SET_SELECTION and a second edit, whose
 * text could reach the next field.
 *
 * Returns true when a frame is wanted. The caller wipes units. */
bool framebind_host_ime_replace(framebind_host_t host, int32_t op, const uint16_t *units, size_t len,
                                int64_t start, int64_t end, int64_t select_start,
                                int64_t select_end);

/* Writes the focused field's text from start to end into out as UTF-16 and returns the units
 * written. A range over FRAMEBIND_MAX_IME_QUERY_UNITS is cut there, and a start inside a surrogate
 * pair moves back by one, so the range's length plus one is always room enough. A secret field
 * answers a bullet for each unit, masked or revealed.
 *
 * -1 without a focused field, for a bad range and when capacity is too small. The caller wipes its
 * buffer. */
int64_t framebind_host_ime_text(framebind_host_t host, int64_t start, int64_t end, uint16_t *out,
                                size_t capacity);

/* Writes the box of a UTF-16 range into *out: the part on the range's first line, or the caret for
 * an empty range. A secret field answers its row with x and w 0, whatever its text. False without a
 * focused field and before its first paint. */
bool framebind_host_ime_rect(framebind_host_t host, int64_t start, int64_t end, FramebindRect *out);

/* Writes the size that the app asked for its Mac window's content into *out, in points, with x and
 * y 0: the size of a new window, or with smallest the least one. False when it asked for none. */
bool framebind_host_window_size(framebind_host_t host, bool smallest, FramebindRect *out);

/* The UTF-16 offset nearest to a point. A secret field answers its selection's end for every point.
 * -1 without a focused field and before its first paint. */
int64_t framebind_host_ime_offset_at(framebind_host_t host, float x_px, float y_px);

/* Connects the app's accessibility elements to view, the UIView or NSView that draws the host. Rust
 * retains neither view nor context: the caller keeps both, and hook callable, until
 * framebind_host_destroy returns. False for a null view or hook, another kind of object and a
 * second attach. */
bool framebind_host_accessibility_attach(framebind_host_t host, void *view,
                                         framebind_accessibility_hook_fn hook, void *context);

/* Whether VoiceOver or Switch Control runs now. Call it once a layer is attached, on each change,
 * and after each return to the foreground, since the background drops the elements. */
void framebind_host_accessibility_appear(framebind_host_t host, bool running);

/* The view's accessibilityElements, or accessibilityChildren on the Mac: an autoreleased NSArray
 * that the caller does not own. The first question builds the elements. NULL before the attach, and
 * when the system asks from inside another call for this host. */
void *framebind_host_accessibility_elements(framebind_host_t host);

/* The element at a point in the view's points, from its top left. It is autoreleased and the caller
 * does not own it. It is the attached view itself when the whole page is one element, and NULL
 * where no element is. */
void *framebind_host_accessibility_hit_test(framebind_host_t host, double x_pt, double y_pt);

/* The element with the app's focus, for the Mac's accessibilityFocusedUIElement. It is autoreleased
 * and the caller does not own it. It is the attached view itself while nothing has the focus. NULL
 * until something asked for the elements: then give the superclass's answer. */
void *framebind_host_accessibility_focused(framebind_host_t host);

/* Runs the actions the elements queued, updates the elements and posts the system's notifications.
 * Call it after every call into the host and every frame, before framebind_host_take_request, so
 * that a field an action focuses gets its keyboard at once. Returns true when a frame is wanted. */
bool framebind_host_accessibility_flush(framebind_host_t host);

/* Logs how many accessibility trees were built so far, and assistive as given. */
void framebind_host_accessibility_report(framebind_host_t host, bool assistive);

#ifdef __cplusplus
}
#endif

#endif  /* FRAMEBIND_HOST_H */
