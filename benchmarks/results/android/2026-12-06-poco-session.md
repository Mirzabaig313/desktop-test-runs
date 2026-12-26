# Part S's phone steps, the darkened dim's look, the island in light mode and Live Updates: Poco X8 Pro, 2026-12-06

A phone session. The look was judged by eye; the rest was read from `dumpsys` and `aapt2`. Device: Poco X8 Pro (`klee`, MediaTek MT6899), HyperOS 3.0, Android 16, SDK 36.0, Android 16.

Builds: the gallery's release build of the tree of `5d47402e` (`FLAG_SECURE` on, so no screenshots of it), and the Compose twin's release build of `b4179a49`. The raw notes (the settings before and after, the build properties, `dumpsys alarm` after the clipboard clear) are kept outside the repository.

## Part S (plan `2026-11-19-m25-s-security-hardening`)

| Task | What was checked | Result |
| --- | --- | --- |
| 15, locked pages | The host's start line | `memlock_kib=64`, AOSP's default |
| 15, locked pages | Locking a secret buffer (`locked_memory()`) | Not read: the Fields page has no `locked_memory()` line |
| 14, `memtagMode` | The release APK's manifest (`aapt2 dump xmltree`) | `android:memtagMode` = 1 (async) |
| 14, `memtagMode` | `dumpsys package` | Shows nothing about memtag |
| 14, `memtagMode` | The phone's MTE state | None: `arm64.memtag.bootctl` is none and `ro.arm64.memtag.bootctl_supported` is empty. MTE is not running on this phone, so the mode's effect is not seen |
| 12, clipboard clear | A password (a test string) copied from the Fields page | The phone's keyboard showed the copy as dots: it reads the sensitive flag |
| 12, clipboard clear | `dumpsys alarm` 59 s after the copy | Lists `*alarm*:dev.framebind.host.CLEAR_CLIPBOARD` (type ELAPSED, not a wakeup, window 45 s) |
| 12, clipboard clear | The alarm's removal history | `alarm_cancelled` 60 s after the copy: with the app in front, the framework cleared the clipboard itself and cancelled its backup alarm |
| 12, clipboard clear | Pasting into the Note field afterwards | Pasted nothing |
| 12, clipboard clear | The keyboard's own clipboard history | **It kept the entry, and tapping it pasted the test string.** The clear reaches the system clipboard only, not a keyboard's or clipboard manager's own history. |

## F4, the darkened dim (plan `2026-12-04-dim-without-blending`, task 7)

| Check | Result |
| --- | --- |
| Light mode: S7 pushed and popped in the gallery and in the Compose twin | The darkening and the text page's light grey background (the theme background, `Rgba(247, 247, 250)`) look the same in both. By eye the Compose twin looked slightly smoother |
| Dark mode | The darkening is hard to see: the feed is nearly black |
| An emoji on a darkened page | Not checked: no gallery page pushes over a page that shows a colour emoji (the Text page has emoji, and nothing is pushed over it) |

## The island dialog, S9 (plan `2026-12-03-island-dialog`)

| Check | Result |
| --- | --- |
| Light mode | The pill, the card, its shadow and the text look right |
| Reduce motion (animator duration scale 0) | No bounce; the dialog fades in and out |

## Live Updates, task 9 (design §11.3; plan `2026-12-03-live-updates-plugin`)

| Item | Result |
| --- | --- |
| 1, the build | The builds above |
| 2, promotion | The first show's answer is "promotion requested", the second's (after Advance) "promoted", access "shown"; the record carries `PROMOTED_ONGOING` at importance 4 |
| 3, the lock screen | Done on 2026-12-05 (`2026-12-05-poco-session.md`) |
| 4, the channel at low importance | HyperOS's per-channel switches ("Floating notifications" and "Sound") leave the channel's Android importance at 4 (`dumpsys notification`), and its settings offer no "low". With both off, the status chip and the Super Island still show the live update. The maintainer restored both switches |
| 5, dismissal | Swiped away from the shade, it goes and the card reads "removed" |
| 5, `open_promotion_settings` | The card's "Promotion settings" button opens a system settings page. With the gallery's promotion switch off there, the Super Island goes and the status chip stays, static |
| 5, a refused permission | With `POST_NOTIFICATIONS` revoked, Start asks; "Don't allow" leaves the card at "refused" and posts nothing |
| 5, the timeout | The live update is removed about 2 minutes after its last post (seen twice: 121 s and 122 s after the `am kill` attempt) |
| 5, the timeout after a killed process | Not tested: `am kill` did not kill the gallery after Home (the same pid before and after: a process that just left the front with a promoted notification is not cached, and a release build cannot be killed another way without root) |
| 5, a tap on the notification | Opens the gallery's Live update card |
| 6, the background check (after the fix of 2026-12-05) | With "Advance every second" on and the app at Home, the bar kept moving to the end (the maintainer watched; the record read progress 100 about 70 s later) and the notification stayed |

## Not run, and open

- **An emoji on a darkened page:** no gallery page pushes over a colour emoji.
- **The timeout after a killed process:** `am kill` did not kill the gallery, and a release build cannot be killed another way without root.
- **Screenshots** of the shade, the chip, the island and the lock screen for both apps (Live Updates task 9's first step): not taken. The gallery's release build has `FLAG_SECURE`.
- **The Compose twin's live update:** its notification permission is off on this phone, so the twin's live update was not shown in this session.
- **F4's smoothness, an open defect (rule 17):** by eye the Compose twin looked slightly smoother on the Poco. On 2026-12-05 the first frame of a push came late on this phone in 9 of 20 bursts. The Test Lab Pixel 8 reads the transition level per cycle (`2026-12-06-pixel8-probe11-cycle.md`); the Poco's feel has no measure.
- **Locking a secret buffer on the phone:** `locked_memory()` is not read.
- **Part S task 14 on an MTE phone:** not run; this phone has no MTE.

## Values changed and restored

Recorded before and read back after: dark mode (night mode yes), the three animation scales (1.0), the screen timeout (600,000 ms), the font scale (0.9), the renderer property (empty), stay-awake (0), the gallery's notification permission and its flags, the promotion app-op (`POST_PROMOTED_NOTIFICATIONS` granted), and the channel's importance (4). Every value read back equal to its record. The "Don't allow" had added `USER_FIXED` to the notification permission, which was cleared. The maintainer restored the floating and sound switches.
