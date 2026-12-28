/*
 * The C functions an iPhone app's Swift code gives the Live Updates plugin (crate
 * framebind-plugin-live-update-apple), over ActivityKit. Rust calls them. An iPhone app without them
 * does not link. Mac Catalyst and the Mac do not use them.
 *
 * Implement each in Swift with @c @implementation, never @_cdecl: the compiler then compares the
 * signature with this file. @_cdecl compiles a wrong one with no message. Swift names a completion's
 * type "@escaping @Sendable @convention(c) (UInt64, Int32) -> Void", which may go into a Task.
 *
 * THREADS. Rust calls every function from threads of its own, never from the main thread, and may
 * call one while another runs. Each returns at once: it waits for neither ActivityKit nor the main
 * thread. A completion may be called on any thread, also inside the call. It waits for nothing and
 * never calls back into these functions on the same thread.
 *
 * COMPLETIONS. show, end and end_all each call their completion once, with the number they were
 * given as call and a FRAMEBIND_LIVE_ANSWER_ number, also when they fail. The number means nothing
 * to Swift. A second call of a completion, one with another number and one that comes after the app's
 * plugin is gone do nothing. Rust waits at most 10 seconds for each; what it does then is said at
 * each function.
 *
 * ORDER. Shows run one after the other, in the order they were called. end and end_all wait for
 * nothing that was called before them, a show that hangs included: Rust calls them at the app's lock,
 * its sign-out and its close, to take text off the screen.
 *
 * TEXTS. They leave the app for ActivityKit only. No function logs, prints or stores one.
 *
 * This file is written by hand. The crate's tests compare its functions, its numbers and its layout
 * with the Rust side.
 */

#ifndef FRAMEBIND_LIVE_ACTIVITY_H
#define FRAMEBIND_LIVE_ACTIVITY_H

#include <assert.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* For Swift only: a completion may cross threads, and which pointers can be NULL. */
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

/* framebind_live_activity_access's answer. Rust takes any other number as UNSUPPORTED. */
#define FRAMEBIND_LIVE_ACCESS_UNSUPPORTED 0
#define FRAMEBIND_LIVE_ACCESS_OFF 1
#define FRAMEBIND_LIVE_ACCESS_ON 2

/* A completion's answer; each function says when it gives which. Rust takes any other number, and
 * REMOVED or UNAVAILABLE from an end, as FAILED. 3 is not used again: an older version had it. */
#define FRAMEBIND_LIVE_ANSWER_FAILED 0
#define FRAMEBIND_LIVE_ANSWER_DONE 1
#define FRAMEBIND_LIVE_ANSWER_REMOVED 2
#define FRAMEBIND_LIVE_ANSWER_UNAVAILABLE 4
#define FRAMEBIND_LIVE_ANSWER_OUT_OF_TIME 5

/* FramebindLiveContent.progress_kind. DETERMINATE is at progress_value of progress_max. JOURNEY is
 * the same, with segments that fill the bar from its start, in order, and points on it. Swift shows
 * no progress for any other number. */
#define FRAMEBIND_LIVE_PROGRESS_NONE 0
#define FRAMEBIND_LIVE_PROGRESS_INDETERMINATE 1
#define FRAMEBIND_LIVE_PROGRESS_DETERMINATE 2
#define FRAMEBIND_LIVE_PROGRESS_JOURNEY 3

/* A text: UTF-8 with no final zero. bytes is NULL when there is none; an empty text has length 0
 * and a pointer that is not NULL and must not be read. */
typedef struct {
    const uint8_t *FRAMEBIND_LIVE_NULLABLE bytes;
    size_t len;
} FramebindLiveText;

/* A segment's length or a point's position, 1 or more, in the units of progress_value, and its
 * colour as 0xRRGGBBAA. */
typedef struct {
    uint32_t at;
    uint32_t color;
} FramebindLiveMark;

/* What a live update shows. A field that no view may show is not here: a live update whose lock
 * screen mode is "hidden" has its title and its progress only.
 *
 * lock_screen_is_public_form: every view that a locked phone can show keeps to the public form.
 *   - The Lock Screen's view, which Notification Center and the banner show too: public_title alone,
 *     or the app's name when it is none.
 *   - The minimal view, which StandBy draws at the top of the Lock Screen: the app's icon alone, and
 *     no progress.
 *   - The compact and the expanded views show the rest of the content.
 * When it is false every view shows the content, and public_title is none.
 * Content past its staleDate is shown by no view: the large ones have the app's name alone, and the
 * small ones its icon.
 *
 * title is never none. progress_max is 1 to 2^31 - 1 for DETERMINATE and JOURNEY, and
 * progress_value is at most that; both are 0 for the others. There are at most 10 segments and 4
 * points, and none unless the kind is JOURNEY; with a count of 0 the pointer must not be read.
 * countdown_ms is the time from now to the countdown's end, 0 for none. stale_after_ms is the time
 * from now to ActivityContent.staleDate, as it is: Rust has made it long enough for a countdown, also
 * for one that is not given here. The system marks an activity stale 2 minutes after the update at
 * the earliest, also for a shorter time (iOS 18.3 and 26.3). ActivityKit does not remove a stale
 * activity: Rust does, while the app runs. */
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

/* The Rust side lays out these types as this file does, on a 64-bit target. */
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

