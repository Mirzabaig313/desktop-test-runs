# The Live Updates plugin's Live Activity on Firebase Test Lab iPhones, 2026-12-25 and 2026-12-26

What the plugin's Live Activity shows on a real iPhone, and whether an end takes it off the screen (design, sections 7.2 and 7.4). Built, not measured: the times below are single observations, not a benchmark. How it runs: [benchmarks/README.md](../../README.md#a-live-activity-on-a-firebase-test-lab-iphone).

| Run | App | Phone | Outcome |
| --- | --- | --- | --- |
| 1 | The lab app over the plugin's own Swift files | iPhone 16 Pro, iOS 18.3 | 14 tests passed, 3 failed by the test's own steps |
| 2 | The same | iPhone SE (third generation), iOS 26.3 | 15 passed, 2 failed by the test's own steps |
| 3 | The release gallery (`build-apple.sh ipa --release`, LLVM) | iPhone 16 Pro, iOS 18.3 | The default lock choice passed. The test did not reach the rest of the card's buttons |
| 4, on 12-26 | The same gallery, the test corrected | iPhone SE, iOS 26.3 | 5 of 5 passed |
| 5, on 12-26 | The same | iPhone 16 Pro, iOS 18.3 | 5 of 5 passed |
| 6, on 12-26 | The lab app, five tests | iPhone 16 Pro, iOS 18.3 | 5 of 5 passed. The run asked for Arabic; the phone stayed in English |

"On screen" means in the home screen's element tree, with Notification Center or the Dynamic Island open on an **unlocked** phone. The query that has to miss a text after an end found the same text before it.

## An end

| Case | iPhone 16 Pro, 18.3 | iPhone SE, 26.3 |
| --- | --- | --- |
| `end_all` with Notification Center open, 3 times: `dismissed` and the answer DONE | 13, 21 and 16 ms after the call | 21, 18 and 16 ms |
| The same: the texts gone from Notification Center, seen by the test | 0.11 to 0.17 s after its signal | 0.15 to 0.38 s |
| ActivityKit's own `.immediate` end, with nobody on the state's stream | `activityState` reads `dismissed` after 12 ms | 12 ms |
| ActivityKit's default end: the state, and the list | `ended`, still listed 5 s later | the same |
| `end_all` of such an ended activity, in the same run | `dismissed`, gone | the same |
| `end_all` of such an ended activity, after a kill | `dismissed`, gone | DONE, gone |
| An end during a first show | the show answers REMOVED, nothing on screen | the same |
| 10 first shows, each with an `end_all` 0 to 45 ms behind it | nothing left | nothing left |
| Two activities in one slot, `end` of the slot | both gone | both gone |
| 40 shows and 40 ends in turn | 80 of 80 DONE, 13.7 s | 80 of 80 DONE, 10.7 s |
| `end_all` as the app leaves the screen, with no background task but the plugin's, the app started from its icon | DONE after 14 ms, gone | not reached |
| `end_all` with 0.99 s of background time left, 3 s after the lab app's own background task had expired | DONE after 20 ms, gone | not reached |
| The gallery at `Shown`: "End all", then Home at once | title, text, chip and bar gone, the card says "ended" | the same |
| The gallery: leaving the page with a countdown on screen | gone | gone |

## `end_all` as the first call after a kill

Two activities were on screen, the app was killed, the text was still in Notification Center, and the app was started again.

| When it is called | 16 Pro: DONE after | SE: DONE after | Left on screen or listed |
| --- | --- | --- | --- |
| Before `UIApplicationMain`, 0 ms into the process | 42 and 37 ms | 47 and 43 ms | nothing |
| In `didFinishLaunching`, about 0.1 s in | 38 and 38 ms | 44 and 37 ms | nothing |
| 5 s later | 63 ms | 51 ms | nothing |

**The list was complete at its first read in all four of these starts that watched it.** It held both activities at that read, 18 and 20 ms after the process started where `end_all` came before `UIApplicationMain`. No read gave an empty list while an activity was on screen. The second read, about 25 ms later, had none.

**An empty list is believed after 1 s (`emptyListProof`). What all runs say about it:**

