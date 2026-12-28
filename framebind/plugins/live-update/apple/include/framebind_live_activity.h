/* The C functions between the Live Updates plugin and ActivityKit. Swift implements them and Rust
 * calls them, on an iPhone only. The crate's tests compare both sides, so change them together.
 *
 * Implement each with @c @implementation, which makes the compiler compare the signature with this
 * file. @_cdecl does not.
 *
 * - Threads: Rust calls from threads of its own, never from the main thread, and can call one
 *   function while another runs. Return at once, without waiting for ActivityKit or the main
 *   thread.
 * - Completions: call each one once, also after a failure, with the call number it came with and a
 *   FRAMEBIND_LIVE_ANSWER_* code. Any thread may do so, also inside the function. Do not call these
 *   functions from a completion. Rust ignores a second and a late answer.
 *   Rust waits at most 10 seconds for an answer.
 * - Order: shows run one after the other. An end waits for no earlier call, since Rust ends live
 *   updates to take their text off the screen when the app locks, signs out or closes.
 * - Texts go to ActivityKit only. Never log or store one. */

#ifndef FRAMEBIND_LIVE_ACTIVITY_H
#define FRAMEBIND_LIVE_ACTIVITY_H

#include <assert.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Tells Swift that a completion can cross threads, and which pointers can be NULL. */
#ifdef __swift__
#define FRAMEBIND_LIVE_SENDABLE __attribute__((swift_attr("@Sendable")))
#else
#define FRAMEBIND_LIVE_SENDABLE
#endif
#ifdef __clang__
#define FRAMEBIND_LIVE_NULLABLE _Nullable
#define FRAMEBIND_LIVE_NONNULL _Nonnull
#else
#define FRAMEBIND_LIVE_NULLABLE
#define FRAMEBIND_LIVE_NONNULL
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* framebind_live_activity_access's answer. */
#define FRAMEBIND_LIVE_ACCESS_UNSUPPORTED 0
#define FRAMEBIND_LIVE_ACCESS_OFF 1
#define FRAMEBIND_LIVE_ACCESS_ON 2

/* A completion's answer. 3 stays unused, since an older version had it. */
#define FRAMEBIND_LIVE_ANSWER_FAILED 0
#define FRAMEBIND_LIVE_ANSWER_DONE 1
#define FRAMEBIND_LIVE_ANSWER_REMOVED 2
#define FRAMEBIND_LIVE_ANSWER_UNAVAILABLE 4
#define FRAMEBIND_LIVE_ANSWER_OUT_OF_TIME 5

/* FramebindLiveContent.progress_kind. JOURNEY is DETERMINATE with segments that fill the bar in
 * order, and points on it. Show no progress for an unknown number. */
#define FRAMEBIND_LIVE_PROGRESS_NONE 0
#define FRAMEBIND_LIVE_PROGRESS_INDETERMINATE 1
#define FRAMEBIND_LIVE_PROGRESS_DETERMINATE 2
#define FRAMEBIND_LIVE_PROGRESS_JOURNEY 3

/* UTF-8 without a NUL. bytes is NULL when there is no text. An empty text has length 0 and a
 * pointer that must not be read. */
typedef struct {
    const uint8_t *FRAMEBIND_LIVE_NULLABLE bytes;
    size_t len;
} FramebindLiveText;

/* A segment's length or a point's position, in the units of progress_value, and its colour as
 * 0xRRGGBBAA. */
typedef struct {
    uint32_t at;
    uint32_t color;
} FramebindLiveMark;

/* What a live update shows. title is always there.
 *
 * With lock_screen_is_public_form, the views that a locked phone can show keep to the public form.
 * The Lock Screen's view has public_title alone, or the app's name without one. The minimal view,
 * which StandBy shows, has the app's icon alone. The compact and the expanded views show the
 * content. Without the flag every view shows the content.
 *
 * Once the content is stale, every view shows the app's name or icon only.
 *
 * There are at most 10 segments and 4 points, for a JOURNEY only. Do not read the pointer when the
 * count is 0. progress_max is 1 to 2^31 - 1 for a DETERMINATE or a JOURNEY, and progress_value is
 * at most that.
 *
 * countdown_ms is the time from now to the countdown's end, 0 for none. stale_after_ms is the time
 * from now to ActivityContent.staleDate. iOS marks an activity stale 2 minutes after an update at
 * the earliest, and it does not remove a stale one: Rust does while the app runs. */
typedef struct {
    FramebindLiveText title;
    FramebindLiveText text;
    FramebindLiveText chip_text;
    FramebindLiveText public_title;
    const FramebindLiveMark *FRAMEBIND_LIVE_NONNULL segments;
    size_t segment_count;
    const FramebindLiveMark *FRAMEBIND_LIVE_NONNULL points;
    size_t point_count;
    int32_t progress_kind;
    uint32_t progress_value;
    uint32_t progress_max;
    uint32_t countdown_ms;
    uint32_t stale_after_ms;
    bool lock_screen_is_public_form;
} FramebindLiveContent;

