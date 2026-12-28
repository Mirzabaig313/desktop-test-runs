# Security

What Framebind does to protect secrets that an app shows or holds, what each protection is set to by default, how an app turns it off, and what Framebind cannot protect. It is written for app authors and for anyone who wants to judge the framework. It describes the framework, not any app built on it.

Framebind has hosts for Android (minimum API 30), the iPhone (iOS 16.0), the Mac (macOS 14.0), Linux on Wayland and Windows (10, version 1809). Version 0.1.0 ships all five. Everything below is about the Android host unless a line says otherwise: a line that covers another host names it, and none was checked on an iPhone unless it says so. The framework itself has no encryption and no key storage; the [secure store plugin](#the-secure-store) keeps small secrets with what each platform offers. The framework limits how long the text of a secret stays in memory and on screen, and who else on the phone can reach it. An app keeps its own keys and its own crypto.

The page states what the code does. A protection that is on by default says so, and so does each switch that turns one off. Where a platform fact matters (what Android does with a flag), the text says it is Android's behaviour.

### What each system has

Version 0.1.0, by default. A section below, or a part of one, says more where the table names it.

| Protection | Android | iPhone | Mac | Linux (Wayland) | Windows |
| --- | --- | --- | --- | --- | --- |
| Freed memory is zeroed | yes | yes | yes | yes | yes |
| Secrets are masked, and masked again when the app leaves | yes | yes | yes: minimised or wholly covered | yes: minimised or hidden, where the desktop says so, and a locked session | yes: minimised, and a locked session |
| Laid-out text is wiped then | yes | yes | yes | yes | yes |
| A copied secret leaves the clipboard after 60 s | yes, with limits | yes | not copied at all | yes, but on GNOME it is [not copied at all](#the-clipboard-on-linux) | yes, with limits |
| Screenshots and recordings leave the app out | yes | no | no | **no** | asked of Windows |
| Secret buffers stay out of swap | yes, up to a bound | yes, up to a bound | yes, up to a bound | [yes, up to a bound](#on-linux-and-windows) | [yes, up to a bound](#on-linux-and-windows) |
| The host keeps the app's memory out of crash dumps | no | no | no | [yes](#crashes-on-linux-and-windows) | [the heap](#crashes-on-linux-and-windows) |
| Taps through another app's window are dropped | yes | no such windows | no | **no** | no |

What no run on a real desktop has shown yet is under [Checks not run](#what-the-framework-cannot-protect). The Linux host ran with a test display and a software graphics driver only.

## Threat model

Three attackers are in scope.

1. **Another app on the same phone.** An app with an overlay, a clipboard reader, an accessibility service or a keyboard. It can draw over the app to mislead taps, read the clipboard, read what accessibility exposes, or read what a keyboard is typed.
2. **A person holding the unlocked phone for a moment.** They can paste the clipboard, read a clip preview or a keyboard's clipboard history, or look at the app switcher.
3. **Someone with a copy of the app's memory.** A memory image of the process, a crash report, a bug report, or swap on a phone that swaps memory to storage. The copy is taken at one moment, so what matters is what is in memory then and how long it stayed.

Out of scope:

- A rooted phone or a compromised system while the app runs. It reads live memory at any time. Wiping shortens how long data is there; it does not stop a reader who is already inside.
- A malicious keyboard, and copies held by other processes (the system's services, the keyboard, an accessibility service).
- The network and the server. They belong to the app.

## What the framework does

Each section names the default and how an app turns the protection off. "No switch" means the framework offers none.

### Freed memory is zeroed

`framebind_android::app!` installs an allocator that overwrites every block it frees, and never grows a block in place, so a resize leaves no old copy. This covers copies the framework does not know about, such as buffers inside the accessibility library or the text shaper.

- **Default:** on. `app!(config)` installs it.
- **An app with its own allocator:** `app!(config, allocator: MyAlloc = MyAlloc::new())` keeps the zeroing over it.
- **Turn off:** `app!(config, zero_on_free = off)`. The Gradle plugin then refuses the build unless `framebind-app.properties` holds `security.off.zero-on-free = <reason>`. The host writes the line `zero_on_free=off` to the log at start.
- **Cost:** each free writes zeros over its block. On the test phone the settled memory read about 1.1 MB higher; no time cost was measurable.
- **Not covered:** the inline bytes of a `thread_local!` value, which std allocates outside the allocator; memory that C code takes from `malloc` and frees itself (the GPU driver, system libraries); memory mapped outside the allocator; blocks that are never freed (leaked, or still held when the process is killed); copies on the stack and in registers. Keep a secret in a heap buffer it owns, or zero it in its `Drop`.

### Secret fields

A field built with `secret_field`, and any `text_field` over a buffer made with `EditBuffer::new_secret`, shows one bullet per character until the user presses its eye button. The text lives in an `EditBuffer` that zeroes its bytes when it is replaced or dropped. One rule, `InputKind::holds_secret`, decides what is secret: the field's kind or its buffer says so. The screen, the keyboard, the accessibility tree and the text layout all follow it. A buffer that turns secret once its field is built is masked from then on, with no eye to show it. A plain buffer under a secret field turns secret at the field's first focus or edit.

- **Keyboard:** the host asks for a password keyboard, no suggestions and no personalised learning. A keyboard may ignore this.
- **Re-mask:** a revealed secret is masked again when the focus leaves the field, when a press lands outside it, and when the app goes to the background.
- **Cut:** a secret never cuts.
- **Under glass:** a see-through surface (`Visual::glass`) whose blur or lens could reach a secret painted under it draws its solid fallback in that frame, and the fallback is always opaque. Covered by itself: a secret field, with everything drawn in it, and text in a sensitive style (`TextStyle::sensitive`, `Text::sensitive`), a canvas's included. The app marks the rest with `BuildCx::mark_secret`: a code drawn on a canvas as shapes, a picture, a copy of a secret in plain text. The framework cannot tell that these are secrets. A marked picture is checked twice, by the paint walk and by the renderer's glass plan; one that is not marked is caught by neither. Past 16 secrets in one frame every later glass surface is solid.
- **Edit filter:** a field's `EditFilter` sees the characters of an insertion one at a time, by value, and keeps none. The keyboard's text is filtered in place, and for a secret field the whole block it was in is wiped after the edit, so the characters the filter left out are wiped too. A paste is copied only when the filter refuses one of its characters, and the copy is wiped after use, a panic included. `TextField::accept` hands the app's closure each character of a secret field's edit by value, so the closure must keep none.
- **Default:** on for every secret field.
- **Turn off:** no switch for masking or wiping. `TextField::allow_copy(false)` removes Copy and Cut from any field, a revealed secret field included.
- **A plain field that allows no copy is no secret field.** Android's keyboard and the iPhone's and the Mac's text system read its text, as they need the text around the caret. On Windows an input method reads bullets but for what it wrote itself in the composition that runs, and gets one box for the whole text, so it learns the text's length and its whole width. On Linux it gets no text of it, only where the caret is. A Windows input method is a library in the app's own process: these rules hold for one that asks, not for one that reads the memory. Use `secret_field` for a secret.

### Text layouts of secret text

The laid-out form of a secret (glyph ids, positions, caret stops) is overwritten when it drops. A text is laid out sensitive when its style says so (`TextStyle::sensitive`, off unless set) or when it belongs to a secret input or a secret buffer; a secret field's text always does. Other text, such as a message, stays cacheable: dropping its layout wipes nothing, the paragraph cache wipes any paragraph it drops, and the wipe below and the zeroing allocator cover the rest.

- **Turn off:** no switch. A layout that is not sensitive does not wipe on drop.

### One wipe for lock, sign-out and the background

`wipe_sensitive()` (or `App::wipe_sensitive` where an app holds the `App`) clears the laid-out text, both glyph atlases, the copies kept for accessibility, the editors' painted layouts and the recycled scene, and asks the host for a renderer purge. The wipe runs after the call that asked for it, so the move to a lock screen happens first. A panic of that call, or of an effect it wakes, does not stop the wipe. The renderer's purge waits for the lock screen's frame, though, and after a panic the host may not draw until the next touch or change.

- **The background:** the Android host runs the text part of the wipe (`App::wipe_text`) and takes the pictures off the GPU (`App::release_pictures`) on every move to the background (`onStop`). After the frame that masks revealed secrets, it wipes, gives accessibility a fresh empty tree, purges the renderer, and draws no frame until the app returns. The first frame after a return lays out and draws every text again. A panic of app code on the way, in an effect of an app's auto-lock for example, skips none of these steps. The iPhone, the Mac, Windows and Linux do the same.
- **Lock and sign-out:** the framework does not lock by itself. The app calls `wipe_sensitive()` when it locks or signs out, and the app's lock screen must replace the old screen in the same change. A lock keeps the lock screen's scene for a redraw and purges the renderer after its frame. `wipe_sensitive()` does not re-mask a revealed field; a field re-masks on the events listed under secret fields.
- **Default:** the background wipe is on.
- **Turn off:** `AppConfig::keep_text_in_background()` removes the background's text wipe, its purge and its frame block. The masked frame is still drawn, the pictures still leave the GPU, and a wipe the app asks for still runs.
- **Not covered:** the app's own state (its signals and buffers) and what it keeps in screens it leaves in the tree.

**On Linux** the app is in the background while the compositor says that the window is suspended, and while the session is locked. The mask, the wipe and `Env::lifecycle` are Android's. `AppConfig::mask_on_focus_loss()` adds a window that lost the keyboard; Windows has the same three.

- **Not every desktop says so.** A compositor with an older `xdg_wm_base` than version 6 never calls a window suspended: a minimised window stays as it was. A lock is known from `systemd-logind` and from the screen saver's signal under KDE's and GNOME's names; a locker that tells none of them is not noticed, and neither is one in a sandbox that hides them from the app. When the connection to a bus is lost, the host is without its word until it is back: it looks after 1 s, then after pauses that double up to a minute, reads then whether the session is locked, and logs the loss once (`dbus_error=SystemBusLost`, `dbus_error=SessionBusLost`). When it had `systemd-logind` and is without it for more than 5 s, the app is masked as at a lock, until it knows again or the user goes on in the window. A program that keeps ending the connection, or floods it, can keep the host from hearing a lock for as long as it goes on, up to that mask.
- **The end of a lock** comes from the same signals, or from the first key, click or touch in the window, since a lock screen takes them all.
- **What the desktop shows of a hidden window** (a task switcher, an overview) is the last frame it got. The host sends the masked one at once, unless the frame before it is still on its way: a window hidden within the refresh that draws it. Then the masked frame goes out as soon as the desktop shows the window again, and until then the last frame stays.
- **Older frames in the graphics memory** of a hidden window stay there until the app draws again: a hidden window cannot be given new ones.
- **A window hidden in the middle of a wipe** that the app asked for (a lock of its own, which presents up to two frames) can hold the graphics driver in its call until the window is shown again. The app cannot close in that time, and the first `SIGTERM` waits with it; a second one ends it.

### Pictures in the image cache

The app's image cache holds every decoded picture, and every picture is user content. The encoded bytes a decode job reads drop wiped on its `framebind-image` thread when the decode ends. Decoded pixels move into the renderer's create step with no copy and are wiped when the step drops. An entry's key (an asset or file path, a loader's key) and its kept encoded bytes are wiped when the entry drops: the frame after the app's last handle on the picture drops, at an eviction, on a lock and on `App::release_pictures`. A decode result that comes back after a release drops wiped.

- **Lock and sign-out:** `wipe_sensitive()` ends with `App::release_pictures(false)`, whatever the keep switch: every running decode is cancelled, the waiting ones and every late result drop, a release of every picture's slot is queued for the lock's renderer purge, and every entry drops with its key, its pixels and its kept bytes.
- **The background:** the hosts' move to the background calls `App::wipe_text`, the text wipe with no picture touched, and `App::release_pictures`, which takes every picture off the GPU and drops each entry with its key and pixels; with `AppConfig::keep_pictures_in_background()` the pictures drawn in the last two frames keep their encoded bytes. `keep_text_in_background()` keeps the text only: the pictures still go, and the host sends one purge that carries their releases (it presents nothing and keeps the last scene). The image cache's steps ride in every frame packet and purge after the text painter's uploads.
- **A hostile picture file on Android:** the host decodes with the platform's `AImageDecoder`. The sides of the file's header are checked against `MAX_SOURCE_SIDE_PX` and `MAX_SOURCE_PIXELS` before any pixel buffer is made, the buffer is sized by what the app draws and holds at most `MAX_DECODED_IMAGE_BYTES`, a truncated or damaged picture is refused whole, and a refused or cancelled decode wipes the buffer. A memory-safety bug inside the platform's decoder is not covered: it runs in the app's process.
- **A hostile picture file on the iPhone and the Mac:** the host decodes with ImageIO, through declarations written in `framebind-apple`. Before ImageIO reads a byte, the file's container is walked: a length that passes the file's end or a missing end marker refuses it (ImageIO answers a truncated file as complete and decodes the part it has), and only PNG, JPEG, GIF, WebP, the HEIF family and BMP are offered, so ImageIO's other parsers (PDF, TIFF, PSD and more) never see outside bytes; the type ImageIO answers for the source must be one offered for the format the walk matched, so an image sequence in a HEIF box file (`public.heics`, `public.avis`) is refused too. The header's sides are checked against the same caps before a pixel is decoded, the thumbnail's own sides against the ask and `MAX_DECODED_IMAGE_BYTES` before the one wiping buffer is made, and every ImageIO and Core Graphics object is released on every path. The walk checks the container only. A file cut short in transfer is refused, except a HEIF whose last box is an `mdat` of size 0, which runs to the end of the file as given; a crafted file whose chunks are each whole is not: a PNG whose image data was cut and its length and CRC fixed, or a BMP cut and its size fixed, reaches ImageIO and decodes as ImageIO reads it. ImageIO's own memory for a thumbnail made from the full picture can approach `MAX_SOURCE_PIXELS` × 4 bytes (about 432 MB), and a call into ImageIO cannot be cancelled: the token is checked between the calls. The fuzz target `image_io` gets coverage feedback from the Rust code only, so ImageIO itself is fuzzed unguided. A memory-safety bug in ImageIO runs in the app's process.
- **Default:** no encoded bytes are kept.
- **Turn off:** `AppConfig::keep_pictures_in_background()`, which the host forwards to `App::set_keep_pictures_in_background(true)`, the keep switch, keeps the encoded bytes of pictures read from an asset, a file or a loader, wiped, within `MAX_KEPT_ENCODED_BYTES`, so a picture shown when the background's release runs decodes again from memory with no read. A lock drops them all whatever the switch, and so does memory pressure (`App::clear_text_caches`).
- **Not covered:** the app's own image handles and the paths, keys and bytes they hold (an app that must forget them drops them), the platform decoder's own buffers, and the GPU driver's memory after a free.

### The renderer purge

Glyph pixels pass through the renderer's staging buffers and sit in its GPU atlases. Glyph positions, atlas rectangles, colour and clip sit in its instance ring and in the last scenes. The purge presents the masked frame into the other swapchain images (at most two), waits for the GPU, overwrites the instance ring and the staging bytes, and overwrites the scenes. Staging bytes are also overwritten at the slot's next use and when the swapchain is rebuilt. Both glyph atlases on the GPU are cleared before they are freed. On Vulkan and on Metal, picture pixels pass through the same staging bytes and sit in a texture for each picture, which is cleared before it is freed: at the frame that releases it, at the purge for a release no frame drew, and at the drop.

**On Metal nothing is freed on a clear that is not known to have run.** A texture that held glyphs, pictures, a glass surface's backdrop or the drawn frame, and a staging or instance buffer the GPU may still read, is freed only once the command buffer that cleared it, or the last one that read it, has ended; for a texture it must have ended without an error. A renderer whose own drop cannot clear (the system refuses GPU work to an app in the background, the GPU failed, or the clear did not end within a second) keeps the memory, and the next renderer clears it with its first frame. At most 512 textures wait so (`MAX_OWED_TEXTURES`); past that, and at the end of the process, they are leaked and not freed. On an iPhone and in Mac Catalyst the move to the background returns to the system only after the purge has run, or after 1 s (on an iPhone then after the renderer has ended too, [D-IOS-24](decisions.md#d-ios-24)), because Apple refuses new GPU work from then on ([Preparing your Metal app to run in the background](https://developer.apple.com/documentation/metal/preparing-your-metal-app-to-run-in-the-background)).

**On Direct3D 11**, which Windows tries first, the purge waits for the GPU, overwrites the whole instance ring, clears the released pictures and overwrites the scenes; the atlases are cleared by the uploads of the frame it presents. The ring is one buffer that every frame maps with `WRITE_NO_OVERWRITE`, which returns the same memory each time ([How to use dynamic resources](https://learn.microsoft.com/en-us/windows/win32/direct3d11/how-to--use-dynamic-resources)), so the overwrite reaches what earlier frames wrote. Not wiped there: glyph and picture pixels on their way to a texture, which Direct3D copies into memory of its own that no call reaches, and any copy of the ring a driver keeps for itself. When the GPU does not finish within a second, the ring stays as it is until the memory goes back to the driver. This was not checked on a real graphics card.

- **Default:** on, as part of the wipe.
- **Turn off:** only with `keep_text_in_background()` for the background; no switch for a lock the app asks for.
- **Not covered:** the glyph atlases on the GPU when no frame of the purge reaches the screen, as can happen to a hidden window: their clear travels with a frame, so they keep their pixels until the next frame or until the renderer goes. On Linux that holds for a lock the app asks for; in the background the clear is sent by itself. Also swapchain images that the presentation engine does not hand back, buffers in the compositor, and the padding bytes inside a scene entry. A GPU clear that a driver carries out as a compression fast clear may leave the old bytes in memory; this is not checked on any driver. On Vulkan, after a device loss the atlases, the picture textures and the glass images are freed without the clear. On Metal, textures whose clear was refused stay in the process's memory with what they showed until the app draws again; an iPhone in the background was not tested.
- **What a driver can leave:** a GPU clear that a driver carries out in its compression data alone leaves the old bytes in memory, for whoever gets that memory next. The source of one driver does this, Mesa's for AMD on Linux ([D-SEC-11](decisions.md#d-sec-11)); no device was checked. It holds for the images behind glass surfaces as for the atlases and the pictures.

### The clipboard

A copy of a revealed secret is marked sensitive, which on Android 13 and later keeps it out of previews. The host clears it 60 s after the copy even when the user never returns to the app: when the clipboard cannot be read, it clears blind; an inexact alarm to a receiver of the host's own (not exported) backs this up when the process is frozen or gone. A clear that ran blind keeps the clip pending, and the host reads the clipboard at the app's next return to the front: our clip is cleared again if it is still there. A masked secret never copies. On Android 11 to 12 (API 30 to 32) the host refuses to copy a revealed secret, because the system honours no sensitive mark there.

- **Default:** on. A copy the app makes with `clipboard_copy(text, true)` gets the same treatment.
- **Turn off:** no switch for the marking or the clear. `allow_copy(false)` stops a field from copying at all, and on Apple platforms turns suggestions and Writing Tools off for it.
- **Limits:** the clear is due 60 s after the copy and runs up to 105 s after it while the phone is awake. When the phone sleeps it waits for the next wake, and Doze and standby limits can delay it. A blind clear may remove something the user copied elsewhere after the secret. A phone that limits clipboard writes to the foreground refuses a clear that is due while the app is in the background, and drops it without an error (HyperOS on 2026-12-08: `WRITE_CLIPBOARD` uid mode `foreground`; on the Poco X8 Pro a copied test password still pasted after the 60 s clear ran in the background). The host clears that clip at the app's next return to the front. A clip copied before the app's process ended stays on such a phone: a process started by the alarm holds no clip to check, and a later return does not clear it. A force stop or an update of the app drops its alarm, and some phone makers stop a swiped-away app's process from starting for it. The clear reaches the system clipboard only: a keyboard or clipboard manager that keeps its own history keeps its copy. one third-party keyboard did in a test on 2026-12-06 and pasted the real text from its history.

#### The clipboard on Linux

A copy of a revealed secret carries `x-kde-passwordManagerHint`, the mark password managers use on Linux, and the host takes it back 60 s later and when the app ends. That works on a desktop that forgets a clip when its app takes it back. By their sources KDE Plasma does, and what is built on wlroots or Smithay: sway, niri, COSMIC. Hyprland has code of its own for it, which was not read.

**GNOME does not forget.** It reads every new clip at once, whatever the mark says, and offers its own copy when the app's is gone. So on GNOME, and on every desktop that may do the same, Framebind refuses to copy a revealed secret, as it does on the Mac: the field's menu has no Copy, Ctrl+C does nothing, and the log says `limit=secret_copies` at start.

- **Default:** refused there, copied elsewhere.
- **How the host knows:** by what the compositor offers. One that decorates windows and has not GTK's private protocol is not GNOME's kind. Any other counts as one that keeps clips, unknown ones included. Wayfire and Phosh would forget a clip and are refused too.
- **Allow it:** `AppConfig::accept_secret_copies_the_desktop_keeps()`. After 60 s nobody can paste the secret while the app runs, but GNOME still holds its copy until the app's window has the keyboard again; then the host replaces it. When the app ends without the keyboard (closed from another window, killed, crashed), GNOME offers the secret again until something else is copied or the session ends.
- **Clipboard managers.** KDE's Klipper leaves a marked clip out of its history, and so does `cliphist` through `wl-paste`; a manager that does not know the mark keeps the secret, on disk perhaps. One that takes clips over to keep them after their app is gone (`wl-clip-persist` by default) ends the 60 s clear, and the secret stays.

### The screen

The activity sets `FLAG_SECURE`, so Android blanks screenshots, screen recording and the app-switcher preview, and does not show the window on displays it does not mark secure. Content capture is switched off, the view gives the assistant no structure, and autofill gets only the fields an app hints, with no values (the next section).

- **Default:** on.
- **Turn off:** the activity's `allowScreenshots` property, which an app's activity can set to true. The gallery sets it from a build field, `-Pframebind.allowScreenshots=true` (or `scripts/build-android.sh <variant> --allow-screenshots`), and the version name then gains the suffix `-screenshots`. It is meant for local test builds only. The build does not forbid it in a release variant unless `framebind-app.properties` holds `app.allow-screenshots = false`; the build then fails when the `ALLOW_SCREENSHOTS` build field of a variant that is not debuggable is true. The check reads that build field only, so an activity that returns true from a fixed value passes it, and that release has no `FLAG_SECURE`.

### Autofill

Never hint a master password or a vault entry. An app that sets no hint tells the system's autofill nothing: the host fetches no autofill service, the view is marked as not important for autofill, and its structure is empty.

`TextField::autofill` (or `InputConfig::with_autofill`) lets the autofill service the user chose, a password manager for example, fill one field. The Android host carries it out, and the iPhone's (built, not checked on a device). On the Mac, Windows and Linux a hint does nothing.

What follows is Android, up to the part on the iPhone.

- **What a hint gives away:** once a hinted field has the focus, the service learns the app's name and, for each hinted field that can be filled now, its kind, its keyboard type (a password's is the same whether the user shows it or not), its place on the screen and whether it has the focus. It never gets a text, a length, a label or a field with no hint. It can tell when a field has been typed in and when it is empty again, since the suggestions go and come back. The box of a secret field is given as wide as the window. A plain field that the app lays out to the width of its text shows by its box about how long that text is; give it a width of its own.
- **What a fill can reach:** a field on the screen that has a hint, in the foreground. A hidden, wholly faded, folded, disabled or read-only field is neither listed nor filled, nor is one behind an element marked `Semantics::modal`, and the check runs again at the fill. The framework's dialogs are marked modal, and the navigator hides covered pages. The framework does not look at what is painted over a field. An app that draws a cover of its own, a lock or a sheet, marks it modal, or hides or removes what is behind it. Otherwise a fill reaches the form behind it, and so do accessibility services. A field scrolled out of view can be filled. In the background every fill is refused and none is kept. An id is given once in the process, and the ids of each process start at a random number, so a late fill finds no other field; one kept from before the process died could name a field only by chance.
- **What is checked:** the id, the length and the UTF-16 of the text; an empty text is refused, so a service cannot clear a field; `accept` and `max_chars` run. A refusal logs nothing. A fill moves no focus, presses no Enter and reveals no masked secret. A password hint works on a secret field only, so a filled password is always in a buffer that is wiped.
- **Saving:** none. No value is reported and every session ends with a cancel, so the service has nothing to save.
- **Default:** no field has a hint.
- **Turn off:** leave the hint out.
- **Not covered:** Android keeps the text of every fill in the app's process (`AutofillManager`, as Java strings) until the activity ends. No public call clears it, so Framebind cannot wipe it. Android also writes it into the activity's saved state, which goes to the system's process; the host takes that entry out first. It knows the entry by its name in Android's own source (`android:lastAutoFilledData`) and, should that change, by its class (`android.view.autofill.*`). Neither is public API: a version of Android that changes both, or puts the texts inside another entry, would send them out again until the host is updated. A service can put a password into the user name's field, where it shows; the framework cannot tell the two texts apart. The service itself has to check which app it fills.
- **A hardware keyboard and the menu:** Android's menu is a window with the key focus. It keeps Enter, Space, Tab and the arrows, and Enter or Space picks a row of it. So the host closes it at the first key typed. Android drops the keys that come in the next 35 ms or so. A native `EditText` loses them in the same way (measured on Android 17). A person rarely types that fast; a security key or a barcode scanner does. Give a field meant for one of those no hint.
- **Checked on a phone** (2026-12-26, Android 17 with a third-party password manager): a fill works, and the saved state held `android:lastAutoFilledData` before the host's rule and does not after it.
- **Not checked on a phone:** that no save question comes, and how the service's menu meets the touch filter and `HIDE_OVERLAY_WINDOWS`.

**On the iPhone** (built, not checked on a device) the hint becomes the keyboard's `textContentType`, for the focused field only, and AutoFill types into it as the keyboard does.

- **What a hint gives away:** its kind, to iOS, while the field has the focus. A field without one sets `nil`, as before hints existed. The answers about a secret field stay bullets and no length of its boxes.
- **What a fill can reach:** the field with the focus. The text passes `accept` and `max_chars`, and a password hint works on a secret field only.
- **Not covered:** the string iOS hands over cannot be wiped; the array the shell makes of it and Rust's copies are.
- **Without any hint** iOS may offer passwords for a secret field, because it is marked as secure entry and Apple guesses the type of fields that say none. Nothing leaves the app through that.
- **Not checked on a device:** that the offer comes, that a fill survives Face ID, that iOS asks to save nothing, and that a one-time code arrives once.

**On Windows and Linux** a password manager types, as the user does. It goes to whatever field has the focus: the app cannot tell it from the user's typing. On Windows, text a program sends as Unicode is text also while the user holds Ctrl, so it is never read as a shortcut. On Linux it is read as the keys it is sent as: a tool that types while Ctrl is held loses letters, and can press a shortcut.

### Screen capture on Apple platforms

The Apple hosts (the iPhone and the Mac) have no counterpart of `FLAG_SECURE`: no public API blocks a screenshot or a screen recording on iOS, and on the Mac `NSWindow.SharingType.none` is, in Apple's words, "a legacy constant that macOS no longer uses" that must not be used to hide content from capture. So a revealed secret is in a screenshot and in a Mac window capture as it is drawn. iOS tells an app that its screen is recorded or mirrored, and the iPhone's host hides the secrets then.

**While an iPhone's screen is recorded, mirrored or shared, secrets are hidden and the rest shows** ([D-IOS-25](decisions.md#d-ios-25)).

- **Default:** a secret field is masked and cannot be revealed until the capture ends. Its bullets still tell how many characters there are. A solid shape is drawn in place of what the app marked (`BuildCx::mark_secret`), of sensitive text (`TextStyle::sensitive`), and of a secret's input that a widget of the app's own draws, unless the widget says that it masks itself (`BuildCx::mark_self_masking`). When the capture ends, a secret field stays masked.
- **A marked thing shows again when the capture ends**, and so does sensitive text. An app that reveals it on demand should close it when `Env::secrets_hidden` turns true.
- **What is not marked shows:** a note's text, its title, a picture, and a snackbar, an error text or a dialog that repeats a marked value. Mark what must not be in a recording, and give it a size of its own: a box as wide as its content tells how long that is. Mark the value and not the card around it: a menu or a sheet built inside a marked card is unseen and still takes touches.
- **Give each secret a copy button that needs no reveal.** The system can say "captured" when nothing is; the user can then neither reveal a secret field nor copy from its menu.
- **Choose:** `AppConfig::hide_in_capture(CaptureHiding::App)` puts the cover over the whole app, with the text of `captureCoverText` in the app's `SceneDelegate` on it, which VoiceOver speaks. Editing ends, and no key reaches the app under it. `CaptureHiding::Nothing` hides nothing. The setting changes nothing on Android and Windows, which keep the whole window out of a capture.
- **How fast:** no frame made after the host heard of the capture holds a secret. Up to three frames were handed over before. The system tells of a capture once it runs, so its first moments can hold a secret that was on the screen. A capture started from Control Centre begins under the cover for the app switcher (below), which then stays until a page without the secrets is on the display, for at most one second. When a panic in the app's code takes the first frame without them, an empty page takes its place; when the renderer stops before it drew one, the cover goes up until a new one did. Under that cover typing and a hardware key still reach the page, and VoiceOver reads it.
- **Not covered:** a screenshot, which no app can prevent. A capture the system does not tell of: developers report misses (a recording that runs when the app starts, an expanded Live Activity), and no public API tells of iPhone Mirroring to a Mac. VoiceOver's voice in a recording with sound: a marked secret and the page under the cover of `CaptureHiding::App` are still in the accessibility tree, and it reads them. The keyboard and a plugin's sheet, which the system draws. An app that shows a secret keeps it shown for as short a time as it can.
- **Not checked on a device:** all of it. In the Simulator, with the state set by hand, a password, a marked text and a canvas with a code were hidden, and the cover of `CaptureHiding::App` hid the rest.

**The app switcher on an iPhone is covered** ([D-IOS-24](decisions.md#d-ios-24)). iOS keeps a picture of an app that leaves the screen, outside the app and outside every wipe. An opaque window in the page's colour, with nothing on it, is over the app whenever its scene is not active: in the app switcher and its live card, under Control Centre and system alerts, and in the background. A return first replaces the Metal layer that may hold an old picture by a fresh one, and the cover goes after that, when the scene is active: what is under it then is a new frame, or an empty page in the page's colour.

- **Default:** the cover is on. It is for a scene that is not active; what is hidden in a capture is above.
- **Turn off:** override `coversWhenInactive` with false in the app's `SceneDelegate`. Two things follow. While the app is only inactive, nothing is hidden: the app switcher's live card, and whoever looks at the phone under Control Centre or an alert, sees the page as it is, a revealed secret included. The picture iOS keeps shows the page, its texts, titles and pictures, or an empty page when iOS takes it while the renderer lets go, unless a secret is on it as the app goes to the background: then the cover goes up all the same and the picture shows nothing. A secret that left the page less than about 1 s before the app stopped being active counts too, as it may still be on the screen. A secret field counts, masked or not, and so do sensitive text and what the app marked with `BuildCx::mark_secret`; a copy of a secret in plain text that is not marked is not known, and is in the picture. The cover is up too when the last frame was not completed in time.
- **Not covered:** a Mac Catalyst or native Mac window, and an iPhone app on a Mac. While the app is only inactive the keyboard lies over the cover, and its suggestions show what was typed in a plain field; the picture iOS keeps has no keyboard. The cover hides the page from the eye only: VoiceOver can still read and use the page under it while the scene is not active, and in the background the page's accessibility tree is dropped. When the masked frame was not completed (a GPU that does not answer, no drawable), a drawable with the earlier frame, a revealed secret included, stays with the old layer, under the cover, until the return takes that layer away. A sheet a plugin shows, such as the file picker's, is under the cover and is not dismissed.
- **Checked on two iPhones** (2026-12-27, [results](../benchmarks/results/apple/2026-12-27-testlab-privacy-cover.md)): the live card, the kept picture, the return, the keyboard and the host's share sheet, with the cover on; and an app that turned it off, whose kept picture showed nothing in 21 of 21 trips with a password in clear on each phone. **Not checked on one:** in such an app, the moment itself of a secret that left the page just before the app did, or whose last frame was lost to a panic in the app's code (the build that ran has the rule for both, and no test provoked them); Face ID and paste prompts, a system alert, the file picker's sheet, and VoiceOver.
- **A Mac app's window is not saved.** The window is not restorable (`isRestorable` is false and `disableSnapshotRestoration()` is called), so that macOS keeps no picture of it in the user's Library for the next start. What macOS writes there was not checked.

**The last of a new layer's first frames can be lost** ([D-IOS-26](decisions.md#d-ios-26)). An iPhone and a Mac can leave an earlier picture on the screen when an app draws several frames quickly at its start or, on an iPhone, at a return, and nothing tells the app. When the last frame was a lock screen or a masked secret, the page before it stays in sight. Framebind draws the newest picture again 100 ms and 300 ms after those frames, so an earlier one stays for about a tenth of a second, or a third if the first of the two is lost as well. On two iPhones no picture was lost with it (0 of 165 launches and returns on each); without it 15 of 27 launches lost theirs. There is nothing to turn off. To be safe from the start, build the app locked, and lock it as `Env::foreground` changes: the first page of a start and of a return is then the lock screen. An app that learns only later that it must lock, from a plugin's answer for one, has drawn its page by then, and that page can be the earlier picture. The cover of an iPhone app does not wait for these frames.

### Screen capture on Windows

The app asks Windows to leave its window out of screenshots, recordings and shared screens (`SetWindowDisplayAffinity`). Before Windows 10 version 2004 the window shows black there instead, and the log says `limit=capture_monitor`.

- **Default:** on for the whole app, in debug and release builds.
- **Turn off, for tests:** `framebind build windows --allow-screenshots`, which turns on the Cargo feature `allow-screenshots` of `framebind-desktop` and `framebind-windows`. The log then says `screenshots=allowed`. The feature works in a build with debug assertions only, so a release keeps the block whichever crate turned it on. A release profile of your own with `debug-assertions = true` counts as a test build.
- **What it does not cover:** a camera, or a program that reads the window in another way. When Windows refuses the request the window shows in captures, and the log says `warning=DisplayAffinity`. It has not been checked against each capture program.

### Screen capture on Linux

Nothing blocks or masks a capture, and no program can ask for it: Wayland has no request that leaves a window out of a screenshot, a recording or a shared screen. The desktop decides who may capture, and the app is not told. The same goes for windows drawn over the app: the desktop puts a click where the user sees it, and does not say what covers the window.

- **Default:** nothing.
- **Turn off:** not applicable. An app keeps a secret masked, and reveals it for as short a time as it can.

### Accessibility services

The host marks the whole view data-sensitive on Android 14 and later, and its accessibility adapter marks every node and event the same way, so only services that declare themselves accessibility tools (`isAccessibilityTool`) receive them; Android does not verify that declaration. A masked secret is read as bullets only. When the app goes to the background the adapter is replaced by an empty one, and when the user turns accessibility off the adapter and its copy of the screen are dropped.

- **Default:** on. The marking does not depend on whether a secret is revealed.
- **Turn off:** no switch.
- **Limit:** on Android 11 to 13 any enabled accessibility service can read a revealed secret, because those versions have no such control.
- **Limit on the Mac:** a program the user gave the Accessibility permission can press "Show password" itself and then read the value, so it can read any secret field that has an eye, shown or not ([D-SEC-23](decisions.md#d-sec-23)). A masked secret itself is read as bullets.

### Touches under another app's window

The host drops a touch whose window another app's window covers where the finger landed (`FLAG_WINDOW_IS_OBSCURED`). A finger that lands covered starts no gesture. A move or a lift that Android marks obscured cancels the gesture, so an obscured lift never taps. Android decides whether a finger is covered when it goes down (see the limits below). A touch covered elsewhere on screen passes.

- **Default:** on.
- **Turn off:** `AppConfig::accept_obscured_touches()`, for an app whose users rely on a screen dimmer or a chat bubble.
- **Hiding overlays (opt-in):** on Android 12 and later, `HostActivity` hides other apps' overlay windows while the app is in front, only when the app declares the `HIDE_OVERLAY_WINDOWS` permission (a normal permission, granted at install) and lists it in `framebind-app.properties`. Without the permission the host skips the call.

### The lab channel

A lab run changes how an app starts, with no rebuild: the system property `debug.framebind.renderer` on Android (set with `adb shell setprop`), the launch argument `--lab` on the iPhone and the Mac, and the variable `FRAMEBIND_RENDERER` on Windows and Linux. The value is hostile input: at most 91 bytes of printable ASCII, known keys only, and it is never written to a log. `--lab` chooses the start page, the frame report, and that nothing is hidden while the screen is recorded (`capture=show`, for a test lab's own video), and nothing else.

The code that reads the channel is part of a build with the Cargo feature `lab` only ([D-API-24](decisions.md#d-api-24)). Framebind's own galleries turn it on. An app that ships has none of it, so nobody can turn a lab run on in it: there is no property read, no variable or argument read, no lab screen and no readback of a frame.

- **Default:** off, twice. The feature is off, and in a build that has it an app that does not allow the lab override never has the channel read.
- **Turn on:** the feature `lab` of the platform crate, and `RendererConfig::with_lab_override(true)` in the app's own config. Cargo adds features up, so another crate can turn the feature on; it changes nothing until the app's config allows the override. An app that ships to users turns on neither.
- **Who can use it:** on a Mac any unsandboxed process of the user can start the app with `--lab`.
- **What it skips:** a lab root (`AppConfig::with_lab_root`) replaces the app's normal root, so an unlock screen there is skipped unless the lab root builds it too.

### The numbers about drawing

One switch is in every Android build: `adb shell setprop debug.framebind.frame_stats 1` turns on the log line `frames=`, with counts and times of the frames drawn, and facts about the graphics chip in the `vulkan=` line. They hold no text, no key and no name, and the switch changes nothing else in the app. Another app can neither set the property nor read the log; somebody with adb access to the phone can do both.

An app that also sets `RendererConfig::with_frame_report(true)` logs the `report` line, which counts what is drawn by kind. The number of glyphs is one of them, so on a screen that shows a secret in clear, somebody who reads the log can tell about how long it is.

- **Default:** off in a release build. The property has to be set by hand after each start of the phone. A debug build logs the `frames=` line always.
- **In an app that ships:** leave the frame report off, as it is by default.

### Panic messages and logs

The host sets a panic hook that writes one log line, `panic_at=<file name>:<line>` (a `mod.rs` file with its folder), and never reads the message, the payload or the thread name. The framework logs no user text, payload, key, token or secret on either side of the JNI boundary, and its Kotlin code does not log. `Debug` output of anything that holds text or a payload shows lengths only.

- **Default:** on.
- **Turn off:** no switch. A hook the app sets after the host's replaces it, and the app then owns what its hook prints. An app keeps `panic = "unwind"`: under `abort`, std copies the message where a crash report prints it.

### No path of the machine that built the app

A Rust program keeps the names of its source files for its panic messages, in full: `/Users/<name>/…` for whoever built it. The release profile of a new app removes them with Cargo's `trim-paths = "object"`: a file of the app reads `./crates/…`, a dependency `/cargo/registry/…`.

- **Default:** on in an app from `framebind create` and in the framework's own builds, release only. A debug build keeps the paths, for the debugger.
- **In an app made before 2026-12-26:** add `trim-paths = "object"` to `[profile.release]` in its `Cargo.toml` (Rust 1.101).
- **Swift in an iPhone or Mac app:** the compiler and the linker get neutral names too, so `#file`, and with it the text of a `fatalError`, is `App/<file>.swift`, in a debug build as well.
- **What it does not cover:** a path your own code or a build script writes into the app as text, and one that C code of a dependency holds.
- **Checked on the iPhone and the Mac:** `framebind build ios release`, `ios-sim release` and `mac release` look for your home folder, Cargo's, rustup's, the app's and Cargo's target folder in every file of the bundle before it is signed, and fail when they find one. The message names the file. A path in C code goes away with `-ffile-prefix-map=<folder>=/src` in `CFLAGS`.
- **Not checked on Android:** `framebind build release` does not search the APK.
- **Checked on Linux and Windows:** `framebind build linux release` and `build windows release` look for your home folder, Cargo's, rustup's and the app's in the program and warn when they find one. A Windows release that names the folder of its PDB file fails. A Linux release's desktop entry holds no path of that machine either; a debug build's holds the build's path. A folder directly under the root, such as `/src` in a container, is found only where a path starts. A path stored in two bytes a letter, or a Windows path with its backslashes doubled, is not found.

### Which DLLs a Windows app loads

A Windows program can take a DLL that lies beside it in place of Windows' own, for example in the Downloads folder. An app from `framebind create` is linked so that the DLLs it imports come from Windows' `System32` only (`/DEPENDENTLOADFLAG:0x800`), and it carries Microsoft's C runtime inside, so it needs no DLL of that.

- **Default:** on in an app with Rust's MSVC target. The GNU toolchain has neither, and its build warns.
- **Checked:** `framebind build windows` reads the finished program. It fails without the flag, when the program delay-loads a DLL (the flag is documented for ordinary imports only), names one by a path or needs one of the C runtime, and when this PC's `System32` lacks a DLL it needs. It warns about any other DLL it does not know as a part of Windows.
- **What it does not cover:** a library loaded as the app runs. The host names `System32` for those it loads itself, and has Windows find its own classes by their registration alone. For your own, and in crates you add, use `LOAD_LIBRARY_SEARCH_SYSTEM32`: a plain `LoadLibrary` looks beside the program first. A Windows older than 10 version 1607 ignores the flag; apps need version 1809. This ran on GitHub's Windows Server only, with false DLLs beside the program.

### Locked pages for secret buffers

A secret `EditBuffer` asks the host to lock the memory of its bytes (`mlock`), so Android does not swap those pages to storage. `locked_memory()` reads `NotAvailable`, `Locked` or `Partial`. A refused lock never stops the buffer; it works unlocked and reads `Partial` until that block is released. The bound is the smaller of 64 pages and the app's `RLIMIT_MEMLOCK`, counted in bytes, so it is 16 pages of 4 KiB on a phone with Android's default limit (4 pages on a phone with 16 KiB pages). The host writes `memlock_kib=<n>` to the log once.

- **Default:** on, for secret buffers only.
- **Turn off:** no switch.
- **Cost:** each locked block keeps a whole page in RAM.

#### On Linux and Windows

The same lock, with each system's own call and limit: `RLIMIT_MEMLOCK` on Linux (8 MiB since Linux 5.16 unless the distribution sets another, 64 KiB before), and on Windows a working set the host raises at start. The first line of the log is `memlock_kib=<n>`. Only secret buffers are locked: other text, its laid-out form and the app's own copies can go to swap. Hibernation writes all memory to disk, locked pages too.

### Crashes on Linux and Windows

A crash can write the app's memory to disk, with whatever the app holds there, passwords and keys among them. The file outlives the app and other programs of the user can read it.

- **On Linux** a release build turns that off before the app is built. The limit for core files is 0, which `systemd-coredump` follows, and the kernel leaves every part of the memory out of what it hands a crash handler that ignores the limit, as Ubuntu's does. A program that the app starts inherits both.
- **On Windows** the dumps of Windows Error Reporting leave the heap out. A full dump that someone set up for the app (`LocalDumps`) holds everything.
- **Default:** on. On Linux a build with debug assertions leaves the system's setting alone, for the debugger.
- **Turn off, for a developer:** `AppConfig::allow_core_dumps()` on Linux. Never in an app people use.
- **What it does not cover:** another program of the same user can read the live process's memory, as it can on most desktops. The switch against that would also keep the desktop from seeing who asks for its file picker and settings, and it would refuse the app.

### Memory tagging

Where the phone supports Arm's memory tagging, it catches memory-safety bugs in the framework's `unsafe` code. A release build must name `android:memtagMode` on `<application>`; the Gradle plugin fails the build otherwise. The gallery uses `sync` in debug and `async` in release.

- **Default:** the build requires a choice.
- **Turn off:** `android:memtagMode="off"` is accepted.
- **Limit:** the tagging runs only on phones that have it and run with it on.

### The secure store

The plugin `framebind-plugin-secure-store` keeps an app's small secrets by name in the system's own store. The framework adds no protection of its own to what the system gives. The app states the strength it accepts, and a system that gives less refuses the call before anything is stored.

Who can read a secret:

| | Android | iPhone | Mac, signed with a profile | Linux | Windows |
| --- | --- | --- | --- | --- | --- |
| Kept in | a file of the app, encrypted with AES-256-GCM under a key in the Android Keystore | the Keychain, for this device and while it is unlocked | the data protection keychain, the same way | the user's keyring, over the Secret Service | a file of the app, encrypted by Windows for the signed-in user (DPAPI) |
| Another program of the user | no | no; apps that the developer put into the same access group can | as on the iPhone | **yes, while the keyring is open. It can also replace and delete the secret** | **yes. It can also replace and delete the secret** |
| Root or an administrator | yes | count on it | count on it | yes | yes |
| Someone with a copy of the disk | the key is not in the files; where hardware holds it, it does not leave the device | not looked at | not looked at | as well as the keyring's password protects it; an empty one leaves the secrets unencrypted | stopped as well as the Windows password is strong; with the password, or an empty one, **not stopped** |
| `SecureStore::app_only()` | stores | stores | stores | keeps nothing (`TooWeak`) | keeps nothing (`TooWeak`) |

- **Default:** none. There is no store without a named strength, and no call falls back to a weaker one.
- **A Mac app without a provisioning profile has no store:** every call is `NotSigned`, and the login keychain is not used in its place. A Mac app without the hardened runtime is open to other programs, which can run their code inside it.
- **`in_hardware()` keeps no program out.** It asks that hardware holds the key. On Linux and Windows it is `NoHardware`: the plugin keeps no key in a PC's security chip. On Android it is `NoHardware` where the Keystore holds the key in software.
- **A locked Android phone:** the key does not ask for an unlocked phone. Once the user has unlocked the phone after its last start, code that runs as the app, root, or a forensic tool that can run code there can read the secrets while the screen is locked. Before that first unlock every call is `Locked`.
- **A vault on Linux and Windows** keeps no key there that opens it by itself, and takes what `get` returns as input from outside: another program can have planted it.
- **What shows:** the names of the secrets are not encrypted on any system. On Windows they are file names, on Linux attributes of the keyring's items.
- **On the session bus of Linux** a secret crosses as it is, over the user's own socket.
- **After `clear`** a backup can still hold a secret on Linux and Windows, and so can KeePassXC's recycle bin and history. An uninstall leaves the secrets on the Mac, Linux and Windows.
- **In memory:** the plugin wipes each buffer of its own that held a secret. Not wiped: what the app copies, and the copies that the system's libraries make in the app's process. The plugin logs nothing, and its errors hold no name and no byte of a secret.
- **Not run:** no iPhone and no Mac app with a profile has run the plugin, so its two columns rest on Apple's documentation, on tests and on a simulator. The Android half ran on one real phone and two virtual ones, the Linux half with three keyrings and nobody at a window, the Windows half on Windows Server and Windows 11 on Arm. In a simulator `app_only()` works and protects nothing.

How an app uses it: [Secrets](guides/building-an-app.md#secrets).

### Notifications

A notification leaves the app. The plugin `framebind-plugin-notifications` hands the system the title, the text, the channel's id and name where the system uses them, and a few numbers: which notification it is, where a tap leads and, on Apple's systems, when the app started and when a scheduled one is due. The system shows them outside the app, and programs that may read notifications read them.

- **What is posted by default:** at `LockScreen::Hidden` Android gets the title and the text, and a secure locked screen shows neither; with several notifications Android can show a summary of its own there, with the app's name and icon. **The iPhone, the Mac, Linux and Windows get the title alone, and a locked screen can show it.**
- **Text of the user's** goes in through `Notification::with_user_text` alone. `Notification::fixed` takes a `&'static str`, so a `String` does not compile there. A user's text that is kept in a `static` or leaked does compile.
- **What the system keeps:** on Android the text of a scheduled notification waits in the memory of the system's process, where the system and root can read it; a restart of the phone drops it. GNOME writes the title and the text to the disk, unencrypted, until the notification is removed; count on the same on Windows. A paired watch, a mirrored screen and a system's history can hold copies.
- **`clear`** takes away every notification of the plugin, shown and scheduled, from earlier runs too. It reaches no copy, and nothing calls it for the app: an app calls it when it locks and signs out, and at its start when it starts locked.
- **A tap is no proof.** On Linux and Windows any program of the user can start the app with a false one, which gives it two numbers and nothing more. On Windows such a program can also change the registry keys by which Windows starts the app for a click. A tap opens no lock.
- **In memory:** the plugin wipes its own copies of a text. The strings that the system's libraries make of it are not wiped. Nothing is logged.
- **Not looked at:** no person has seen a notification of the plugin on a locked screen of any system.

How an app uses it: [Notifications](guides/building-an-app.md#notifications).

### Hostile input and the build

- **Fonts:** every font file is checked before any parser reads it (its table directory, table counts and variation stores). On Android, only files on system partitions are mapped. A font that fails the check, or that makes a parser or the shaper panic while it is opened, is refused. A font that causes a panic later, while text is shaped or drawn, is retired: it draws nothing more, and the app keeps running. The code that reads fonts, their colour glyphs and their PNG bitmaps (`framebind-text`, read-fonts, harfrust) forbids `unsafe`.
- **Slow fonts:** glyphs are drawn on the UI thread, so each has a budget of work, counted before it is done ([D-TEXT-12](decisions.md#d-text-12)). A glyph past it is blank, or a colour glyph its plain outline, is not tried again, and leaves the font's other glyphs working. A crafted outline takes at most about 1 ms up to 558 px, and more above that, up to 4 ms at 2,000 px, because real glyphs of that size need it (Apple M4, release build). A font whose axes take longer than about a millisecond to place at a weight is refused when it opens. **What it leaves open:** a crafted `COLR` glyph takes up to about 2.6 ms at 32 px, 4.3 ms at 100 px, 35 ms at 400 px and 0.15 s at 850 px, because the budgets are three and four times what real emoji need; a crafted `GSUB` table holds shaping for about 46 ms for a run of 100 characters. A page of many crafted glyphs does not hold the app: a frame starts new glyphs until about 1.5 ms of work is spent, 8 ms when all of the window's text is new, and the lines that need more come in the next frames ([D-TEXT-13](decisions.md#d-text-13)); 1,000 different ones at 32 px take 334 frames. Meanwhile a label that is on screen stays when its letters change, and the texts of a dialog over the page that need letters never shown before come one a frame, from its second frame on, so its button is there without its label for a frame or a few. A page of more of them than the atlas holds asks for frames until each was tried once. No memory is exposed. An app that loads fonts from outside (downloads, documents, files the user picks) is exposed to that ([the reference](reference/framebind-text.md#font) has the detail).
- **Plugin channels:** a channel marked `sensitive` wipes every Rust buffer that held one of its payloads, and its Kotlin half zero-fills the byte arrays. A call whose two halves disagree about the flag is refused, and the half's copy of its payload zero-filled ([D-PLUGIN-21](decisions.md#d-plugin-21)). An event is wiped on both sides on every channel, as listening carries no flag that could show a mismatch. The Live Updates plugin copies its texts into Android's notification service, which shows them outside the app; its docs say not to put private data there, and its lock screen mode is `Hidden` unless the app picks another. `Hidden` keeps a live update off Android's lock screen. A platform half written in Rust whose platform cannot promise that gets the title and the progress only, never the text, the chip text or the countdown, and the title, and a progress the platform draws, can show on a locked screen there: the iPhone, the Mac and Linux. On Linux the texts go to the desktop portal and the desktop's notification server: `Hidden` posts the title with a hint that the desktop may ignore, a desktop's own history can keep what has expired, and GNOME writes the title and the text to the disk until the live update's end. An `end_all` at lock or sign-out runs after every show sent before it and removes what they posted, with no further call needed: an end that a full queue refuses is sent again until it is taken, and a platform half written in Rust makes a removal that failed again until it succeeds, both at waits of a second to a minute while the app runs. At the app's close the removal is tried once; what is left then is removed at the first live update call of the next run. The HTTPS plugin's Android half uses the platform's process-wide TLS defaults (`HttpsURLConnection.setDefaultSSLSocketFactory`, `setDefaultHostnameVerifier`), which the platform copies into each connection, so they decide its trust; an installed process-wide `java.net.Authenticator` can answer a 401 with a second request that carries an `Authorization` header. An app keeps all three unset (any code in its process can set them, a third-party SDK included); the plugin does not detect them.
- **Manifest rules:** every variant's merged manifest is checked at build time. A build fails on backup enabled, data-extraction rules that are missing or let any part of the app's data into a cloud backup or a transfer to another device, cleartext traffic, an app that requests `INTERNET` without a network security config, a network security config that allows clear text or trusts user-installed CAs (user CAs pass only in a debuggable variant's `debug-overrides`, and only with the named line `security.off.user-ca-in-debug`), a `values` alias of one of those two files, a target SDK below 28, an exported component other than the launcher, a provider that grants URI permissions, a shared user id, a direct-boot component, a debuggable flag in a variant that is not debuggable, and a release without `memtagMode`. Every permission the merged manifest requests must be listed in `framebind-app.properties`, so a plugin or library cannot add one unseen. The named line `security.off.user-ca-in-debug` is the one switch, and it affects debuggable variants only; there is no other switch for these rules.
- **Runtime permissions, one plugin each:** the host requests no runtime permission of its own. A permission belongs to the one plugin that needs it: the plugin declares it in its own manifest, so an app carries only the permissions of the plugins it adds, and each must be listed in `framebind-app.properties` (above). A plugin asks for it when it needs it, through `PluginHost.requestPermissionState`, which answers `NOT_DECLARED` without asking for a permission the merged manifest does not request. To tell a permission refused for good from one never asked for, the host keeps one entry per refused permission name in a private preferences file (`dev.framebind.host.permission_refusals`): the name only, no state, time or user data; it is gone with an uninstall or the app's data, and is in no backup while backups stay off.
- **Dependencies:** `android/gradle/verification-metadata.xml` holds a SHA-256 for every artifact of the `android/` Gradle build; Gradle fails on a different or unlisted artifact. Builds with their own Gradle root (the benchmark twins, an app's own root) are not covered. `cargo deny check` runs licence, ban and advisory checks on the Rust dependencies; the public repository's CI runs it for each pull request, and its advisory check once a day. Its config ignores three advisories, each of which marks a D-Bus library of the Linux host as unmaintained.
- **`unsafe`:** it exists only in the renderer, the Android host (JNI, `mmap`, `mlock`, the allocator, the `AImageDecoder` calls in `image_decoder/platform.rs`), the Apple host (the shell's pointers, the font entries, the ImageIO, Core Graphics and Core Foundation calls of its image decoder and asset reader, the accessibility classes), the Windows and Linux hosts, the plugins' Apple and desktop halves (their calls to the system and to libcurl), the test harness's allocators, the `app!` expansion and the vendored accessibility adapter. The other crates forbid it. Each block has a comment that states what makes it sound.
- **Pictures an app names on Linux and Windows:** the reader of files (`framebind_host::files`) and of the app's own pictures (`framebind_host::assets`) take a path as hostile input.
  - On Windows, opening a path on another machine makes Windows sign in to it, so a path from outside could send the user's sign-in proof to a stranger. The file reader opens a plain path on a drive only, and refuses every other form before any open, device and stream names among them.
  - An asset path cannot leave the app's folder: not by `..`, not by a link, and on Windows by no junction. On Windows a link in that folder is refused before it is followed.
  - The folder comes from the program's own path. No environment variable moves it.
  - **What is left:** on Windows a drive letter the user joined to a share and, for a file the app names, a link on the disk that leads to one are followed. An asset is not protected from someone who can write its folder: they can change the picture, and nearly always the program too, and on Windows a link to a share they put there between the check and the open is followed. A picture that must not be swapped goes into the program (`Image::from_static`).
- **Fuzzing:** twenty-three fuzz targets (`codec_reader`, `fonts_xml`, `colr`, `font_open`, `shape`, `outline`, `strike_png`, `ime_edit`, `decode_utf16`, `https_reply`, `https_request`, `image_plan`, `file_picker_reply`, `file_picker_request`, `live_update_show`, `notifications_show`, `secure_store_reply`, `secure_store_request`, `secure_store_blob`, `settings_file`, `image_profile`, `image_decode` and, on a Mac, `image_io`) in `fuzz/` feed random bytes to the decoders of outside input: plugin messages, the system fonts list, font files (opening, shaping, outlines, colour glyphs and their PNG bitmaps), keyboard edits, UTF-16 text, the HTTPS plugin's requests and replies, the numbers Android's image decoder reads from a picture's header, the file picker's replies, the secure store's messages and its file on Windows, and the pictures that Linux and Windows decode. The public repository's CI is set to run each of them once a week, for 5 or 15 minutes. They are not among the checks of a change. The five font targets (`colr`, `font_open`, `shape`, `outline`, `strike_png`) each ran for 600 s on 2026-12-21 with no crash and no hang. A fuzz run does not measure the slow fonts described above.
- **App settings are plain:** `framebind-settings` keeps an app's settings unencrypted in one file and is not for secrets; its docs say so first, since nothing in it can tell a password from a colour. On Unix systems the folder it makes has mode 0700 and the file 0600, and it refuses a folder that is a symbolic link or another user's. A file it reads is hostile input: it is decoded strictly, at most 64 KiB, and refused whole (fuzz target `settings_file`). It logs nothing, and `Debug` prints counts.

## What the framework cannot protect

- **The keyboard.** The keyboard app sees every character typed. Framebind asks it not to learn or suggest from secret fields; a keyboard may ignore that. On the iPhone a secret field asks for secure entry, for which iOS puts its own keyboard in place of a third-party one (not checked on a device); in every other field, a note or a search among them, a keyboard the user installed sees the text. Framebind has no switch that refuses such keyboards. An app refuses them for all its fields in its own `AppDelegate`: `application(_:shouldAllowExtensionPointIdentifier:)` returns false for `.keyboard`. The text passes between the keyboard and the app through system memory the app cannot clear.
- **Stack slots.** A character typed on a hardware keyboard is encoded into a stack buffer that Framebind wipes after the edit. It also passes through other stack slots (the JNI arguments, the key event) that nothing wipes, until later calls overwrite them.
- **Java strings.** Text that passes through the Android runtime as a string cannot be wiped: what the keyboard sends, what an autofill service fills (Android keeps that until the activity ends), what the user pastes or copies, what accessibility services read, and text a plugin decodes as a string.
- **Java arrays.** Framebind zero-fills the byte arrays that held the payloads of a sensitive plugin channel, and every array given to `emit`. The runtime's garbage collector can move an array and leave an older copy behind for a time. In the Android 16 runtime source that was read, the copying and compacting collectors clear or release the space they moved from when the collection ends. This was read in the source and is not measured on a phone.
- **What a desktop keeps.** On Linux and Windows other programs of the user run beside the app with the user's rights. They can read its memory, its files and the clipboard, and take pictures of the screen; the protections above are for what stays behind and what is seen in passing.
- **The clipboard.** A copied secret lives in a system service and in any clipboard-history app or keyboard that read it. Framebind marks it sensitive (Android 13 and later), clears it as described above, and refuses to copy a revealed secret on older versions. It cannot recall a copy another app already made, and the clear does not reach the history a keyboard or clipboard manager keeps (one third-party keyboard kept the copy in a test on 2026-12-06 and pasted the real text from it). On a phone that limits clipboard writes to the foreground, the clear of a backgrounded app is refused by the system, so the copy stays until the app is in front again (see the limits above).
- **Accessibility services.** An enabled accessibility service receives the text of a revealed secret in its own process. Android 14 and later limit this to services that declare themselves accessibility tools, a declaration Android does not verify; Android 11 to 13 do not limit it.
- **The screen.** The final pixels belong to the system's compositor. `FLAG_SECURE` blocks screenshots, screen recording and the app-switcher preview, and the host draws the masked screen when the app leaves. A person looking at the screen or a camera sees what is shown. A rooted phone can change the system that enforces the flag; Framebind makes no claim that `FLAG_SECURE` holds against root, which is out of scope above. In a build that allows screenshots, Android takes the app-switcher preview before the masked frame is drawn, so the preview shows the screen as it was, a revealed secret included.
- **Root and live memory.** A rooted phone, or a forensic tool on a phone unlocked since it started, can read the app's memory while it runs.
- **The secure store.** On Windows and Linux any program that the user runs can read, replace and delete what the plugin keeps, and on Android code that runs as the app, and root, can read it while the phone is locked: [the secure store](#the-secure-store).
- **Crashes.** A native crash report holds bytes near the registers at the moment of the crash, and `mlock` does not stop that.
- **Freed graphics memory.** Framebind clears its glyph textures before it frees them. Whether the graphics driver clears other freed memory before giving it to another app depends on the driver.
- **Swap.** On phones that swap memory to storage, only the pages of secret buffers are kept in RAM, and only up to the bound above. Other memory can be swapped.
- **The shaper's own buffers.** The text shaper's working memory cannot be reached through its API. Only the zeroing allocator covers it.
- **The app's own state.** The wipe does not reach an app's signals, the values it provides to its views or keeps per app (`provide`, `app_local`), its buffers, or the screens it keeps in the tree. A secret text the app holds in a plain buffer stays there until the app drops it.
- **The size of text on screen.** The background wipe and `wipe_sensitive()` keep the sizes layout gave each element, and the row heights a measured list keeps for rows it built (an index in `framebind-widgets`, dropped with the list). A row's height can tell how many lines its text had, never what it said. The index's `Debug` prints counts only.
- **Overlays that cover only part of the screen.** The host drops touches that arrive while another app's window covers the app where the finger landed. A touch that lands outside the covering window passes (`FLAG_WINDOW_IS_PARTIALLY_OBSCURED`), so an overlay that redraws part of the screen and takes no touch is not detected.
- **An overlay that appears after a touch began.** Android decides whether a window is covered when a finger goes down. An overlay that appears after the finger is down does not make the gesture's later events obscured, so the touch already under way, its lift included, still reaches the app. Android 12 and later block touches through an untrusted overlay, and hiding overlays (an app that holds `HIDE_OVERLAY_WINDOWS`) stops one from appearing.
- **Text given to a live update.** It leaves the app and is shown by the system and read by every app with notification access.
- **Text given to a notification.** It leaves the app in the same way, and `clear` does not reach every copy: [notifications](#notifications).
- **Apps that turn protections off.** An app built on Framebind can turn off the wiping allocator, the background wipe, the touch filter or memory tagging, and can allow screenshots (meant for local test builds). Each is on by default or required to be chosen. The zeroing allocator's opt-out needs a written reason in the app's settings file.
- **Checks not run.** The Windows host has run on GitHub's Windows Server and its Windows 11 on Arm only: on no graphics card, and with no real input method. The Linux host has run on no real desktop: how GNOME and KDE tell it of a hidden window and a locked session, and that a copied password is gone from KDE's clipboard after 60 s, is read in their sources and tested on stand-ins, not seen. The tests run on the host. The time the purge and the first frame after a return take, the clipboard alarm on phones with autostart limits, the overlay protections against a real overlay app, memory tagging on a phone that has it, and the locked-page status after typing in a password field have not been measured or observed on a device.

## Reporting a security problem

Write to **security@framebind.dev**, in English. Please do not open a public issue or pull request for it: that shows the problem to everybody before there is a fix.

Say what an attacker can do, on which platform and version, and how to repeat it. A small example app or a failing test helps most. Do not send real passwords or other people's data.

We answer you, tell you whether we can repeat it, and tell you when a fix is out. If you wish, the release notes name you. There is no reward programme.
