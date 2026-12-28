# Host contract

What a platform host must do, for someone who writes a host for a new platform or changes one of the four that exist: Android (`framebind-android`), Apple (`framebind-apple`, iPhone and Mac), Linux (`framebind-linux`, Wayland) and Windows (`framebind-windows`).

Paths are relative to the repository's root. Where this document and the code disagree, the code is right: fix this document. [`architecture.md`](architecture.md) explains how the framework works and [`security.md`](security.md) what is and is not protected; this document holds the duties.

## How to read this document

A **host** is the platform layer that runs an app. It owns the `App` (`crates/framebind-core/src/app/`), feeds it the platform's input and settings, draws what it paints and carries out what it asks for. It has two halves: a **Rust half** that holds the app, and a **shell** that receives the platform's callbacks and passes plain values to the Rust half (Kotlin on Android, Swift on Apple; on Linux and Windows the shell is Rust too).

Do not build the Rust half on `App` directly. Build it on `HostCore` (`crates/framebind-host/src/host/`), which all four hosts use and which already does much of what follows. [Section 20](#20-what-a-new-host-reuses-and-what-it-writes) lists what you get and what you write. Where a rule below names a `HostCore` method, call that and not the `App` method behind it.

| Term | Meaning |
| --- | --- |
| dp | Logical pixel. Layout, styles and handler positions are in dp. px = dp × scale (`Env::scale`). On Apple systems one dp is one point. |
| px | A physical pixel of the drawing surface. Positions and sizes that cross into the host are in px. |
| UI thread | The thread that owns the `App`: the platform's main thread. |
| Frame clock | One monotonic clock in ns that frame times and input times share. |
| Wanted | A call returned `true`: the app wants a frame at the next vsync. |
| At rest | Nothing moves and nothing changed. No frame is drawn and no timer runs, except the host's clear of a sensitive clipboard copy (section 8). |

## 1. Process and app creation

### Start

- The app is declared by one macro line: `framebind_android::app!`, `framebind_apple::app!` or `framebind_desktop::app!`, each with a closure that returns an `AppConfig` (`AppConfig::new(root)`). The line also installs the zeroing allocator (section 14, duty 10). A new platform needs a macro of its own with the same three forms: default, own allocator, and `zero_on_free = off`.
- Install the panic hook first, then the page lock, then build the app (section 14, duties 7 and 12).
- Load the system fonts before the app is built (section 10).
- Check the allocator choice with `check_zero_on_free(config, info)`: a config that does not come from an `app!` line is refused. A desktop host calls `start_declared_app`, which also builds the config inside the guard and checks its `WindowIdentity` (`start_error=BadWindowIdentity`, exit code 2).
- Build the app once, on the UI thread, inside `init_guarded`: `HostCore::new` for a host whose shell runs plugins, `HostCore::with_shell_plugins(.., ShellPlugins::None)` for one that does not. A panic logs `render_error=AppInit`. A failure must show the user a start-up error, not end the process without a word.
- Keep the host until the platform destroys it. Then close the plugins and drop it (section 13).
- If the shell names the host by a handle, use a number and never an address. `framebind_host::handles` does this: a table per thread, at most `MAX_LIVE_HOSTS` (8), handles never reused, 0 never issued, and a nested entry for a host that is in use finds nothing.

`HostCore` connects the plugin side for you, and sends the calls that the root view made while it was built (at most `MAX_HELD_CALLS`, 256). `App::set_toolkit_name` is optional; accessibility services see the name.

### Host values

What the host knows at start reaches the app as one `HostValues`, passed with `AppConfig::with_host_values` before the app is built, so `app_folders()`, `device_info()` and `app_version()` answer while the root view is built.

| Part | Built from | Note |
| --- | --- | --- |
| `AppFolders` | `files`, `cache`, `no_backup` | Read them at every start, since a platform may move them. |
| `DeviceInfo` | OS name, version and level, maker, model | |
| `AppVersion` | version name, build number | |
| `Locale`, `SystemAccent` | the device's | The start values of `Env::locale` and `Env::system_accent`. |

- Build each part through its checked constructor and leave a refused part out: a relative or oversized path, a path with NUL, a text over `MAX_DEVICE_TEXT_BYTES` (128) or with a control character, a tag `Locale::parse` refuses, an accent that is not opaque.
- Log one fixed line that names the refused part, never its value.
- A part that is not set answers `None`; the locale then starts at `und`.

The Android host sets all of these. The Linux and Windows hosts set the folders only. The Apple host sets none.

On Linux and Windows the folders come from `framebind_host::app_folders` (`with_app_folders`, `xdg_folders`, `local_folders`), and folders the app set itself win. On Linux they are under `$XDG_DATA_HOME`, `$XDG_STATE_HOME` and `$XDG_CACHE_HOME` (else the usual folders in the home), each with the app id; a missing one is made with mode 0700, and one that is a link, belongs to another user or can be written by everyone is refused. On Windows they are under one folder of the local app data. Whoever starts the program can choose the folders through the environment (`USERPROFILE` on Windows), so do not treat their place as proof of anything.

### Files and pictures

The host installs the ports through which the app reads pictures and files. Without one, the matching pictures fail.

- **Files.** `App::set_file_reader` with `framebind_host::files::HostFiles`. Every host installs it. It refuses what is not a plain file of a sane size: before the open a relative path, a `..`, and paths under `/proc` and `/sys` (on Windows: a network share, a `\\?\` or `\\.\` path, a device name, a second `:`); after it, another kind of file, a size of 0 or over the cap, and a size that changed while it was read. It opens so that a FIFO never blocks. The source says where the Apple and Windows rules differ.
- **Assets.** `App::set_asset_reader` with the platform's reader of the app's own pictures. Linux and Windows use `FolderAssets::of_program(app_id)`: `assets` beside the program, or `../share/<app id>/assets` for a program in a `bin` folder. No environment variable is read, and nothing outside the folder is reached. Android reads through `AAssetManager` and Apple the bundle's `assets/`.
- **Decoder.** `App::set_image_decoder`. Linux and Windows use `framebind-image-decoder` (the feature `pictures`); Android and Apple use the system's decoder. A decoder must check the source's size before it allocates for it ([pictures](security.md#pictures-in-the-image-cache)).

A desktop host calls `framebind_host::driver::start_core`, which builds the app and installs all three.

An asset reader that holds a platform object must outlive every read in flight: at destroy, take the reader out of the app, drop the app (which closes its decode pool), then wait for the reads still inside platform calls before you release the object.

### Desktop apps

A Linux or Windows app is a binary whose `app!` line writes `fn main`, which calls `run`. The window's title and app id come from the app's `WindowIdentity`, else the program's file name. `run` writes every line to standard error (on Windows also to `OutputDebugStringW`) and returns 0 after a close, 2 for a refused start, 3 when no renderer starts and 4 when there is no window or event loop. On a system with no desktop host, `framebind-desktop` returns 5.

## 2. The window surface and its lifecycle

A window has one drawing surface, sized in px, with a known scale. `SurfaceSlot` (`framebind-host/src/surface/`) holds it.

- Create the surface with `SurfaceSlot::create(host, window, size, make)`. `make` builds the backend with the `RendererConfig` it is given: pass it on unchanged. `HostCore::attach` then redraws everything, sends the whole glyph atlas and all pictures again (a new surface is blank) and starts the render thread.
- A new size of the same window is `HostCore::resize`. Another native window, even behind the same platform object, is a new surface: `SurfaceSlot::change` compares them.
- **The backend must be dropped before the platform frees the surface.** `SurfaceSlot::release` does it: it returns only after the render thread dropped the backend, and then releases the window. Do this from the platform's "surface destroyed" callback, before it returns.
- A window that outlives its host is as wrong: destroy the host before the object that owns the surface.
- Every size and scale from the OS must be checked before the app sees it. On desktops pass them through `viewport_from_window`: a side from 1 to `MAX_SURFACE_SIDE_PX` (16,384), a scale that is finite and from `MIN_DISPLAY_SCALE` to `MAX_DISPLAY_SCALE` (0.25 to 16). A refused value changes nothing.
- A desktop host opens a new window at the app's start size (`AppConfig::window_size_dp`) and holds the user to its smallest size (`min_window_size_dp`), where the app set them and the platform allows. Windows and a Mac make both fit the screen's free area; a Linux compositor may ignore the smallest size.
- Where the platform can hold a window back until its first frame, do so. Compare `HostCore::submitted_frames` with `presented_frames` (`u64::MAX` when no frame will come), and give up after a time limit.
- A backend that does not start must show: tell the user, or exit with a `render_error=<kind>` line.

**Apple.** A compositor can lose the last of the first frames on a new layer. Call `HostCore::draw_again_on_new_surfaces` before you attach: the deadline then also asks for two extra frames, about 100 ms and 300 ms after the first ones. A host on a platform with the same fault makes the same call.

**Wayland.** Learned by the Linux host, and likely to hold for any host on Wayland:

- The render thread makes every request on the `wl_surface` from its spawn until it is joined. The Vulkan driver commits from its present there, and a commit from the UI thread in between can be a fatal protocol error under `linux-drm-syncobj-v1`. Make the surface and its first commit before the spawn and destroy it after the join. `HostCore::surface_call` runs a request on the render thread between two frames.
- Keep the buffer scale at 1 and map the buffer to the window with `wp_viewport`. A buffer whose sides are not a multiple of the buffer scale is a fatal error.
- After the first frame, draw only on a frame callback (section 13 has the reason).
- A compositor need not send a callback to a surface with no buffer: draw the first frame at the first configure.

**Windows.** `SetWindowPos`, `ShowWindow`, `DestroyWindow` and many more run the window procedure before they return. The host's window client therefore never calls Windows itself: it returns what it wants done, and the window does it with nothing borrowed. Keep state in a table of your own, not in `GWLP_USERDATA`, which any process of the session can write. Any process can also post a message, so read sizes, pointers and input from the API and not from a message's parameters.

## 3. Frame scheduling

The framework draws only when something changed. The host must:

1. After **every** call into the app, look at what it returned. Wanted: ask for one frame at the next vsync. Not wanted: ask `HostCore::next_deadline_ns`. A time: arrange one frame then, or at the first vsync after it. `None`: arrange nothing.
2. On that vsync, call `HostCore::frame(now_ns, accessibility)`, then do step 1 with its result. Where input comes once per vsync, the frame runs after that vsync's input.
3. Run no periodic timer, no free-running vsync source and no polling loop.
4. Use one monotonic clock for frame times and input times. `HostCore` corrects a bad input time (`touch_time`): a time of 0 or less keeps the last one, a step back keeps the last one, and a step back of more than 10 s is taken as a new base.
5. Cap a deadline wait at 60 s (`MAX_DEADLINE_DELAY_MS`); the capped wake asks again.
6. Draw and schedule nothing without a surface and in the background. `HostCore` answers `None` and draws nothing by itself then.

A deadline can come early: a frame before a sleeping ticker's time draws nothing and asks for no next frame, so ask for the deadline again. After a frame in which the app's code panicked, `next_deadline_ns` asks for one more frame, once: ask it after a panicked call too.

**Flings run by the platform's scroller** (only a host that sets `FlingCurve::Host`; the others get the framework's own curve):

- Set `App::set_fling_config` with `FlingCurve::Host` and the platform's slowest and fastest fling in dp/s, at start and on each change.
- Carry out `FlingStart { id, speed, axis }` (speed in dp/s, forwards along the axis) and `FlingStop { id }`.
- Before each frame, report each running fling once with `App::report_fling(id, travelled, speed, state, time_ns)`: dp travelled, dp/s, `Moving`, `Finished` or `Dropped`, at that frame's time. A first report of 0 at the start speed is normal. A fling with no report for 3 frames is dropped.
- Ask for no frame for a fling, and call nothing while none runs.
- When the scale changes, call `App::drop_host_flings`. Going to the background drops them by itself.

**The wake hook.** Values from other threads (`ui_channel`, `spawn`), plugin replies and decoded pictures ask for no frame. They wake the host.

- `HostCore::new` installs a hook that wakes the plugin queue. A host without that queue must call `HostCore::set_wake` at start.
- The hook runs on any thread. It returns at once, never calls into the host, and arranges one `HostCore::deliver_plugin` on the UI thread, with or without a surface. It must be safe to call and to drop on any thread for as long as anything holds it.
- It is called at most once per delivery, and must not be refused when a queue is full.
- A delivery that returns true wants a frame: go to step 1.

**Desktops** arm their frame source with `VsyncArm` (`framebind-host/src/vsync_arm/`). `after_frame`, `after_input`, `take_tick` and `deadline_reached` say what to do next (`NextWake`): ask for one tick, set the one timer, or nothing. At most one tick is owed. Every tick asked for must reach `take_tick`; if the source can lose one (a surface made again), start over with `VsyncArm::new`. A `Driver` (section 20) does this for you.

**A frame source must not stall.** The Windows host's thread waits for the compositor's clock, and that wait can fail or return at once (the display is off). It then sleeps 16 ms and ticks, so that an asked tick still comes and nothing spins. Its one limit is Windows': while the user drags the window's frame or holds its menu open, Windows runs a loop of its own, and wakes and deadlines wait until the user lets go.

**Linux.** The loop is one `poll` with no timeout over the display, a wake `eventfd` and timers. At rest the process sleeps in it. A hidden window gets no frame callback, so nothing is drawn. The Wayland client library allocates for each frame callback, so this host does not meet the zero-allocation rule of a steady frame; it is the one accepted exception.

**The check run.** A desktop app started with `--check` writes `presented=<n>` once every frame was presented and the app rests, then `rest_frames=<n> rest_cpu_ticks=<n>` after 10 s of rest, and closes. `scripts/build-desktop.sh linux --check` requires both rest numbers to be 0.

## 4. The render thread and presenting

The UI thread never waits on the GPU, except to stop the render thread and to wait for a purge at a move to the background. `RenderThread` (`framebind-host/src/render_thread/`) is that thread, and `HostCore` drives it. [Threads and ownership](architecture.md#2-threads-and-ownership) has what crosses.

What it already does: it keeps only the newest frame and the atlas uploads of the ones it replaced, hands finished scenes back so that a steady frame allocates nothing on either thread, runs purges in order with the frames, redraws a stale frame up to 6 times at 16 ms (a surface that reports its size late, as after a rotation), retries `OutOfDate`, and ends on every other error. It logs a fixed kind, never the driver's text.

A new host must:

- give it a `RenderBackend` for its surface. For a new window kind with Vulkan, implement `framebind_render::vulkan::PlatformSurface` and call `VulkanBackend::new`;
- clear the surface to exactly `FrameOutput::clear`, the straight sRGB clear colour of the same frame, also on a redraw of that scene: the scene leaves out a background of that colour (`HostCore` passes it in the packet);
- expect that drawing can stop: `HostCore::frames_come` is then false and `presented_frames` is `u64::MAX`;
- never let the log sink or the wake hook wait for the UI thread, which may be waiting for this one.

`HostCore::frame_at` also takes the time the frame should be on screen, for a platform that can be told (Android).

**Which backend.** Android and Linux use Vulkan, Apple uses Metal. Windows tries Direct3D 11 on the GPU, then Vulkan, then WARP; `BackendPreference::Vulkan` puts Vulkan first. A window takes one swap chain at a time, so drop a backend that was given up before you make the next. Each one given up logs `render_fallback=<name> reason=<kind>` and the one that starts `render_backend=<name>`. Load system libraries from the system's folder only ([which DLLs a Windows app loads](security.md#which-dlls-a-windows-app-loads)).

## 5. Pointer input: coordinates and units

### Touch

Send every sample, in order, in px from the surface's top left, with its own time on the frame clock, through `HostCore::touch(PointerSample, accent)`. A `PointerSample` uses Android's numbers on every platform: an action (`ACTION_DOWN`, `ACTION_POINTER_DOWN`, `ACTION_MOVE`, `ACTION_UP`, `ACTION_POINTER_UP`, `ACTION_CANCEL`), a pointer id, a tool type (`TOOL_TYPE_FINGER`, `TOOL_TYPE_STYLUS`, `TOOL_TYPE_MOUSE`; an unknown one is a finger), x, y, time, and the flags of the next part.

The host must:

1. send the samples a platform batches between frames, oldest first, each with its own time, since velocity needs them. Do not send predicted samples;
2. give each pointer an id from 0 to 31 that is stable from down to up. A platform with large ids maps them to the lowest free one and drops a 33rd pointer;
3. send `ACTION_DOWN` for the first pointer of a new gesture and `ACTION_POINTER_DOWN` for the others: `ACTION_DOWN` first ends what a lost up left pressed;
4. send `ACTION_CANCEL` when the platform takes the gesture away, the window loses focus or is hidden, or the app pauses. To cancel one pointer and keep the others, use `HostCore::cancel_pointer`.

`HostCore` drops an id above 31 and a down or move at a position that is not finite; an up always goes through, so that the press ends. Only the first pointer drives gestures.

A host with held dead keys (an accent that already shows in the field) passes its `AccentHold`; the others pass `NoAccent`.

### Obscured touches

By default a touch that another app's window covers must not act. Pass the platform's flags in `PointerSample::with_flags`: `FLAG_WINDOW_IS_OBSCURED` (`0x1`) and `FLAG_WINDOW_IS_PARTIALLY_OBSCURED` (`0x2`); other bits are ignored. `HostCore` then:

- drops a pointer that goes down fully covered, until its up;
- cancels every gesture when a pointer that went down clean arrives covered, so that a covered up never taps;
- lets a partly covered touch pass, since the other window is elsewhere.

`AppConfig::accept_obscured_touches` turns this off. It works only where the platform tells. Android works the flags out when a pointer goes down, so a window that appears later does not stop that gesture. Android also hides other apps' overlays for an app that holds `HIDE_OVERLAY_WINDOWS` (section 14, duty 11). Apple, Linux and Windows send no flags.

### Mouse buttons

A host with a mouse sends buttons through `HostCore::mouse_button(sample, button, accent)`, with `PointerButton::{Primary, Secondary, Middle, Back, Forward}`. The primary button is a touch. The host must:

1. use one pointer id for all buttons of a mouse;
2. send each press as a down and each release as an up of the button that changed, at the pointer's position;
3. not send a cancel before the press of another button: it would end a primary press that is down;
4. send motion as moves while the primary button is down, and as hover otherwise, whatever other button is held;
5. send a cancel when the gesture is taken away. It ends the press of every button. Send one too when the platform reports no button down while the app was told of one (a lost release);
6. choose when a right click acts, as the platform's menus do, since the app acts at the up. The macOS and Linux hosts send the down and the up together at the press and nothing at the release; the Windows host sends both as they happen. A right click is never sent as a long press.

The back button goes back inside the app by itself when `App::can_go_back` is true, so send no back of your own for it. While a primary press is down the other buttons do nothing. Android and iPhone hosts send no button other than the primary one.

### Hover and cursor

A host with a mouse or trackpad must:

1. send `HostCore::hover(x_px, y_px, time_ns)` only for a pointer that is not pressed: none while the primary button is down, and one at the release point after the up;
2. send `HostCore::hover_end` when the pointer leaves the window, hides or the window loses focus, and when a touch begins. A touch never hovers;
3. read `HostCore::cursor` after every call and every frame, since a layout change can move what is under a resting pointer, and change the platform's cursor only when the shape changed.

A hover presses nothing and leaves focus and key mode alone. A position that is not finite is ignored. The Android host sends no hover.

### Scroll input

A wheel or a trackpad is scroll input, never pointer events: `HostCore::scroll_input(ScrollInput::new(x_px, y_px, dx_px, dy_px, time_ns, phase))`, in px. The host must:

1. send a wheel notch as one `Step`;
2. send a trackpad scroll as `Begin`, an `Update` per move and one `End { velocity }` in px/s, horizontal then vertical. The `Begin` carries the first move's deltas, which pick the axis and the handler and are not applied, so send the first move again as an `Update`. Wait for a move that is not (0, 0): a `Begin` of (0, 0) counts as vertical;
3. send deltas as the content moves: a positive `dy_px` moves it down. Where the platform already applied the user's natural-scrolling setting, pass its deltas on; do not invert twice;
4. end every scroll it began: an `End` with velocity 0 when the platform cancels or loses it;
5. work the release velocity out itself where the platform gives none, 0 for fingers that rested before they lifted;
6. send no momentum events: the framework glides from the end's velocity.

Values that are not finite are refused and run no handler. The Android host sends no scroll input. A host without a platform scroller calls `HostCore::run_own_flings` once, before the first frame.

A trackpad can also report fingers that come to rest without moving, which should stop a glide. The native Mac host does it by sending a `Begin` that does not move and an `End` with no speed; no other host is told of such fingers. Where a platform uses a two-finger swipe for Back, `App::offer_scroll_begin` says whether a scroll view takes the scroll first.

A host that reads a touchpad through the platform's manipulation engine (Windows' DirectManipulation) must keep it asleep at rest: pump it only from a touchpad contact until the manipulation ends.

## 6. Keys, Back and other input

### Keys

Hardware keys go to the app first: `HostCore::key_event(KeyEvent::new(key, modifiers).with_repeat(..).with_soft(..).with_code(..))`. False leaves the key to the platform, where the platform has a default for it. `soft` is true for a key a soft keyboard sent.

- Say once, with `HostCore::field_key_rules`, how this platform's fields differ. `clipboard_keys`: Shift+Insert pastes, Ctrl+Insert copies, Shift+Delete cuts. `alt_shortcuts`: a character with Alt is a shortcut and never text. Linux and Windows set both; Android and Apple set neither.
- A character made with AltGr must carry neither Ctrl nor Alt, so that it is text.
- The core's shortcuts are Ctrl+A, C, X and V and Ctrl+arrows. A host on a platform with other keys maps them: the Apple rule turns Command and Option into these (`framebind-apple/src/keys/`).
- `KeyCode` is the key's physical place, its usage on the USB HID keyboard page, whatever the layout. `framebind_host::key_codes` has `evdev_key_code` and `windows_key_code`; unknown is `KeyCode::UNKNOWN`. Android and Apple set none. A code says what was typed, so never log one.
- Keep the repeats of a held key with its first down: a repeat of a down the app took is not passed to the platform.
- A host that repeats keys itself (Wayland) must stop when the focus moved (`App::focused_element`), unless the key moves focus or the caret, so that a held letter cannot type into the next field, a password among them. Stop also at release, another key, focus loss, suspend and close.
- While an input method composes, its keys (Escape, the arrows, Return, Space) are its own. While a field's menu shows (`App::menu_keys_wanted`), arrows, Home, End, Return, Space and Escape go to the app before the field's text system.
- A key or character that the platform's text system takes must not reach the app as well, and the other way round.

Dead keys and the Compose key are the host's job where key events arrive raw (Android, Linux): show what waits as composing text, commit the result, and end it when the field, the focus or the caret changes. A secret field is given no composing text.

### Back

Back is `HostCore::back(kind, fraction, edge, accent)` with `BACK_STARTED`, `BACK_PROGRESS` (fraction 0 to 1), `BACK_CANCELLED` or `BACK_INVOKED`, and `EDGE_LEFT`, `EDGE_RIGHT` or `EDGE_NONE`.

- Offer the platform's back gesture only while `HostCore::can_go_back` is true, and read it after every call and frame. On the root screen back belongs to the platform.
- A start or an invoke cancels the touch in progress; `HostCore` does it.
- An unknown kind and a progress that is not finite are ignored; an unknown edge is no edge.
- Escape order: an input method's composition, then the focused field's menu, then the field's text system, then the app's own claim, then Back.

### A menu bar and shortcuts

A platform with a menu bar asks which items are enabled as the menu opens and again when one is chosen: Cut and Copy need a selection, a secret offers neither Cut nor Copy where the host takes no sensitive copy, a read-only field offers neither Cut nor Paste, and with no field focused `App::has_shortcut` says whether the app takes the key. Paste is never enabled by reading the clipboard.

## 7. Text input and the keyboard (IME)

While a text input has the focus, the host connects the platform's keyboard to it. The app keeps the text. The keyboard edits it through calls, and the app tells the keyboard what changed through requests. All offsets that cross are UTF-16 code units. Text that crosses is decoded strictly (a lone surrogate refuses the call) and every copy is wiped after use. `framebind_host::utf16::decode_utf16` accepts at most `MAX_TEXT_UNITS` (512 Ki units).

### Edits in

`HostCore::ime_edit(ImeEdit)`, modelled on Android's `InputConnection`:

| `ImeEdit` | Meaning |
| --- | --- |
| `Commit { text, cursor }` | insert in place of the composition or selection; `cursor` as Android's `newCursorPosition` |
| `Compose { text, cursor }` | set the composing (marked) text |
| `ComposeRegion { start, end }` | mark existing text as composing |
| `FinishComposing` | keep the composing text, end composing |
| `DeleteSurrounding { before, after }` | delete UTF-16 units around the selection |
| `DeleteSurroundingCodePoints { before, after }` | the same in code points |
| `SetSelection { start, end }` | move the selection |
| `BeginBatch`, `EndBatch` | group edits |
| `Action(EnterAction)` | the Enter key's action in a one-line field |
| `Menu(MenuAction)` | Cut, Copy, Paste, SelectAll |
| `Reset` | the platform made a new keyboard connection: composing ends |

**An edit can move the focus**, since it runs the app's code, and the next field may be a secret one. Where the platform gives a range and a text in one event, use `HostCore::ime_replace(range, edit, select)`, which drops the rest once the focus moved. Where a series of edits belongs to one field, use `HostCore::ime_edit_in(field, edit)` with the field from `focused_element`.

### Queries

`App::ime_text(ImeText::{Before(n), After(n), Selected, Range { start, end }})`, `App::ime_selection`, `App::ime_rect(start, end)` (a range's box in window px), `App::ime_offset_at(x_px, y_px)`, `App::input_config` and `App::ime_revision` (tells whether app code rewrote the field). Cap how much text one query returns (Android and Apple: 32 Ki units).

A secret field answers bullets from `ime_text`, `[0, y, 0, height]` from `ime_rect` and its selection's end from `ime_offset_at`, so that neither text nor geometry measured from it leaves.

### Requests out

Take them with `HostCore::next_request` after every call into the app, a frame included. `PlatformRequest` is an exhaustive enum: a host handles every case, and a new case does not compile until it does.

| Request | The host must |
| --- | --- |
| `StartInput { config, selection, len_utf16, focus_moved }` | (re)start the keyboard connection with this config. Show a hidden keyboard only when `focus_moved`, so that a restart leaves a keyboard the user closed closed. |
| `ShowKeyboard` | show the keyboard |
| `HideKeyboard` | hide it |
| `SelectionChanged(selection)` | tell the keyboard the new selection and composing range, unless its own call caused it |
| `Copy { text, sensitive, serial }`, `ClearClipboard { serial }`, `Paste` | section 8 |
| `FlingStart`, `FlingStop` | section 3 |
| `OpenUrl`, `ShareText`, `Haptic`, `OpenAppSettings` | section 8, host actions |

A host that does not serve a request drops it with `framebind_host::driver::drop_request`, which wipes the text of a copy, a link and a share. Requests that are never taken pile up.

### The field's config

`InputConfig { kind, action, suggestions, capitalize, read_only, copy_allowed, autofill }`, with `kind` one of `Text`, `Multiline`, `Email`, `Url`, `Number` and `Secret { revealed }`. One rule decides what is secret: `InputKind::holds_secret`.

- Map the kind, the Enter action and the capitalisation to the platform's keyboard types.
- A secret uses the platform's secure entry, with no suggestions, no learning and no writing tools, revealed or not. Where the platform has a system-wide secure input mode (macOS), turn it on exactly while such a field has the keyboard and the app is active, and off on every way out.
- A field with `suggestions` false gets no correction, spelling or prediction.
- A field with `copy_allowed` false gives the platform no more of its text than the keyboard needs.
- A read-only field takes no edit.

A host whose text service or input method is a library in the app's process (Windows) keeps a secret field apart: it gets no text store, and nothing of it is told. The Windows host also marks the context as closed to the keyboard, which turns the input methods off, and takes the input context from the window while such a field and the window have the focus; the default one is back once another field or none has the focus. An input method that watches keys with a hook of its own is not stopped. The Linux host gives a secret field no input method at all. [Secret fields](security.md#secret-fields) says what each system's keyboard can still read.

### The text service's own rules

- Check every offset, count, text and flag from the platform before the app sees it. Refuse an edit whole, not in part, and then start the connection again with the field's true state.
- Keep no copy of the field's text in the host. A host that must (an input method that asks under a lock) reads it through the queries each time.
- Text that an input method composed for one field must not land in the next one. Where the platform delivers edits late (Wayland's `done` serials, the Mac's one key that brings several calls), drop what belongs to the field that lost the focus.

### Autofill

Only where the platform fills fields. `InputConfig::autofill` is the focused field's hint, or `None`. With no hinted field focused, tell the platform's autofill **nothing**. With one:

- `App::autofill_fields(&mut Vec<AutofillField>)` lists the fields that can be filled now: id, hint, box in window px, config, focused. Never a text or a length. It allocates nothing when the vector has room.
- `HostCore::autofill(id, utf16)` fills one, after the same checks again. Wipe your own copy of the text, on a refusal and a panic too.
- Tell the platform of a field when it gets the focus, never of a value, and save nothing.
- A platform may make the app inactive in the middle of a fill (a password manager's unlock screen, Face ID). Do not end the session or mask the page for that; only a move to the background does.

Android and the Apple hosts carry hints out; Linux and Windows ignore them. [Autofill](security.md#autofill) has what a hint gives away and what stays in the process. One Android note for a host: the autofill menu takes Enter, Space and the arrows while it is open, so the host closes it at the first key typed.

## 8. Clipboard

The host touches the clipboard only on request.

- **Copy** `{ text, sensitive, serial }`: place the text, then call `HostCore::copied(serial)` only once the platform confirmed it. A cut deletes its text at that call, so never confirm a copy that failed or cannot be checked.
- **Sensitive copy** (a revealed secret): keep it out of previews, history and sync where the platform allows. Where it cannot be kept out, refuse the copy and wipe the text. A host that knows this at start says so with `App::set_secret_copies(false)`, so that fields offer no Copy.
- **Clear** a sensitive copy after `SENSITIVE_CLIP_MS` (60 s), also when the user never returns to the app, if the clipboard still holds it. A plain copy that replaced it must not be cleared.
- **Paste**: read the clipboard only for a `Paste` request, then `HostCore::paste(utf16)`. It refuses text that is too long or not UTF-16. A host that reads the clipboard later than it took the request (the desktops) pastes only into the field that had the focus when the app asked. Wipe your copy.
- Never read the clipboard for anything else, except what you need to recognise your own clip (a change count, a timestamp, the owner).

What each system does, and where the clear fails, is in [the clipboard](security.md#the-clipboard) and [the clipboard on Linux](security.md#the-clipboard-on-linux).

### The clear on Android and Apple

**Android** (`Clipboard.kt`, `ClipClearPolicy.kt`). A sensitive copy is refused below API 33 and marked sensitive from 33. The clip is recognised by its timestamp, never by reading its text. A clear that can read the clip's description clears only that clip; one that cannot (the app has no focus) clears blind, and checks again at the next return. An inexact alarm to a receiver that is not exported covers a frozen or ended process. So the clear can be late, can remove a later copy from another app, and does not run for a force-stopped app.

**Apple.** An iPhone host places a sensitive clip on this device only, with a 60 s expiry, and clears it only while the pasteboard's change count is still the copy's. Every other Apple target (the Mac, Catalyst, an iPhone app on a Mac, a simulator) refuses sensitive copies. The shell must say what it runs on (`framebind_host_set_device`); untold counts as not an iPhone. AppKit reads the pasteboard only inside a paste action or the user's own key or click.

### The clear on desktops

`framebind_host::clip_policy::ClipPolicy` decides; it has no clock and no OS call. The host:

- passes each copy, with `ClipOwnership` (the owner and sequence number the OS then reports), to `copied`;
- tells it of `rendered`, `replaced`, core's `clear_requested`, `returned` (back to the front) and `exiting`, and carries out the `ClipDecision` it gets back;
- runs **a timer of its own** on `deadline_ns` and calls `expired`. It is not the frame deadline: a host in the background reports none. Read `deadline_ns` again after each step. The timer's clock must count sleep;
- reads the owner and clears in one step, so that another app's copy is never cleared;
- never clears blind. An owner that cannot be read leaves the clip pending; retry with growing pauses without blocking the UI thread, and try again at close;
- holds a sensitive text only in a wiping buffer, and wipes it when the clip is replaced or cleared.

On Windows, mark a sensitive copy with `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory` and `CanUploadToCloudClipboard`, render its text only when asked, and ignore a posted `WM_DESTROYCLIPBOARD`, which any process can send. On Wayland a copy needs the serial of a press; with none, or with no data device, refuse it. A compositor that keeps its own copy of every clip (GNOME's) gets no sensitive copy unless the app accepts it with `AppConfig::accept_secret_copies_the_desktop_keeps`. Limit the size of what is read. Where a transfer waits on another program (Wayland), do it off the UI thread with a time limit.

### Host actions

`OpenUrl { url }`, `ShareText { text }`, `Haptic(kind)` and `OpenAppSettings` are one shot, with no result to the app. The core checks what goes out: a link is printable ASCII with no `\`, at most `MAX_URL_BYTES` (8 KiB), with a scheme of `URL_SCHEMES` (`https`, `http`, `mailto`, `tel`), and a web link has a host; a text is not empty, has no NUL and is at most `MAX_SHARE_TEXT_BYTES` (64 KiB). In the background nothing is queued and what waits is dropped. At most one of each kind waits.

The host must:

- check the scheme again against `URL_SCHEMES` before it opens a link, since a link starts another app;
- never log a link or a text, and wipe its own copy where the platform's types allow;
- run them only while the app is shown, and drop what comes late;
- drop an action it does not carry out with `drop_request`;
- map every `Haptic` kind (the enum is exhaustive): a kind with no counterpart does nothing.

A link that nothing opens fails without an error to the app. Android and Apple carry the actions out (the Mac has no settings page and drops that one). Linux and Windows drop all four.

## 9. Host state in `Env`

Platform settings reach the app as signals in `Env`. A host must send each value it has a source for before the first frame and on every change. Call the `HostCore` method: it forwards only a change and returns true, and the shell then schedules a frame.

| `Env` field | Written by | Android | Apple | Linux | Windows |
| --- | --- | --- | --- | --- | --- |
| `system_dark` | `HostCore::config` (desktops: `Driver::set_text_settings`) | yes | yes | portal | registry |
| `scale`, `window_size` | `config` (the scale), `attach` and `resize` (the size) | yes | yes | yes | yes |
| `safe_area` | `HostCore::insets`, in px | bars, cutout and keyboard | the window's safe area; on an iPhone and iPad a docked keyboard too | its own header bar | no |
| `keyboard_inset` | `HostCore::keyboard_inset`, in px | yes | iPhone and iPad, 0 for a floating keyboard | no | no |
| `font_scale` | `HostCore::config` | yes | iPhone: text size; Mac: always 1 | GNOME's text scale | text scale |
| (no field) font weight | `HostCore::config`, -999 to 999 | API 31 and later | iPhone: Bold Text as +300; Mac: 0 | no | no |
| `system_reduce_motion` | `HostCore::reduce_motion` | animator scale 0 | iPhone and Mac: Reduce Motion | portal | animations off |
| `power_saving` | `HostCore::power_saving` | battery saver or low RAM | Low Power Mode | portal | energy saver |
| `reduce_transparency` | `HostCore::reduce_transparency` | no | yes | no | yes |
| `increase_contrast` | `HostCore::increase_contrast` | no | yes | yes | yes |
| `foreground` | `HostCore::foreground` | yes | yes | yes | yes |
| `lifecycle` (`Inactive`) | `HostCore::active` | yes | no | no | no |
| `locale` | `HostCore::locale` | yes | no | no | no |
| `system_accent` | `HostCore::system_accent` | yes | no | no | no |
| `density` | `HostCore::control_density` | no (`Touch`) | by idiom: `Compact` on a Mac | `Compact` | `Compact` |
| `fling` | `App::set_fling_config`, `HostCore::run_own_flings` | `Host` | `Decay` | `Decay` | `Decay` |
| `caret_handle` | `App::set_caret_handle` | no | false | no | no |
| `secret_copies` | `App::set_secret_copies` | false below API 33 | true on an iPhone only | false where the desktop keeps clips | no |
| `window_active` | `HostCore::window_active` | no | native Mac | no | no |
| `window_focused` | `HostCore::window_focused` | no | native Mac | no | no |
| `window_frame` | `HostCore::window_frame` | no | no | yes | no |
| `screen_captured`, `secrets_hidden` | `HostCore::screen_captured` | no | iPhone and Catalyst | no | no |
| `backdrop_blur_available` | `App::set_backdrop_blur_available` | no | no | no | no |
| `color_emoji`, `frame_stats`, `frame_report` | `HostCore`, in its frame | shared | shared | shared | shared |

"No" means that the field keeps its start value. An app that chose its own fling curve keeps it on the hosts that run `Decay`. The other fields (`dark`, `dark_override`, `reduce_motion`, `reduce_motion_override`, `glass_level`, `glass_level_override`, `glass_material`, `show_frame_stats`, `focus`, `press`, `touch_input`) are written by the app and the framework, never by a host. `touch_input` follows the pointer kind and the `soft` flag you send.

Rules:

- **Ranges.** `config` ignores a density outside 0.25 to 16 and a font scale that is not finite or not above 0; the core clamps the font scale to 0.5 to 3. A weight adjustment outside -999 to 999 counts as 0 and logs `warning=BadFontWeightAdjustment`. Insets are clamped to 0 to 65,536 px.
- **Check what you read.** A value of the wrong type or out of range keeps the default and is not logged with its value.
- Do not block the first frame on a slow source of settings. The Linux host waits at most 150 ms for the desktop portal, then draws the defaults and redraws when the values come.
- `HostCore::page_color(dark)` gives the colour for a surface before a frame covers it. Keep no colour of your own.
- A platform that reports a screen capture calls `screen_captured` and then draws a frame at once. What the app hides is `HostCore::capture_hiding`; for `CaptureHiding::App` the shell covers the whole app. The app may change its choice (`Env::hide_in_capture`, which starts with `AppConfig::hide_in_capture`) in any call: read `capture_hiding` after each frame and whenever you decide about the cover, with the number of the last frame that had its secrets in it (`HostCore::last_unmasked_frame`). A choice that hides more counts as a capture that starts, and from `App` to `Secrets` the cover waits for frames without the secrets as well. When the call that chose asked for no frame, because it panicked or because no renderer draws, `next_deadline_ns` answers "now" once.
- `window_active` is how the window looks (on a Mac the key or main window); `window_focused` is whether it has the keyboard.

A desktop window whose frame the app draws also reports `window_frame`, sets a top inset for the header bar, and drains `App::take_window_requests` (move, resize, maximise, window menu) after every call.

A setting that changes with no system message needs its own watch (on Windows the text size and the energy saver). Read everything again on your own thread when one fires.

## 10. Fonts

The app ships no fonts. The host finds the system's fonts, builds an ordered fallback chain and loads the bytes without copying large files to the heap where the platform allows.

- Build a `FontCollection` with `FontCollection::from_chain(primary, fallbacks, prefer_lang, load)`, from `ChainFont` entries (a file, a face index or PostScript name, language tags). `FontCollection::single` is the last resort. Put the user's language's CJK face early.
- Start `FontCollection::read_in_background`, so that fallbacks are read on a worker. The UI thread reads only the primary font. If the worker cannot start, log `warning=FontWorkerUnavailable`.
- `HostCore` polls for the worker's answers in its frame and keeps frames coming for them for at most 5 s (`warning=FontsOwed`). A character no font has draws as a box.
- No usable font refuses the start (`start_error=NoFonts` on desktops).
- Load bytes with `framebind_host::mapped_file`: `read_font` (at most `MAX_FONT_BYTES`, 64 MiB) or a mapping.

**Mapping is `unsafe` for a reason.** Nothing may write or cut a mapped file while it is mapped. Map only what only the system can change:

- Android maps below `/system`, `/system_ext`, `/product` and `/vendor` and reads the rest.
- Apple maps only inside the system's font folders, checked as written and again with links resolved, at most 256 MiB (the colour emoji font is large).
- Linux checks its folders with `drop_writable_folders`, then maps with `open_root_owned_in`, which refuses a link and checks the opened file's owner and mode. In a Flatpak sandbox root's files show another owner, so every font is read.
- Windows maps only files below the system's fonts folder that only administrators and the system can change (`open_administrator_owned_in`).

Where the font list comes from: Android reads `/system/etc/fonts.xml`, Apple asks CoreText (cascade list plus one probe per script, since some entries have no file), Linux asks fontconfig (`FcFontSort`), Windows asks DirectWrite for one character per script. Two things that cost others time: fontconfig with no current cache reads every font on its first load, on the UI thread; and on Windows only fonts on a fixed local disk are opened, so no font of another machine is reached.

## 11. Accessibility

The framework builds an AccessKit tree from the last paint. The host hands it to the platform's screen reader through an adapter, carries actions back and raises the adapter's events. Bounds are in dp; the root's transform has the scale.

The adapter implements `AccessibilitySync` (`sync`, `update`, `trees_built`, `deadline_ns`, `forget_tree`), and `HostCore` calls it after each frame, at a move to the background and after a lock. A host without one passes `NoAccessibility`.

The host must:

- **Turn it on only when asked.** `App::set_accessibility_active(true)` when a service or the platform first asks for the tree; `false`, and drop the tree and its copies, when accessibility goes off. Where the platform never says that a client left, drop an unasked tree after a while (the Mac host: 30 s with no screen reader reported).
- **Pace changes.** Take them with `App::accessibility_urgency` and `take_accessibility_change`: urgent ones (focus, typing, actions, announcements) go at once, routine ones at most every 100 ms. `Pacing` and `PendingEvents` in `framebind_host::accessibility_pacing` do this and report the deadline of a held change.
- **Raise no event while you hold the host.** A platform can call back at once. Queue events, and raise them after the call into the app returned; queue an action too where its callback can arrive inside another call. Bound the queues (the hosts: 64 events, 32 or 64 actions).
- Pass actions to `App::accessibility_action`. It checks the target and refuses a number that is not finite. Actions from another thread are queued and wake the UI thread.
- Answer a question that arrives during another call into the host with nothing, and change nothing.
- **Secrets.** A masked secret is a password field of bullets. Never give a secret's text while it is masked. Whether a revealed one is read out follows the platform: Android, Apple read it; Windows calls `App::mask_revealed_secrets(true)`, so bullets are read revealed or not, and no value can be set in a secret field. A Linux adapter must follow Windows.
- **In the background** hand over the masked tree and replace the adapter (`forget_tree`).

`announce` reaches the adapter as live nodes of the next tree; a platform with an announcement call posts them. The Android host marks its nodes data-sensitive. There is no Linux adapter. [Accessibility services](security.md#accessibility-services) has the limits.

## 12. Plugin channel: the native side

A plugin's calls go to native code; replies and events come back from any thread. A platform half is written in Rust ([how](guides/writing-a-plugin.md#a-platform-half-written-in-rust)) or, on Android, in Kotlin.

**A new host should need nothing here**: start with `ShellPlugins::None`. A call on a channel with a Rust half runs there, a call on any other channel is answered `Missing` at once, and a cancel, listen or unlisten there is dropped. Each half has its own pool (at most 8 threads), and one control thread runs every half's other hooks. Call `HostCore::deliver_plugin` when woken, and `HostCore::close_plugins` before a process ends.

A host whose shell has plugins of its own starts with `HostCore::new` and drains `HostCore::plugin_native` (`QueueNative`). Its bridge must keep these guarantees, as Android's does (`android/host/.../plugin/`):

- One pump thread blocks in `QueueNative::wait` and routes each message. The bytes are `encode`'s: kinds call 0, cancel 1, listen 2, unlisten 3, and the one-byte wake 4, which posts one delivery. An unknown kind is dropped.
- A plugin runs on the main thread or on its own pool, sized by its concurrency. A background plugin's cancel, listen, unlisten and scheduled blocks run on one control thread, so that they reach it while a call blocks.
- Bound what waits: at most `MAX_QUEUED` (1,024) calls and `MAX_QUEUED_BYTES` (16 MiB) of payloads, in the queue and in front of each plugin. Past a bound answer `Busy`.
- Replies carry a status (`REPLY_OK` 0, `REPLY_UNKNOWN_METHOD` 1, `REPLY_BAD_MESSAGE` 2, `REPLY_PLUGIN_ERROR` 3, `REPLY_MISSING` 4, `REPLY_HOST_GONE` 5, `REPLY_TOO_LARGE` 6, `REPLY_BUSY` 7; any other counts as a bad message), read by `reply_result`. An error message is cut to 256 characters. The JNI side refuses a payload over 64 MiB.
- Refuse a call whose sensitive flag differs from the plugin's (`BadMessage`), and enforce the plugin's message limit on calls and replies.
- Wipe sensitive payloads and every event's bytes once handed on. A cancel while a call's `onCall` runs wipes its payload only after `onCall` returned.
- At shutdown, in this order: close the queue (pending calls end `HostGone`), let the pump take what waited, stop accepting replies and events, stop the threads, hand each call that never ran to its plugin's `onUnrun`, detach, release the handle. All waits share one budget of 2 s.

Platform permissions belong to the app. The build must fail when the built app asks for a permission or entitlement that the app's list does not name (Android: the `permission.*` keys of `framebind-app.properties`, checked by the Gradle plugin on the merged manifest).

## 13. Lifecycle and memory

### Foreground, active, background

- Tell the app with `HostCore::foreground(bool, accessibility)`. Being covered by a system dialog is not the background: that is `HostCore::active(false)`, which wipes nothing.
- The move to the background must reach the app at once, before the platform takes its picture of the window or stops the process.
- A lost window focus is not the background unless the app asked (`AppConfig::mask_on_focus_loss`, desktops).

`HostCore::foreground(false)` then does the whole move: the frame that masks revealed secrets, the masked tree for accessibility, and, unless `AppConfig::keep_text_in_background`, the wipe of text and pictures, a fresh accessibility adapter, the recycled scenes dropped and one renderer purge. A panic of app code on the way skips none of it. After it no frame is drawn and no deadline reported until `foreground(true)`; replies still reach the app through deliveries. [The wipe](security.md#one-wipe-for-lock-sign-out-and-the-background) and [the purge](security.md#the-renderer-purge) say what is covered. A lock the app asks for (`wipe_sensitive`) needs nothing from the host beyond its frames: `HostCore` sends that purge after the next one.

The host still has to:

- **End open input** first: touches, a held key, a dead key, a scroll, the hover.
- **A platform that refuses GPU work in the background** (iPhone): use `SurfaceSlot::leave_screen(host, accessibility, timeout)` in place of `foreground(false)`. It waits for the masked frame and the purge (the Apple host: at most 1 s, and the renderer's waits end after `MAX_LEAVE_MS`, 3 s), then releases the surface. False means that the surface may still show an earlier frame: cover it. Attach nothing while `is_away`; return with `return_to_screen`, then attach a fresh surface.
- **A platform whose window may not have shown the masked frame:** `HostCore::show_masked_frame` draws it again.
- **Cover the app** where the platform takes its switcher picture before the masked frame is on screen (iPhone). The cover is opaque, goes up when the app is not active, and on any doubt stays up.

**Sources of the move.** Android: `onStop`. Apple: the scene enters the background, or on the native Mac the window is minimised or fully covered. Linux: the configure's `suspended` state, a locked session, and lost keyboard focus if asked. Windows: a minimised window, a locked session, and deactivation if asked; the end of the user's session runs the move and closes the plugins before the message is answered.

A host that learns of a lock from a service must not end the lock because the service is lost. The Linux host reconnects, logs the loss once, masks after 5 s without a `systemd-logind` it was following, and takes the user's own input in the window as the end of a lock.

**Never present twice to a hidden window on Wayland.** Mesa's FIFO present waits with no limit for a frame callback that a hidden window never gets, and the close waits for the render thread. In the background the Linux host draws only when every callback has come, and its purge presents nothing.

### Memory pressure

Call `HostCore::clear_text_caches` (on Android `trim_memory(level)`, which ignores "UI hidden" alone). It wipes the text caches and drops the recycled scenes, with no purge and no mask. Returns true when a frame is wanted. Do not loop on a signal that stays low. Apple and Linux hosts read none.

### Destroy and exit

- Stop platform flings, then shut plugins down, then destroy the host. Dropping `HostCore` closes the plugin queue and halves and waits for no thread.
- A host whose process ends right after (the desktops, the Mac) first gives the app its last call, `HostCore::window_closes`: the handlers of `on_window_close`, and a wait of at most 2 s (`MAX_CLOSE_WAIT_MS`) for the work they started, with the plugins still open. The app is in the background by then. A host that closes after a panic leaves it out, and a phone's host never calls it. Then it calls `HostCore::close_plugins`, which waits at most 500 ms for the halves' `close`.
- On Windows the end of the user's session gives the app the same call before the host answers it.
- Release the surface before the window goes.
- On Linux, `SIGTERM` and `SIGINT` take the same close path as the close button: the masked frame, the app's last call, the clipboard's clear, the plugins, the render thread.

The framework saves no state: a process the system killed starts fresh.

## 14. Security duties

A host must:

1. **Keep the app out of screenshots, recordings and the app switcher** where the platform allows, and say plainly where it does not. Set it before the window exists or is first shown. Android: `FLAG_SECURE`. Windows: `SetWindowDisplayAffinity` (`WDA_EXCLUDEFROMCAPTURE`, or `WDA_MONITOR` on older builds). Apple has no such flag: the iPhone covers the app and hides secrets while captured. Linux offers nothing. An opt-out is for test builds only. See [the screen](security.md#the-screen).
2. **Keep content capture and assistants out.** Android turns content capture off and gives the assistant no view structure; its autofill structure holds only hinted fields, with no text.
3. **Use secure text entry for secrets** (section 7). The keyboard gets no suggestions or learning, and only bullets of a secret.
4. **Wipe every copy of user text the host makes**, on both sides of the boundary where the language allows. Keep such a copy in a buffer that wipes itself, so that a panic wipes it too. Where a language cannot wipe (a Java or Swift `String`), keep it in no field and hand it on in the same call.
5. **Never log user text, payloads, keys or tokens**, also not through `Debug`. The host logs fixed words and numbers. The shell logs nothing of its own.
6. **Treat everything from the platform and the shell as hostile.** Check ranges, lengths, ids, pointers, enum values and encodings in Rust before they reach the app. Refuse an unknown code. This includes compositor events, window messages, D-Bus values and files the OS hands over.
7. **Let no panic cross into the platform, and print no panic message**, since a message can quote user data.
   - Every callback from the platform runs inside a guard that catches the panic, drops its payload, logs `panic=<entry>` and returns a fallback: `framebind_host::boundary::guard_callback`, or `guard_dispatch` for a desktop event loop, which also closes the window and exits with 101.
   - Install the panic hook of `framebind_host::panic_hook` first, at start. It logs file name and line only. It replaces any hook set before it; an app that sets one later owns what it prints.
   - Keep `panic = "unwind"`: with `abort`, the standard library copies the message to the platform's abort message.
8. **Ask for the least privilege.** No permission or entitlement beyond the app's list (section 12).
9. **Persist nothing secret.** The host stores nothing. Keys go to the platform's secure store through a plugin.
10. **Zero freed memory by default.** The `app!` line installs `ZeroOnFree`. Turning it off takes a named option, which the host reads at start (`check_zero_on_free`, logs `zero_on_free=off`). The Android build and the desktop compile also refuse it without a written reason. See [freed memory](security.md#freed-memory-is-zeroed).
11. **Do not let another app's window act on the app.** Pass the obscured flags (section 5), and hide other apps' overlays where an app can opt in (Android: `setHideOverlayWindows` when the app holds `HIDE_OVERLAY_WINDOWS`). Where the platform tells nothing (Linux), say so.
12. **Keep pages that hold a secret in RAM** where the platform can. Install the page lock before the app is built: `framebind_host::page_lock::posix::install` with the platform's constants, or `page_lock::windows::install`. It counts locks per page, since `mlock` does not nest, stays inside the process's limit and logs it once (`memlock_kib=`). A host with no such call installs none. See [locked pages](security.md#locked-pages-for-secret-buffers).

And on desktops:

- **Crash dumps** must not take the heap where the host can prevent it. Linux sets the core limit and the dump filter to 0 in release builds (`AppConfig::allow_core_dumps` restores them); Windows calls `WerSetFlags` to leave the heap out. A dump the user configured is not changed. See [crashes](security.md#crashes-on-linux-and-windows).
- **A refused protection is logged and the host runs on**, one fixed line each (`warning=DisplayAffinity`, `warning=SessionNotification`, `warning=CoreDumps`, `warning=WerFlags`, `limit=capture_monitor`). Never report as protected what was refused.
- **A lab switch** (an environment variable, a system property, a launch argument) exists only in a build with the `lab` feature and is read only when the app's config allows it. Parse it as hostile input, take known keys only and never log its text ([the lab channel](security.md#the-lab-channel)).

## 15. Logging and diagnostics

One log sink, passed to `HostCore` as `Log`. It is called from any thread, the render thread among them. **A line holds fixed words and numbers only**: no text, path, name, message of an error or panic, or driver code.

A host writes to Android's log (tag `Framebind`), through a callback into Swift's `Logger`, or to standard error.

`framebind-host` writes these for you: `frames=`, `report`, `images=`, `warning=<kind>[ count=n]` (the app's and the renderer's warnings, `EffectsCapped`, `EmojiWithoutColor`, `FontsOwed`, `RendererProp`), `memlock_kib=`, `panic_at=file:line`, `panic=<entry>`, `render_error=…`, `background_purge=late`, `background_frame=not_completed`, `background_wipe=panicked`, `plugin_half_refused=…`, `plugin_half_close=…`, `zero_on_free=off`, `limit=folders`.

- `frames=<n> ui_avg_us= ui_p99_us= render_avg_us= render_p99_us= atlas=` once a second while frames are drawn, in debug builds, or when `HostCore::set_frame_stats_logged(true)`. Android turns it on with the property `debug.framebind.frame_stats`. The measuring scripts read this format: keep it. `report …` follows it when the app asked for the frame report.
- The statistics on screen (`Env::frame_stats`, `frame_report`) are written at most once a second, only while the app shows them, and only on a frame drawn anyway. A report never causes a frame.

The hosts add:

| Lines | Meaning |
| --- | --- |
| `fonts=…`, `fonts_chain=<n>`, `fonts_skipped=<n>`, `font_dir_skipped=<n>`, `font_error=<kind>` | what the font loader found |
| `vulkan=major.minor`, `metal=apple<n>` | the backend that was made |
| `render_backend=`, `render_fallback=… reason=`, `render_cpu=1` | Windows' start order; `render_cpu=1` comes before `render_backend=` when Direct3D draws on the CPU (WARP, or a machine with no GPU driver) |
| `start_error=<kind>` | a desktop host refused to start |
| `host_values=Refused …` | a host value was left out (Android) |
| `asset_error=<kind>`, `a11y_error=<entry>` | Android's asset reader or accessibility adapter failed |
| `keyboard_error=`, `clipboard_error=`, `display_error=`, `dbus_error=`, `settings=defaults`, `warning=DbusValueRefused` | a Linux service is missing, lost or answered badly |
| `scale_120ths=<n>`, `decorations=client` or `server` | Linux's window |
| `display=<bits>`, `density=`, `window_active=`, `window_focused=` | a setting reached `Env` (Apple) |
| `limit=<name>`, `warning=AppId`, `warning=ComApartment` | the platform lacks or refused something; the host runs on |
| `screenshots=allowed` | a test build that does not exclude captures (Windows) |
| `lab …`, `lab_error=BadValue` | the lab channel; on Apple a line of counters every 4 s |

## 16. Build and packaging

- The app's Rust code, the framework and the host become one native library per architecture (a binary on desktops), with shaders compiled at build time.
- A build script, one per platform, must check that the shell's entry points are really in the library: `llvm-nm` for `nativeCreate` on Android (`checkNativeLibrary`), `nm` for every function of `framebind_host.h` on Apple (`scripts/build-apple.sh`). A desktop `app!` line writes `fn main`, so a missing one already fails to link. An Android app crate links with `--no-undefined` for the same reason.
- A build must also check what the finished app may load and request: the merged manifest and network config on Android, the required-reason APIs on Apple, the linked libraries on Linux (`readelf -d`) and Windows.
- A release must not carry [the folder paths of the machine that built it](security.md#no-path-of-the-machine-that-built-the-app), and a lab build is never one to give away.
- **Each platform's dependencies never reach another platform's build.** Declare them for their targets; `scripts/check-target-deps.sh` lists each target's tree and fails on a foreign crate.
- Release builds use `lto`, one codegen unit and `strip`.

How to build for each system: [Building an app](guides/building-an-app.md), and `scripts/build-android.sh`, `scripts/build-apple.sh` and `scripts/build-desktop.sh`.

## 17. Tests a host must have

All run on the development machine without a device unless marked. `framebind_host::testing` has a fake backend, a recording log and a counting allocator. The names in brackets are tests that hold the same promise; unless a path is given they are in `crates/framebind-android/src/host/tests/`.

1. **Any root view runs** (`the_host_runs_any_root_view`).
2. **Idle after the first frame**: no frame wanted, no deadline (`idle_after_the_first_frame`); with extra frames for a new surface, after those (`framebind-host/src/host/tests/new_surface.rs`).
3. **No heap operation per steady frame**, on the UI thread and the render thread (`steady_frames_build_in_the_scene_the_renderer_gave_back`, `framebind-host/src/render_thread/tests/`).
4. **Deadlines** follow timers and tickers and are `None` without a surface (`next_deadline_follows_the_app_timers_while_drawing`, `no_surface_means_no_frames_and_no_queued_uploads`).
5. **Surface**: a new one redraws all and gets the rows of the atlas that hold glyphs; frame numbers go on across surfaces (`a_new_surface_redraws_everything_and_gets_every_glyph`, `frame_numbers_go_on_across_surfaces`).
6. **Render thread**: newest packet wins and keeps uploads, stale redraws are bounded, errors stop or go on as in section 4 (`render_thread/tests/`).
7. **Input**: ids bounded, a lost gesture does not block a new one, cancel ends every finger, times follow the clock rule, batched samples in order (`touch_routes_pointer_ids`, `a_new_gesture_is_never_blocked_by_a_lost_one`, `cancel_ends_every_fingers_gesture`, `touch_times_follow_the_clock_rule`). A host with scroll input also refuses unknown phases and values that are not finite, and maps a cancel to an end with no velocity (`framebind-apple/src/ffi/tests/`).
8. **Back** is validated, root back is left to the platform, and a back gesture cancels a held press (`back_with_nothing_to_pop_is_the_platforms`, `back_gesture_cancels_a_held_press`).
9. **`Env`**: each value reaches the app and only a change causes work (`host_feeds_the_app_env`).
10. **Keyboard**: an edit round trip, a secret never hands its text back, requests drain in order, a cut deletes only after the copy is confirmed (`host_ime_round_trip`, `secret_round_trip_never_hands_its_text_back`, `requests_encode_and_drain_in_order`, `cut_deletes_once_the_platform_confirms_the_copy`).
11. **The boundary refuses bad values** (`jni_rejects_bad_values`), and no block freed by the host's thread still holds a typed secret (`framebind-apple/tests/secrets.rs`, with `framebind_test::free_spy`).
12. **Accessibility**: the first tree, actions, refusals, one routine change per interval, urgent ones at once, the masked tree at the background, off drops the adapter.
13. **Fonts**: the chain builds, fallbacks are read on the worker, a revealed password never reaches it, frames stop waiting for a font that never comes (`a_revealed_password_never_reaches_the_font_worker`, `frames_stop_looking_for_a_font_that_never_comes`).
14. **Plugins and the wake**: a call and its reply, delivery without a surface, destroy closes the native side; several wakes make one, never refused by a full queue (`plugin_call_reaches_queue_and_reply_wants_frame`, `plugin_replies_are_delivered_without_a_surface`, `destroying_the_host_closes_the_native_side`, `ui_channel.rs`, `framebind-host/src/plugin_native/tests/`; shell side for a plugin bridge, `android/host/src/test/java/dev/framebind/host/plugin/`).
15. **Memory pressure** clears caches and leaving the screen does not (`only_memory_pressure_clears_the_text_caches`).
16. **Logging** holds kinds and counts only (`app_warnings_are_logged_as_kinds_and_counts`).
17. **On the platform** (emulator, simulator or device): the app starts, draws, takes a tap and a keyboard edit, and is idle at rest.
18. **Platform flings**, if the host has them: requests and reports in the right units, bad reports ignored, a scale change and the background drop them, no allocation (`fling.rs`).
19. **Background**: the masked frame, then the wipe and one purge; no frame, deadline or allocation until the return; the opt-out keeps the text; a lock purges after its frame (`purge.rs`).

## 18. Conformance checklist

A new host is ready when every line is true. Each names its section.

- [ ] §1 One `app!` line declares the app; it is built once, on the UI thread, inside a panic guard, after `check_zero_on_free`; a failure shows a start-up error.
- [ ] §1 Host values are built through checked constructors; a refused one is left out. File reader, asset reader and decoder are installed.
- [ ] §2 One surface per window, created through `SurfaceSlot`; sizes and scales are checked; the backend is dropped before the platform frees the surface.
- [ ] §2 The window is not shown empty where the platform can wait for the first frame.
- [ ] §3 Frames run only when wanted or at a deadline; no periodic timer and no free-running vsync source.
- [ ] §3 Frame and input times share one monotonic clock in ns.
- [ ] §3 Deadlines are capped and asked again; an early wake that draws nothing is handled.
- [ ] §3 At rest: zero frames and zero CPU over 20 s, measured on the platform.
- [ ] §3 The wake hook arranges one `deliver_plugin` on the UI thread from any thread, with or without a surface, is never refused, and several wakes make one (tested).
- [ ] §3 With platform flings: requests carried out, every running fling reported before each frame, no frame or call for flings otherwise.
- [ ] §4 A render thread owns the backend; the UI thread waits for it only to stop it and for a background purge.
- [ ] §4 Steady frames allocate nothing on either thread (tested); the surface is cleared to the frame's clear colour.
- [ ] §5 Every pointer sample in px with its own time, batched ones in order; ids 0 to 31; a cancel on takeover, pause and focus loss; obscured flags passed where the platform has them.
- [ ] §5 With a mouse or trackpad: buttons as described; hover only with the primary button up; `hover_end` on leave and focus loss; the cursor read after every call and frame.
- [ ] §5 Scroll input: steps and begin, update, end; velocity in px/s; no momentum events; a cancel ends what began.
- [ ] §6 Keys go to the app first and back to the platform when not taken; a repeat follows its first down.
- [ ] §6 Back is offered only while `can_go_back` is true.
- [ ] §7 Every `ImeEdit` the platform can produce is mapped and every `PlatformRequest` carried out or dropped with its text wiped.
- [ ] §7 Offsets in UTF-16; text decoded strictly and wiped; a secret uses secure entry and hands out bullets only.
- [ ] §7 With no hinted field focused autofill is told nothing; with one, kinds and places and no text; nothing is saved.
- [ ] §8 Copy confirmed only when done; a sensitive copy kept private or refused, and cleared after 60 s; paste only on request.
- [ ] §9 Every `Env` value with a source is sent before the first frame and on change.
- [ ] §10 System fonts, mapped only where only the system can change them; fallbacks on a worker; CJK and colour emoji draw.
- [ ] §11 The tree reaches the screen reader, actions come back, announcements are spoken, nothing is built while accessibility is off, and a masked secret is bullets.
- [ ] §12 Plugin channels without a half answer `Missing`, or the shell's bridge keeps the queue's bounds, statuses, wipes and 2 s shutdown, and the codec vectors (`plugins/codec-vectors.txt`) pass on its side.
- [ ] §12 A build check fails on a permission or entitlement that the app's list does not name.
- [ ] §13 Every move to the background goes through `HostCore` or `SurfaceSlot::leave_screen` after open input ended; caches are cleared under memory pressure; destroy closes plugins and releases the surface first.
- [ ] §14 Screen capture protection as far as the platform allows, with the limits written down.
- [ ] §14 No panic crosses the boundary or prints its message; every value from outside is checked; the page lock is installed where it exists.
- [ ] §15 Logs carry fixed words and numbers only, and the `frames=` line has the common format.
- [ ] §16 One build script, which checks the entry points; shaders compiled at build time; no foreign dependency.
- [ ] §17 The tests exist and pass.

## 19. Host-facing API in `framebind-core`

`HostCore::app` and `app_mut` give the `App`. A host built on `HostCore` calls these directly; [the reference](https://docs.rs/framebind-core/0.1.0/framebind_core/) and each method's doc comment have the details. Most are outside the version promise: they are for Framebind's own hosts.

| For | `App` methods | Section |
| --- | --- | --- |
| Start | `set_toolkit_name`, `set_image_decoder`, `set_asset_reader`, `set_file_reader` | 1 |
| Settings with no `HostCore` method | `set_caret_handle`, `set_secret_copies`, `set_backdrop_blur_available` | 9 |
| Flings | `set_fling_config`, `report_fling`, `drop_host_flings` | 3 |
| Scroll as Back | `offer_scroll_begin` | 5 |
| Keys and menus | `focused_element`, `has_shortcut`, `menu_keys_wanted` | 6 |
| Keyboard | `ime_text`, `ime_selection`, `ime_rect`, `ime_offset_at`, `input_config`, `ime_revision`, `autofill_fields` | 7 |
| Accessibility | `set_accessibility_active`, `accessibility_tree`, `accessibility_urgency`, `take_accessibility_change`, `accessibility_action`, `mask_revealed_secrets` | 11 |
| Window and cover | `take_window_requests`, `shows_secret` | 9, 13 |

Everything else a host would call on `App` (viewport, frames, scenes, warnings, purges, pictures, fonts, pointer and key input, requests, deliveries) goes through `HostCore`. `App::layout_of` is for tests and diagnostics.

## 20. What a new host reuses, and what it writes

`crates/framebind-host` has no platform binding in its core and is tested on the development machine.

| Module | What it already does |
| --- | --- |
| `host` (`HostCore`) | checks input and times, obscured touches, dead-key and accessibility seams (`AccentHold`, `AccessibilitySync`), `Env` setters that forward changes, the frame (fonts, scenes, uploads, warnings, statistics, lost frames), the move to the background and the purges, the wake |
| `surface`, `render_thread` | the window's backend and its thread |
| `driver` (desktops) | `Driver<W, I, A>`: `configure`, `tick`, `deadline_reached`, `wake`, `input`, `set_background`, `close`; it holds `VsyncArm` and answers `NextWake`. The shell implements `ShellInput` (end open input, take requests, is a key repeating). `start_core`, `guard_dispatch`, the check run |
| `app_config` | `AppConfig`, the start checks, exit codes |
| `plugin_native`, `plugin_halves` | the queue for a shell's plugins; Rust halves and their threads |
| `boundary`, `panic_hook`, `page_lock`, `zero_on_free`, `handles`, `utf16` | section 14 and the boundary |
| `files`, `assets`, `mapped_file`, `app_folders` | files, pictures, fonts, folders |
| `clip_policy`, `vsync_arm`, `key_codes`, `accessibility_pacing` | the decisions, as plain state |

A new host writes: the window and surface, the frame source, the input decoders, the keyboard connection, the clipboard's calls, the accessibility adapter, the system's settings, the font list, the log sink, the lifecycle, the `app!` macro and the build script. Keep the decisions as functions of plain numbers, apart from the OS calls, so that they are tested on any machine: the Linux and Windows hosts are built that way, and their shells are a thin layer around it.

Android's assumptions that show in the shared code: `HostCore` takes Android's action, tool type, back and trim-memory numbers, `ImeEdit`'s cursor follows `newCursorPosition`, the core's shortcuts use Ctrl, and the text menu and handles look and act as Android's. The spline fling curve copies Android's scroller; a host picks `Host` or `Decay` instead where that is wrong.