/* The Rust side has the same layout, on a 64-bit target. */
static_assert(sizeof(FramebindLiveText) == 16, "FramebindLiveText");
static_assert(sizeof(FramebindLiveMark) == 8, "FramebindLiveMark");
static_assert(sizeof(FramebindLiveContent) == 120, "FramebindLiveContent");
static_assert(offsetof(FramebindLiveText, bytes) == 0, "bytes");
static_assert(offsetof(FramebindLiveText, len) == 8, "len");
static_assert(offsetof(FramebindLiveMark, at) == 0, "at");
static_assert(offsetof(FramebindLiveMark, color) == 4, "color");
static_assert(offsetof(FramebindLiveContent, title) == 0, "title");
static_assert(offsetof(FramebindLiveContent, text) == 16, "text");
static_assert(offsetof(FramebindLiveContent, chip_text) == 32, "chip_text");
static_assert(offsetof(FramebindLiveContent, public_title) == 48, "public_title");
static_assert(offsetof(FramebindLiveContent, segments) == 64, "segments");
static_assert(offsetof(FramebindLiveContent, segment_count) == 72, "segment_count");
static_assert(offsetof(FramebindLiveContent, points) == 80, "points");
static_assert(offsetof(FramebindLiveContent, point_count) == 88, "point_count");
static_assert(offsetof(FramebindLiveContent, progress_kind) == 96, "progress_kind");
static_assert(offsetof(FramebindLiveContent, progress_value) == 100, "progress_value");
static_assert(offsetof(FramebindLiveContent, progress_max) == 104, "progress_max");
static_assert(offsetof(FramebindLiveContent, countdown_ms) == 108, "countdown_ms");
static_assert(offsetof(FramebindLiveContent, stale_after_ms) == 112, "stale_after_ms");
static_assert(offsetof(FramebindLiveContent, lock_screen_is_public_form) == 116, "lock_screen_is_public_form");

typedef void (*framebind_live_completion)(uint64_t call, int32_t answer);

/* Whether the app may start a Live Activity now. UNSUPPORTED before iOS 16.2, and for an app
 * without NSSupportsLiveActivities or without a widget extension marked FramebindLiveUpdates in its
 * Info.plist. OFF when the user turned Live Activities off. */
int32_t framebind_live_activity_access(void);

/* Shows content as the Live Activity of slot, 0 to 3. is_first starts a new activity, after ending
 * what the slot holds. Without it the slot's activity is updated.
 *
 * content and everything it points to live until this function returns. Copy them, since Rust wipes
 * the texts then.
 *
 * - DONE: ActivityKit took the content. It does not say when it drops an update or cannot draw a
 *   view.
 * - REMOVED: nothing was posted. The activity to update is gone, or an end was called after this
 *   show.
 * - UNAVAILABLE: nothing was posted, and a later try would be refused too. Rust shows a
 *   notification instead.
 * - FAILED: nothing was posted for another reason: too many activities, the app is not in front,
 *   more than 4 KB of content, or the slot's old activity did not go within 5 seconds.
 *
 * An end can come while ActivityKit works on a show. Answer DONE all the same when the show lands,
 * also after Rust stopped waiting: Rust then ends the activity. */
void framebind_live_activity_show(uint32_t slot, bool is_first,
                                  const FramebindLiveContent *FRAMEBIND_LIVE_NONNULL content,
                                  uint64_t call,
                                  FRAMEBIND_LIVE_SENDABLE framebind_live_completion
                                      FRAMEBIND_LIVE_NONNULL completion);

/* Ends every activity of slot, 0 to 3, and takes it off the screen at once, also one of an earlier
 * run of the app and one that has ended and is still on the Lock Screen.
 *
 * With holds_app it holds a background task until the completion, since an app that locks as it
 * leaves the screen is suspended soon. Rust passes false for 10 seconds after the system took such
 * a task back: iOS does not tell a task that begins then of its end, and kills the app.
 *
 * - DONE: every activity is dismissed, or there was none.
 * - FAILED: one was not dismissed within 5 seconds.
 * - OUT_OF_TIME: the system took the background task back.
 *
 * Rust calls again after a FAILED, an OUT_OF_TIME and no answer.
 *
 * ActivityKit gives an empty list both when there is no activity and when it cannot read them. The
 * first empty list of a run is therefore read again for 1 second. An activity of an earlier run
 * that ActivityKit never lists cannot be ended. */
void framebind_live_activity_end_slot(uint32_t slot, bool holds_app, uint64_t call,
                                      FRAMEBIND_LIVE_SENDABLE framebind_live_completion
                                          FRAMEBIND_LIVE_NONNULL completion);

/* Ends every activity of every slot at the same time, as framebind_live_activity_end_slot does for
 * one. Rust calls it when the app locks, signs out and closes, and once before the first call of a
 * run. */
void framebind_live_activity_end_every(bool holds_app, uint64_t call,
                                       FRAMEBIND_LIVE_SENDABLE framebind_live_completion
                                           FRAMEBIND_LIVE_NONNULL completion);

/* Opens the app's page in Settings. There is no answer. */
void framebind_live_activity_open_settings(void);

#ifdef __cplusplus
}
#endif

#endif
