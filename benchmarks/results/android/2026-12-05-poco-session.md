# The island's look, the background wipe and a first look at Live Updates: Poco X8 Pro, 2026-12-05

A phone session, cable in. Thermal status 0 throughout. The look was judged by eye; the rest was read from `dumpsys` and the event log. Device: Poco X8 Pro, Android 16, SDK 36 (`sdk_full` 36.0), HyperOS 3.0.

Builds: the gallery's release build of `7d32701e` (Live Updates task 5), plain and with `--allow-screenshots`; two test builds of the island made from `7d32701e` in a scratch copy and never committed (X: `SHAPE_FADE_PROGRESS` 0.1 to 0.35; Y: X plus `ISLAND_STIFFNESS` 100 to 60, `CONTENT_IN_MS` 150 to 200, `CONTENT_OUT_MS` 90 to 150); the Compose twin's release build with the Live update page of Live Updates task 7, as built in the working tree on 2026-12-05 (not yet reviewed or committed). The gallery was started with `am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER`: started without the launcher category, a later tap on its icon stacked a new activity on the task (three in one task, each opening on Home), which looked like a lost page and was not one.

## The island dialog (plan `2026-12-03-island-dialog`, task 8's open look)

- **Place:** the pill starts below the camera, just above the page's top bar: where the design puts it (8 dp below the safe area's top; aligning with the cutout is a non-goal, design §5.1). The maintainer chose to keep it there.
- **Bounce:** good. **Dark mode:** fine. Light mode and reduce motion were not looked at.
- **The motion looked abrupt at its start and end:** not dropped frames. SurfaceFlinger's present times for the gallery's layer over one open and one close (`dumpsys SurfaceFlinger --latency`, 128 frames): every interval 8.1 to 8.5 ms at 120 Hz, the one long gap the rest between the open and the close. The cause read from the code: the shape's fill and shadow fade in over the first 10% of its travel (`SHAPE_FADE_PROGRESS`), which the spring covers in about 45 ms, so the pill appears and vanishes almost at once.
- **The two test builds:** the maintainer found both X (the pill fades over 35% of the travel) and Y (that fade, a softer spring that first reaches the card after about 0.42 s instead of 0.33 s, and slower content fades) good, and decided (2026-12-05): an app sets the island's spring with a free value, `Dialog::island_spring(SpringConfig)` (name approved); the default is Y (stiffness 60, damping ratio 0.7, content 200 ms in and 150 ms out); both have the fade over 35%. Not built yet.

## The background wipe (part S task 8, `70242b7d`)

- **Home and back, lock and unlock** on the Fields page with typed letters (the plain release build): the page came back whole each time, with the letters, the text and the icons.
- **Memory in the background:** the event log's `am_pss` for the gallery read 76.1 MB on screen and 37.0 MB after 60 s in the background.
- **The app-switcher preview** (the `--allow-screenshots` build, the Fields page's password field): with the field hidden the preview showed dots; with it revealed the preview showed the letters. Android takes the preview as the window leaves the screen, before `onStop`, and the host draws its masked frame (which re-masks a revealed secret) at `onStop`, so the preview holds the frame before it. A build without `--allow-screenshots` sets `FLAG_SECURE`, which blanks the preview; that was not looked at in this session. The maintainer decided to record the limit in the docs only (2026-12-05).

## Live Updates, a first look (design §11.3; not the whole of plan task 9)

1. **The build:** above.
2. **Promotion:** the gallery's live update was posted with `ONGOING_EVENT|ONLY_ALERT_ONCE|LOCAL_ONLY|PROMOTED_ONGOING`, `android.requestPromotedOngoing` true, a chip text of four characters (the progress was 100) and a 2-minute timeout. The maintainer saw it in the status chip and in the Super Island.
3. **The lock screen** (each mode's visibility read from `dumpsys notification`, the gallery's record only):
   - `Hidden`: `vis=-1` (secret). Nothing on the lock screen, the island included: HyperOS honours it while locked (design risk R3).
   - `ShownUnlessUserHidesContent { public_title: "Sample public title" }`: `vis=0` (private). With the phone's "show all content" setting (`lock_screen_allow_private_notifications` 1) the lock screen showed the full text; with it set to 0 for the check (and set back to 1 after), only "Sample public title".
   - `Shown`: `vis=1` (public), read on a step after the picker changed.
   - The picker's buttons show nothing on screen: `Button::selected` tells accessibility only ("It changes nothing on screen"), so the maintainer read the picker as broken. Android received each mode.
4. Not run: the channel at low importance, the always-on display, dismissal, demotion in settings, `open_promotion_settings`, a refused permission and the timeout after the process ends.
6. **The background check:**
   - **The gallery:** a journey with "Advance every second" on, then Home: the progress stayed at 40 for 80 s (process state 15, cached, alive), and the notification was gone after 2 minutes, its timeout after the last step. The card's auto advance runs on a `ticker`, which sleeps until a frame, and the host draws no frame in the background (D-SEC-10), so it stops when the app leaves the screen.
   - **The Compose twin:** the same journey; the activity paused, and the event log shows a post about every second after it for 8 s, until the journey's end. Its auto advance runs on its own worker thread.
   - So on this phone Android lets an app keep posting for at least the length of a journey in the background, and the gallery's card cannot: the stop is the framework's, not Android's.
- The twin's Live update page opens only through `--es open live-update`; its start screen has no button for it, so after leaving it a user cannot return by hand.

## Values changed and restored

Recorded: the renderer property, `debug.framebind.frame_stats` and `debug.vulkan.layers` empty; brightness automatic; screen timeout 600,000 ms; rotation locked at 0; airplane mode off; animation scales 1.0; battery saver off; stay awake off; lock-screen notifications on with all content; night mode yes; thermal status 0; battery 76%. Changed: the installed gallery (yesterday's build, then the builds above), the Compose twin (yesterday's build, then the task 7 build), the renderer property (`report=1` for the frame check, then cleared), `lock_screen_allow_private_notifications` (0 for the public-title check, then 1), the notification permission of the gallery and the twin (granted in the session, then revoked with its user flags cleared). Read back: every recorded setting as before; installed are the gallery's plain release build of `7d32701e` and the twin's task 7 build; neither app running and no notification of either left; battery 80%.