/* Whether the app may start a Live Activity now: UNSUPPORTED before iOS 16.2, and for an app that
 * is not built for them: its Info.plist has no NSSupportsLiveActivities, or it has no WidgetKit
 * extension whose Info.plist has FramebindLiveUpdates. That is read once from the app's bundle, with no call into ActivityKit, which takes an
 * activity that no extension can draw. Else OFF when
 * ActivityAuthorizationInfo().areActivitiesEnabled is false (the user turned them off), and ON when
 * it is true. It answers at once: Rust has no bound for it. */
int32_t framebind_live_activity_access(void);

/* Shows content as the Live Activity of slot, 0 to 3.
 *
 * content and what it points to are never NULL, and live until this function returns: copy every
 * field before that, and keep no pointer. Rust wipes the texts then.
 *
 * is_first is true until the slot's live update has been shown once: the function then starts a new
 * activity, after ending what the slot holds. When it is false it updates the slot's activity.
 *
 * DONE: ActivityKit took the content. It does not prove that a view is drawn: an app whose widget
 *   extension cannot start gets it too. ActivityKit does not say when it refuses an update: a later
 *   show is then DONE too, and the old content stays.
 * REMOVED: nothing was posted and no activity was started, because is_first is false and the slot
 *   has no activity, or the user or the system ended or dismissed it; or because an end of the slot,
 *   or an end_all, was called after this show and before it was given to ActivityKit.
 * UNAVAILABLE: nothing was posted, and a later try would be refused too: ActivityKit said
 *   unsupported, unsupportedTarget, unentitled or denied, or access answers UNSUPPORTED. Rust shows
 *   the live update as a notification then.
 * FAILED: nothing was posted: ActivityKit refused it for another reason (too many activities, the app
 *   is not in front), the encoded attributes and state are over 4 KB together, or what the slot held
 *   is not dismissed after 5 seconds.
 *
 * An end that is called while ActivityKit works on this show does not stop it: answer DONE when it
 * lands, and Rust ends it again. With no answer in 10 seconds the show has failed for the app. The
 * completion is still needed: a DONE that comes later has Rust end what it posted, if its live update
 * is over. A show that ActivityKit never returns from is never answered, and the shows behind it wait
 * until an end of their slot answers them REMOVED: nothing of them is on screen. Rust calls no further
 * show while 16 are unanswered. */
void framebind_live_activity_show(uint32_t slot, bool is_first,
                                  const FramebindLiveContent *FRAMEBIND_LIVE_NONNULL content,
                                  uint64_t call,
                                  FRAMEBIND_LIVE_SENDABLE framebind_live_completion
                                      FRAMEBIND_LIVE_NONNULL completion);

/* Ends every activity of slot, 0 to 3, with the dismissal policy .immediate: also one that an
 * earlier run of the app started, so an activity's attributes hold its slot, and also one that is in
 * the state ended, which can still be on the Lock Screen.
 *
 * It starts at once (ORDER, above). With holds_app it holds a background task
 * (UIApplication.beginBackgroundTask) from the call to the completion: an app that locks as it leaves
 * the screen is suspended soon after. Rust passes false for 10 seconds after the system took such a
 * task back: one that begins then is never told of its end, and the system kills the app for it.
 * One that begins with less than 10 seconds of the app's time left is let go at once.
 * The answer ends the waiting and not the asking: an activity that is found later is asked to end too.
 *
 * DONE: each of them is in the state dismissed, or there was none. Always before iOS 16.2.
 *   An app that is not built for activities any more can have some of its older version, so its ends
 *   look all the same.
 * FAILED: one is not dismissed 5 seconds after the call, or the list of activities was not read by
 *   then.
 * OUT_OF_TIME: as FAILED, since the system took the background task back.
 *
 * What DONE proves. An activity that this process started, or that ActivityKit listed once, counts
 * until it is dismissed, whatever the list says later. For one of an earlier run there is only the
 * list, and ActivityKit gives an empty one both when there is none and when it cannot read them. An
 * empty list is therefore read again for 1 second, once in a process, before it counts as none: the
 * first end of a run with nothing to end takes that long. An activity that ActivityKit never lists
 * stays unknown, and the end is DONE.
 *
 * On FAILED and OUT_OF_TIME, and with no answer in 10 seconds, Rust calls it again by itself, after 1
 * second at first and at most a minute later, until it answers DONE or the app closes. A later answer
 * of the call that got none does nothing. */
void framebind_live_activity_end_slot(uint32_t slot, bool holds_app, uint64_t call,
                                      FRAMEBIND_LIVE_SENDABLE framebind_live_completion
                                          FRAMEBIND_LIVE_NONNULL completion);

/* Ends every activity of these attributes, those of an earlier run of the app included, all at the
 * same time: one that hangs holds up no other. The rest is as for end. Rust calls it at the app's
 * lock and sign-out, at its close, also while another function has not answered, and once before
 * the first call of a run. */
void framebind_live_activity_end_every(bool holds_app, uint64_t call,
                                       FRAMEBIND_LIVE_SENDABLE framebind_live_completion
                                           FRAMEBIND_LIVE_NONNULL completion);

/* Opens the app's page in Settings (UIApplication.openSettingsURLString) from a task on the main
 * actor. It answers nothing: Rust tells the app that the page opens. */
void framebind_live_activity_open_settings(void);

#ifdef __cplusplus
}
#endif

#endif