| Starts after a kill, with an activity on screen | Starts | The first read |
| --- | --- | --- |
| `end_all` at the start, the list watched beside it | 5 | held every activity, in all 5 |
| `end_all` at the start or 5 s later, not watched (in one, the watcher's own first read came after the end) | 7 | not seen. DONE came within 63 ms, before a second read (100 ms) and long before an empty list is believed, and nothing was left: the first read held them all |
| A plain read 1.5 s after the start | 17 | held the activity, in all 17 |

No read was empty while an activity was on screen. That is 10 starts with a read in the first 0.15 s, 2 at 5 s and 17 at 1.5 s, on two phones that were idle and charging, with an app the test had just stopped. With no failure in 10 early reads, a rate of up to about 1 in 4 is still possible. No start came after a restart of the phone, under load or with little memory.

**The gallery, killed at `Shown` and started again, on both phones:** the title and the text were still in Notification Center while the new run had made no plugin call. After its first call ("Check access") they were gone; the test looked 5 s later.

## What each lock screen choice shows

The lab app passes what the plugin's Rust half passes for each choice. In the gallery the default, the public title and `Shown` went through the Rust half itself, on both phones.

| Choice | Notification Center | Compact and expanded Dynamic Island (16 Pro) |
| --- | --- | --- |
| `Hidden` (the default) | the title and the bar; no text, chip or countdown. Both phones, lab app and gallery | the same |
| Public form with a title | the public title alone. Both phones, lab app and gallery | title, text, chip, bar |
| Public form without one | the app's name alone, both phones | title, text, chip, bar |
| `Shown` | title, text, chip, bar. Both phones, lab app and gallery | the same |

- An update in place reached Notification Center at `Hidden` and `Shown` (the bar from 40 % to 70 %; in the gallery, at `Hidden`, from 0 % to 10 %, on both phones). After an update the public forms still showed no other text and no bar.
- The countdown and the journey's bar are drawn, on both phones, in the lab app and the gallery. The gallery's journey has white points: they show on the iPhone SE's dark card and cannot be seen on the 16 Pro's white one, where they look like gaps in the bar. Since then each point has a thin outline, which a test that draws the bar on a light and a dark card checks; no phone has shown it.
- The minimal view (16 Pro, beside the probe's activity): the app's icon and no progress in the public form; the ring at 40 % at `Hidden`. Its element carries the title as its name at `Hidden`.
- The iPhone SE showed nothing on the home screen 1.5 s after a show.
- The gallery's app icon is drawn in the expanded view, so the extension reads it from the app's bundle.
- `_NSExtensionMain` starts the extension on iOS 26.3: its views are drawn.

## The time after which content is stale

A show with a stale time of 15 s, and the app killed. On both phones the system planned to mark it stale 120 s after the show, not 15 (`liveactivitiesd`'s own log line). On the iPhone SE the texts were gone from Notification Center 121 s after the show, and the app's name stood there alone. On the 16 Pro they left the element tree 120 s after the show. Its picture was taken in the middle of the system's fade: the app's name, and behind it the old text and chip, very faint. No later picture of Notification Center was taken there; the closed island had the icon alone.

## Other answers

- **An activity the user swipes away** (both phones): it leaves the list, and the next show answers REMOVED.
- **`update` and `end` hold their thread** for the whole call, on both phones: 4 ms for an update, 20 and 26 ms for an end. They hold the plugin's queue, not Swift's shared threads.
- **`activity.content` right after an update** is the old content; 100 ms later it was the new one (iPhone SE).
- **The first show of a run takes about 1.1 s** on both phones, of which 1 s is the plugin's wait before it believes an empty list.
- No text of a live update was in the system log of any of the six runs.

## Not checked

- **A locked phone, StandBy, and the Dynamic Island on a locked phone:** a UI test cannot lock an iPhone. Notification Center draws the Lock Screen's view, but what a locked phone hides or adds takes a person.
- **Right to left.** Run 6 asked Test Lab for Arabic (`locale=ar`) and passed, but its pictures are in English and run from left to right.
- **The background cases on the iPhone SE:** `end_all` as the app leaves the screen, and with little background time.
- **The largest text size:** a system setting of a shared phone, left alone.
- **The first read of the list** after a restart of the phone, under load, or with little memory.
