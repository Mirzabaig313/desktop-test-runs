# Security

What Framebind does to protect secrets that an app shows or holds, each protection's default, how an app turns it off, and what Framebind cannot protect. It describes the framework, not an app built on it.

Framebind has hosts for Android (API 30 or later), the iPhone (iOS 16.0), the Mac (macOS 14.0), Linux on Wayland and Windows (10, version 1809). The text below is about the Android host unless it names another.

The framework has no encryption functions and no key storage of its own: the [secure store plugin](#the-secure-store) keeps small secrets with what each system offers. It limits how long the text of a secret stays in memory and on screen, and who else can reach it. Your app keeps its own keys and crypto.

### What each system has

By default, in version 0.1.0.

| Protection | Android | iPhone | Mac | Linux (Wayland) | Windows |
| --- | --- | --- | --- | --- | --- |
| Freed memory is zeroed | yes | yes | yes | yes | yes |
| Secrets are masked, and masked again when the app leaves | yes | yes | yes: minimised or wholly covered | yes: minimised or hidden, where the desktop says so, and a locked session | yes: minimised, and a locked session |
| Laid-out text is wiped then | yes | yes | yes | yes | yes |
| A copied secret leaves the clipboard after 60 s | yes, with limits (Android 13 and later; older versions refuse the copy) | yes (refused for an iPhone app on a Mac) | not copied at all | yes, but on GNOME it is [not copied at all](#the-clipboard-on-linux) | yes, with limits |
| Screenshots and recordings leave the app out | yes | no; secrets are [hidden in a recording](#screen-capture-on-apple-platforms) | no | **no** | asked of Windows |
| Secret buffers stay out of swap | yes, up to a bound | yes, up to a bound | yes, up to a bound | [yes, up to a bound](#on-linux-and-windows) | [yes, up to a bound](#on-linux-and-windows) |
| The host keeps the app's memory out of crash dumps | no | no | no | [yes, in a release](#crashes-on-linux-and-windows) | [the heap](#crashes-on-linux-and-windows) |
| Taps through another app's window are dropped | yes | no such windows | no | **no** | no |

What not to count on is at the end of [What the framework cannot protect](#what-the-framework-cannot-protect).

## Threat model

Three attackers are in scope.

1. **Another app on the same phone:** an overlay that misleads taps, a clipboard reader, an accessibility service or a keyboard.
2. **A person holding the unlocked phone for a moment.** They can paste the clipboard, read a clip preview or a keyboard's clipboard history, or look at the app switcher.
3. **Someone with a copy of the app's memory:** a memory image, a crash report, a bug report, or swap on a phone that swaps to storage. The copy is taken at one moment, so what matters is what is in memory then and how long it stayed.

Out of scope:

- A rooted phone or a compromised system while the app runs. It reads live memory at any time. Wiping shortens how long data is there; it does not stop a reader who is already inside.
- A malicious keyboard, and copies held by other processes (system services, the keyboard, an accessibility service).
- The network and the server. They belong to the app.

## What the framework does

Each section names the default and how an app turns the protection off. "No switch" means the framework offers none.

### Freed memory is zeroed

The `app!` line of every platform installs an allocator that overwrites every block it frees, and never grows a block in place, so a resize leaves no old copy. This also covers copies the framework does not know about, such as buffers inside the accessibility library or the text shaper.

- **Default:** on. `app!(config)` installs it.
- **Your own allocator:** `app!(config, allocator: MyAlloc = MyAlloc::new())` keeps the zeroing over it.
- **Turn off:** `app!(config, zero_on_free = off)`. The host logs `zero_on_free=off` at start. On Android the Gradle plugin refuses the build unless `framebind-app.properties` holds `security.off.zero-on-free = <reason>`. A Linux or Windows app does not compile without `security.off.zero-on-free = "<reason>"` in its `framebind-app.toml`. An iPhone or Mac app needs no reason.
- **Cost:** each free writes zeros over its block. Settled memory is about 1.1 MB higher.
- **Not covered:** blocks that are never freed (leaked, or held when the process is killed); copies on the stack and in registers; memory mapped outside the allocator; memory that C code takes from `malloc` and frees itself (GPU driver, system libraries); the Java heap and graphics memory; old pages that the kernel leaves behind when it moves, swaps or joins pages, which root or a memory image can read; on Android, the inline bytes of a `thread_local!` value. Keep a secret in a heap buffer it owns, or zero it in its `Drop`.

### Secret fields

A field built with `secret_field`, and any `text_field` over a buffer made with `EditBuffer::new_secret`, shows one bullet per character. The eye button of a secret field shows it. The `EditBuffer` zeroes its bytes when they are replaced or dropped. One rule, `InputKind::holds_secret`, decides what is secret (the field's kind or its buffer), and the screen, keyboard, accessibility tree and text layout follow it. A buffer that turns secret after its field is built is masked from then on, with no eye. A plain buffer under a secret field turns secret at the field's first focus or edit.

- **Keyboard:** the host asks for a password keyboard, no suggestions and no personalised learning. A keyboard may ignore this.
- **Input methods on Windows and Linux:** a secret field has none, masked or revealed. So text that only an input method can write, such as Chinese, Japanese or Korean, cannot be typed into it. The keyboard layout types, with its dead keys, so `é` and `ñ` work where the layout has them. On Windows the host takes the input method from the window while the field and the window have the focus, gives it back afterwards, and changes neither the person's choice of it nor its mode. An input method that watches keys with a hook of its own is not stopped.
- **Re-mask:** a revealed secret is masked again when the focus leaves the field, at a press outside it, and when the app goes to the background.
- **Cut:** a secret field offers no Cut.
- **Secure Event Input:** on the Mac it is on while a secret field has the focus and the app is active, so that no other process's event tap sees the keys.
- **Under glass:** a see-through surface (`Visual::glass`) whose blur or lens could reach a secret painted under it draws its opaque fallback in that frame. Covered by itself: a secret field with everything in it, and sensitive text (`TextStyle::sensitive`, `Text::sensitive`), on a canvas too. Mark the rest with `BuildCx::mark_secret`: a code drawn as shapes, a picture, a copy of a secret in plain text. The framework cannot tell that these are secrets. A marked picture is checked twice, by the paint walk and the renderer; an unmarked one by neither. Past 16 secrets in one frame every later glass surface is solid. A surface that the app fades with `Visual::opacity` lets what is under it show, a secret too.
- **Edit filter:** an `EditFilter` sees the characters of an insertion one at a time, by value, and keeps none. The keyboard's text is filtered in place, and for a secret field the whole block it was in is wiped after the edit, filtered characters included. A paste is copied only when the filter refuses one of its characters, and the copy is wiped, after a panic too. `TextField::accept` hands your closure each character by value: keep none.
- **Default:** on for every secret field.
- **Turn off:** no switch for masking or wiping. `TextField::allow_copy(false)` removes Copy and Cut from any field, a revealed secret included.

**A plain field that allows no copy is no secret field. Use `secret_field` for a secret.** Android's keyboard and the iPhone's and Mac's text systems read its text, as they need the text around the caret. On Windows an input method reads bullets except for what it wrote in the running composition, and gets one box for the whole text, so it learns the length and width. On Linux it gets no text, only where the caret is. A Windows input method is a library in your app's process: these rules hold for one that asks, not for one that reads the memory.

### Text layouts of secret text

The laid-out form of a secret (glyph ids, positions, caret stops) is overwritten when it drops. A text is laid out sensitive when its style says so (`TextStyle::sensitive`, off unless set) or when it belongs to a secret input or buffer. Other text, such as a message, stays cacheable: dropping its layout wipes nothing. The paragraph cache wipes any paragraph it drops, and the wipe below and the zeroing allocator cover the rest.

- **Turn off:** no switch. A layout that is not sensitive does not wipe on drop.

### One wipe for lock, sign-out and the background

`wipe_sensitive()` (or `App::wipe_sensitive`) clears the laid-out text, both glyph atlases, the accessibility copies, the editors' painted layouts, waiting announcements, the recycled scene and the [image cache](#pictures-in-the-image-cache), and asks for a [renderer purge](#the-renderer-purge).

- **Lock and sign-out:** the framework does not lock by itself. Call `wipe_sensitive()` when your app locks or signs out, and replace the old screen with the lock screen in the same change. The wipe runs after the call that asked for it, so that move happens first, and a panic of that call, or of an effect it wakes, does not stop it. The purge waits for the lock screen's frame, though, and after a panic the host may not draw until the next touch or change. `wipe_sensitive()` does not re-mask a revealed field.
- **The background:** every host masks revealed secrets in one last frame, then wipes the text, takes the pictures off the GPU, gives accessibility an empty tree, purges the renderer, and draws nothing until the app returns. A panic of app code on the way, in your auto-lock for example, skips none of this. The first frame after the return lays out and draws every text again. On Android the background is `onStop`.
- **Default:** the background wipe is on.
- **Turn off:** `AppConfig::keep_text_in_background()` removes the background's text wipe and frame block. The masked frame is still drawn, the pictures still leave the GPU, and a wipe your app asks for still runs.
- **Not covered:** your app's own state (signals and buffers) and what it keeps in screens left in the tree.

**Linux and Windows** follow the same steps. On Linux the app is in the background while the compositor says the window is suspended, and while the session is locked. On Windows it is while the window is minimised or the session locked; if Windows refuses to report locks, a lock does not mask the app, and the log says `warning=SessionNotification`. On both, `AppConfig::mask_on_focus_loss()` adds a window that lost the focus (on Linux the keyboard's).

On Linux:

- **Not every desktop says so.** A compositor with `xdg_wm_base` below version 6 never calls a window suspended. A lock is known from `systemd-logind` and from the screen savers of KDE's and GNOME's names; a locker that tells none of them is not noticed, nor one in a sandbox that hides them from the app.
- **A lost bus** is tried again after 1 s, then after pauses that double up to a minute, and the host then reads whether the session is locked. It logs `dbus_error=SystemBusLost` or `dbus_error=SessionBusLost` once. When it had `systemd-logind` and is without it for more than 5 s, the app is masked as at a lock. A program that keeps ending the connection, or floods it, can keep the host from hearing a lock for as long as it does, up to that mask.
- **The end of a lock** comes from the same signals, or from the first key, click or touch in the window, since a lock screen takes them all.
- **A task switcher or overview** shows the last frame it got. The masked one is sent at once, unless the frame before it is still on its way (a window hidden within the refresh that draws it). Then the last frame stays until the desktop shows the window again.
- **Older frames in graphics memory** of a hidden window stay until the app draws again.
- **A window hidden in the middle of a wipe** that your app asked for can hold the graphics driver in its call until the window is shown. The app cannot close meanwhile; a first `SIGTERM` waits too, and a second one ends it.

### Pictures in the image cache

Every picture is treated as user content. The encoded bytes of a decode job are wiped when the decode ends, on the `framebind-image` thread. Decoded pixels move into the renderer's create step without a copy and are wiped when it drops. An entry's key (path or loader key) and kept bytes are wiped when the entry drops: the frame after your last handle drops, at an eviction, on a lock and on `App::release_pictures`. A decode result that arrives after a release is wiped.

- **Lock and sign-out:** `wipe_sensitive()` cancels running decodes, drops waiting and late results, queues the release of every picture for the purge, and drops every entry, whatever the switch below says.
- **The background:** every picture leaves the GPU and every entry drops with its key and pixels, also with `keep_text_in_background()`.
- **Default:** no encoded bytes are kept.
- **Turn off:** `AppConfig::keep_pictures_in_background()` keeps the encoded bytes (asset, file or loader) of the pictures drawn in the last two frames, at most `MAX_KEPT_ENCODED_BYTES`, so they decode again without a read. A lock drops them anyway, and so does memory pressure (`App::clear_text_caches`).
- **Not covered:** your own image handles and the paths, keys and bytes they hold, the platform decoder's buffers, and the GPU driver's memory after a free.

**A hostile picture file.** A memory-safety bug inside a system's decoder is not covered: it runs in your app's process.

- **Android** decodes with `AImageDecoder`. The header's sides are checked against `MAX_SOURCE_SIDE_PX` and `MAX_SOURCE_PIXELS` before a pixel buffer is made, the buffer holds at most `MAX_DECODED_IMAGE_BYTES`, a truncated or damaged picture is refused whole, and a refused or cancelled decode wipes the buffer.
- **iPhone and Mac** decode with ImageIO. First the container is walked: a length past the file's end or a missing end marker refuses it, because ImageIO reports a cut file as complete. Only PNG, JPEG, GIF, WebP, the HEIF family and BMP reach ImageIO, and the type it reports must fit the format walked, which also refuses HEIF image sequences. The same size caps apply before a pixel is decoded, and every ImageIO and Core Graphics object is released on every path.
  - The walk checks the container only. A HEIF whose last box is an `mdat` of size 0 passes as it is, and so does a crafted file whose chunks are whole, such as a PNG with cut data and a fixed length and CRC.
  - ImageIO's own memory can approach `MAX_SOURCE_PIXELS` × 4 bytes (about 432 MB). A call into it cannot be cancelled. The fuzz target `image_io` gets coverage from the Rust code only.
- **Linux and Windows** decode with Rust libraries (PNG, JPEG, WebP, GIF).

### The renderer purge

Glyph pixels pass through the renderer's staging buffers and sit in GPU atlases (on Metal the processor writes them straight into the atlases, without a staging buffer); glyph positions and colours sit in the instance ring and the last scenes; picture pixels pass through staging into a texture. The purge presents the masked frame into the other swapchain images (at most two), waits for the GPU, and overwrites the instance ring, the staging bytes and the scenes. Staging bytes are also overwritten at their next use and when the swapchain is rebuilt. Atlases, and on Vulkan and Metal picture textures, are cleared before they are freed. On Metal the processor zeroes the atlases, also when no frame of the purge reaches the screen, as with a hidden window.

**On Metal nothing is freed on a clear that is not known to have run.** The processor zeroes the glyph atlases and the staging and instance buffers itself, once the frames that read them have ended. That needs no work of the GPU, so an iPhone in the background allows it. A texture that held pictures, a glass surface's backdrop or the drawn frame is freed only once the command buffer that cleared it has ended without an error. A renderer whose drop cannot clear those (no GPU work in the background, a failed GPU, a clear over a second) keeps them for the next renderer to clear with its first frame. While a frame still runs after that second, everything it may read is kept so, the glyph atlases too. Past 512 textures that wait so (`MAX_OWED_TEXTURES`), and at the end of the process, they are leaked uncleared. On an iPhone and in Mac Catalyst the move to the background waits up to 1 s for the purge, because Apple refuses GPU work afterwards.

**Direct3D 11**, which Windows tries first, overwrites the whole instance ring, which every frame maps with [`WRITE_NO_OVERWRITE`](https://learn.microsoft.com/en-us/windows/win32/direct3d11/how-to--use-dynamic-resources), so the same memory is reached. The atlases are cleared by the frame the purge presents. **Not wiped:** pixels that Direct3D copies into its own memory on the way to a texture, and any copy of the ring the driver keeps. When the GPU does not finish within a second, the ring stays as it is.

- **Default:** on, as part of the wipe.
- **Turn off:** `keep_text_in_background()` for the background; no switch for a lock your app asks for.
- **Not covered:**
  - On Android, Linux and Windows, glyph atlases keep their pixels when no frame of the purge reaches the screen, as can happen to a hidden window, until the next frame or the end of the renderer. On Linux this holds for a lock your app asks for; in the background the clear is sent by itself.
  - On an iPhone and a Mac the glyph atlases keep their pixels only when a frame does not end in the time the purge waits (at most a second, and less near the end of an iPhone's move to the background), and, in an app that keeps its text in the background, when it locks while its window is hidden: that purge waits for the next frame.
  - Swapchain images that the presentation engine does not hand back, buffers in the compositor, and padding bytes inside a scene entry.
  - On Vulkan, after a lost device the atlases, picture textures and glass images are freed without a clear.
  - On Metal, textures of pictures, glass backdrops and drawn frames whose clear was refused stay in your process with their content until the app draws again.
  - **A driver can clear in its compression data alone** and leave the old bytes for whoever gets the memory next. By its source, Mesa's driver for AMD on Linux does. This holds for atlases, pictures and the images behind glass.

### The clipboard

A masked secret never copies. A copy of a revealed secret is marked sensitive, which on Android 13 and later keeps it out of previews. On Android 11 and 12 (API 30 to 32) the host refuses the copy, because the system honours no sensitive mark there, and the field offers no Copy.

The host clears the clip 60 s after the copy, also if the user never returns: when it cannot read the clipboard it clears blind, and an inexact alarm to the host's own receiver (not exported) covers a frozen or ended process. After a blind clear it reads the clipboard at the app's next return and clears again if the clip is still there.

- **Default:** on. A copy your app makes with `clipboard_copy(text, true)` is treated the same.
- **Turn off:** no switch. `allow_copy(false)` stops a field from copying at all, and on Apple platforms turns suggestions and Writing Tools off for it.
- **Timing:** while the phone is awake the clear runs up to 105 s after the copy. Asleep, it waits for the next wake, and Doze and standby limits can delay it.
- **A blind clear** may remove something the user copied elsewhere after the secret.
- **Some phones refuse a clear from the background** without an error (HyperOS, for example). The host clears it at the app's next return. If the app's process has ended, the clip stays: a process started by the alarm cannot check it, and a later return does not clear it. A force stop or update drops the alarm, and some phone makers keep a swiped-away app from starting for it.
- **The clear reaches the system clipboard only.** A keyboard or clipboard manager with its own history keeps its copy, and can paste the real text from it.

The other systems: the iPhone puts the clip on this device only, with a 60 s expiry. The native Mac and Mac Catalyst copy no secret. Windows asks that the copy stays out of clipboard history, cloud clipboard and monitoring programs (a monitor may ignore that) and clears it after 60 s and at exit.

#### The clipboard on Linux

A copy of a revealed secret carries `x-kde-passwordManagerHint`, and the host takes it back after 60 s and when the app ends. That works where a desktop forgets a clip that its app takes back. By their sources KDE Plasma does, and so do compositors built on wlroots or Smithay (sway, niri, COSMIC).

**GNOME does not forget.** It reads every new clip at once, whatever the mark says, and offers its own copy when the app's is gone. There, and on every desktop that may do the same, Framebind refuses to copy a revealed secret: the menu has no Copy, Ctrl+C does nothing, and the log says `limit=secret_copies` at start.

- **Default:** refused there, copied elsewhere.
- **How the host knows:** a compositor that offers server-side decorations and lacks GTK's private protocol counts as one that forgets. Any other counts as one that keeps clips. Wayfire and Phosh would forget and are refused too.
- **Allow it:** `AppConfig::accept_secret_copies_the_desktop_keeps()`. After 60 s nobody can paste the secret while the app runs, but GNOME holds its copy until the app's window has the keyboard again, when the host replaces it. If the app ends without the keyboard (closed from another window, killed, crashed), GNOME offers the secret again until something else is copied or the session ends.
- **Clipboard managers:** the mark asks KDE's Klipper to leave the clip out of its history. A manager that does not know the mark keeps the secret, perhaps on disk. One that takes clips over to keep them ends the 60 s clear, and the secret stays.

### The screen

The activity sets `FLAG_SECURE`, so Android blanks screenshots, screen recordings and the app-switcher preview, and does not show the window on displays it does not mark secure. Content capture is off, the assistant gets no structure, and autofill gets only the fields an app hints, with no values ([Autofill](#autofill)).

- **Default:** on.
- **Turn off, for local test builds:** the activity's `allowScreenshots` property. `framebind build --allow-screenshots` and `-Pframebind.allowScreenshots=true` set it where the activity reads the `ALLOW_SCREENSHOTS` build field, as in a new app and the gallery; the version name gains `-screenshots`.
- **Keep it out of a release:** `app.allow-screenshots = false` in `framebind-app.properties`, which a new app has, fails a non-debuggable build whose `ALLOW_SCREENSHOTS` field is true. **The check reads that field only:** an activity that returns true from a fixed value passes, and that release has no `FLAG_SECURE`. Without the line the build does not forbid screenshots.

### Autofill

**Never hint a master password or a vault entry.** An app that sets no hint tells Android's autofill nothing: the host fetches no autofill service, the view is marked not important for autofill, and its structure is empty.

`TextField::autofill` (or `InputConfig::with_autofill`) lets the user's autofill service, a password manager for example, fill one field. Android and the iPhone carry it out. On the Mac, Windows and Linux a hint does nothing.

On Android:

- **What a hint gives away:** once a hinted field has the focus, the service learns the app's name and, for each hinted field that can be filled now, its kind, keyboard type (a password's is the same shown or masked), place on screen and focus. It never gets a text, a length, a label or an unhinted field. It can tell when a field is typed in and when it is empty again, since its suggestions go and come back. A secret field's box is given as wide as the window. A plain field sized to its text shows about how long the text is: give it its own width.
- **What a fill can reach:** a hinted field in the foreground. A hidden, wholly faded, folded, disabled or read-only field is neither listed nor filled, nor one behind an element marked `Semantics::modal`, and this is checked again at the fill. A field scrolled out of view can be filled. In the background every fill is refused. Field ids start at a random number in each process, so a late fill from before a restart could name a field only by chance.
- **What is painted over a field does not count.** The framework's dialogs are modal and the navigator hides covered pages. If you draw your own lock or sheet, mark it modal, or hide or remove what is behind. Otherwise fills and accessibility services reach the form behind it.
- **What is checked:** the id, the length and the UTF-16 of the text. An empty text is refused, so a service cannot clear a field. `accept` and `max_chars` run. A refusal logs nothing. A fill moves no focus, presses no Enter and reveals nothing. A password hint works on a secret field only, so a filled password is in a buffer that is wiped.
- **Saving:** none. No value is reported and every session ends with a cancel.
- **Default:** no field has a hint. **Turn off:** leave the hint out.
- **Not covered:**
  - Android keeps the text of every fill in your app's process (`AutofillManager`, as Java strings) until the activity ends, and no public call clears it.
  - Android also writes it into the activity's saved state, which goes to a system process. The host removes that entry, found by its name in Android's source (`android:lastAutoFilledData`) or its class (`android.view.autofill.*`). Neither is public API: a version of Android that changes both, or moves the texts elsewhere, would send them out until the host is updated.
  - A service can put a password into the user name's field, where it shows. It has to check for itself which app it fills.
- **Hardware keys and the service's menu:** the host closes the menu at the first key typed, because an open one takes Enter, Space, Tab and the arrows. Android then drops hardware keys for about 35 ms, as a native `EditText` does. Give a field meant for a security key or barcode scanner no hint.
- **Saved state:** the host removes filled text from it. A password manager may still ask to save, and its menu may not show over a page that filters touches.

**On the iPhone** the hint becomes the keyboard's `textContentType`, for the focused field only, and AutoFill types into it as the keyboard does.

- iOS learns the hint's kind while the field has the focus. An unhinted field sets `nil`.
- The fill passes `accept` and `max_chars`, and a password hint works on a secret field only.
- **Not covered:** the string iOS hands over cannot be wiped (the shell's array and Rust's copies are).
- iOS may offer passwords for an unhinted secret field, because it is marked as secure entry. Nothing leaves the app through that.
- **iOS decides** whether it offers a saved password or a one-time code, and whether it asks to save one.

**On Windows and Linux** a password manager types as the user does, into whatever field has the focus, and the app cannot tell the difference. On Windows, text a program sends as Unicode stays text also while the user holds Ctrl. On Linux it is read as the keys sent, so a tool that types while Ctrl is held loses letters and can press a shortcut.

### Screen capture on Apple platforms

The Apple hosts have no counterpart of `FLAG_SECURE`: no public API blocks a screenshot or recording on iOS, and on the Mac `NSWindow.SharingType.none` is, in Apple's words, "a legacy constant that macOS no longer uses". A revealed secret is in a screenshot and in a Mac window capture as drawn.

**While an iPhone's screen is recorded, mirrored or shared, secrets are hidden and the rest shows.**

- **Default:** a secret field is masked and cannot be revealed until the capture ends, and stays masked after. Its bullets still tell the length. A solid shape replaces what you marked (`BuildCx::mark_secret`), sensitive text, and a secret input that your own widget draws without declaring `BuildCx::mark_self_masking`.
- **Marked and sensitive things show again when the capture ends.** If your app reveals one on demand, close it when `Env::secrets_hidden` turns true.
- **What is not marked shows:** a note's text or title, a picture, a snackbar, error text or dialog that repeats a marked value. A box as wide as its content tells the length: give it a fixed size. Mark the value, not the card around it: a menu or sheet inside a marked card is unseen and still takes touches.
- **Give each secret a copy button that needs no reveal.** The system can report a capture when there is none.
- **Choose:** `AppConfig::hide_in_capture(CaptureHiding::App)` covers the whole app, with the `captureCoverText` of your `SceneDelegate`, which VoiceOver speaks; editing ends and no key reaches the app. A capture that the app makes of itself with ReplayKit does not have the cover in it: it shows the page without its secrets. In Mac Catalyst and an iPhone app on a Mac there is no cover, and only secrets are hidden. `CaptureHiding::Nothing` hides nothing. Android and Windows ignore the setting and keep the whole window out.
- **Change it while the app runs:** the app writes `Env::hide_in_capture`, for a setting of its user. A stricter choice holds from the next frame on, also while a capture runs, with the same care as a capture that starts: under the cover until frames without the secrets were committed, an empty page in place of a lost frame, and the cover over a renderer that stopped. From the whole app to its secrets the cover goes in the same way. **`Nothing`, chosen while a capture hides something, waits until that capture has ended;** until then the secrets stay hidden, and `Env::secrets_hidden` stays true. Closing the app and opening it again does not end the wait: a capture that iOS reports before the app's first frame hides the secrets, also when the stored choice is `Nothing`. Only a `Nothing` compiled into `AppConfig::hide_in_capture` holds there. A caller who sees the screen and asks the user to switch the protection off, or somebody who holds the unlocked phone while it is recorded, sees no secret by it. This leaves two gaps, which iOS decides: a capture that it reports only after the app's first frame, and one that it reports as ended for so long that a frame is drawn. It protects the running capture only: who switches it off and then starts a new one has their secrets in it. A `secret_field` that a capture masked stays masked until the user reveals it. Any Rust code in the app can write the choice, a dependency's widget too; no call of the shell and no message of a platform half does.
- **Start strict:** the user's choice is known only once the app has read its settings. Pass the strictest choice the app offers to `AppConfig::hide_in_capture` and relax it then ([guide](guides/building-an-app.md#what-a-capture-hides)); the other way round a recording that runs at the start shows the first page.
- **How fast:** no frame made after the host hears of a capture holds a secret; up to three were handed over before. The system reports a capture once it runs, so its first moments can hold a secret: **some recordings that an app makes of itself with ReplayKit have one frame with part of a secret.** A capture started from Control Centre begins under the app-switcher cover, which stays until a page without secrets is on the display, at most 1 s. If a panic takes that frame, an empty page replaces it; if the renderer stops before drawing one, the cover stays until a new one does or the capture ends. Under that cover typing and hardware keys still reach the page, and VoiceOver reads it.
- **Not covered:** screenshots. Captures the system does not report (developers report misses, such as a recording already running at app start; no public API tells of iPhone Mirroring). VoiceOver's voice in a recording with sound, which reads a marked secret and the page under `CaptureHiding::App`. The keyboard and a plugin's sheet, which the system draws.
- **What counts as a capture** is what iOS reports as one, such as a recording by the app or from Control Centre. If iOS does not report a way of sharing the screen, the secrets stay visible in it.

**The app switcher on an iPhone is covered.** iOS keeps a picture of an app that leaves the screen, outside every wipe. An opaque window in the page's colour is over the app whenever its scene is not active: app switcher, Control Centre, system alerts and background. A return puts a fresh Metal layer in place before the cover goes.

- **Default:** on.
- **Turn off:** override `coversWhenInactive` with false in your `SceneDelegate`. Then:
  - While the app is only inactive nothing is hidden: the live card in the app switcher, or whoever looks under Control Centre, sees the page, a revealed secret included.
  - The picture iOS keeps shows the page with its texts and pictures, or an empty page.
  - The cover still goes up in the background when a secret is on the page or left it less than about 1 s before, or when the last frame was not completed. A secret field counts, masked or not, and so do sensitive and marked content. An unmarked copy of a secret is in the picture.
- **Not covered:**
  - A Mac Catalyst or native Mac window, and an iPhone app on a Mac.
  - While the app is only inactive the keyboard lies over the cover, with what was typed in a plain field among its suggestions. The kept picture has no keyboard.
  - The cover hides from the eye only: VoiceOver can still use the page while the scene is inactive. In the background the accessibility tree is dropped.
  - When the masked frame was not completed, an earlier frame, a revealed secret included, stays in the old layer under the cover until the return removes it.
  - A plugin's sheet, such as the file picker's, is covered and not dismissed.
- **Keep the cover on.** With it off, the kept picture can hold a secret that left the page just before the app did, or the last frame before a panic.

**A Mac app's window is not saved** (`isRestorable` is false, `disableSnapshotRestoration()` is called), so that macOS keeps no picture of it for the next start. What macOS writes there by itself is outside the framework's control.

**A new Metal layer can lose its last of several quick frames.** An iPhone or Mac can then keep showing an earlier picture, and nothing tells the app: the page before a lock screen or masked secret stays in sight. Framebind draws the newest picture again 100 ms and 300 ms after those frames, so an old one stays for about a tenth of a second, or a third if the first redraw is lost too. There is no switch. To be safe from the start, build the app locked, and lock it as `Env::foreground` changes. An app that learns later that it must lock, from a plugin's answer for example, has already drawn its page, and that page can stay. The iPhone's privacy cover does not wait for these frames.

### Screen capture on Windows

The app asks Windows to leave its window out of screenshots, recordings and shared screens (`SetWindowDisplayAffinity`). Before Windows 10 version 2004 the window shows black there instead, and the log says `limit=capture_monitor`.

- **Default:** on for the whole app, in debug and release builds.
- **Turn off, for tests:** `framebind build windows --allow-screenshots`, which turns on the Cargo feature `allow-screenshots` of `framebind-desktop` and `framebind-windows`; the log says `screenshots=allowed`. It works only with debug assertions, whichever crate turned it on. A release profile with `debug-assertions = true` counts as a test build.
- **Not covered:** a camera, or a program that reads the window another way. When Windows refuses the request the window shows in captures, and the log says `warning=DisplayAffinity`.

### Screen capture on Linux

Nothing blocks or masks a capture: Wayland has no request for it, and the app is not told of one. The desktop decides who may capture. It also does not say what covers the window.

- **Default:** nothing.
- **Turn off:** not applicable. Keep a secret masked, and reveal it as briefly as you can.

### Accessibility services

On Android 14 and later the host marks the whole view, and every accessibility node and event, data-sensitive, so only services that declare themselves accessibility tools (`isAccessibilityTool`) receive them. Android does not verify the declaration. A masked secret is read as bullets. In the background the tree is replaced by an empty one, and when the user turns accessibility off it is dropped.

- **Default:** on, whether or not a secret is revealed.
- **Turn off:** no switch.
- **Android 11 to 13:** any enabled accessibility service can read a revealed secret.
- **Mac:** a program with the Accessibility permission can press "Show password" and then read the value, so it can read any secret field that has an eye.
- **Windows:** UI Automation gets bullets for a secret field, revealed or not. Any client learns its length.

### Touches under another app's window

The host drops a touch where another app's window covers the finger (`FLAG_WINDOW_IS_OBSCURED`). A covered finger starts no gesture, and a move or lift marked obscured cancels it, so it never taps. A window that covers only some other part of the screen does not count ([limits](#what-the-framework-cannot-protect)).

- **Default:** on.
- **Turn off:** `AppConfig::accept_obscured_touches()`, for users of a screen dimmer or chat bubble.
- **Hiding overlays (opt-in):** on Android 12 and later, `HostActivity` hides other apps' overlay windows while the app is in front, if the app declares the `HIDE_OVERLAY_WINDOWS` permission (granted at install) and lists it in `framebind-app.properties`.

### The lab channel

A lab run changes how an app starts without a rebuild: the system property `debug.framebind.renderer` on Android (`adb shell setprop`), the launch argument `--lab` on the iPhone and Mac, the variable `FRAMEBIND_RENDERER` on Windows and Linux. The value is hostile input: at most 91 bytes of printable ASCII, known keys only, never logged. `--lab` chooses the start page, the frame report, and `capture=show` (hide nothing in a recording), nothing else.

- **Default:** off, twice. The code exists only with the Cargo feature `lab`, and even then it reads nothing unless the app allows the override. Without the feature there is no property, variable or argument read, no lab screen and no frame readback.
- **Turn on:** the feature `lab` of the platform crate, and `RendererConfig::with_lab_override(true)`. Another crate can turn the feature on; it changes nothing until your config allows the override. **An app that ships turns on neither.**
- **Who can use it:** on Android anyone with `adb shell`; on a Mac any unsandboxed process of the user (`--lab`).
- **What it skips:** a lab root (`AppConfig::with_lab_root`) replaces the app's root, and with it an unlock screen.

### The numbers about drawing

In every Android build, `adb shell setprop debug.framebind.frame_stats 1` turns on the log line `frames=` (frame counts and times) and facts about the graphics chip in the `vulkan=` line. They hold no text, key or name. Another app can neither set the property nor read the log; somebody with adb access can.

`RendererConfig::with_frame_report(true)` adds the `report` line, which counts what is drawn by kind, glyphs included. With a secret shown in clear, somebody who reads the log can tell about how long it is.

- **Default:** off in a release build; the property must be set after each start of the phone. A debug build always logs `frames=`.
- **In an app that ships:** leave the frame report off.

### Panic messages and logs

The host's panic hook writes one line, `panic_at=<file name>:<line>` (a `mod.rs` file with its folder), and never reads the message, payload or thread name. The framework logs no user text, payload, key, token or secret on either side of JNI, and its Kotlin code does not log. `Debug` output of anything that holds text or a payload shows lengths only.

- **Default:** on.
- **Turn off:** no switch. A hook your app sets later replaces it, and you own what it prints. Keep `panic = "unwind"`: with `abort`, the message is copied where a crash report prints it.

### No path of the machine that built the app

Rust keeps source file names for panic messages, in full: `/Users/<name>/…`. The release profile of a new app removes them with Cargo's `trim-paths = "object"`: your files read `./crates/…`, a dependency `/cargo/registry/…`.

- **Default:** on in an app from `framebind create` and in the framework's builds, release only. A debug build keeps the paths for the debugger.
- **An app without the line:** add `trim-paths = "object"` to `[profile.release]` in its `Cargo.toml` (Rust 1.101).
- **Swift:** `#file`, and so the text of a `fatalError`, is `App/<file>.swift`, in debug too. Release builds also give the compiler and linker neutral folder names.
- **Not covered:** a path that your code or a build script writes into the app as text, or that C code of a dependency holds. For C, add `-ffile-prefix-map=<folder>=/src` to `CFLAGS`.
- **iPhone and Mac:** `framebind build ios release`, `ios-sim release` and `mac release` search every file of the bundle before signing for your home, Cargo, rustup, app and target folders, and fail with the file's name.
- **Android:** not checked. `framebind build release` does not search the APK.
- **Linux and Windows:** `framebind build linux release` and `build windows release` search the program for your home, Cargo, rustup and app folders and only warn. A Windows release that names its PDB file's folder fails. A Linux release's desktop entry holds no such path; a debug one holds the build's. A folder directly under the root (`/src` in a container) is found only where a path starts. A path stored as two bytes a letter, or a Windows path with doubled backslashes, is not found.

### Which DLLs a Windows app loads

A Windows program can load a DLL that lies beside it, in Downloads for example, in place of Windows' own. An app from `framebind create` is linked so that its imported DLLs come from `System32` only (`/DEPENDENTLOADFLAG:0x800`), and carries Microsoft's C runtime inside.

- **Default:** on with Rust's MSVC target. The GNU toolchain has neither, and its build warns.
- **Checked:** `framebind build windows` reads the finished program. It fails without the flag, when a DLL is delay-loaded (the flag is documented for ordinary imports only), named by a path or part of the C runtime, and when this PC's `System32` lacks one. It warns about other DLLs it does not know as part of Windows.
- **Not covered:** a library loaded while the app runs. The host takes those it loads itself from `System32`. For your own and your crates', use `LOAD_LIBRARY_SEARCH_SYSTEM32`: a plain `LoadLibrary` looks beside the program first. Windows before 10 version 1607 ignores the flag (apps need 1809).

### Locked pages for secret buffers

A secret `EditBuffer` has the host lock its memory (`mlock`), so that it is not swapped out. `locked_memory()` reads `NotAvailable`, `Locked` or `Partial`. A refused lock never stops the buffer: it works unlocked and reads `Partial` until released. The bound is the smaller of 64 pages and `RLIMIT_MEMLOCK` in bytes: 16 pages of 4 KiB with Android's default limit, 4 with 16 KiB pages. The host logs `memlock_kib=<n>` once.

- **Default:** on, for secret buffers only.
- **Turn off:** no switch.
- **Cost:** each locked block keeps a whole page in RAM.

#### On Linux and Windows

The same lock, with each system's call and limit: `RLIMIT_MEMLOCK` on Linux (8 MiB since Linux 5.16 unless the distribution sets another, 64 KiB before), and on Windows a working set that the host raises at start. Only secret buffers are locked: other text, its layout and your app's copies can go to swap. Hibernation writes all memory to disk, locked pages too.

### Crashes on Linux and Windows

A crash dump can hold passwords and keys, outlives the app and can be read by other programs of the user.

- **Linux:** a release build turns dumps off before the app is built. The core file limit is 0, which `systemd-coredump` follows, and the kernel leaves all memory out of what it hands a handler that ignores the limit, as Ubuntu's does. Programs that the app starts inherit both. A refusal logs `warning=CoreDumps`.
- **Windows:** dumps of Windows Error Reporting leave the heap out. A full dump that someone set up for the app (`LocalDumps`) holds everything. A refusal logs `warning=WerFlags`.
- **Default:** on. A Linux build with debug assertions keeps the system's setting, for the debugger.
- **Turn off, for a developer:** `AppConfig::allow_core_dumps()` on Linux. Never in an app people use.
- **Not covered:** another program of the same user can read the live process's memory, as on most desktops. The Linux switch against that would also stop the desktop portal (file picker, settings) from serving the app.

### Memory tagging

On phones with Arm's memory tagging, it catches memory-safety bugs in native code, the framework's `unsafe` code included. A release build must name `android:memtagMode` on `<application>` in the app's own manifest, or the Gradle plugin fails it. The gallery uses `sync` in debug and `async` in release.

- **Default:** the build requires a choice.
- **Turn off:** `android:memtagMode="off"` is accepted.
- **Limit:** only phones that have it, with it on.

### The secure store

The plugin `framebind-plugin-secure-store` keeps small secrets by name in the system's own store. The framework adds no protection to what the system gives. Your app states the strength it accepts, and a system that gives less refuses the call before anything is stored.

Who can read a secret:

| | Android | iPhone | Mac, signed with a profile | Linux | Windows |
| --- | --- | --- | --- | --- | --- |
| Kept in | a file of the app, encrypted with AES-256-GCM under a key in the Android Keystore | the Keychain, for this device and while it is unlocked | the data protection keychain, the same way | the user's keyring, over the Secret Service | a file of the app, encrypted by Windows for the signed-in user (DPAPI) |
| Another program of the user | no | no; apps that the developer put into the same access group can | as on the iPhone | **yes, while the keyring is open. It can also replace and delete the secret** (only KeePassXC asks first before a read) | **yes. It can also replace and delete the secret** |
| Root or an administrator | yes | count on it | count on it | yes | yes |
| Someone with a copy of the disk | the key is not in the files; where hardware holds it, it does not leave the device | what Apple's Keychain gives | what Apple's keychain gives | as well as the keyring's password protects it; an empty one leaves the secrets unencrypted | stopped as well as the Windows password is strong; with the password, or an empty one, **not stopped** |
| `SecureStore::app_only()` | stores | stores | stores | keeps nothing (`TooWeak`) | keeps nothing (`TooWeak`) |

- **Default:** none. There is no store without a named strength, and no call falls back to a weaker one.
- **A Mac app without a provisioning profile has no store:** every call is `NotSigned`. A Mac app without the hardened runtime is open to other programs, which can run code inside it.
- **`in_hardware()` keeps no program out.** It asks that hardware holds the key. On Linux and Windows it always answers `NoHardware`, and so does an Android phone whose Keystore holds the key in software.
- **A locked Android phone:** the key does not require an unlocked phone. After the first unlock since a start, code running as the app, root, or a forensic tool that can run code can read the secrets while the screen is locked. Before that unlock every call is `Locked`.
- **A vault on Linux or Windows** must not keep a key there that opens it by itself, and must treat what `get` returns as outside input: another program can have planted it.
- **Names are not encrypted** on any system (file names on Windows, item attributes on Linux).
- **On Linux's session bus** a secret crosses as it is, over the user's own socket.
- **After `clear`** a backup can still hold a secret on Linux and Windows, and so can KeePassXC's recycle bin and history.
- **After an uninstall** the secrets stay on the Mac, Linux and Windows. An iPhone keeps them too, until the first call of a new install erases them.
- **In memory:** the plugin wipes its own buffers. Your copies and those of the system's libraries are not wiped. The plugin logs nothing, and its errors hold no name or byte of a secret.
- **On the iPhone and the Mac** the protection is that of Apple's keychain, as Apple documents it. In a simulator `app_only()` works and protects nothing.

How an app uses it: [Secrets](guides/building-an-app.md#secrets).

### Notifications

A notification leaves the app. `framebind-plugin-notifications` hands the system the title, the text, a channel's id and name where used, and a few numbers (which notification, where a tap leads, and on Apple systems start and due times). Programs that may read notifications read them.

- **On the lock screen,** by default (`LockScreen::Hidden`): Android gets title and text, and a secure lock screen shows neither (with several, Android may show its own summary with the app's name and icon). **The iPhone, Mac, Linux and Windows get the title alone, and a locked screen can show it.**
- **User text** goes in through `Notification::with_user_text`. `Notification::fixed` takes a `&'static str`, so a `String` does not compile there; a user's text kept in a `static` or leaked does.
- **What the system keeps:** on Android a scheduled notification's text waits in the system process, where the system and root can read it, until a restart drops it. GNOME writes title and text to disk, unencrypted, until removal; count on the same on Windows. A watch, a mirrored screen and a system's history can hold copies.
- **`clear`** removes every notification of the plugin, scheduled and from earlier runs too, but no copy. Nothing calls it for you: call it on lock, sign-out, and at a start that begins locked.
- **A tap is no proof.** On Linux and Windows any program of the user can start the app with a false one, which carries two numbers. On Windows it can also change the registry keys by which Windows starts the app for a click. A tap opens no lock.
- **In memory:** the plugin wipes its own copies; the system libraries' strings are not wiped. Nothing is logged.

How an app uses it: [Notifications](guides/building-an-app.md#notifications).

### Hostile input and the build

**Fonts.** Every font file is checked before a parser reads it (table directory, table counts, variation stores), and a font that fails, or panics the parser or shaper on opening, is refused. A font that panics later is retired: it draws nothing more and the app keeps running. The font code (`framebind-text`, read-fonts, harfrust) forbids `unsafe`. On Android only files on system partitions are mapped.

**Slow fonts.** Glyphs are drawn on the UI thread, so each has a work budget; one past it is blank (a colour glyph falls back to its outline) and is not tried again. Figures for crafted fonts, release build on an Apple M4:

- An outline: about 1 ms up to 558 px, up to 4 ms at 2,000 px.
- A `COLR` glyph: about 2.6 ms at 32 px, 4.3 ms at 100 px, 35 ms at 400 px, 0.15 s at 850 px.
- A crafted `GSUB` table: about 46 ms to shape a run of 100 characters.

A font whose axes are too costly to place at a weight is refused. A frame stops starting new glyphs after about 1.5 ms of work (8 ms when all text is new), so a page of crafted glyphs fills over many frames (1,000 at 32 px take 334) and dialog labels may come some frames late. No memory is exposed. An app that loads fonts from outside (downloads, documents, picked files) is exposed to these delays ([reference](https://docs.rs/framebind-text/0.1.0/framebind_text/)).

**Plugin channels.** A channel marked `sensitive` wipes every Rust buffer that held a payload, and its Kotlin half zero-fills the byte arrays. A call whose halves disagree about the flag is refused and its payload wiped. Events are wiped on both sides on every channel.

**Live updates** copy their texts to the system, which shows them outside the app: put no private data there. The default `LockScreen::Hidden` keeps them off the lock screen on Android and Windows. The iPhone, Mac and Linux cannot promise that: there the title, and on a Live Activity the progress, can show on the lock screen, and nothing else is posted. On Linux the texts go to the desktop portal; the desktop may ignore the `Hidden` hint, its history can keep expired ones, and GNOME writes the title to disk until the live update ends. Call `end_all` at lock or sign-out: a refused removal is retried while the app runs, and what is left at close is removed at the first live update call of the next run.

**HTTPS on Android** uses the process-wide TLS defaults (`HttpsURLConnection.setDefaultSSLSocketFactory`, `setDefaultHostnameVerifier`), which therefore decide its trust, and an installed `java.net.Authenticator` can answer a 401 with a second request carrying `Authorization`. Any code in the process, a third-party SDK included, can set them. The plugin does not detect it: keep all three unset.

**Manifest rules.** The Gradle plugin checks every variant's merged manifest and fails the build on:

- backup enabled; data-extraction rules that are missing or let app data into a cloud backup or device transfer;
- cleartext traffic; `INTERNET` without a network security config; a config that allows clear text or trusts user-installed CAs, or a `values` alias of it; a target SDK below 28;
- an exported component other than the launcher, a provider that grants URI permissions, a shared user id;
- a direct-boot component or device-protected storage; native libraries not left in the APK (`extractNativeLibs`);
- a debuggable flag in a non-debuggable variant; a release without `memtagMode`;
- a requested permission that `framebind-app.properties` does not list, so that a library cannot add one unseen.

The one switch: `security.off.user-ca-in-debug` lets a debuggable variant's `debug-overrides` trust user CAs.

**Runtime permissions.** The host requests none. Each belongs to the plugin that needs it, which declares it and asks when needed. To know a permission refused for good from one never asked for, the host keeps the refused permission's name, and nothing else, in the private preferences file `dev.framebind.host.permission_refusals`.

**Dependencies.** `android/gradle/verification-metadata.xml` holds a SHA-256 for every artifact of the `android/` Gradle build. Builds with their own Gradle root, such as your app's, are not covered. `cargo deny check` runs licence, ban and advisory checks on the Rust dependencies; the public repository's CI runs it on each pull request, and the advisory check daily.

**`unsafe`** is in the renderer, the hosts (JNI, `mmap`, `mlock`, the allocator, system calls and decoders), the notification center crate, the plugins' Apple and desktop halves, the test harness's allocators, the `app!` expansion and the vendored accessibility adapter. The core, text, layout, widget and plugin app-half crates forbid it. Each block has a comment saying why it is sound.

**Picture paths on Linux and Windows** (`framebind_host::files` and `::assets`) are hostile input.

- Opening a network path on Windows signs the user in to that machine, so the file reader opens a plain path on a drive only, and refuses every other form, devices and streams included, before any open.
- An asset path cannot leave the app's folder, by `..`, a link or a junction; on Windows a link in that folder is refused before it is followed. The folder comes from the program's path, not from an environment variable.
- **What is left:** on Windows, a drive letter mapped to a share and, for a named file, a disk link that leads to one are followed. Assets are not protected from someone who can write their folder (who can usually change the program too); a link to a share placed between the check and the open is followed. Build a picture that must not be swapped into the program (`Image::from_static`).

**Fuzzing.** 30 targets in `fuzz/` feed random bytes to the decoders of outside input: plugin messages and files, the system font list, font files, keyboard edits, UTF-16, image headers and pictures, the settings file, and what other programs send: answers of the Linux desktop portal and keyring, the desktop's settings and session lock, and taps on notifications on Linux and Windows. The public repository's CI is set to run each weekly, for 5 to 15 minutes; they are not part of a change's checks. Fuzzing does not measure slow fonts.

**App settings are plain.** `framebind-settings` stores them unencrypted: never a secret. On Unix a folder it makes has mode 0700 and the file 0600, and it refuses a folder that is a symbolic link or another user's (on an iPhone it does not look at the owner). An existing folder keeps its mode. The file it reads is hostile input: at most 64 KiB, decoded strictly or refused whole.

## What the framework cannot protect

- **The keyboard** sees every character typed, and may ignore the request not to learn. On the iPhone a secret field asks for secure entry, for which iOS replaces a third-party keyboard with its own; in every other field an installed keyboard sees the text. Framebind has no switch against them; your `AppDelegate` can refuse them all by returning false for `.keyboard` in `application(_:shouldAllowExtensionPointIdentifier:)`. Text passes between keyboard and app through system memory the app cannot clear.
- **Stack slots.** A character from a hardware keyboard passes through a stack buffer that is wiped, and through others (JNI arguments, the key event) that are not.
- **Java strings** cannot be wiped: what the keyboard sends, autofill fills (kept until the activity ends), the user pastes or copies, accessibility services read, and a plugin decodes as a string.
- **Java arrays.** Sensitive channel payloads and every array given to `emit` are zero-filled, but the garbage collector can have left an older copy. In the Android 16 runtime source, the copying and compacting collectors clear or release the old space when a collection ends.
- **What a desktop keeps.** On Linux and Windows other programs of the user run with the user's rights. They can read your app's memory and files and the clipboard, and take pictures of the screen.
- **The clipboard.** A copied secret lives in a system service and in every history app or keyboard that read it, and no clear recalls those. See [the clipboard](#the-clipboard).
- **Accessibility services** get a revealed secret in their own process, with [the limits above](#accessibility-services).
- **The screen.** The pixels belong to the system's compositor, and a person or camera sees what is shown. A rooted phone can change what enforces `FLAG_SECURE`. In a build that allows screenshots, Android takes the app-switcher preview before the masked frame is drawn, so it shows a revealed secret.
- **Root and live memory.** A rooted phone, or a forensic tool on a phone unlocked since it started, can read the app's memory while it runs.
- **The secure store** does not keep out other programs on Linux and Windows, or the app's own uid and root on a locked Android phone ([the secure store](#the-secure-store)).
- **Crashes.** A native crash report holds bytes near the registers, and `mlock` does not stop that.
- **Freed graphics memory.** Whether the driver clears memory before giving it to another app depends on the driver.
- **Swap.** Only secret buffers are kept in RAM, up to the bound. Other memory can be swapped.
- **The shaper's buffers** cannot be reached through its API; only the zeroing allocator covers them.
- **Your app's state.** The wipe does not reach signals, `provide` and `app_local` values, buffers, or screens kept in the tree.
- **The size of text on screen.** The wipes keep layout sizes and a measured list's row heights, so a row can tell how many lines its text had.
- **Partial overlays.** A touch that lands outside a covering window passes (`FLAG_WINDOW_IS_PARTIALLY_OBSCURED`), so an overlay that repaints part of the screen and takes no touch is not detected.
- **An overlay that appears after a finger is down** does not mark that gesture's later events, lift included. Android 12 and later block touches through untrusted overlays, and `HIDE_OVERLAY_WINDOWS` stops one appearing.
- **Notification and live update texts** are shown by the system and read by apps with notification access. `clear` does not reach every copy ([notifications](#notifications)).
- **Apps that turn protections off.** An app can turn off the wiping allocator (with a written reason on Android, Linux and Windows), the background wipe, the touch filter or memory tagging, and can allow screenshots.
- **Do not count on these:**
  - that the wipe in the background clears a graphics card's own memory on Windows;
  - that a Linux desktop reports every hidden window and locked session, or that its clipboard history drops a password after 60 s: that depends on GNOME, KDE and their versions;
  - that a phone with autostart limits clears the clipboard on time;
  - that every overlay on Android is recognised.

## Reporting a security problem

Write to **security@framebind.dev**, in English. **Do not open a public issue or pull request:** that shows the problem to everybody before there is a fix.

Say what an attacker can do, on which platform and version, and how to repeat it. A small example app or a failing test helps most. Do not send real passwords or other people's data.

We answer you, tell you whether we can repeat it, and tell you when a fix is out. If you wish, the release notes name you. There is no reward programme. The repository's `SECURITY.md` has the times we keep to and a second, private way to report.
