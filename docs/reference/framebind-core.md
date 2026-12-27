# `framebind-core` reference

`framebind-core` is the core of the UI framework. It holds the reactive runtime, the element tree and the view layer that builds it, layout and visual bindings, input and gestures, keyboard focus and text-input glue, animation and time, accessibility, the canvas, icons, the host state, the `App` a host drives, and the plugin channel.

This file lists the public items of the crate, by topic. The checked list is `docs/public-api/framebind-core.txt`; [section 19](#19-completeness) counts it by section and names the 80 items that are not on this page. For a guided start read [`docs/guides/building-an-app.md`](../guides/building-an-app.md) and [`docs/component-contract.md`](../component-contract.md) first.

Other crates' references: [`framebind-layout.md`](framebind-layout.md), [`framebind-text.md`](framebind-text.md), [`framebind-render.md`](framebind-render.md), [`framebind-widgets.md`](framebind-widgets.md), [`framebind-android.md`](framebind-android.md).

## Contents

1. [Terms and ground rules](#1-terms-and-ground-rules)
2. [The app and the host contract](#2-the-app-and-the-host-contract)
3. [Host state: `Env`](#3-host-state-env)
4. [Reactive state](#4-reactive-state)
5. [Building views](#5-building-views)
6. [Layout and visuals](#6-layout-and-visuals)
7. [Text](#7-text)
8. [Pointer input and gestures](#8-pointer-input-and-gestures)
9. [Focus, keyboard and Back](#9-focus-keyboard-and-back)
10. [Text input](#10-text-input)
11. [Animation and time](#11-animation-and-time)
12. [Accessibility](#12-accessibility)
13. [The canvas](#13-the-canvas)
14. [Icons](#14-icons)
15. [Warnings](#15-warnings)
16. [The plugin channel](#16-the-plugin-channel)
17. [Values from other threads](#17-values-from-other-threads)
18. [Pictures: the image ports and the image cache](#18-pictures-the-image-ports-and-the-image-cache)
19. [Completeness](#19-completeness)

## 1. Terms and ground rules

These terms are used with one meaning throughout.

| Term | Meaning |
| --- | --- |
| dp | Logical pixel. Every length in this crate is dp unless it says otherwise. Paint multiplies by the viewport scale (physical px per dp) into the physical pixels of the [`Scene`](framebind-render.md). Pointer events arrive in physical px. |
| runtime | The [`Runtime`](#runtime): the arena that owns every signal, memo, effect and scope. One per `App`, UI thread only. |
| current runtime | The runtime made current by [`Runtime::enter`](#runtime). Every reactive function and handle needs one; outside `enter` they panic. The `App` enters its runtime for you in every call it takes and in every handler, effect, timer and callback it runs. |
| handle | A `Copy`, `!Send` generational id into the runtime (`Signal`, `Memo`, `Scope`, `Animated`, `Timer`, `Ticker`). A handle used while another runtime is current panics. |
| scope | A [`Scope`](#scope): owns what is created inside it. Disposing it frees everything it owns. |
| owner | What owns a node created now: the scope inside `Scope::run`, the current effect or memo run, or a handler's call scope. |
| effect | A function that re-runs when a signal or memo it read changes ([`effect`](#effect)). |
| flush | [`Runtime::flush`](#runtime): runs the effects queued by signal writes. The `App` flushes after every call it takes. |
| binding | An effect made by a `BuildCx::bind_*` (or `text`, `icon` ...) call that writes one property of one element. It lives in the element's scope. |
| element | A node of the element tree, named by an [`ElementId`](#elementid). |
| view | Something that builds a part of the element tree once ([`View`](#view)). |
| call scope | A fresh scope each call of a handler, ticker or timer callback runs in, disposed before the next call. What a call creates lives until the next call. |
| frame | One [`App::frame`](#appframe): timers, animations and tickers step, effects run, layout, paint. |
| frame time | The `now_ns` given to `App::frame`, on the host's monotonic clock. |
| host | The platform code that owns the `App` and calls it (on Android, `framebind-android`). |
| paint walk | The pass that turns the laid-out tree into a `Scene`. A canvas's paint callback runs inside it. |
| culled | Not painted and not hit, because the element lies wholly outside a clip. Layout still runs. |
| hit path | The element under a touch and its ancestors up to the root. |
| gesture arena | What decides which recognizer (tap, press, long press, pan) on the hit path wins a touch. |
| slop | 8 dp. A press that moves further is not a tap; a pan claims only past it. |
| focus | The element in [`Env::focus`](#3-host-state-env). Keyboard and key input go to it. |
| key mode | The last input was a key the app took. The focused element shows its focus ring only in key mode; a touch or an accessibility action ends it. |
| focus order | What Tab and the arrows move through: what the accessibility tree offers `Focus` on, depth first (section 9). |
| warning | A fixed kind name and a count queued for the host's log (section 15). |

Ground rules that apply to every item:

- **UI thread only.** Everything except `PluginBridge`, `BlockingChannel`, `CancelToken`, `NativeSide`, `UiSender` and `UiSendError` lives on the thread that made the `App`. Handles are `!Send`. Another thread reaches the UI thread with a value through a [`UiSender`](#uisender) or [`spawn`](#spawn) (section 17).
- **Panics outside the runtime.** Every free function (`signal`, `effect`, `after`, `announce`, `warn`, `clipboard_copy` ...) and every handle method panics outside `Runtime::enter`, unless its entry says otherwise. Code run by the `App` is always inside it. Tests that call these directly use `app.update(|| ...)` or `Runtime::enter`.
- **Panics in user code.** A handler, effect, ticker, timer or plugin callback that panics does not stop its siblings. The `App` runs the rest, then re-raises the first panic from the call that ran them. The handler is kept.
- **Bad numbers.** NaN, infinities and negative lengths never panic. Each entry says what they become.
- **Struct-update syntax.** Build `LayoutStyle`, `Semantics` and the like with `..Default::default()`. Structs marked "more fields may come" are `#[non_exhaustive]` and are built with their `new` or builder methods outside this crate.

## 2. The app and the host contract

### `App`

```rust
pub struct App { /* private */ }
```

A UI: the element tree built once from a root view, its runtime, the text painter, and everything needed to lay out, paint and route input. UI thread only. Dropping it closes the plugin bridge (pending calls end with `HostGone`) and wipes the sensitive replies and every event still waiting. It also closes the inbox of [values from other threads](#17-values-from-other-threads): later sends are refused as `Closed`, and the values still queued, the wake hook and the `spawn` jobs still waiting drop on the UI thread, unrun.

#### `App::new`

```rust
pub fn new<V: View>(text: TextPainter, root: impl FnOnce() -> V) -> App
```

Builds the tree from `root()`'s view. `root` and the view's build run in a view scope (`Scope::current()` there), a child of a private scope that owns the `Env` signals. Both live as long as the app unless user code disposes the view scope, which removes the view. Plugin calls made during the build are held until the host sets a native side (section 16).

```rust
let font = Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses");
let mut app = App::new(TextPainter::new(font), || |cx: &mut BuildCx| cx.element());
app.set_viewport(400, 800, 1.0);
let frame = app.frame(0);
```

#### `App::with_host_values`

```rust
pub fn with_host_values<V: View>(text: TextPainter, values: HostValues, root: impl FnOnce() -> V) -> App
```

`App::new`, with the host's values kept in the app before `root` runs, so [`app_folders`, `device_info` and `app_version`](#host-values-app_folders-device_info-app_version) answer from them in the root's build and for the app's whole life. `App::new` is this call with `HostValues::new()`. A host calls it through `framebind-host`'s `AppConfig::with_host_values`; an app has no reason to call it.

#### What a host must call, and when

| When | Call |
| --- | --- |
| Surface size or density known or changed | `set_viewport(width_px, height_px, scale)` |
| New surface (starts blank) | `repaint_all()` |
| Platform settings, at start and on change | `set_system_dark`, `set_font_scale`, `set_font_weight_adjustment`, `set_safe_area`, `set_power_saving`, `set_reduce_motion`, `set_reduce_transparency`, `set_increase_contrast`, `set_window_active`, `set_window_focused`, `set_screen_captured`, `set_secrets_hidden`, `set_backdrop_blur_available`, `set_density`, `set_foreground`, `set_active`, `set_locale`, `set_system_accent` |
| A host that knows the soft keyboard, on each inset change after `set_safe_area` | `set_keyboard_inset(dp)`, 0 when the keyboard goes |
| A host that runs flings with its platform's scroller | `set_fling_config` at start and on change; before each `frame`, `report_fling` once per running fling; `drop_host_flings()` when the density changes ([Flings run by the host](#flings-run-by-the-host)) |
| Each pointer event | `pointer(e)`; schedule a frame when it returns true |
| Each hover of a mouse or trackpad pointer that is not pressed, and its leaving the window | `hover(x_px, y_px, t)`, then read `cursor()` and show it; `hover_end()`; schedule a frame when either returns true |
| App paused, lost focus or surface, `ACTION_CANCEL` | `pointer(PointerEvent::cancel(t))` (required: a press left open stays pressed) |
| Back button or gesture | `back(e)`; read `can_go_back()` after every call to decide whether back events come to the app |
| Hardware or soft-keyboard key | `key_event(e)`; false means the platform acts on it. A host that repeats a held key itself reads `focused_element()` at the press and ends the repeat of a typing key when the focus moved |
| Keyboard (IME) call or query | `ime_edit`, `ime_text`, `ime_selection`, `ime_rect`, `ime_offset_at`, `ime_revision`, `input_config` |
| Clipboard answers | `paste(text)` after a `Paste` request; `confirm_copy(serial)` after a `Copy` was put on the clipboard |
| After every call above, and after each frame | `take_requests()` and act on each `PlatformRequest` in order |
| Display vsync, while frames are wanted | `frame(now_ns)`; draw the `FrameOutput`; ask for another frame while `wants_next` |
| Idle (no frame wanted) | schedule a frame at `next_deadline_ns()` |
| After each frame | `take_warnings()` and log them; `text_painter_mut()` to take glyph atlas uploads |
| Renderer finished with a scene | `recycle_scene(scene)` before the next frame |
| Font reading thread answered | `fonts_changed()` |
| At start, once | `set_wake(hook)`: a hook that, from any thread, arranges one `deliver_plugin()` on the UI thread, with or without a surface |
| Plugin bridge says work waits, or the wake hook ran | `deliver_plugin()` (also run by `frame`) |
| Accessibility | `set_accessibility_active`, `take_accessibility_change` / `accessibility_urgency`, `accessibility_tree`, `accessibility_action` (section 12) |
| Lock path, sign-out, the move to the background | `wipe_sensitive()`; once the next frame is submitted, `take_purge_request()`, and purge the renderer when it is true |
| Memory pressure | `clear_text_caches()` |

Every call that runs user code flushes before it returns, so its effects have run, and then runs the wipe that code asked for with [`wipe_sensitive`](#wipe_sensitive), if any. Call `frame` afterwards as usual.

#### `App::update`

```rust
pub fn update<R>(&mut self, f: impl FnOnce() -> R) -> R
```

Runs `f` inside the app's runtime, then flushes. This is how a host pushes values into the UI, and how tests call runtime functions. Panics when `f` panics, or re-raises the first panic of an effect the flush ran.

#### `App::frame`

```rust
pub fn frame(&mut self, now_ns: i64) -> Option<FrameOutput>
```

Lays out what changed and paints. Returns `None` when nothing is dirty, the pointer did not move, no animation runs, no ticker goes on and no timer is due within a frame (the delay of a press inside a scrollable counts only once it is over).

- `now_ns` is the frame time on the host's monotonic clock (the display's vsync time). A time that went back, or jumped more than 10 s ahead, is a new base: that frame steps animations by 0.
- Order: write [`frame_time`](#frame_time); count missed reports of host-run flings (the watchdog, [Flings run by the host](#flings-run-by-the-host)); deliver plugin replies and events; fire due timers (earliest first; timers set meanwhile wait); step animations; call tickers; flush; lay out; write the frame signals of elements that moved and flush (up to 3 rounds; the next frame goes on with a layout that still moves, for at most 8 frames in a row); paint; write editable geometry and flush (what that changes waits for the next frame); reveal the focused element if needed.
- Panics when a timer callback panics (later timers fire next frame), or re-raises the first panic of a plugin callback, a ticker (it stops) or an effect.

#### `FrameOutput`

```rust
pub struct FrameOutput { pub scene: Scene, pub clear: Rgba, pub wants_next: bool, pub effects_capped: bool }
```

| Field | Meaning |
| --- | --- |
| `scene` | What to draw, in physical px. Give it back with `recycle_scene` when drawn. |
| `clear` | The root element's background, or white (black when `Env::dark`) without one. The scene is told it before the paint (`Scene::set_clear_color`), so a background in exactly this colour with nothing drawn under it is no quad, unless the element is [darkened](#visual) (a darkened background is not the clear colour on screen, so it is kept): clear the surface to this colour. |
| `wants_next` | Another frame is wanted: an animation runs, a timer is due within a frame, something changed while painting, or this frame's layout was cut off and the next one goes on with it (`effects_capped`). A finger resting on the screen wants none, and neither does a press waiting to show inside a scrollable: `next_deadline_ns` gives the end of its delay. |
| `effects_capped` | A flush since the previous drawn frame stopped at its 32-round cap and its leftover work was dropped, or this frame's layout kept moving frame signals after 3 rounds. The next frame goes on with such a layout (`wants_next` is true), for at most 8 frames in a row while nothing else changes the layout (a layout that reads `frame_time` changes in each of them, and they count all the same); each one cut off sets this again, and after them the layout rests as last painted. Log it. |

#### `App::next_deadline_ns`

```rust
pub fn next_deadline_ns(&self) -> Option<i64>
```

The earliest pending deadline in ns on the frame clock: an [`after`](#after) timer's (a press delay's included), or a sleeping ticker's wake time. Both run only in `frame`, so the host schedules a frame for this time. A timer due within one frame (16.67 ms) already makes frames wanted; a sleeping ticker and the delay of a press inside a scrollable get no such lead, so a frame before their time draws nothing and the host asks for the deadline again. A timer or sleep set outside a frame or event is due at once (it counts from the next frame). So is, one time, a frame that a panic in the app's code took after its paint.

#### `App::ticker_wake_due`

```rust
pub fn ticker_wake_due(&self, now_ns: i64) -> bool
```

For hosts, the pair of `next_deadline_ns`: whether the earliest sleeping ticker's wake time is at or before `now_ns`, so the frame at `now_ns` calls that ticker, and `frame` draws when it calls a ticker that goes on. A host may add work to such a frame (the statistics line and the frame report) without causing a draw. A timer is not counted: an [`after`](#after) timer's frame draws only when its callback changes something. False when no ticker sleeps. A ticker that returns false in that call may draw nothing.

#### Viewport and settings

```rust
pub fn set_viewport(&mut self, width_px: u32, height_px: u32, scale: f32)
pub fn set_font_scale(&mut self, font_scale: f32)
pub fn set_font_weight_adjustment(&mut self, adjustment: i32)
pub fn set_foreground(&mut self, foreground: bool)
pub fn set_active(&mut self, active: bool)
pub fn set_system_dark(&mut self, dark: bool)
pub fn set_locale(&mut self, locale: Locale)
pub fn set_system_accent(&mut self, accent: Option<SystemAccent>)
pub fn set_safe_area(&mut self, area: Edges)
pub fn set_keyboard_inset(&mut self, dp: f32)
pub fn set_power_saving(&mut self, saving: bool)
pub fn set_reduce_motion(&mut self, reduce: bool)
pub fn set_reduce_transparency(&mut self, on: bool)
pub fn set_increase_contrast(&mut self, on: bool)
pub fn set_window_active(&mut self, active: bool)
pub fn set_window_focused(&mut self, focused: bool)
pub fn set_screen_captured(&mut self, captured: bool)
pub fn set_secrets_hidden(&mut self, hidden: bool)
pub fn set_backdrop_blur_available(&mut self, available: bool)
pub fn set_secret_copies(&mut self, taken: bool)
pub fn set_caret_handle(&mut self, shown: bool)
pub fn set_density(&mut self, density: Density)
pub fn set_color_emoji(&mut self, color: bool)
pub fn set_frame_stats(&mut self, line: String)
pub fn set_frame_report(&mut self, report: FrameReport)
pub fn shows_frame_stats(&self) -> bool
pub fn set_toolkit_name(&mut self, name: &'static str)
pub fn set_fling_config(&mut self, config: FlingConfig)
pub fn set_field_key_rules(&mut self, rules: FieldKeyRules)
pub fn report_fling(&mut self, id: FlingId, travelled: f32, speed: f32, state: FlingState, time_ns: i64)
pub fn drop_host_flings(&mut self)
```

| Method | What it does | Bad input |
| --- | --- | --- |
| `set_viewport` | Viewport in physical px and its scale (physical px per dp); writes `Env::scale`. A size change relayouts. | A scale that is 0, negative or not finite becomes 1; others are clamped to 0.25..=16. |
| `set_font_scale` | The user's text size; writes `Env::font_scale`. A change relayouts every text. | NaN becomes 1; others are clamped to 0.5..=3. |
| `set_font_weight_adjustment` | Bold-text setting (typically +300): text draws at its weight plus this, held to 1..=1000. A change relayouts every text. No `Env` field. | Past ±999 counts as ±999. |
| `set_foreground` | Writes `Env::foreground` on change, and `Env::lifecycle` in the same flush (`Background` on false; on true `Active` or `Inactive` by the last `set_active`). Going to the background drops (and wipes) announcements; none is kept there. It also drops every fling the host runs (`drop_host_flings`). | — |
| `set_active` | Whether the shown app takes input: false while a system dialog covers it or the system shows its recent apps. Writes `Env::lifecycle` on change while the app is in the foreground; in the background the value is kept for the return. Wipes and drops nothing. | — |
| `set_locale` | The device's language and region ([`Locale`](#locale)); writes `Env::locale` on change, in place (no heap operation of its own). | The tag was checked by `Locale::parse` when made. |
| `set_system_accent` | The platform's accent colour ([`SystemAccent`](#systemaccent)), `None` when it has none; writes `Env::system_accent` on change. | An accent with either alpha below 255 is written as `None`. |
| `set_system_dark` | The platform's dark setting; writes `Env::system_dark` on change. | — |
| `set_safe_area` | Space the system bars and keyboard cover, in dp; writes `Env::safe_area` on change. | NaN, infinite and negative sides become 0. |
| `set_keyboard_inset` | The height the soft keyboard covers at the window's bottom edge, in dp, 0 while none shows; writes `Env::keyboard_inset` on change. The safe area still holds the keyboard: the host sends it in both. A host that knows no soft keyboard never calls it. | NaN, infinite and negative values become 0. |
| `set_power_saving` | True while the system asks apps to save power or the device is low-memory class; writes `Env::power_saving` on change. | — |
| `set_reduce_motion` | True while the platform's "remove animations" setting is on; writes `Env::system_reduce_motion` on change; `Env::reduce_motion` follows it unless the app set `Env::reduce_motion_override`. | — |
| `set_reduce_transparency` | True while the user asked for opaque surfaces; writes `Env::reduce_transparency` on change. | — |
| `set_increase_contrast` | True while the user asked for stronger contrast; writes `Env::increase_contrast` on change. | — |
| `set_window_active` | False while another window or another app is in front, on a desktop system that draws inactive windows apart; writes `Env::window_active` on change. | — |
| `set_window_focused` | False while the app's window has not the keyboard, behind a sheet or a panel too, on a desktop system that draws the controls of such a window apart; writes `Env::window_focused` on change. | — |
| `set_screen_captured` | Whether the system says that the screen is recorded, mirrored or shared; writes `Env::screen_captured` on change. It hides nothing by itself. | — |
| `set_secrets_hidden` | Whether secrets are hidden for a capture; writes `Env::secrets_hidden` on change. No frame made after the call holds a secret while it is true, also when the app's code panics on hearing of it. Called before `set_screen_captured`. | — |
| `set_backdrop_blur_available` | False while the platform says that it blurs nothing on this device; writes `Env::backdrop_blur_available` on change. No host of the framework calls it. | — |
| `set_secret_copies` | False from a host that drops the copy of a shown secret (the Mac, Catalyst, the simulators, GNOME on Linux); writes `Env::secret_copies` on change. Said once, before the first frame; a host that says nothing takes such copies. | — |
| `set_caret_handle` | False from a host whose platform shows no handle under a plain caret (the Apple host); writes `Env::caret_handle` on change. Said once, before the first frame; a host that says nothing has the handle. | — |
| `set_density` | `Density::Touch` for fingers, `Density::Compact` for a window used with a mouse or a trackpad; writes `Env::density` on change. Not the display scale: that is `Env::scale`, set by `set_viewport`. | — |
| `set_color_emoji` | Whether emoji draw in colour; writes `Env::color_emoji` (`Some(color)`) on change. | — |
| `set_frame_stats` | The platform's frame statistics line; writes `Env::frame_stats` on change. Send one only while `shows_frame_stats()` is true. | — |
| `set_frame_report` | The platform's latest frame report, numbers only; writes `Env::frame_report` (`Some(report)`) on change. A report alone asks for no frame: what reads it repaints in a frame that is drawn anyway. | Ignored while `shows_frame_stats()` is false. |
| `shows_frame_stats` | `Env::show_frame_stats`, read untracked. | — |
| `set_toolkit_name` | The toolkit name accessibility services are told; default is the crate name. Set before the first `accessibility_tree`. | — |
| `set_fling_config` | How a scroll view's fling moves, and the speed a swipe row's release is capped at (`max_speed`); writes `Env::fling` on change ([Flings run by the host](#flings-run-by-the-host)). | Limits that are not finite, not above 0 or out of order become the defaults' (20 and 8,000 dp/s); the curve is kept. |
| `set_field_key_rules` | Which keys a focused field has on the platform beside the ones of every platform ([`FieldKeyRules`](#fieldkeyrules)). Set once at start; neither rule holds before. | — |
| `report_fling` | The host's report on one fling it runs, for the frame at `time_ns`: dp travelled forwards along its axis, dp/s now, and its state. Writes no signal, touches no heap, asks for no frame. | An id no fling holds now, or a `travelled` or `speed` not finite: ignored. `travelled` and `time_ns` never go back within a fling; a negative speed is 0. |
| `drop_host_flings` | Every running host fling ends as `FlingState::Dropped` where it last was, and a `PlatformRequest::FlingStop` is queued for each. For a density change. | — |

#### Requests, warnings and resources

```rust
pub fn take_requests(&mut self) -> Vec<PlatformRequest>
pub fn take_warnings(&mut self) -> Vec<Warning>
pub fn text_painter_mut(&mut self) -> &mut TextPainter
pub fn set_first_draws_bounded(&mut self, on: bool)
pub fn recycle_scene(&mut self, mut scene: Scene)
pub fn repaint_all(&mut self)
pub fn fonts_changed(&mut self)
pub fn clear_text_caches(&mut self)
pub fn wipe_sensitive(&mut self)
pub fn take_purge_request(&mut self) -> bool
pub fn shows_secret(&self) -> bool
pub fn plugin_bridge(&self) -> PluginBridge
pub fn deliver_plugin(&mut self) -> bool
pub fn plugin_work_pending(&self) -> bool
pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>)
```

- `take_requests`: the [`PlatformRequest`](#platformrequest)s queued since the last call, oldest first. A request the host never takes is dropped with the `App`, which wipes the text of each `Copy` among them. Take them after every call into the app, a frame included (a clipboard clear comes from a timer).
- `take_warnings`: the warnings since the last call, one per kind with its count (section 15).
- `text_painter_mut`: the text painter, for the host to take atlas uploads.
- `set_first_draws_bounded`: whether a frame draws new glyphs only up to a budget of counted work, about 1.5 ms on an Apple M4, and about 8 ms in a frame in which all of the window's text is new. Lines that need more are left out whole (a text input shows the letters it has) and come in the next frames, which `wants_next` asks for until every letter on screen is there but those the glyph atlas has no room for; a label of at most 64 letters that is on screen stays when its letters or weight change, and the texts of a dialog come before the rest of a page under it, one a frame. The layout and the accessibility tree have the whole text at once. Off by default; `HostCore::new` turns it on. See [`framebind-text`](framebind-text.md#new-glyphs-over-several-frames).
- `recycle_scene`: gives back a drawn scene, emptied here and reused for the next frame, so a steady frame allocates no scene. One is kept; a second replaces it. A scene with room for more than 4 times what the last frame drew of some instance kind, and more than 1,024, is dropped instead.
- `repaint_all`: repaints everything at the next frame, for a new blank surface. Layout is kept.
- `fonts_changed`: the font reading thread answered. Every text drops its cached layouts and is laid out again at the next frame.
- `clear_text_caches`: for memory pressure. Wipes the painter's shaped paragraphs and glyph atlases (a clear queued for each GPU texture), every element's cached layouts, the text inputs' values kept for accessibility, the recycled scene (overwritten first with `Scene::wipe`) and the working lists kept between frames, and drops (and wipes) announcements. Nothing on screen changes; the next frame (wanted) lays everything out again. Asks for no renderer purge.
- `wipe_sensitive`: for the lock path, sign-out and the move to the background. Everything `clear_text_caches` does, and it drops each editor's last painted layout and the text runs of the last accessibility tree, replaces the tables that keyed what was shown (glyphs, paragraph hashes, accessibility values) with new ones so the old ones are freed, overwrites (`Scene::wipe`) every scene given back through `recycle_scene` until the next frame paints, and asks for a renderer purge, which covers the scenes the renderer still holds. Until the next frame paints, an editor's position queries answer `None` and an accessibility action on a text position is refused. It does not touch the app's own signals and buffers. Runs a waiting [`wipe_sensitive`](#wipe_sensitive) request too.
- `shows_secret`: whether the last frame painted a secret (a text input that holds one, masked or revealed, sensitive text, or what `BuildCx::mark_secret` marked), so that the screen may show one. It is what the paint noted, so it costs nothing to ask; a change no frame has drawn is not in it, and neither a wipe nor a frame lost to a panic changes it. The Apple host covers an app that opted out of the privacy cover by it.
- `take_purge_request`: whether a wipe asked for a renderer purge since the last call; true once per wipe. Take it after submitting the frame that follows the wipe (the lock screen), then send the purge (`framebind_render::backend::Backend::purge`), so that frame is in place first. `clear_text_caches` asks for none.
- `plugin_bridge`: the app's [`PluginBridge`](#pluginbridge), for the host to set the native side on and pass replies and events to, from any thread.
- `deliver_plugin`: runs waiting reply callbacks, then event listeners, in arrival order, then the values waiting for a [`ui_channel`](#ui_channel) receiver (a `spawn`'s `done` included) in the order they were queued, then flushes once, so what an `on_value` changed (a focus request too) is applied in this call. Returns whether any of them ran. A value sent meanwhile, by an `on_value` too, waits for the next call; a value whose receiver's scope ended drops here, unrun. Calls held for a native side that was never set are answered `Missing` here. Events dropped from a full inbox raise one `PluginEventsDropped` warning. Re-raises the first panic, after everything ran and the flush: a reply callback's or listener's, else a value's `on_value` (or a `spawn`'s `work`), else an effect's.
- `plugin_work_pending`: whether `deliver_plugin` has work: a plugin reply or event, or a value for a `ui_channel` receiver.
- `set_wake`: UI thread. Sets the host's wake hook, replacing any earlier one. The hook is called on the sending thread, never under a framework lock, at most once per delivery: by the first send since the last delivery that queued a value or was refused as `Full`, and by `set_wake` itself, at once, when values already wait (one sent while the root view was built). It carries no value and no count. It must return promptly, must not call into the `App`, must not panic, and must arrange one `deliver_plugin` on the UI thread. With no hook, values wait for the next `deliver_plugin` or `frame` (tests, `TestNative`). A send that took the hook just before the app's drop or the next `set_wake` may still call it once afterwards, on its own thread, and drop the last reference there: a hook stays callable, and safe to drop, on any thread. If the hook panics, the panic goes on in the send (or the `set_wake`) that called it; a value that send queued stays queued, with no wake asked for it, until the next send, delivery or frame. The Android host sets it to the plugin queue's wake ([`framebind-android.md`](framebind-android.md#jni-entry-points)).

#### Layout box

| Method | Signature | Counts |
| --- | --- | --- |
| `App::layout_of` | `pub fn layout_of(&self, e: ElementId) -> Option<LayoutFrame>` | `e`'s box from the last layout, dp, relative to its parent's border box. `None` once removed; all zeros before the first frame. |

#### `testing::AppCounts`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AppCounts {
    pub measure_calls: u64, pub layout_passes: u64, pub live_elements: usize,
    pub layout_nodes: usize, pub live_reactive_nodes: usize, pub pending_announcements: usize,
}
pub fn of(app: &App) -> AppCounts
```

The counts of an `App` as one `Copy` value in the public module `framebind_core::testing`, so a test in another crate takes a snapshot, does its work and compares. Compare two snapshots of one test: the numbers themselves may change between versions. It compares with `==` and allocates nothing. The fields are: `measure_calls` (text measurements since the app was made; misses relayouts that hit the layout caches, so pair it with `layout_passes`), `layout_passes` (layout passes since the app was made), `live_elements` (elements alive now; a virtual list must keep it bounded), `layout_nodes` (layout nodes alive now, one per element), `live_reactive_nodes` (signals, memos, effects and scopes alive now; disposed rows must free theirs) and `pending_announcements` (announcements waiting for the next tree build, which never shows their text; always 0 while no accessibility service is active). `framebind_test::TestApp::counts` wraps `AppCounts::of`. The module also re-exports `testing::instances(&Scene) -> InstanceData` and `InstanceData` from `framebind-render` (the instance arrays of a scene, collected; [`framebind-render`](framebind-render.md), `testing::InstanceData`), so a test reads a scene's quads and glyphs without a dependency on `framebind-render`. The module is always compiled and an app that does not name it does not link it. `App` has no public method for these counts (rule 93 of `AGENTS.md`, [D-API-18](../decisions.md#d-api-18)).

The other `App` methods are covered with their topic: `pointer` in section 8; `back`, `can_go_back`, `key_event`, `focused_element` in section 9; `ime_edit`, `ime_text`, `ime_selection`, `ime_rect`, `ime_offset_at`, `ime_revision`, `input_config`, `paste`, `confirm_copy` in section 10; the accessibility methods in section 12.

### `reveal_focus_again`

```rust
pub fn reveal_focus_again()
```

Asks the app to reveal the focused element again after the next paint, as if the focus had just moved to it: its nearest [`on_reveal`](#reveal-and-scroll-position) ancestor is asked to show the caret (or the element's box) where that paint puts it. For a scroller that refused a reveal while the user dragged it: at the release it asks now. A frame is wanted for it. Nothing happens without a focused element under an `on_reveal` ancestor.

### `wipe_sensitive`

```rust
pub fn wipe_sensitive()
```

Wipes what the app has shown, for a lock or a sign-out made in app code: what `App::wipe_sensitive` wipes (laid-out text, glyph atlases, accessibility copies, the scenes the app holds or gets back before its next paint), and the host is asked to purge the renderer. Panics outside `Runtime::enter`; the call itself allocates nothing.

- **When it runs.** When the call into the app that ran the current handler, effect, timer or plugin callback has flushed, so the effects that handler woke (the move to the lock screen among them) run first. A request from a timer, a ticker or a plugin callback that a frame runs is done before that frame lays anything out. A request made while a frame lays out or paints (an effect of a frame signal, a reveal handler) waits: the next call into the app that runs app code does it after its flush, or the next frame, which is wanted, does it before its layout, whichever comes first. More calls before the wipe runs add nothing.
- **What it leaves.** The app's own state: its signals (a private text in a `Signal<String>`), its buffers, the geometry an editor published. Clear those in the same handler.
- **A lock, the recipe.** In the lock handler, replace what is shown with the lock screen in the same flush, then call `wipe_sensitive()`:

```rust
cx.on_tap(lock_button, move || {
    locked.set(true); // the root shows the lock screen in place of the content from here
    wipe_sensitive();
});
```

The next frame lays out the lock screen from empty caches and a cleared atlas; the host sends the renderer purge after it.

- **What does not work.** A change that keeps the private screen in the tree for a while: `Navigator::push` keeps the screen below on its stack and draws it while the lock screen slides in, and any animated change does the same, so the frames after the wipe lay the private screen's text out again. A navigator reset without animation (`Navigator::reset`) is planned in roadmap R-CORE-8; today, switch the root.

### Host values: `app_folders`, `device_info`, `app_version`

```rust
pub fn app_folders() -> Option<AppFolders>
pub fn device_info() -> Option<DeviceInfo>
pub fn app_version() -> Option<AppVersion>

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct HostValues { /* private */ }
impl HostValues {
    pub const fn new() -> HostValues
    pub fn with_folders(self, folders: AppFolders) -> HostValues
    pub fn with_device(self, device: DeviceInfo) -> HostValues
    pub fn with_app_version(self, version: AppVersion) -> HostValues
    pub fn with_locale(self, locale: Locale) -> HostValues
    pub fn with_system_accent(self, accent: SystemAccent) -> HostValues
    pub fn folders(&self) -> Option<&AppFolders>
    pub fn locale(&self) -> Option<Locale>
    pub fn system_accent(&self) -> Option<SystemAccent>
}

impl AppFolders {   // Clone, PartialEq, Eq, Send, Sync; #[non_exhaustive]
    pub fn new(files: impl Into<PathBuf>, cache: impl Into<PathBuf>, no_backup: impl Into<PathBuf>)
        -> Result<AppFolders, HostValueError>
    pub fn files(&self) -> &Path
    pub fn cache(&self) -> &Path
    pub fn no_backup(&self) -> &Path
}
impl DeviceInfo {   // Clone, PartialEq, Eq; #[non_exhaustive]
    pub fn new(os_name: impl Into<String>, os_version: impl Into<String>, os_level: u32,
        maker: impl Into<String>, model: impl Into<String>) -> Result<DeviceInfo, HostValueError>
    pub fn os_name(&self) -> &str
    pub fn os_version(&self) -> &str
    pub fn os_level(&self) -> u32
    pub fn maker(&self) -> &str
    pub fn model(&self) -> &str
}
impl AppVersion {   // Clone, PartialEq, Eq; #[non_exhaustive]
    pub fn new(name: impl Into<String>, build: u64) -> Result<AppVersion, HostValueError>
    pub fn name(&self) -> &str
    pub fn build(&self) -> u64
}

#[non_exhaustive]
pub enum HostValueError { RelativePath, PathTooLong, PathHasNul, TextTooLong, TextNotPrintable }

pub const MAX_FOLDER_PATH_BYTES: usize = 4_096;
pub const MAX_DEVICE_TEXT_BYTES: usize = 128;
```

What the host knows when it starts: the app's folders, the device and the app's version. The host hands them over before the root view is built (`App::with_host_values`), so the root's build can read them, to load the app's own files before its first screen. Each reader answers a clone, or `None` when the host gave no value; call it on the UI thread inside the app's runtime (it panics outside `Runtime::enter`), and read it once, not on a per-frame path. The Android host sets all three, and the Linux and Windows hosts the folders of an app that has an app id. Every other reader answers `None`: all three on Apple's systems, and the device and the version on Linux and Windows.

- **Checked when made.** `AppFolders::new` refuses a path that is not absolute by the target's rule (`Path::is_absolute`; an empty path is not absolute) as `RelativePath`, one longer than `MAX_FOLDER_PATH_BYTES` (counted in the path's encoded bytes) as `PathTooLong`, and one with a NUL byte as `PathHasNul`. `DeviceInfo::new` and `AppVersion::new` refuse a text longer than `MAX_DEVICE_TEXT_BYTES` (UTF-8 bytes) as `TextTooLong` and one with a control character (`char::is_control`) as `TextNotPrintable`; an empty text is kept, for a value the host does not know. A host leaves a refused value out.
- **The folders.** `files()` is kept until the app is uninstalled and is part of a platform backup when the app allows backups; `cache()` may be deleted by the system when space is short; `no_backup()` is as `files()` and left out of automatic backup, where the platform has one: on Linux and Windows it is only a folder of its own. The host reads them at every start, since a platform may move them: keep paths relative to a folder. `std::fs` does the rest. Every file under them is plaintext at rest, inside the platform's own storage encryption only. `AppFolders` is `Send`, so a worker thread takes a clone.
- **The device.** The texts are the host's data: the OS name is what the host writes, not a name this crate defines. A maker and a model identify a class of device, so an app that sends them anywhere shares that.
- **`Debug`** prints each path's and each text's length, the level and the build number, never a path or a text.
- **Two start values.** `with_locale` and `with_system_accent` give [`Env::locale`](#env) and `Env::system_accent` their values before the root's build, so the first build reads them; no reader function answers them. A host reads them back from the values with `locale()` and `system_accent()` (`None` when unset), so the value it keeps to tell a change starts at the app's. `with_system_accent` leaves out an accent with either alpha below 255, as `App::set_system_accent` refuses it.

## 3. Host state: `Env`

### `Env`

```rust
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Env { /* public signal fields */ }
```

Values the platform sets through the `App`. Each field is a `Signal`: read it inside a binding to follow changes. Only the app builds an `Env`; get it with [`BuildCx::env`](#buildcx-basics). The host writes them through the `App::set_*` methods, which write only on change (except `press`).

| Field | Type | Start | Set by | Meaning |
| --- | --- | --- | --- | --- |
| `dark` | `Signal<bool>` | false | the app (follows the two below) | The theme widgets paint with. Once `dark_override` or `system_dark` has left its start value, it is always `dark_override.unwrap_or(system_dark)` and the flush undoes a direct write; the undone write still asks for one frame. Before that, a direct write (in `App::update` or a handler) stands and repaints what binds `dark`, but not the default clear colour, which follows it at the next repaint. Hosts set the theme with `App::set_system_dark`, apps with `dark_override`. |
| `system_dark` | `Signal<bool>` | false | `App::set_system_dark` | The platform's dark setting. |
| `dark_override` | `Signal<Option<bool>>` | `None` | the app's own code (a theme switch) | The app's theme choice; `None` follows the system. |
| `safe_area` | `Signal<Edges>` | `Edges::ZERO` | `App::set_safe_area` | Space the system bars and keyboard cover on each side, dp; every side finite and not negative. Keep content inside. |
| `keyboard_inset` | `Signal<f32>` | 0 | `App::set_keyboard_inset` | The height the soft keyboard covers at the window's bottom edge, dp (measured from that edge, so a navigation bar under the keyboard counts); 0 while none shows, for a hardware keyboard, and on a host that knows no soft keyboard. Finite and not negative. It tells the keyboard from the system bars, which `safe_area` holds together; for a layout that changes while the keyboard is up (a bottom bar that hides). Set on Android from the IME inset; the Apple host leaves it at 0. |
| `color_emoji` | `Signal<Option<bool>>` | `None` | `App::set_color_emoji` | `None` until the platform drew an emoji; then false when one had neither colour nor outline. |
| `power_saving` | `Signal<bool>` | false | `App::set_power_saving` | Use less: battery saver or a low-memory device. Widgets animate at a lower rate or not at all, and never change what they show or mean. |
| `reduce_motion` | `Signal<bool>` | false | kept by core | Animations are reduced: `reduce_motion_override.unwrap_or(system_reduce_motion)`, kept as `dark` is. A widget that animates its own appearance shows and hides at once while it is true, and never changes what it shows or means; read it untracked where an animation starts. The dialog and the segmented control read it today. |
| `system_reduce_motion` | `Signal<bool>` | false | `App::set_reduce_motion` | The platform's setting: on Android, the animator duration scale is 0, which "Remove animations" sets. |
| `reduce_motion_override` | `Signal<Option<bool>>` | `None` | the app | The app's own choice, for example from a settings switch; `None` follows the system. |
| `glass_level` | `Signal<GlassLevel>` | `GlassLevel::DEFAULT` | kept by core | How tinted glass is drawn, from clear to tinted, for a look to read ([`GlassLevel`](#glasslevel)): always `glass_level_override.unwrap_or(GlassLevel::DEFAULT)`. A direct write is undone at the next flush; an override equal to the level writes nothing and asks for no frame. No host sets a system value for it. |
| `glass_level_override` | `Signal<Option<GlassLevel>>` | `None` | the app | The app's own glass level, for example from a settings slider through `GlassLevel::from_fraction`; `None` is the default level. Write it only when it changes: an equal write asks for no frame but reruns the effect that keeps the level (no heap operation). |
| `glass_material` | `Signal<GlassMaterial>` | `GlassMaterial::Regular` | the app | The glass material the app picks for every glass surface (`Regular`, `Clear` or `Blur`), for a look to read. Core draws nothing by it. |
| `reduce_transparency` | `Signal<bool>` | false | `App::set_reduce_transparency` | The user asked for opaque surfaces. A look draws every see-through surface as a solid one while it is true. |
| `increase_contrast` | `Signal<bool>` | false | `App::set_increase_contrast` | The user asked for stronger contrast. A look uses stronger borders and text colours while it is true. |
| `window_active` | `Signal<bool>` | true | `App::set_window_active` | The app's window is the one the user works in. While it is false a look that follows such a system draws its glass without the lens and the light, and its controls as while `window_focused` is false. It is apart from `lifecycle`: an inactive window is shown. |
| `window_focused` | `Signal<bool>` | true | `App::set_window_focused` | The app's window has the keyboard: on a Mac, it is the key window. Behind a sheet or a panel it is false while `window_active` stays true; an inactive window has no keyboard, whatever this says. A look that follows such a system then draws its controls without the accent, and a text field hides its caret and its focus border. |
| `screen_captured` | `Signal<bool>` | false | `App::set_screen_captured` | The system says that the screen is recorded, mirrored or shared (an iPhone, Mac Catalyst). It can be late, and misses some captures. |
| `secrets_hidden` | `Signal<bool>` | false | `App::set_secrets_hidden` | Secrets are not drawn now: the screen is captured and the app did not choose `CaptureHiding::Nothing`. For a line of the app's own that says why. |
| `backdrop_blur_available` | `Signal<bool>` | true | `App::set_backdrop_blur_available` | The platform blurs what lies behind a surface on this device now. A look draws opaque surfaces in place of its glass while it is false. No host of the framework sets it: the framework's glass blurs in the app's own frame and does not use the system's blur, and phone makers switch that off on phones that can draw this glass. |
| `secret_copies` | `Signal<bool>` | true | `App::set_secret_copies` | The platform's clipboard takes the copy of a shown secret. A text field offers no Copy of one while it is false. |
| `caret_handle` | `Signal<bool>` | true | `App::set_caret_handle` | A text field shows a round handle under its caret after a tap. The two handles of a finger's selection show either way. |
| `density` | `Signal<Density>` | `Density::Touch` | `App::set_density` | How close together a look sets its controls (not the display scale: that is `scale`): `Touch` for fingers, `Compact` for a window used with a mouse or a trackpad. `Density` is `#[non_exhaustive]`. |
| `fling` | `Signal<FlingConfig>` | `FlingConfig::default()`: `FlingCurve::Spline`, 20 and 8,000 dp/s | `App::set_fling_config` | How a scroll view's fling moves, read at each release by a scroll view and a swipe row (the swipe only for its `max_speed` cap): the curve and the slowest and fastest release in dp/s ([Flings run by the host](#flings-run-by-the-host)). An app may write it too, unchecked: read the limits through `FlingConfig::checked`. |
| `frame_stats` | `Signal<String>` | empty | `App::set_frame_stats` | The platform's frame statistics line, sent only while `show_frame_stats` is true. |
| `frame_report` | `Signal<Option<FrameReport>>` | `None` | `App::set_frame_report` | The latest frame report: UI, render and GPU time and a scene's cost, as numbers. The numbers are the latest each thread has, not one frame's: `ui_ns` is the frame before the one being built, `render_ns` the last submitted frame, `gpu_ns` the frame drawn two draws before the latest, and the cost is of the renderer's kept scene (a scene never drawn, when its frame was skipped). `None` until the platform has one, and always when the app did not ask for the report (`RendererConfig::with_frame_report`) or the renderer makes none. Sent once a second at most, only while `show_frame_stats` is true. Nothing in it is text; nothing leaves the device. |
| `show_frame_stats` | `Signal<bool>` | false | the app (a debug overlay) | Whether the app shows `frame_stats` and `frame_report`; until true the platform formats no line and writes no report. |
| `scale` | `Signal<f32>` | 1.0 | `App::set_viewport` | Physical px per dp, 0.25..=16. |
| `window_size` | `Signal<WindowSize>` | `WindowSize::default()` (0 by 0) | `App::set_viewport` | The window in dp: the viewport in px divided by `scale`. `WindowSize` is `#[non_exhaustive]` with `width` and `height` (`f32`) and `WindowSize::new`. Written only when the value changes, so a host that repeats one viewport writes nothing. `App::new` builds the root before any host call, so the first build reads 0 by 0. A view that picks its form by width builds its narrow form first and the other one after the host's first `set_viewport`; `sidebar` picks none, and hides its pane in a narrow window. |
| `font_scale` | `Signal<f32>` | 1.0 | `App::set_font_scale` | The user's text size, 0.5..=3. The app already applies it to text; widgets read it only to adapt other things to large text. |
| `focus` | `Signal<Option<ElementId>>` | `None` | widgets, keys, accessibility | The focused element, of any kind. A text field sets it to its own element in its tap handler and clears it to give the focus up. It goes back to `None` after a flush that leaves the element removed or detached from the root. The keyboard follows it: after every flush the app starts input when an element with a text input becomes focused, and hides the keyboard when focus moves to `None` or an element without one. |
| `foreground` | `Signal<bool>` | true | `App::set_foreground` | The window is shown. Widgets hide what should not stay on screen in the background. |
| `lifecycle` | `Signal<Lifecycle>` | `Lifecycle::Active` | `App::set_foreground` and `App::set_active` | Where the app stands ([`Lifecycle`](#lifecycle)): `Background` while `foreground` is false, else `Active` or `Inactive` by the host's last `set_active`. `set_foreground` writes it in the same flush as `foreground`. |
| `locale` | `Signal<Locale>` | the host's start value (`HostValues::with_locale`), else `Locale::UNDETERMINED` | `App::set_locale` | The device's language and region ([`Locale`](#locale)), written only on a change. The root's build reads the host's start value. |
| `system_accent` | `Signal<Option<SystemAccent>>` | the host's start value (`HostValues::with_system_accent`), else `None` | `App::set_system_accent` | The platform's accent colour for the light and the dark theme ([`SystemAccent`](#systemaccent)), opaque when a host wrote it; `None` where the platform has none. A look uses it only when the app passes it on: `look.with_accent(accent.into())` (`framebind-widgets`). A direct write is not checked. |
| `press` | `Signal<Option<ElementId>>` | `None` | the app | The element the user last pressed: written on every touch `Down` (the element its press goes to, else the innermost element hit, else `None`), every accessibility `Click`, and with the scroller when an accessibility scroll or a key pages it. Written every time, an equal value too. May name a removed element. A shown password uses it to mask itself when a press lands outside its field ([`BuildCx::within`](#within)). |
| `touch_input` | `Signal<bool>` | true; `density == Density::Touch` once the host sets a density | the app | The user last acted with a finger or a pen: true after a press of one, false after a mouse's or a trackpad's press (primary or secondary button) and after a hardware key. A hover, a wheel, a soft keyboard and an accessibility action leave it as it is; a change of `density` sets it again. A trackpad on Android counts as a finger, as the system reports it. Written before `press` and before the handlers of that press or key run, on change only. A text field shows its selection handles and its touch menu to a finger only by it. |

### `WidthClass`

```rust
pub fn width_class(&self) -> WidthClass // on WindowSize
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum WidthClass { Compact, Medium, Expanded, Large, ExtraLarge }
pub const MIN_MEDIUM_WIDTH_DP: f32 = 600.0;
pub const MIN_EXPANDED_WIDTH_DP: f32 = 840.0;
pub const MIN_LARGE_WIDTH_DP: f32 = 1200.0;
pub const MIN_EXTRA_LARGE_WIDTH_DP: f32 = 1600.0;
```

`WindowSize::width_class` gives the window's width class, by Material 3's window size classes. Each class starts at its edge, inclusive: under 600 dp `Compact`, from 600 `Medium`, from 840 `Expanded`, from 1,200 `Large`, from 1,600 `ExtraLarge`. A width that is NaN or negative is `Compact`, and so is the first build's 0 by 0. The classes are ordered from narrow to wide, so `class >= WidthClass::Expanded` reads "expanded or wider".

A layout that picks its form by class reads the class in a `memo` and the memo in `bind_children`, so a resize within one class rebuilds nothing (the recipe is in [the building guide](../guides/building-an-app.md)).

### `Lifecycle`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Lifecycle { Active, Inactive, Background }
```

Where the app stands, for `Env::lifecycle`: `Active` is shown and taking input (the start value), `Inactive` shown and not taking input (a system dialog covers the app, or the system shows its recent apps), `Background` not shown. Read it to pause work while the app cannot be used (a video, a timer the user watches) and resume on `Active`. The background's wipe and drops are `App::set_foreground(false)`'s, not this value's.

### `Locale`

```rust
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Locale { /* the tag in a fixed buffer */ }
pub const UNDETERMINED: Locale; // "und"
pub fn parse(tag: &str) -> Option<Locale>
pub fn tag(&self) -> &str
pub fn language(&self) -> &str
pub fn script(&self) -> Option<&str>
pub fn region(&self) -> Option<&str>
pub const MAX_LOCALE_TAG_BYTES: usize = 64;
```

A language tag in BCP 47's form ("en", "en-GB", "zh-Hant-TW"). `parse` keeps a tag of 1 to `MAX_LOCALE_TAG_BYTES` bytes of ASCII letters, digits and hyphens, split by single hyphens into subtags of 1 to 8 characters (BCP 47's subtag limit), and answers `None` for anything else (an empty or longer tag, a non-ASCII byte, `en--GB`, `-en`, `en-`, a subtag of 9 characters or more). It checks the form, not whether the language or region exists, and keeps the tag's letter case. `language` is the first subtag; `script` is a subtag of 4 letters after the language and up to three extended language subtags of 3 letters (`zh-yue-HK` has none); `region` is a subtag of 2 letters or 3 digits after those and the script ("GB", "419"); a variant (`de-1996`) or a private-use part (`en-x-gb`) is neither. The tag lives in the value, so a `Locale` is `Copy` and its write to a signal allocates nothing. `Debug` prints the tag: a language setting is not user text.

### `SystemAccent`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SystemAccent { pub light: Rgba, pub dark: Rgba }
pub const fn new(light: Rgba, dark: Rgba) -> SystemAccent
```

The platform's accent colour, one for each theme, for `Env::system_accent`. `App::set_system_accent` and `HostValues::with_system_accent` refuse an accent with either alpha below 255, since a see-through accent breaks the contrast a look checks. `framebind-widgets` turns it into its `Accent` (`From<SystemAccent> for Accent`).

### `GlassLevel`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlassLevel { /* private step, 0..=255 */ }
pub const CLEAR: GlassLevel;   // step 0, fraction 0
pub const DEFAULT: GlassLevel; // step 128, the middle
pub const TINTED: GlassLevel;  // step 255, fraction 1
pub fn from_fraction(fraction: f32) -> GlassLevel
pub fn fraction(self) -> f32
```

How tinted glass is drawn, in 255 equal steps from clear (see-through, little tint) to tinted (more frosted, more tint). Core keeps it in `Env::glass_level` for a look to read; core itself draws nothing by it. `DEFAULT` is step 128 of 255, the middle; `from_fraction(0.5)` gives it. `from_fraction` takes the nearest step: a value under 0 is `CLEAR`, one over 1 `TINTED`, and NaN `DEFAULT`; `fraction` gives the step over 255, and `from_fraction` of it gives the same level back. No host reads a system setting for it: the level is the app's choice (`Env::glass_level_override`).

## 4. Reactive state

Fine-grained reactivity in the SolidJS style. A component function runs once; later changes reach only the effects that read the changed signal. The module `framebind_core::reactive` (`pub mod reactive`) holds the items below; each is also re-exported at the crate root (`use reactive::Signal` and the like).

### `Runtime`

```rust
pub struct Runtime { /* private */ }
pub fn new() -> Self
pub fn enter<R>(&self, f: impl FnOnce() -> R) -> R
pub fn flush(&self) -> FlushReport
```

Owns the reactive arena. One per app, UI thread only (`!Send`). Several may exist on one thread; each handle works only while its own runtime is current. An `App` owns its runtime, so apps rarely call these directly.

- `Runtime::new`: a runtime with no nodes. Also `Default`.
- `Runtime::enter`: makes this runtime current while `f` runs. Nested `enter` of the same runtime is fine. Entering another runtime inside `f` makes that one current until its `enter` returns. Leaves on unwind too.
- `Runtime::flush`: runs queued effects in rounds. Within a round each queued effect runs at most once, in creation order; writes made during a round queue the next round. After 32 rounds the rest is dropped and the report says `capped`. A flush called from inside a running flush does nothing. When an effect (or a memo it pulls) panics, the flush runs the other effects and rounds, then re-raises the first panic. The panicking effect stays alive, subscribed to what it read before the panic.

### `FlushReport`

`#[non_exhaustive]`: returned by `Runtime::flush`; read its fields, do not build one.

| Field | Type | Meaning |
| --- | --- | --- |
| `effects_run` | `u32` | Effects that actually ran (one whose memos turned out unchanged is not counted). |
| `capped` | `bool` | The flush stopped after 32 rounds with work left, which it dropped. Report it. |

### `Signal`

```rust
pub struct Signal<T: 'static> { /* private */ }
pub fn signal<T: 'static>(value: T) -> Signal<T>
```

A writable reactive value. `Copy`, `!Send`. It belongs to the owner that created it (a scope or an effect run) and dies with it. If the owner was already disposed (code still running in an effect that disposed its own scope), the signal is freed at once and the handle is dead.

| Method | Signature | Behaviour |
| --- | --- | --- |
| `Signal::get` | `pub fn get(&self) -> T where T: Clone` | Clone of the value; subscribes the running effect or memo. Panics when disposed. |
| `Signal::with` | `pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R` | Calls `f` with a reference; subscribes. `f` may read the signal again, and may `set` it (`f` keeps seeing the old value) but not `update` it (panics). |
| `Signal::get_untracked` | `pub fn get_untracked(&self) -> T where T: Clone` | Clone, subscribing no one. Panics when disposed. |
| `Signal::try_get_untracked` | `pub fn try_get_untracked(&self) -> Option<T> where T: Clone` | As `get_untracked`; `None` when disposed. |
| `Signal::set` | `pub fn set(&self, value: T)` | Replaces the value and marks every dependant dirty; effects run at the next flush. Panics when disposed. |
| `Signal::update` | `pub fn update(&self, f: impl FnOnce(&mut T))` | Changes the value in place and marks dependants dirty. Panics when disposed, when `f` reads this signal, or inside this signal's own `with`. |
| `Signal::try_get` | `pub fn try_get(&self) -> Option<T> where T: Clone` | `get`, or `None` when disposed. For code that may outlive the signal's scope (a handler, a timer). |
| `Signal::try_with` | `pub fn try_with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R>` | `with`, or `None` (`f` not called). |
| `Signal::try_set` | `pub fn try_set(&self, value: T) -> Option<()>` | `set`, or `None` (value dropped). |
| `Signal::try_update` | `pub fn try_update<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R>` | `update`, giving what `f` returns, or `None`. |
| `Signal::is_alive` | `pub fn is_alive(&self) -> bool` | Whether its scope has not been disposed. |

A `set` always notifies, even with an equal value. Use a memo to filter equal values.

### `Memo`

```rust
pub struct Memo<T: 'static> { /* private */ }
pub fn memo<T: PartialEq + 'static>(f: impl Fn() -> T + 'static) -> Memo<T>
```

A derived value. Lazy: `f` runs on the first read, and again on a read after a dependency changed. A memo that something depends on is also brought up to date during a flush, and its dependants run only when the new value differs (`PartialEq`). `Copy`, `!Send`, owned like a signal. Reading an up-to-date memo does no heap operation (a defect fix of 2026-11-17, found by milestone 2.5 part E's heap test: the read used to copy the memo's source list in every state, 2 heap operations; `reading_an_up_to_date_memo_touches_no_heap` and `reading_a_chain_of_up_to_date_memos_touches_no_heap` in `framebind-android/src/test_support/memo_reads.rs`).

| Method | Signature | Behaviour |
| --- | --- | --- |
| `Memo::get` | `pub fn get(&self) -> T where T: Clone` | Current value (recomputed first if needed); subscribes. Panics when disposed or read by its own function. |
| `Memo::with` | `pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R` | As `get`, by reference. |
| `Memo::try_get` | `pub fn try_get(&self) -> Option<T> where T: Clone` | `None` when disposed. Still panics when read by its own function or when its function panicked. |
| `Memo::try_with` | `pub fn try_with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R>` | `with`, or `None`. |
| `Memo::get_untracked` | `pub fn get_untracked(&self) -> T where T: Clone` | Without subscribing. |
| `Memo::is_alive` | `pub fn is_alive(&self) -> bool` | Whether its scope has not been disposed. |

### `effect`

```rust
pub fn effect(f: impl FnMut() + 'static)
```

Runs `f` once now, then again during a flush after any signal or memo it read changed. Each run re-collects dependencies, so a branch not taken is not subscribed. Signals, memos, effects and scopes created during a run belong to that run and are disposed before the next one. The effect belongs to the current scope and stops for good when that scope is disposed. Allowed inside another effect (it then belongs to that run).

### `untrack`

```rust
pub fn untrack<R>(f: impl FnOnce() -> R) -> R
```

Runs `f` without subscribing the running effect or memo to anything `f` reads.

### `app_local`

```rust
pub fn app_local<T: Default + 'static>() -> Rc<T>
```

The current app's value of type `T`: state that belongs to one app, for code that must find it with no handle (a free function such as `show_snackbar`). The current app is the innermost runtime `Runtime::enter` has entered on this thread now, so two apps on one thread (two windows or activities, an app built inside another's handler) each get their own value ([D-VIEW-11](../decisions.md#d-view-11)).

- Made with `T::default()` on first use, untracked and with no owner: the effect or memo that asks first is not subscribed to what `Default` reads, and a signal `Default` makes lives as long as the app. One value per type per app.
- The type is the key. Wrap the state in a private type of your crate (`struct MyHosts(RefCell<Vec<Weak<Host>>>)`), never a shared type such as `String`.
- The value drops with its app's runtime, after the app's signals, memos, effects and scopes, while that runtime is current. A strong clone kept in a long-lived closure (an element's handler) keeps it until that closure drops; keep a `Weak` there, or call `app_local` again. The `Drop` of an app-local value must not call `app_local` (it panics, in every build).
- Keep no key material here: the value lives until the app drops, and a lock does not clear it. `App::wipe_sensitive` and `App::clear_text_caches` reach neither an app-local value nor the app's signals. Keep a handle to a store that the lock clears, and secret text in a `Signal` of an `EditBuffer::new_secret()` that the lock sets to a new one.
- A read after the first touches no heap (`an_app_local_read_after_the_first_allocates_nothing` in `framebind-android/src/host/tests/app_local.rs`); the first read of a type makes one `Rc`, and grows the runtime's list when its room runs out. `Rc` keeps the value `!Send`.
- Panics outside `Runtime::enter`. A `Default` that panics stores nothing; the next call makes the value afresh. A `Default` that comes back to its own type, directly or through another type, overflows the stack.

### `provide` and `inherited`

```rust
pub fn provide<T: 'static, V: View>(value: T, make: impl FnOnce() -> V) -> impl View
pub fn inherited<T: 'static>() -> Option<Rc<T>>
```

Values a subtree inherits ([D-VIEW-14](../decisions.md#d-view-14)). `provide` is the view `make` returns, with `value` for `inherited` to find from that view and everything in it, and from nothing outside it. `inherited` returns the nearest value of type `T` above the code that calls it, or `None`. `provide` is at the crate root only; `inherited` is in `reactive` too.

- `make` and the build of what it returns both run where the value is found, so a lookup in the body of a function that returns a view works. A view made before the call and moved into `make` has run that body already, so a lookup there missed the value.
- The type is the key. A `provide` inside another one of the same type hides the outer value from its own view only. Use a type of your own; an `Rc<Service>` is found as `inherited::<Rc<Service>>()`. For several values, nest the calls or provide one struct.
- Not reactive: a lookup subscribes to nothing. Provide a `Signal`, or a struct of signals, for a value that changes.
- The lookup goes up the scopes, not the elements. A view's function body, its build, an effect, a memo and a handler look from the scope they were made in, and so do an `after` timer, a `spawn`'s `done` and a `ui_channel`'s receiver; made inside a handler, they look from that handler's scope. What is bound to an element (its children among them, and a canvas's paint) looks from the scope that made the element: a navigator's screens from where the navigator was built, and a snackbar's button from the snackbar host. An `on_cleanup` callback, the `Default` of an `app_local` value, a `create_root_scope` and code still running in a disposed scope find nothing.
- The value drops when the view goes, after its `on_cleanup` callbacks and once its signals are freed, or with a view that is never built. An `Rc` from `inherited` that is still held keeps it alive past that.
- Do not provide key material. A lock does not clear the value: `wipe_sensitive` reaches neither a provided value nor the app's signals. Provide a handle to a store that the lock clears, or provide below the part of the screen that the lock replaces. For secret text, provide a `Signal` of an `EditBuffer::new_secret()` and set it to a new one at the lock: the old buffer wipes itself as it drops.
- `inherited` touches no heap and makes no reactive node (`an_inherited_read_costs_nothing` in `framebind-widgets/src/tests/inherited.rs`, more than 20 scopes up); it walks the scopes in between, so look once while building. `provide` adds one scope and no element, and makes 2 heap operations, the value's `Rc` and the scope's list.
- `inherited` panics outside `Runtime::enter`. `provide` panics when it is built with no current scope, which a view never is.

### `Scope`

```rust
pub struct Scope { /* private */ }
pub fn create_scope(parent: Option<Scope>) -> Scope
pub fn create_root_scope() -> Scope
pub fn on_cleanup(f: impl FnOnce() + 'static)
```

Owns the signals, memos, effects and child scopes created inside `Scope::run`. `Copy`, `!Send`.

| Item | Behaviour |
| --- | --- |
| `create_scope` | A scope owned by `parent`, or with `None` by the current owner (a scope made inside an effect is disposed before the effect's next run). With no current owner it is a root scope. Panics when `parent` was disposed. |
| `create_root_scope` | A scope nothing owns: it lives until disposed itself (or the runtime drops), even when made inside an effect run. |
| `on_cleanup` | Registers `f` to run when the current owner is disposed: the scope inside `Scope::run`, or, inside an effect or memo, before its next run. Cleanups run before the contents are freed, children first and later registrations first, untracked. With no current owner `f` is dropped unrun; so are cleanups still registered when the runtime drops. |
| `Scope::current` | `pub fn current() -> Option<Scope>`: the current owner, or `None` at the top level. |
| `Scope::run` | `pub fn run<R>(self, f: impl FnOnce() -> R) -> R`: runs `f` with this scope as owner. `f` runs untracked, so building a subtree inside an effect does not subscribe that effect. Panics when the scope was disposed. |
| `Scope::dispose` | `pub fn dispose(self)`: frees everything it owns, children included, and itself. Its effects never run again. Twice does nothing. |
| `Scope::is_alive` | `pub fn is_alive(self) -> bool` |

**Batching.** There is no explicit batch call. Writes only mark effects dirty; effects run at the next flush, which the `App` does once after each call it takes. So several writes in one handler cause one run of each dependant.

**Liveness.** A handle outlives its node safely only through the `try_` methods and `is_alive`. Code that may run after the scope went (an `after` timer, a plugin reply) should use `try_set` / `try_get`. These answer for a dead handle, not for a handle of another runtime: the `try_` methods and `is_alive` panic inside another runtime than the one that made the handle, as every other method of a handle does. Per-app state that code finds with no handle goes in `app_local`, which never meets another app's handles.

```rust
// From the runtime's tests (set_inside_effect_runs_once_more): an effect that writes a
// signal it reads runs once more, in the next round of the same flush.
let rt = Runtime::new();
let seen = Rc::new(RefCell::new(Vec::new()));
let n = rt.enter(|| {
    let n = signal(0);
    let s = seen.clone();
    effect(move || {
        let v = n.get();
        s.borrow_mut().push(v);
        if v % 2 == 1 {
            n.set(v + 1);
        }
    });
    n
});
rt.enter(|| n.set(1));
let report = rt.flush();
assert_eq!((report.effects_run, report.capped), (2, false));
assert_eq!(*seen.borrow(), vec![0, 1, 2]);
```

## 5. Building views

### `View`

```rust
pub trait View: BoxedView {
    fn build(self, cx: &mut BuildCx) -> ElementId;
}
impl<F: FnOnce(&mut BuildCx) -> ElementId> View for F
impl View for Box<dyn View>
```

Something that builds a part of the element tree, once, and returns its root element. What changes later goes through the bindings it sets up. Any `FnOnce(&mut BuildCx) -> ElementId` is a view; a `Box<dyn View>` is one too, for code that picks a view at run time.

### `BoxedView` (sealed)

```rust
mod sealed {
    pub trait BoxedView {
        fn build_boxed(self: Box<Self>, cx: &mut BuildCx) -> ElementId;
    }
}
```

What lets a `Box<dyn View>` build (`build` takes `self` by value). Every `View` has it through a blanket impl. It is sealed: public inside a private module of `view/mod.rs`, so it can be `View`'s supertrait while no other crate can name it, and so none can implement it (two `compile_fail` doctests in `view/mod.rs` check both paths). A `Box<dyn View>` still offers `build_boxed` as a method, in other crates too, since a trait object's supertrait methods need no import (checked with a doctest, 2026-11-24); it does what `View::build` does.

### `ElementId`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ElementId { /* private */ }
```

Names an element. `Copy`, `!Send`. An id of a removed element is dead: calls on it do nothing (each entry says what it returns).

### `BuildCx`

```rust
pub struct BuildCx<'a> { /* private */ }
```

Creates elements in the current scope and binds their properties. Each element is removed (with its layout node and handlers) when the scope that created it is disposed. Bindings are effects inside the element's scope, so they stop with it.

**Handler rules (all `on_*` methods and `BuildCx::accessibility_action`).** Each call of a handler runs in a fresh call scope below the scope current when it was registered, disposed before the next call. What a call creates lives until the next call. Keep state that must last in the registering scope. An [`after`](#after) timer or a plugin call made in a handler belongs to the registering scope instead, so the next call does not cancel it. A handler whose scope was disposed is not called (`on_down`, the down half of `on_down_and_end`, `on_back`, `on_scroll_page` and `on_scroll_input` then return false). One handler of each kind per element: a later call replaces the earlier one.

**Binding rules (`bind_*`).** One binding of each kind per element: a later call replaces the earlier binding, which never runs again. The binding runs in the element's scope whichever scope calls it, so what it reads must live as long as the element. `bind_enabled` and `bind_reveal_below` keep a value that is read when it is needed (at each dispatch, at each reveal) and run no effect; their sections give their rules.

#### BuildCx basics

```rust
pub fn element(&mut self) -> ElementId
pub fn text(&mut self, content: impl Fn() -> String + 'static,
            style: impl Fn() -> (TextStyle, Rgba) + 'static) -> ElementId
pub fn set_children(&mut self, parent: ElementId, children: &[ElementId])
pub fn env(&self) -> Env
```

- `BuildCx::element`: a plain box. No content until children, a layout or a visual are bound.
- `BuildCx::text`: a text leaf (section 7).
- `BuildCx::set_children`: replaces `parent`'s children, in paint order. Dead ids, duplicates, `parent` itself and its ancestors are ignored; a child that had another parent is moved.
- `BuildCx::env`: the [`Env`](#3-host-state-env).

```rust
// framebind-gallery motion.rs, shortened
move |cx: &mut BuildCx| -> ElementId {
    let track = cx.element();
    cx.bind_layout(track, || LayoutStyle { height: Dimension::Dp(DOT), ..LayoutStyle::default() });
    let dot = cx.element();
    cx.set_children(track, &[dot]);
    track
}
```

#### Children that change: `bind_children` and `bind_keyed_children`

```rust
pub fn bind_children(&mut self, parent: ElementId,
                    mut build: impl FnMut(&mut BuildCx) -> Vec<ElementId> + 'static)
pub fn bind_keyed_children<K: Eq + Hash + Clone + 'static>(&mut self, parent: ElementId,
                    keys: impl Fn() -> Vec<K> + 'static,
                    mut build: impl FnMut(&mut BuildCx, &K) -> ElementId + 'static)
```

- `BuildCx::bind_children`: `build` is an effect. It runs now and after any signal it read changes; its result replaces `parent`'s children. The previous run's elements are disposed before the new ones are made. Every signal `build` reads directly rebuilds the whole list: read per-child values inside that child's bindings.
- `BuildCx::bind_keyed_children`: one child per key. Children whose key stays are kept (their scope lives on), new keys build, gone keys dispose; order follows `keys`. `keys` is tracked; each `build` runs untracked in the key's own scope. A reorder moves kept children without rebuilding. A duplicate key uses its first occurrence. A run with the same rows in the same order leaves `parent` untouched, so do not set `parent`'s children elsewhere. A `build` that panics has its key's scope disposed and the panic propagates to the flush; the key is built again next run.
- Both live in `parent`'s scope. One children binding per element: a later one replaces this one, and the old children go once the new binding has built its own. For a removed `parent` nothing runs.

Virtual (windowed) lists are not in this crate: see `list` in [`framebind-widgets.md`](framebind-widgets.md), built on `bind_keyed_children` and `frame_signal`.

#### `frame_signal`

```rust
pub fn frame_signal(&mut self, e: ElementId) -> Signal<LayoutFrame>
```

`e`'s layout frame (dp, relative to its parent's border box) as a signal. It holds the last layout's frame (zeros before the first) and is written after each layout that moves `e` by more than 0.001 dp, before the paint. Effects that change the layout from it are laid out again, at most 3 rounds per frame; then the frame reports `effects_capped` and the next frame goes on, for at most 8 frames in a row: feedback that never settles rests after them, with the signal at an older frame than the last layout's. One signal per element, made on the first call in `e`'s scope and disposed with `e`: read it only from `e`'s scope or below. For a removed `e` it is a new signal in the current scope that never changes.

#### `within`

```rust
pub fn within(&self, root: ElementId) -> impl Fn(ElementId) -> bool + 'static
```

A test of whether an element lies in `root`'s subtree (`root` included), by the tree as it is when the test runs. On-top descendants count; removed elements do not. May run in a binding or handler. When the tree cannot be read (the app is gone, or the call is inside a paint callback) it gives false: treat false as "not known to be inside".

#### `behind_modal`

```rust
pub fn behind_modal(&self, e: ElementId) -> impl Fn() -> bool + 'static
```

A test of whether a shown modal element (`Semantics::modal`) holds the user back from `e`: true while the modal element that counts, the one drawn last, does not hold `e`. A modal element that is hidden or faded out, or that a covered screen holds, does not count. The framework keeps the keyboard and accessibility services inside the modal element by itself; a touch reaches what the modal element does not cover, so a control beside it asks here before it acts (a tab bar beside a page with a dialog). It walks the element tree as it is when the test runs: ask in a handler, not in a binding. When the tree cannot be read it gives false, as `within` does.

## 6. Layout and visuals

### Layout binding

```rust
pub fn bind_layout(&mut self, e: ElementId, f: impl Fn() -> LayoutStyle + 'static)
```

`BuildCx::bind_layout` binds `e`'s [`LayoutStyle`](framebind-layout.md). It re-runs when what `f` reads changes, and relayouts when the style differs. Each run writes the whole style.

Re-exported from `framebind-layout` (see [`framebind-layout.md`](framebind-layout.md)): `Align`, `Dimension`, `Direction`, `Edges`, `FlexWrap`, `Justify`, `LayoutStyle`, `MAX_DP` (the largest length any style or position holds, in dp), `Offsets`, `Position`, and `LayoutFrame` (the layout box of a node: `x`, `y`, `w`, `h` in dp).

### `Visual`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Visual { /* public fields below */ }
pub fn bind_visual(&mut self, e: ElementId, f: impl Fn() -> Visual + 'static)
```

How an element paints itself. `BuildCx::bind_visual` binds it; a change repaints without a relayout. Each run writes the whole `Visual`, so put every visual property of an element in one binding. Outside this crate build it from `Visual::default()` (no background, border, shadow or glass, square corners, opaque, no clip) with the builder methods, each setting one field.

| Field / builder | Type | Meaning |
| --- | --- | --- |
| `background` | `Option<Rgba>` | The box's fill; `None` paints none. Builder `background(c: impl Into<Option<Rgba>>)`. |
| `radii` | `[f32; 4]` | Corner radii, dp: top-left, top-right, bottom-right, bottom-left. Builder `radii([f32; 4])`. |
| `border` | `Option<(f32, Rgba)>` | Width (dp) and colour, drawn inside the box. Builder `border(impl Into<Option<(f32, Rgba)>>)`. |
| `shadow` | `Option<ShadowStyle>` | A drop shadow under the box. Builder `shadow(impl Into<Option<ShadowStyle>>)`. |
| `glass` | `Option<GlassStyle>` | Draws the box as glass ([`GlassStyle`](#glassstyle-glassmodel-glassrim-glassshadow-and-glassoutline)): what was painted before it shows through, through the fitted model. The glass has its own border and fallback, so with it set neither `background` nor `border` is painted. Where it could show a secret painted before it, it draws its fallback. Builder `glass(impl Into<Option<GlassStyle>>)`. |
| `opacity` | `f32` | 0..=1, multiplied into the alpha of every colour this element and its descendants paint (no offscreen layers: overlapping descendants show through each other). Does not affect input: opacity 0 is still pressed. At 0 the subtree leaves the accessibility tree. NaN counts as 1. Builder `opacity(f32)`. |
| `darken` | `f32` | 0..=1, the alpha of a layer of black laid over this element and its descendants: 0 (the default) changes nothing, 0.3 is 30% darker. Every colour they paint (boxes, shadows, text, colour emoji, icons, lines, an editor's caret and selection, a canvas's shapes) has its red, green and blue multiplied by `1 - darken` in linear light and its alpha left as it is, so what lies under them is not darkened. No offscreen layer and no blended quad: `Scene::set_darken` (its twin, in `framebind-render`) applies the factor as each primitive is converted, in steps of 1/255. It nests as two black layers do (`outer + inner × (1 - outer)`) and composes with `opacity` in either order. NaN and values below 0 are 0, values above 1 are 1. Paint only: no effect on input or on the accessibility tree. Builder `darken(f32)`. It equals a black layer over the box when the element paints an opaque background with square corners over its whole box at full opacity and nothing it paints falls outside that box; flat pixels are then equal bit for bit, and at a translucent edge or shadow the two differ by up to one level for each translucent layer on the pixel. Without such a background it darkens what the subtree paints, not what lies under it. On-top elements (`BuildCx::set_on_top`) and the focus ring take no darken from their ancestors (an on-top element's own darken applies to it and its descendants, except one that is itself on top). The navigator uses it on the page below a pushed screen. |
| `clip` | `bool` | Clips descendants to the border box (a hard rectangle; radii do not round it). A point outside never hits them. Descendants wholly outside are culled. Builder `clip(bool)`. |
| `focus_ring` | `Option<Rgba>` | The keyboard focus ring's colour; `None` is black (white when dark). Its corners follow `radii`, as far out as the offset and the width together (4 dp by default). Builder `focus_ring(impl Into<Option<Rgba>>)`. |
| `focus_ring_width` | `f32` | The ring's width in dp, `FOCUS_RING_WIDTH_DP` (2) by default. Held to 0..=`MAX_FOCUS_RING_DP` (8); a negative or non-finite value is the default. A width of 0 draws no ring and no gap. Builder `focus_ring_width(f32)`. |
| `focus_ring_offset` | `f32` | How far outside the box the ring starts, in dp, `FOCUS_RING_OFFSET_DP` (2) by default; held to the same bound, with the same default for a bad value. Builder `focus_ring_offset(f32)`. |
| `focus_ring_gap` | `Option<Rgba>` | The colour of the gap between the box and the ring: `None` (no gap) by default. The gap is a band as wide as the offset, drawn under the ring in the same clip, so the ring reads on any background; where the ring does not fit its clip and is drawn over the box's own edge, the gap is the band just inside the ring. No gap is drawn for an offset of 0. Builder `focus_ring_gap(impl Into<Option<Rgba>>)`. |

Lengths that are NaN, infinite or negative become 0; huge ones `MAX_DP`.

```rust
cx.bind_visual(card, move || Visual::default().background(bg.get()).radii([8.0; 4]));
```

### `ShadowStyle`

```rust
#[non_exhaustive]
pub struct ShadowStyle { pub dy: f32, pub blur: f32, pub color: Rgba }
pub const fn new(dy: f32, blur: f32, color: Rgba) -> Self
```

A drop shadow. `ShadowStyle::new` builds it outside this crate.

| Field | Meaning |
| --- | --- |
| `dy` | Vertical offset, dp (positive is down). |
| `blur` | Gaussian sigma, dp; the shadow fades out within about 3 × `blur` of the box. |
| `color` | The colour at its darkest. |

It uses the element's top-left radius (`radii[0]`) for every corner.

### `GlassStyle`, `GlassModel`, `GlassRim`, `GlassShadow` and `GlassOutline`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassStyle { /* public fields below */ }
pub const fn new(tint: Rgba, fallback: Rgba) -> GlassStyle
pub const fn with_border(self, width_dp: f32, color: Rgba) -> GlassStyle
pub const fn with_model(self, small: GlassModel, large: GlassModel) -> GlassStyle
pub const fn with_shadow(self, dy_dp: f32, sigma_dp: f32, alpha_large: f32) -> GlassStyle
pub const fn with_outline(self, sides_dp: f32, ends_dp: f32, alpha: f32) -> GlassStyle
pub fn mix(self, other: GlassStyle, share: f32) -> GlassStyle

#[non_exhaustive]
pub struct GlassModel { pub tone: [f32; 4], pub mix: [f32; 2], pub blur_dp: f32, pub sharp_dp: f32,
                        pub lens: [(f32, f32); 2], pub blur_bend: f32, pub rim: GlassRim }
pub const IDENTITY: GlassModel
pub const fn new(tone, mix, blur_dp, sharp_dp, lens, rim) -> GlassModel
pub const fn with_blur_dp(self, blur_dp: f32) -> GlassModel
pub const fn with_lens(self, band: (f32, f32), curve: (f32, f32)) -> GlassModel
pub const fn with_blur_bend(self, share: f32) -> GlassModel
pub const fn with_rim(self, rim: GlassRim) -> GlassModel
pub fn mix(self, other: GlassModel, share: f32) -> GlassModel

#[non_exhaustive]
pub struct GlassRim { pub line: [f32; 2], pub glow: [f32; 2], pub line_dp: f32, pub glow_dp: f32,
                      pub side_power: f32, pub floor: f32 }
pub const NONE: GlassRim
pub const fn new(line, glow, line_dp, glow_dp, side_power, floor) -> GlassRim

#[non_exhaustive]
pub struct GlassShadow { pub dy_dp: f32, pub sigma_dp: f32, pub alpha: f32 }
pub const fn new(dy_dp: f32, sigma_dp: f32, alpha: f32) -> GlassShadow

#[non_exhaustive]
pub struct GlassOutline { pub sides_dp: f32, pub ends_dp: f32, pub alpha: f32 }
pub const fn new(sides_dp: f32, ends_dp: f32, alpha: f32) -> GlassOutline

pub const GLASS_SMALL_DP: f32 = 62.0;
pub const GLASS_LARGE_DP: f32 = 140.0;
pub const MAX_GLASS_SECRETS: usize = 16;
```

How an element draws itself as glass (`Visual::glass`): the model fitted to Apple's glass, at two sizes, with a shadow, a dark outline and a border (`style/glass.rs`). `GlassStyle::new` draws the backdrop as it is (`GlassModel::IDENTITY` at both sizes), with no shadow, no outline and no border. The paint walk mixes `small` and `large` by the surface's shorter side as drawn, `t = clamp((shorter dp - 62) / 78, 0, 1)` (`GlassModel::mix`, every number), and writes the mixed model into the scene's glass in px; the shadow is pushed just before the glass, black at `alpha · t`, faded with the surface, so a surface 62 dp or less across casts none. The outline is pushed after the shadow, at every size: one black shape a little larger than the surface, so a thin line shows outside the edge; its alpha falls with the square of the opacity, since it would show through a surface that fades. `Visual::shadow` is drawn under both and adds to them, so an element with a shadow of its own takes a style with none. None of the three is in the backdrop the surface reads. Lengths that are negative or not finite are drawn as 0; another NaN (a tone, a mix, a lens fraction, a rim level) reaches the renderer, which drops the surface. `GlassStyle::mix` mixes every number, the two models, the shadow and the outline (one that only one end has fades in by its alpha). The `tint` reaches no pixel, of the glass or of the fallback: a look reads it to tell glass that lets nothing through. A colour laid over the glass, as a press lays one, goes into both models' `tone`.

| Field | Meaning |
| --- | --- |
| `tint` | Read by a look, not drawn: an opaque tint marks glass that lets nothing through. |
| `fallback` | The fill drawn in place of the glass, always opaque: its alpha is not read. Choose a colour the content reads well on. |
| `border` | Width (dp) and colour, drawn inside the edge; a width of 0 draws none. |
| `small`, `large` | The model of a surface 62 dp or less, and 140 dp or more, across its shorter side. |
| `shadow` | `None`, or the shadow under the surface: `dy_dp` down, `sigma_dp`, black at `alpha` under a large surface. |
| `outline` | `None`, or the black line just outside the edge: `sides_dp` past the left and right side, `ends_dp` past the top and the bottom (below 0 it ends under the surface), at `alpha`. |

| `GlassModel` field | Meaning |
| --- | --- |
| `tone` | q0, q1, q2, s: the colour is `q0 + q1 Y + q2 Y^2 + s (C - Y)` on the mix's Rec. 709 luma Y, sRGB-encoded. |
| `mix` | a_dark, a_light: how much of the sharp read darker, then lighter, than the blurred one shows. |
| `blur_dp`, `sharp_dp` | The blurred and the sharp read's sigma, dp. A sharp read of 2 px or less as drawn is the backdrop at half size, as it is. |
| `lens` | The band B and the curve L, each `(fraction of the shorter side, cap in dp)`, the smaller of the two. |
| `blur_bend` | The part of the lens's bend the blurred read takes, 0.0 to 1.0 (0 from `GlassModel::new`): 0 for a wide blur, which Apple's glass reads straight, 1 for a light one. |
| `rim` | The line's and the glow's level (0 to 255) and what a dark backdrop adds, their fall-off widths in dp, the side fade's power and floor. |

A negative or non-finite length is 0 (an outline's `ends_dp` may be negative); a NaN in a tone, a mix, a lens fraction, the bend's share or a rim level, side power or floor drops the surface, with its shadow and its outline; the renderer holds each value to its bound. `Visual::opacity` fades the whole surface, its blur with it, and at 0 nothing is drawn. What lies under it, a secret among it, shows through by the rest, as under any solid element that fades. The `glass` feature of this crate (off by default; `framebind-look-glass` turns it on) hands the surface to the renderer as glass; without it the walk draws one quad of `fallback` and `border`. The renderer draws it as glass on Metal and on Vulkan, and draws the same quad for a surface past one of its bounds (four glass layers in a frame, for one) and on a device that cannot run the glass pass or is too slow for it.

**Pictures** show through the glass as everything else painted before it does. One that is a secret is marked with `BuildCx::mark_secret`, itself, its canvas or a box it lies in, and the glass that could show it is solid. Two checks hold that, the paint walk's and the renderer's own (`scene::Picture::secret`); neither knows of a picture that is not marked. A layer of glass with more than 256 pictures under it is solid too.

**Secrets.** Glass never shows a secret painted before it: where its blur and lens could reach one (the blur past its own box, the lens under a part of the box that a clip hides), it draws its fallback in that frame, opaque whatever the fallback's alpha. Two things are covered by themselves: a text input whose kind or buffer holds a secret (`InputKind::holds_secret`), from the first time it did until its element goes, with everything drawn in it, inside its box or past it; and text in a `TextStyle::sensitive` style, a canvas's included. Nothing else is known to be a secret, so an app marks it with `BuildCx::mark_secret`. A password field on a glass sheet is painted after the sheet and leaves it glass. A frame with more than `MAX_GLASS_SECRETS` secrets draws every later glass element as its fallback and queues one `GlassSecretsFull` warning.

```rust
pub fn mark_secret(&mut self, e: ElementId)
pub fn mark_self_masking(&mut self, e: ElementId)
```

`BuildCx::mark_secret` marks `e` as a secret, for glass and for a capture of the screen, for good: its box counts, and so does everything its descendants draw. Use it for a code drawn on a canvas as shapes, a picture of a document, an icon that stands for a value, or a plain text that shows a copy of a secret. On an iPhone whose app turned the privacy cover off, the mark also keeps `e` out of the picture iOS keeps of the app. It does nothing else: it wipes nothing and hides nothing from accessibility services.

**Secrets in a capture.** While `Env::secrets_hidden` is true the paint draws a solid shape in the box of each marked element, of sensitive text, of a canvas that draws sensitive text, and of a text input that holds a secret, and gives the renderer nothing of them or of what lies in them. The shape is opaque, in the page's colour moved a fifth of the way to black, or to white on a dark page. Of a canvas that draws sensitive text the paint takes all it drew back out of the scene, so nothing shows through in a page that fades. Layout, touches and the accessibility tree stay, so a box as wide as its content still tells its length, and a menu built inside a marked card is unseen and takes touches: mark the value. What is not marked shows. A marked thing shows again when the capture ends; an app that reveals it on demand closes it when `Env::secrets_hidden` turns true. `BuildCx::mark_self_masking` is for a widget that builds a secret's input of its own and shows bullets in all it draws: the input is drawn then, and an editor in it that shows its text is a solid shape all the same. `secret_field` calls it ([D-IOS-25](../decisions.md#d-ios-25)).

### `Transform`

```rust
#[non_exhaustive]
pub struct Transform { pub dx: f32, pub dy: f32, pub scale: f32, pub pivot: (f32, f32) }
pub const IDENTITY: Transform
pub const fn translate(dx: f32, dy: f32) -> Transform
pub const fn scale(factor: f32) -> Transform
pub const fn scale_about(factor: f32, pivot: (f32, f32)) -> Transform
pub const fn then_translate(self, dx: f32, dy: f32) -> Transform
pub const MAX_TRANSFORM_SCALE: f32 // 8.0
pub const MIN_TRANSFORM_SCALE: f32 // 0.0
pub fn bind_transform(&mut self, e: ElementId, f: impl Fn() -> Transform + 'static)
```

The paint transform of an element's children: a uniform `scale` about a `pivot`, then a translation in dp (`dx` positive right, `dy` positive down). The pivot is fractions of the binding element's box ((0, 0) its top-left corner, (0.5, 0.5), the default, its centre). Build it with `Transform::translate`, `Transform::scale`, `Transform::scale_about` (then `then_translate` to add a translation) or `Transform::default()` / `Transform::IDENTITY`, never as a literal. The paint walk applies the scale to the subtree about the pivot, as the box is painted: boxes, radii, borders, shadows, text, icons, canvases, clips and the focus ring; layout does not change. A point `q` of a child (dp, as laid out) is painted at `P + scale * (q - P) + (dx, dy)`, and the translation of an inner transform is in the dp of its own parent, so an outer scale shrinks it too. A scale of 0 paints none of the subtree; a scale of exactly 1 paints what no transform paints, bit for bit. Text is laid out once at its unscaled size and its glyphs keep that raster, drawn scaled (`TextPainter::draw_layout_scaled`) and sampled linearly from that raster, so text and icons look softer than at scale 1; a scaled colour glyph is filtered as a straight colour, so its edge reads slightly darker than a premultiplied blend; a canvas's text and icons are made again at the scaled size.

`BuildCx::bind_transform` binds it. `e`'s own box stays put; its children move. A change repaints without a relayout: layout frames do not move. Input and accessibility follow the paint: hit boxes and accessibility bounds are the boxes as drawn, so a scaled child is hit where it shows and a tap where it is only laid out misses it. A handler's position (`on_tap_at`, `on_long_press_at`, `on_double_tap_at`, a pan's `x` and `y`) is in the element's own dp as laid out: the pointer's distance from the drawn top-left, divided by the element's zoom (the product of the scales above it). A pan's `dx`, `dy`, `vx` and `vy` stay in screen dp, and `PanEvent::zoom` says what to divide them by; a translation bound under a scale is drawn `zoom` times as far, so a widget that moves its content by the finger divides (`swipe_row`, `scroll_view`, the snackbar's swipe-down and the field's selection handles do). An editor's caret, selection and handles stay in its own dp (`Editable::offset_at` takes the position a handler receives), `EditGeometry::window_origin` and `EditGeometry::zoom` say where that dp is drawn, an editor's accessibility text runs have the drawn bounds, scrolling a target into view asks for the caret's box as drawn (in the dp of the element that scrolls), and an accessibility click runs the tap handler at the middle of the drawn box. Each coordinate is clamped to ±`MAX_DP`; NaN and an infinity are 0. The scale is clamped to `MIN_TRANSFORM_SCALE..=MAX_TRANSFORM_SCALE` (0 to 8; NaN is 1, an infinity is the nearest limit) and each pivot fraction to 0..=1 (NaN is 0.5, an infinity the nearest end). The four constructors are `const fn`, so a widget can keep `const ENTER: Transform = Transform::scale(0.9);`. With `Visual::clip` on `e` this is a scroll viewport: children move under a clip that stays put, and descendants wholly outside the clip (shadow included) are culled.

```rust
// framebind-gallery gestures.rs: a card that springs after the finger
let x = spring(move || target.get().0, SpringConfig::BOUNCY);
let y = spring(move || target.get().1, SpringConfig::BOUNCY);
cx.bind_transform(area, move || Transform::translate(x.get(), y.get()));
```

### On top and pass-through

```rust
pub fn set_on_top(&mut self, e: ElementId, on_top: bool)
pub fn set_covers_window(&mut self, e: ElementId, covers: bool)
pub fn set_pass_through(&mut self, e: ElementId, through: bool)
pub fn bind_pass_through(&mut self, e: ElementId, f: impl Fn() -> bool + 'static)
```

- `BuildCx::set_on_top`: paints `e` and its subtree after the whole tree, above everything, and without its ancestors' clips, except the clip of its nearest clipping [`scrollable`](#gesture-recognizers) ancestor (it is cut there and culled wholly outside it). It still lays out in place, inherits ancestors' opacity and transforms (but not their `Visual::darken`), and is hit where drawn, before anything below. On-top elements paint in walk order; one inside another paints after it. Inside a culled ancestor it is not painted. `false` also ends a window cover (`set_covers_window`). A repaint, never a relayout. For selection handles and menus.
- `BuildCx::set_covers_window`: paints `e` and its subtree on top and from the window's top-left corner, wherever its parent is: no clip cuts it, its scroller's neither, and it is drawn at its laid-out size whatever its ancestors' transforms are; it inherits their opacity, and is hit where drawn. Its layout is still inside its parent, so give it a `Position::Absolute` box of `Env::window_size`. An ancestor that is not painted (wholly outside a clip) takes it along. The dialog's scrim uses it. `false` ends both, the on-top painting too. A repaint, never a relayout.
- `BuildCx::bind_pass_through`: while `f` gives true, `e`'s own box passes input through to what is painted below it. Descendants are hit as usual. Painting is unchanged. Takes effect at once.
- `BuildCx::set_pass_through`: the same with a constant, without an effect. A pass-through binding on `e` overwrites it at its next run.

### Hit outset

```rust
pub fn set_hit_outset(&mut self, e: ElementId, outset: Edges)
pub fn bind_hit_outset(&mut self, e: ElementId, f: impl Fn() -> Edges + 'static)
```

- `BuildCx::bind_hit_outset`: a touch reaches `e` up to the outset past its box on each side, so the tap area can be larger than what `e` draws (Apple draws a 34.5 pt button in a 44 pt tap area). `Edges` is in dp as laid out (`end` is the right side), scaled with the element's zoom as padding is. A negative, NaN or infinite side is 0 and a huge one is `MAX_DP`. The outset is not part of layout and draws nothing, and the accessibility bounds stay the drawn box. It never reaches past a clipping ancestor, and an element with no visible part of its box has none. The hit boxes are recorded at paint, so a change takes effect at the next frame (it repaints, and does not relayout).
- Where outsets meet: an element's own box wins over a neighbour's outset, painted before or after it, and a box painted later covers an outset. An outset wins over the own box of an ancestor, so a button inside a card reaches into the card's padding. Between two outsets the one whose box is nearer to the touch wins, and a tie goes to the one painted later. A pass-through element has no outset. Hover and wheel input use the same test, and a handler such as `on_tap_at` can be given a point outside the box, up to the outset away.
- Stated limits: an outset takes a point only from an ancestor's own box, so a floating or `on_top` control painted over a list gets no extra area over the rows' boxes (a later sibling does not take an earlier sibling's own box). A handler such as `on_tap_at`, a pan or a long press can be given a point outside `0..size`, up to the outset away; a widget that turns the point into an index or a caret position clamps it first.
- `BuildCx::set_hit_outset`: the same with a constant, without an effect. A binding on `e` overwrites it at its next run.

## 7. Text

```rust
pub fn text(&mut self, content: impl Fn() -> String + 'static,
            style: impl Fn() -> (TextStyle, Rgba) + 'static) -> ElementId
```

`BuildCx::text` makes a text leaf. `style` gives the [`TextStyle`](framebind-text.md) (with `size` in dp, laid out at dp × scale × `Env::font_scale`, at its weight plus the bold-text adjustment) and the colour. Changing the content or style relayouts; changing only the colour repaints. Children given to it are not laid out. Without a semantics binding it is a `Role::Label` whose value is its content. [`BuildCx::editable`](#editable) turns a text element into an editor.

Re-exported from `framebind-text` (see [`framebind-text.md`](framebind-text.md)):

| Item | What it is |
| --- | --- |
| `TextStyle` | Size, weight, family and flags of a text (`sensitive`: never cached, wiped). |
| `TextPainter` | Fonts, shaping, the glyph atlas. The host makes one and passes it to `App::new`; `App::text_painter_mut` reaches it. |
| `EditBuffer` | The editing model: text, selection, composition, revision, secret flag. |
| `CaretMotion` | A caret motion for `EditBuffer::move_caret`. |
| `DEFAULT_MAX_LEN_BYTES` | An `EditBuffer`'s default length limit. |
| `LockedMemory`, `locked_memory` | Whether secret buffers are kept in RAM: `NotAvailable` (the host installed no page lock), `Partial` (the lock of a live secret buffer made since the install was refused, so its pages can be swapped) or `Locked` (every secret buffer made since the install is locked). A free function, `locked_memory()`, reads it. The host installs the lock (`framebind_text::install_page_lock`); an app cannot lock its own buffers ([D-SEC-18](../decisions.md#d-sec-18), [`framebind-text.md`](framebind-text.md#locked-pages)). |
| `IconData` | An icon's outline (section 14). |

Re-exported from `framebind-render` (see [`framebind-render.md`](framebind-render.md)): `Rgba` (a straight, non-premultiplied sRGB colour, 8 bits per channel, `Rgba(r, g, b, a)`), `Scene` (the display list a frame draws) and `FrameCost` with `ClassCost` and `GlassCost` (what `Scene::cost` returns: area per shader class, [Cost model](framebind-render.md#cost-model)), `FrameReport` (the latest numbers the threads have about frames, not all of one frame, which `App::set_frame_report` hands to the app and `Env::frame_report` holds, [Frame report](framebind-render.md#frame-report)), and `RendererConfig`, `RendererStage`, `StageChoice` and `BackendPreference` (what an app asks of the renderer, [Renderer config](framebind-render.md#renderer-config)).

## 8. Pointer input and gestures

### `PointerEvent`

```rust
#[non_exhaustive]
pub struct PointerEvent { pub id: u32, pub kind: PointerKind, pub phase: PointerPhase,
                          pub x: f32, pub y: f32, pub time_ns: i64, pub button: PointerButton }
pub fn touch(phase: PointerPhase, id: u32, x: f32, y: f32, time_ns: i64) -> PointerEvent
pub fn cancel(time_ns: i64) -> PointerEvent
pub fn with_kind(self, kind: PointerKind) -> PointerEvent
pub fn with_button(self, button: PointerButton) -> PointerEvent
```

A pointer event from the platform, in **physical px**.

| Field | Meaning |
| --- | --- |
| `id` | The platform's pointer id, stable from `Down` to `Up`. |
| `kind` | `PointerKind`. |
| `phase` | `PointerPhase`. |
| `x`, `y` | Position in physical px from the surface's top-left. |
| `time_ns` | When it happened, ns on the host's monotonic clock (the frame clock). |
| `button` | The `PointerButton` a `Down` pressed or an `Up` released, `Primary` unless the host says another; not read on a `Move` or a `Cancel`. |

- `PointerEvent::touch`: an event of kind `Touch`.
- `PointerEvent::cancel`: ends the gesture in progress whatever its pointer. Send it when the app pauses, loses focus or its surface, when the system takes every touch (`ACTION_CANCEL`), or when a new gesture starts over one whose end was lost.
- `PointerEvent::with_kind`: the same event from another device kind.
- `PointerEvent::with_button`: the same event for another button. A mouse keeps one `id` for all its buttons.

### `PointerKind`, `PointerButton` and `PointerPhase`

All three are `#[non_exhaustive]`.

| `PointerKind` | Device |
| --- | --- |
| `Touch` (default) | A finger. |
| `Mouse` | A mouse or touchpad. |
| `Pen` | A stylus. |

| `PointerButton` | What its press and release do |
| --- | --- |
| `Primary` (default) | The main button, a finger and a pen's tip: everything under `App::pointer` below. The only one that presses, taps and drags. |
| `Secondary` | The right button for most users: `BuildCx::on_secondary_click_at`, at the release. |
| `Middle` | Nothing. |
| `Back` | `App::back(BackEvent::Invoked)`, at the release, when `App::can_go_back` is true; nothing otherwise. |
| `Forward` | Nothing. |

| `PointerPhase` | Meaning |
| --- | --- |
| `Down` | Touched down (or a button pressed). |
| `Move` | Moved while down. |
| `Up` | Lifted. |
| `Cancel` | The platform took this pointer's gesture: the press ends without a tap. Only the pointer with this `id` is cancelled. |

### `App::pointer`

```rust
pub fn pointer(&mut self, e: PointerEvent) -> bool
```

Handles one pointer event; true when a frame is wanted.

- Only the first pointer counts; others are ignored until it lifts.
- `Down` hits the last painted element under it. Every recognizer on the hit path joins the gesture arena. Every `on_down` on the path runs, innermost first. The press goes to the nearest element on the path with a tap or press handler (a tap on a button's label presses the button). With no handler on the path nothing is pressed: an element painted on top blocks the ones below unless its box passes input through.
- Hit boxes are clipped only by clipping ancestors; children are hit where transforms drew them (a scale included). Opacity is ignored: opacity 0 is still pressed.
- Moving beyond the slop, or `Cancel`, releases the press without a tap; `Up` within the slop taps. A pan that claims, or a long press, releases it without a tap.
- A touch an `on_down` swallowed presses nothing. The elements that swallowed it hear its end through `on_down_and_end` unless their own pan takes it.
- An element removed during its gesture drops out with no call.
- Positions given to handlers are the element's local dp as laid out: taps and long presses from where the element was painted at `Down`; pans from where it was painted last. Under a [scale](#transform) the pointer's distance from the drawn top-left is divided by the element's zoom; at a zoom of 1 it is that distance, bit for bit.
- Timers set by handlers count from the event's time when it is between 10 s before and a day after the latest known time; otherwise from the next frame.
- A `Down` ends key mode: the focus ring hides, the focus stays.
- Frames are wanted only after a move, until the next frame shows it, while a shown press, a won pan or a long-press drag is on a live element. A press inside a scrollable that waits to show wants none, moved or not: the host wakes at the end of its delay (`next_deadline_ns`), and that frame shows it.

**Two buttons at once.** One press counts at a time:

| Pressed while held | What happens |
| --- | --- |
| Another button during a primary gesture (a press, a pan, a long press, also a finger's) | Nothing, and nothing at its release. The gesture goes on and ends as it would have. |
| The primary button while another is down | The primary press starts as usual. The other one is called off: its release does nothing. |
| A second one of the other buttons | The last one pressed counts; the release of the first does nothing. So a release the platform lost blocks nothing. |

No button but the primary one enters the arena, calls `on_down`, starts a timer, or changes the focus, key mode, the hovered element or the cursor. A secondary press that counts is written to `Env::press` with the element a touch there would press, so a widget that masks or closes on a press elsewhere does; the middle, back and forward buttons write nothing. A press of any other button between two taps makes the second a first tap, not a double tap. A `Cancel` ends the press of any button, so its release does nothing.

### The right click: `BuildCx::on_secondary_click_at`

```rust
pub fn on_secondary_click_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static)
```

Calls `f` for a press and a release of the secondary button that are both on `e` or inside it, with the release point in `e`'s local dp, for a menu to open there.

- The nearest element with a handler on the hit path takes the click, as a tap's does: a row answers for its text, and a child with a handler of its own answers in its place.
- All of it is decided at the release. `f` runs only when the release is on the same element as the press and that element is then shown, not behind a shown modal element, not `Semantics::disabled`, and has no `bind_enabled` value that reads false. A disabled element still takes the click: it does not go on to an element around it.
- Nothing runs on an element removed during the press, on one that took its place, or after a cancel.
- The hit path is the pointer's: what is painted on top takes the click, with a handler or not, and an element whose box passes input through lets it by. An element that is hidden from accessibility services or faded out, or is inside one that is, counts as not shown.
- A keyboard and an accessibility service have no secondary click: give them the same menu with `on_context_key` and `accessibility_action`.
- A long press and a right click are two handlers: an element that answers both registers both.
- A click costs the 2 heap operations of the write of `Env::press`, at the press, and none at the release (`crates/framebind-test/tests/secondary_click_heap.rs`).

```rust
cx.on_secondary_click_at(row, move |x, y| menu_at.set(Some((x, y))));
cx.on_context_key(row, move || menu_at.set(Some((0.0, 0.0))));
```

### Gesture recognizers

```rust
pub fn on_down(&mut self, e: ElementId, mut f: impl FnMut() -> bool + 'static)
pub fn on_down_and_end(&mut self, e: ElementId, mut down: impl FnMut() -> bool + 'static, mut end: impl FnMut() + 'static)
pub fn on_tap(&mut self, e: ElementId, mut f: impl FnMut() + 'static)
pub fn on_tap_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static)
pub fn on_double_tap_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static)
pub fn on_press_change(&mut self, e: ElementId, f: impl FnMut(bool) + 'static)
pub fn on_long_press(&mut self, e: ElementId, mut f: impl FnMut() + 'static)
pub fn on_long_press_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static)
pub fn on_long_press_drag(&mut self, e: ElementId, f: impl FnMut(PanEvent) + 'static)
pub fn on_pan(&mut self, e: ElementId, axis: Axis, f: impl FnMut(PanEvent) + 'static)
pub fn set_scrollable(&mut self, e: ElementId, on: bool)
pub fn set_pinned(&mut self, e: ElementId, on: bool)
pub fn bind_content_inset(&mut self, e: ElementId, f: impl Fn() -> (f32, f32) + 'static)
```

| Method | Fires | Rules |
| --- | --- | --- |
| `BuildCx::on_down` | When a touch goes down on `e` or below, before any press shows. | Returning true swallows the touch: nothing is pressed, tapped or long-pressed (pans may still claim). A scroll view uses it to stop a fling. |
| `BuildCx::on_down_and_end` | `down` as `on_down`; `end` once when a touch `down` swallowed ends without `e`'s own pan taking it: at its `Up` or `Cancel` while no pan has claimed it, or when another element's pan claims it (before that pan's `Start`). | A touch `e`'s own pan claims goes on as that pan's events, and a touch `down` did not swallow calls no `end`. Swallowers hear the end innermost first. A `Down` over an open touch whose `Up` or `Cancel` was lost runs the new `down` before the old touch's `end` (hosts cancel before each new first `Down`). It shares one slot with `on_down`: a later call of either replaces it. A scroll view uses it to let go of the content a finger held after stopping a fling. |
| `BuildCx::on_tap` | After a press on `e` ends within the slop. | Not when a pan or long press won, nor for the second tap of a double tap on an `e` with `on_double_tap_at`. |
| `BuildCx::on_tap_at` | Same, with the `Down` point in `e`'s local dp. | Both `on_tap` and `on_tap_at` may be set: both fire, `on_tap` first. |
| `BuildCx::on_double_tap_at` | A tap whose `Down` is within 300 ms of the previous tap's `Up` on `e`, and within 100 dp of that tap's `Down`. | The first tap fires `on_tap` at once (nothing waits); the second fires this instead. A third tap starts a new pair. |
| `BuildCx::on_press_change` | `f(true)` when a press starts, `f(false)` when it ends (lifted, moved past slop, cancelled, or lost to a pan or long press). | Below a `scrollable`, the start shows 100 ms late. |
| `BuildCx::on_long_press` | The press stays within the slop for 500 ms. | Wins the gesture: the press ends, no tap or pan follows. An inner element with one takes it first. |
| `BuildCx::on_long_press_at` | Same, with the `Down` point in local dp. | Both may be set: `on_long_press` first. |
| `BuildCx::on_long_press_drag` | Pointer moves after a long press on `e` won. | `e` needs `on_long_press` or `on_long_press_at`. Gets `Update` per move, then `End` (with velocity) or `Cancel`; no `Start`. No pan claims a gesture a long press won. |
| `BuildCx::on_pan` | A drag on `e` or below along `axis`. | Claims once the pointer moves more than 8 dp along `axis` (and, for one axis, more along it than across), unless a pan nearer the pointer claims first. Then `Start`, `Update` per move, `End` or `Cancel`. A later call replaces handler and axis (a gesture already started keeps its axis). |
| `BuildCx::set_pinned` | not pinned | Marks `e` as pinned over its siblings, a scroller's content (a section header that stays at the top): it paints in its place and is read before all its siblings, in the accessibility tree and the focus order. Going back, the keys pass over it while the scroller has more that way, and from inside it they leave the scroller. The focus in it reveals nothing. |
| `BuildCx::set_scrollable` | none | Marks `e` a scroll container (`on` true), or clears the mark (`on` false; an element is not one by default): a press below it shows after 100 ms without a pan claiming, or at once on the `Up` of a quick tap, so scrolling never flashes highlights. |
| `BuildCx::bind_content_inset` | none | Tells the keys that bars float over `e`, a scroller (`on_scroll_page` or `on_reveal`): `f` gives `(start, end)`, the dp of its viewport at the start and the end of its scroll axis that lie under them ((0, 0) without one; not finite or negative: 0). Tab (Shift+Tab) with nothing focused passes over each stop whose box, with the reveal's 16 dp margin, reaches under the bar at the start (the end), wholly or in part, unless the scroller is at that end, so the focus starts on a row in view and nothing scrolls back; a focus group is one stop, judged by the member it is entered at, and the insets of every scroller around a stop count. With no stop clear of the bars the first (last) one takes the focus. Insets that leave no room count as none. `f` runs in an effect; nothing runs each frame. The widgets' scroll view and lists bind it from their `ContentInset`. A scroller with no `bind_scroll_position` counts as at both ends, so its inset has no effect |

When `e` is removed during its pan or drag, it ends with no further call.

### `EnabledValue` and `BuildCx::bind_enabled`

```rust
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum EnabledValue { Signal(Signal<bool>), Memo(Memo<bool>) }
impl From<Signal<bool>> for EnabledValue
impl From<Memo<bool>> for EnabledValue
pub fn get(self) -> bool
pub fn bind_enabled(&mut self, e: ElementId, enabled: impl Into<EnabledValue>)
```

An opt-in enabled value for `e`'s activation handlers, as Jetpack Compose's `clickable(enabled = …)` (milestone 2.5 part E, 2026-11-17). An element without a call behaves as if its value were always true. One value per element: a later call replaces the earlier one.

| Path | While the value reads false |
| --- | --- |
| Touch | None of `on_tap`, `on_tap_at`, `on_double_tap_at`, `on_long_press`, `on_long_press_at` runs, and no `on_press_change(true)`. A long-press drag gets no `Update`. |
| A right click | `on_secondary_click_at` does not run, and the click goes to no element around `e`. |
| Keyboard | Enter, Space and the D-pad centre on `e` are unhandled (`App::key_event` returns false, held repeats too), as for an element with nothing to run. A key claim on `e` (`BuildCx::on_key`) is passed over, and the key goes on to the claim around it. |
| Accessibility | `Click` on `e` is refused (`App::accessibility_action` returns false); `on_activate` does not run. |

- **The press rule.** `on_press_change(false)` always comes, so a pressed look begun while enabled always clears. The value is read at each dispatch: a press begun enabled whose value turns false runs no tap at its release and no long press at its timer; a press begun disabled whose value turns true taps at its release, with no pressed look. A long-press drag's `End` or `Cancel` always comes, so a drag under way when the value turns false ends; a handler can receive a lone `End` (or `Cancel`) for a drag whose long press was refused.
- **Not gated:** `on_pan`, `on_scroll_input`, `on_down`, both halves of `on_down_and_end`, `on_hover_change`, Back, `on_scroll_page`, the extra accessibility actions (`BuildCx::accessibility_action`), the context-menu key, a focused field's keys and IME input. The hit test is unchanged: `e` still takes the press (a tap on a disabled button never falls through to a tappable ancestor, as on Android), and `Env::press` is still written.
- **Separate from `Semantics::disabled`, on purpose.** `bind_enabled` changes nothing in the accessibility tree or the focus order; `Semantics::disabled` (section 12) takes the element out of both and does not stop touch ([D-A11Y-07](../decisions.md#d-a11y-07)). A widget that can be disabled sets both itself, as `Button::enabled` and `TextField::enabled` do; a control can be shown disabled to a screen reader and still, for example, explain itself on a tap.
- **Cost.** The value is read only at dispatch, with no tree borrow held (a `Memo` may recompute there and run app code), never at rest: writing it schedules no frame and no rebuild in the core. A signal read allocates nothing; a memo allocates only in the first read after one of its inputs changed (host tests `a_gated_tap_costs_no_more_heap_than_an_ungated_one` and `a_memo_gated_tap_costs_no_more_heap_than_an_ungated_one` in `framebind-android/src/host/tests/touch.rs`).
- `EnabledValue::get`: the value, tracked, for a widget's own bindings (a dimmed look). A handle whose scope is gone reads true. A handle from another `App`'s runtime panics at dispatch.

### `LONG_PRESS_MS` and `DOUBLE_TAP_NS`

```rust
pub const LONG_PRESS_MS: u32 = 500;
pub const DOUBLE_TAP_NS: i64 = 300_000_000;
```

The two times the gesture arena decides by, public so a test that drives time does not copy the numbers (`framebind-test`'s `long_press` and `tap` use them). `LONG_PRESS_MS` is how long a press is held, within the slop, to be a long press: the timer fires at the first frame at least that long after the `Down`, so a frame at 499 ms leaves the press a tap and a frame at 500 ms makes it a long press. `DOUBLE_TAP_NS` is the most a second `Down` may come after the first tap's `Up`, inclusive, to be a double tap on an element with a double-tap handler (Android's `DOUBLE_TAP_TIMEOUT`); a second tap that comes later is a plain tap. `LONG_PRESS_MS` was a private `f32` of 500.0 and is a `u32` of ms now (`AGENTS.md` rule 86).

### `Axis`

| Variant | Claims |
| --- | --- |
| `Horizontal` | A drag past the slop sideways, more sideways than up or down. |
| `Vertical` | A drag past the slop up or down, more up or down than sideways. |
| `Both` | Any drag past the slop. |

`Axis` is `#[non_exhaustive]`: a `match` on it outside `framebind-core` needs a wildcard arm.

### `PanEvent` and `PanPhase`

```rust
#[non_exhaustive]
pub struct PanEvent { pub phase: PanPhase, pub dx: f32, pub dy: f32,
                      pub vx: f32, pub vy: f32, pub x: f32, pub y: f32, pub zoom: f32 }
```

One step of a pan, in dp. `#[non_exhaustive]`: the app receives it and reads its fields; only `framebind-core` builds one.

| Field | Meaning |
| --- | --- |
| `phase` | `PanPhase`. |
| `dx`, `dy` | Distance from where the pointer went down, in screen dp (not divided by `zoom`). `Start` already carries the slop moved. |
| `vx`, `vy` | Release velocity in screen dp/s (least squares over the last 100 ms), set on `End`, 0 otherwise. |
| `x`, `y` | The pointer now, in the element's local dp as laid out, from where it was last painted (divided by `zoom`). |
| `zoom` | The factor the element is drawn larger or smaller by (a scale on it or above it); 1 when there is none. A distance in the element's own dp is `zoom` times as long on the screen. |

| `PanPhase` | Meaning |
| --- | --- |
| `Start` | The pan won the arena. |
| `Update` | The pointer moved. |
| `End` | The pointer lifted; carries the release velocity. |
| `Cancel` | The gesture was taken away. |

`PanPhase` is `#[non_exhaustive]`: a `match` on it outside `framebind-core` needs a wildcard arm. The framework's widgets end a drag in a phase they do not know as they end it on `Cancel`.

### Scroll input: `ScrollInput`, `ScrollInputPhase` and `AxisScroll`

A mouse wheel and a trackpad's two-finger scroll. A scroll input is not a pointer event: it has no down and no up, so it never enters the gesture arena, never presses or taps, and leaves key mode as it is. A pan on the same element does not see it.

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ScrollInputPhase { Step, Begin, Update, End { velocity: [f32; 2] } }

#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ScrollInput { pub x_px: f32, pub y_px: f32, pub dx_px: f32, pub dy_px: f32,
                         pub time_ns: i64, pub phase: ScrollInputPhase }
impl ScrollInput {
    pub const fn new(x_px: f32, y_px: f32, dx_px: f32, dy_px: f32, time_ns: i64,
                     phase: ScrollInputPhase) -> ScrollInput
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum AxisScroll { Step { delta_dp: f32 }, Begin { delta_dp: f32 }, Update { delta_dp: f32 },
                      End { velocity_dp: f32 } }

impl App { pub fn scroll_input(&mut self, input: ScrollInput) -> bool }
impl App { pub fn offer_scroll_begin(&mut self, input: ScrollInput) -> bool }
impl BuildCx { pub fn on_scroll_input(&mut self, e: ElementId, axis: Axis,
                                      f: impl FnMut(AxisScroll) -> bool + 'static) }
```

| Item | Meaning |
| --- | --- |
| `ScrollInputPhase::Step` | A wheel notch, applied at once. |
| `ScrollInputPhase::Begin`, `Update`, `End { velocity }` | A trackpad scroll's start, moves and end. `velocity` is the release velocity in px/s, x then y. A `Begin` carries the deltas of the scroll's first move (a host that has none waits for the first non-zero delta before it sends the `Begin`): they pick the axis and the handler, tell the handler which way the scroll goes, and are not applied. A delta of (0, 0) picks the vertical axis. |
| `ScrollInput` fields | The pointer's position and the scroll in physical px from the surface's top-left, the time in ns on the host's monotonic clock (the clock frame times use), and the phase. `ScrollInput::new` builds one outside the crate. |
| Sign of the deltas | A positive `dy_px` moves the content down and a positive `dx_px` moves it right, as a drag's distances do. A host sends the deltas as the content moves; where the platform's deltas already follow the user's setting (natural scrolling), it sends them as they come. |
| `AxisScroll` | What a handler gets: the input along the handler's own axis, in dp and dp/s (`px` divided by the app's scale). |
| `App::scroll_input` | True when a frame is wanted, as `App::pointer`. A position, delta or velocity that is not finite is refused (false) and no handler runs. Timers set by handlers count from the event's time under `App::pointer`'s rule. A handler's panic stops the routing, the effects it woke run, then the panic is re-raised (the handler is kept). |
| `App::offer_scroll_begin` | The first pass of `App::scroll_input` for a trackpad `Begin`, and nothing else. True when a handler took the `Begin` with its own direction: it holds the scroll, and the `Update`s and the `End` go through `scroll_input`. False when none took it: nothing is held, and no handler got the second pass's offer with a `delta_dp` of 0, so a view at its edge has not stretched. False too, with no handler run, for an input of another phase and for one `scroll_input` refuses. A `Begin` while a scroll is held ends that scroll first. The answer is "taken", not "frame wanted". A host that wants the gesture for something else when no view scrolls that way (the Apple host's Back swipe) asks here first and does not send the same `Begin` to `scroll_input`. `scroll_input` keeps both passes. |
| `BuildCx::on_scroll_input` | One handler per element: a later call replaces the earlier handler and axis. `f` returns whether the view moved. A handler on `Axis::Horizontal` or `Axis::Vertical` gets only input whose delta is larger along that axis, and its delta is along it. A handler on `Axis::Both` gets all input, with the delta along whichever axis is larger. It needs no `on_pan` beside it. |

**Routing.** The hit path at the position is walked from the innermost element out (the pointer's hit test, into a list the app keeps). The axis of an input is the one its delta is larger along, vertical when they are equal. The first element on the path with a handler for that axis whose handler returns true takes the input. A handler that returns false, because its view is at its edge, passes the input to the element around it (scroll chaining). An input nothing takes does nothing. Scroll input does not check an element's `bind_enabled` value.

**A trackpad scroll** starts with `Begin`, routed as above with `AxisScroll::Begin { delta_dp }`, the first move's delta along the handler's axis. A `Begin`'s deltas are those of the first move: they pick the axis and with it the handler, and are not applied (a delta of (0, 0) picks the vertical axis), so the first move is applied by the next `Update`. A handler returns true on `Begin` to take the hold of the whole scroll, and false when its view cannot move the way `delta_dp` goes (it is at its edge there), so the scroll goes to the element around. A `Begin` that no handler took with its delta is offered once more, with a `delta_dp` of 0, which means no direction, to the handlers on the path along the axis, outermost first and moving inwards until one takes it: a view takes it when it has anything to scroll, so a list at its edge with nothing around it that can scroll still stretches (also inside a page whose content fits). Each handler is offered a `Begin` at most twice, and a `Begin` of delta 0 once. The element whose handler returns true holds the scroll until its `End`, along the axis its `Begin` chose. Each `Update` and the `End` go to that element only, whatever lies under the pointer by then, and the results of their handlers are not asked. A `Begin` while one is held first ends the held scroll with `End { velocity_dp: 0.0 }`. A `Step` while one is held routes on its own and leaves the hold alone. An `Update` or `End` with nothing held does nothing, and so does one for an element that was removed. A `Begin` nothing takes holds nothing.

### Hover and the cursor: `App::hover`, `App::hover_end`, `BuildCx::on_hover_change`, `Cursor`

```rust
impl App {
    pub fn hover(&mut self, x_px: f32, y_px: f32, time_ns: i64) -> bool
    pub fn hover_end(&mut self) -> bool
    pub fn cursor(&self) -> Cursor
}
impl BuildCx {
    pub fn on_hover_change(&mut self, e: ElementId, f: impl FnMut(bool) + 'static)
    pub fn set_cursor(&mut self, e: ElementId, cursor: Cursor)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Cursor { #[default] Default, Text, Pointer, ResizeHorizontal, ResizeVertical, NotAllowed }
```

| Item | Meaning |
| --- | --- |
| `App::hover` | The host's mouse or trackpad pointer that is not pressed, at a position in physical px with a time on the frame clock. The hit path is found as for a `Down` and kept; the hovered element is the nearest on it with a hover handler. True when a frame is wanted, as `App::pointer`; a hover itself asks for one only when a handler's write marks something for repaint. The position is kept, and each frame that paints looks again under it, except while the primary mouse button is down (a scroll, a layout change or a rebuild under a pointer that has not moved); a handler that panics there panics out of `frame`, which paints again at the next one: no heap operation when the hovered element is the same, nothing at rest. A position that is not finite, or not finite in dp, is refused (false) and nothing changes. |
| `App::hover_end` | The pointer left the window: the hovered element's handler gets `false`, the kept path is emptied and `App::cursor` answers `Cursor::Default`. Nothing when no element is hovered. |
| `BuildCx::on_hover_change` | `f(true)` when the pointer enters the element, `f(false)` when it leaves. One hovered element at a time: moving from an element to its child that has a handler calls the parent's `f(false)` and then the child's `f(true)`. Each call runs in a fresh call scope, as the other handlers do. One handler per element: a later call replaces the earlier one. The element's enabled value is not checked: a widget that can be disabled checks it in its handler. |
| `App::cursor` | The nearest element on the kept hit path that called `set_cursor`, whether or not it has a hover handler; `Cursor::Default` when none did, before any hover and after `hover_end`. A pull: no `PlatformRequest` is sent, and the host reads it after each hover. |
| `BuildCx::set_cursor` | The cursor for the element and for what is below it that sets none. `Cursor::Default` on an element overrides its ancestor's. Set once; nothing is repainted. |
| `Cursor` | The shape the host draws in the platform's own form: `Default` (arrow), `Text` (beam), `Pointer` (hand), `ResizeHorizontal`, `ResizeVertical`, `NotAllowed`. A platform with no such shape draws its nearest one. |

**A hover is not a press.** It never enters the gesture arena, never taps, and changes neither the focus, `Env::press` nor key mode. A touch never hovers; while the primary mouse button is down the host sends pointer events, and the hovered element stays as it was. An element removed while hovered ends its hover with no call. A move inside one hovered element, or over nothing hovered, calls nothing and makes no heap operation (`crates/framebind-test/tests/hover_heap.rs`). A handler that panics does not stop the other: both run, the effects they woke run, then the first panic is re-raised.

## 9. Focus, keyboard and Back

### Focus handlers

```rust
pub fn on_activate(&mut self, e: ElementId, mut f: impl FnMut() + 'static)
pub fn on_context_key(&mut self, e: ElementId, mut f: impl FnMut() + 'static)
pub fn on_key(&mut self, e: ElementId, f: impl FnMut(KeyEvent) -> bool + 'static)
pub fn on_arrow_key(&mut self, e: ElementId, f: impl FnMut(Key, ElementId) -> bool + 'static)
pub fn on_menu_key(&mut self, field: ElementId, shown: Memo<bool>, f: impl FnMut(KeyEvent) -> bool + 'static)
pub fn on_adjust(&mut self, e: ElementId, f: impl FnMut(Adjust) + 'static)
```

- `BuildCx::on_activate`: what an accessibility click, or Enter / Space on the focused element, does instead of its tap handlers.
- `BuildCx::on_context_key`: called for `Key::ContextMenu` while `e` or an element inside it has the focus; the nearest such handler from the focus up takes it, unless its element is disabled. This is how a keyboard reaches what a gesture offers (a swipe row's actions).
- `BuildCx::on_menu_key`: the keys of a text input's own menu. While `field` has the focus and `shown` reads true, `f` gets Up, Down, Left, Right, Home, End, Enter, Escape and Space, each with no modifier held, before the field. Tab is never one: it moves the focus on, which closes the menu. An Escape `f` takes while `shown` stays true goes on as if the menu had no handler, so a menu that does not hide never holds Escape. From `f`, true takes the key; false lets the key go on as ever. No other key comes: a character typed into the field, a secret field's above all, never reaches `f`. Not asked while the field composes, is disabled or is behind a shown modal element. The field keeps the focus and its selection. `App::menu_keys_wanted() -> bool` says whether this is so now, for a host whose text system gets a field's Escape or Space first. At rest it costs one read per key.
- `BuildCx::on_key`: offers `f` the keys that arrive while `e` or an element inside it has the focus; `f` returns true when it takes the key. The handlers from the focus up are asked in turn, the nearest first, until one takes it; a handler is passed over while its element is not shown (hidden or faded out, or neither painted nor built since the last paint under a shown element), is behind a shown modal element, is disabled, or has a `bind_enabled` value that reads false. A repeat reaches `f` with `KeyEvent::repeat` set. A taken key switches to key mode, as a focus move does. Tab never reaches a claim, and no claim is asked while a text input has the focus, so a field's keys (a secret field's characters among them) reach no other handler. One handler per element: a later call replaces the earlier one, which is dropped with no borrow held. This is how a custom control (a slider, a rating, a picker) takes the arrows, Page Up and Page Down.
- `BuildCx::on_arrow_key`: for a container whose children lie in rows and columns. `f` gets each arrow that is about to move the focus from inside a child of `e`, with that child; true takes the key, most often after `move_focus`, and false lets the focus move in its order. It comes after the claims and the adjustable keys, and not from inside a focus group, so a control in a child keeps its arrows; from a text input only Up and Down come, when they leave the field. The nearest such container from the focus up is asked, and no other; not while `e` is not shown or is behind a shown modal element. One handler per element.
- `BuildCx::on_adjust`: makes `e` adjustable, the base of a slider or a stepper. `e` takes the focus (a Tab stop, and a service may focus it), with or without a range; it offers no click unless it has `on_activate` or a tap handler. While `e` has a usable `Semantics::range` (the check of `RangeValue` below) and is not disabled, its node offers `Increment`, `Decrement` and `SetValue`, and `f` gets each as an `Adjust`: `Increment` and `Decrement` for a service's increment and decrement, `Set(v)` for its set value with `v` clamped into the range (a value that is not finite is refused). While `e` has the focus, the unmodified keys no claim took adjust it: Right and Up `Increment`, Left and Down `Decrement`, Home `Set(min)`, End `Set(max)`, Page Up and Page Down `Set` of the value a tenth of the range up or down, clamped; repeats adjust again, and inside a focus group the focused adjustable element keeps its arrows. How far a step goes is `f`'s choice: core reports the request. Nothing reaches `f` without a usable range, while `e` is disabled or not shown, or while its `bind_enabled` value reads false. One handler per element; a later call replaces the earlier one.

### `FocusHandle` and `BuildCx::bind_focus_handle`

```rust
#[derive(Clone, Copy)]
pub struct FocusHandle { /* private */ }
pub fn new() -> Self          // also Default
pub fn focus(&self)
pub fn is_focused(&self) -> bool
pub fn bind_focus_handle(&mut self, e: ElementId, handle: &FocusHandle)
```

A value an app keeps so that code moves the keyboard focus to an element later, as a tap on it would: the keyboard's Next moving to the next field, a failed check returning the focus to the field at fault (milestone 2.5 part E, 2026-11-17). `TextField::focus_handle` binds one to a field.

- `FocusHandle::new`: a handle bound to nothing, owned by the current scope like a signal (it panics outside `Runtime::enter`).
- `BuildCx::bind_focus_handle`: the handle now names `e` and the `Env::focus` of this `BuildCx`. A later bind replaces the earlier one. When the scope current at the bind goes (the view that built `e` is rebuilt or removed), the handle forgets `e`, unless it was bound to another element since. Binding rebuilds nothing.
- A handle whose element goes names the element bound before it again, when that one is still there.
- `FocusHandle::focus`: queues a request for the bound element; of several requests before a flush, from any handles, the last one wins. It returns nothing: the tree is checked at the flush that follows (every handler and `App::update` ends in one), before the keyboard is told. A text input then gets `PlatformRequest::StartInput`, as a tap gives; nothing else opens. A text input that already has the focus, and that the keyboard was started for, gets `PlatformRequest::ShowKeyboard` instead, as a second tap gives, so a keyboard the user closed opens again. It allocates nothing, and a frame is asked for only when the focus moves. A request made outside a flush is applied at the next one.
- **Refused** (nothing changes) when the handle is bound to nothing (never bound, its element's view rebuilt or removed, or its scope gone), when the element already has the focus (a text input still gets `ShowKeyboard`, above), or when a user could not focus it then: not attached to the root, hidden or faded out (or under an element that is), outside the `Semantics::modal` element that counts, disabled, with a `BuildCx::bind_enabled` value that reads false, or neither a text input with a live buffer, an element with a tap or activate handler, nor an adjustable element (`on_adjust`). "Behind a modal" is decided from the element tree when the request is applied, so a dialog the same handler built counts (Tab's focus order and the accessibility tree still use the last paint). An element scrolled out of view qualifies: its scroller reveals it, as for Tab.
- `FocusHandle::is_focused`: whether the bound element has the focus, read tracked (an effect reruns when the focus moves or the handle is bound again). False while bound to nothing. It turns true after the flush that applied a request, not in the handler that called `focus`.
- Its `Debug` shows only the bound element's id (`None` outside the runtime that made it).

### `move_focus`, `move_focus_or_else` and `FocusTo`

```rust
pub fn move_focus(to: FocusTo)
pub fn move_focus_or_else(to: FocusTo, otherwise: impl FnOnce() + 'static)
#[non_exhaustive]
pub enum FocusTo {
    FirstIn(Vec<ElementId>),
    NextIn(ElementId),
    PreviousIn(ElementId),
    After(ElementId),
    Before(ElementId),
}
```

Asks for the focus to move to a place in the focus order, in the flush that follows, as `FocusHandle::focus` does for one element: for a container that knows its children and not the controls in them. Nothing happens when there is no such element. Of several requests before a flush, a handle's among them, the last one wins. It panics outside `Runtime::enter`.

- `FirstIn`: the first element that takes the focus inside the first of the given elements that holds one. It may be scrolled out of view, or built by the same handler.
- `NextIn`, `PreviousIn`: the one after or before the focused element inside the given one, also when a scroller has it out of view.
- `After`, `Before`: the stop after the given element and all it holds, or the one before it, as Tab goes, round an end when there is none; when every stop is inside it, the first (last) of all.

`move_focus_or_else` runs `otherwise` when nothing there takes the focus, in the same flush: another request, or a scroll that builds more and a request to look again, which sees what the scroll built. At most 32 requests in one flush go on this way.

### `App::key_event`

```rust
pub fn key_event(&mut self, e: KeyEvent) -> bool
```

`key_event` handles one key press; true when handled. False for keys that are neither the focused field's, nor a claim's, nor focus moves (Escape, control characters, Meta, unknown Ctrl shortcuts, any key when nothing is focusable), so the platform can act on them.

**The order a key is tried in:** the focused field's own menu while it shows (`on_menu_key`); Tab; the context-menu key's `on_context_key` handler; the focused field's own keys; claimed keys (`on_key`), from the focus up; the adjustable keys of the focused element (`on_adjust`); the arrows' focus moves (a focus group's among them, and those a container takes with `on_arrow_key`); Enter and Space on the focused element; shortcuts. A key one step takes goes no further. For a hardware key that is not a repeat, pass `KeyEvent::new(key, mods)`. Effects run before it returns. Panics when a handler panics (after the flush; it is kept).

**Focus order.** What the accessibility tree offers `Focus` on: enabled, painted, shown elements with a click, an adjust handler (`on_adjust`) or a live text input, and scrollers with room to page and no such element painted inside. Depth first, an element's on-top children after its others. While a `Semantics::modal` element is shown, the order holds only what is inside it.

| Key | Off a field | In the focused field |
| --- | --- | --- |
| Tab / Shift+Tab | Next / previous element, wrapping (from nothing: first / last). | Same. A soft keyboard's Tab moves only between text inputs. |
| Arrows | Move the focus (Up and Left back, Down and Right on). | Move the caret (Shift extends, Ctrl by word). Up and Down go a line, keeping the goal x. Without modifiers, a hardware Up or Down leaves a one-line field, or a multiline one from its first or last line with nothing selected. A soft keyboard's Up and Down always stay. |
| Enter / Space | Clicks the focused element as an accessibility service does (`on_activate`, else its tap handlers at the middle of its painted box), writing `Env::press` first. A repeat is taken but clicks nothing. | Enter calls `on_action` with the config's action in a one-line field (false without one); a repeat is taken and calls nothing, so a held Enter submits once. Types a newline in a multiline field, repeats included. |
| Home / End | — | Line edges; with Ctrl, the text's. |
| Backspace, Delete, characters | — | Edit at the selection. |
| Ctrl+A, C, X, V | — | Go to `on_menu` (false without one). |
| Context menu | Nearest `on_context_key` from the focus up; repeats are taken and call nothing. Without one, or when the nearest one is on a disabled element, the key goes on to the claims, so a claim above a disabled handler may take it. | Same. |
| Any key but Tab | The `on_key` claims from the focus up, before the arrows, Enter and Space; a claimed arrow moves no focus, in a focus group too. | Not offered: the field's own keys, then shortcuts. |
| Arrows, Home, End, Page Up, Page Down on an adjustable element | After the claims, before the arrows' focus moves, with no modifier: the focused `on_adjust` element with a usable range takes them (Right and Up step up, Left and Down down, Home and End its ends, Page Up and Page Down a tenth of the range); its arrows move no focus, in a focus group too. | — |
| Page Up / Page Down | A claim or a focused adjustable element takes them; otherwise they do nothing. | — |

**A focus group** (`BuildCx::set_focus_group(e, on)`) makes the elements inside `e` one Tab stop. Tab and Shift+Tab pass the group in one step, and page no scroller that the group holds or is. A Tab move into it from outside lands on the member whose `Semantics::selected` is true (or the radio whose `toggled` is), also when a scroller has it out of view: the focus scrolls it in. With no such member it lands on the first one (the last, going backwards). Up, Down, Left and Right move inside it along the focus order and stop at its ends: they do not wrap, leave the group or page a scroller, and a member that a scroller has out of view is scrolled in by the focus. Arrows that start outside a group are plain moves. Enter, Space and clicks are unchanged, and so is the accessibility tree, so a service still reaches every member. Groups do not nest: where one holds another, the outer one decides and the inner flag changes nothing. `Tab` from a group that holds every stop returns false. `segmented` is a focus group.

**Shortcuts** (`BuildCx::on_shortcut(e, key, mods, f)`) run `f` for `key` with exactly `mods` while `e` is painted, not hidden and not behind a shown modal element; `key_event` then returns true. A shortcut sees only a key that nothing before it took: Tab, the context-menu key, the focused field's own keys (a field that takes Ctrl+A keeps it), claimed keys, the keys of a focused adjustable element, the focus moves of the arrows, and Enter and Space on the focused element come first. A repeat of a held key is taken and calls nothing. A shortcut does not switch the focus ring on. Of several bindings of one key, the one made last among the shown ones runs; one binding per element, key and modifiers, and a later call replaces the earlier one. A key bound nowhere costs the same heap operations as with no shortcut in the tree. `App::has_shortcut(key, mods) -> bool` says whether a shown binding exists now: a host asks it to enable a menu item that sends the key. It runs nothing and allocates nothing.

**From nothing focused**, Tab and Shift+Tab start on the first (last) stop clear of the bar behind them over each scroller around it (`BuildCx::bind_content_inset`); a focus group is one stop, entered at its selected member. **In a scroller** (`on_scroll_page`), a move that would leave it, or wrap, pages it instead while it can page that way. After the next paint the focus goes to the first element the page brought into view, else to the scroller if it is a focus stop, else it stays. Any input before then cancels that. Tab pages any scroller; an arrow only one along its axis. A key that moved the focus, paged, clicked, adjusted or was claimed switches to key mode; an edit leaves the mode as it was. A field the keyboard has not been started for takes no keys but Tab.

### `App::focused_element`

```rust
pub fn focused_element(&self) -> Option<ElementId>
```

The element in `Env::focus`, or `None`; no heap operation. A host that repeats a held key itself (the Linux host) reads it at the press and on each repeat: when it differs, a repeat that types or acts ends, so a letter held in one field does not type into the field the focus went to.

### `Key`

```rust
#[non_exhaustive]
pub enum Key { Backspace, Delete, Enter, Tab, Escape, Left, Right, Up, Down, Home, End, PageUp, PageDown, Insert, F(u8), ContextMenu, Char(char) }
```

| Variant | Meaning |
| --- | --- |
| `Backspace` | Deletes before the cursor. |
| `Delete` | Forward delete. With Shift it cuts where the host set `FieldKeyRules::clipboard_keys`. |
| `Enter` | Enter or Return. |
| `Tab` | Moves the focus (with Shift, backwards). |
| `Escape` | Taken only by a claim (`on_key`); otherwise `key_event` returns false and the platform handles it. |
| `Left`, `Right`, `Up`, `Down` | Arrows. |
| `Home`, `End` | Line edges in a field (with Ctrl, the text's); the ends of a focused adjustable element (`on_adjust`). |
| `PageUp`, `PageDown` | Taken by a claim (`on_key`) or a focused adjustable element (a tenth of its range); otherwise they do nothing. Android maps `KEYCODE_PAGE_UP` and `KEYCODE_PAGE_DOWN`, the Apple host UIKit's page keys. |
| `Insert` | Taken only by a claim (`on_key`) or a shortcut (`on_shortcut`); while a field has the focus, only by a shortcut, or by the field for Shift+Insert (paste) and Ctrl+Insert (copy) where the host set `FieldKeyRules::clipboard_keys`. The Linux host sends it. |
| `F(u8)` | A function key, 1 to 24: `Key::F(5)` is F5. Taken only by a claim or a shortcut; while a field has the focus, only by a shortcut. The Linux host sends them. |
| `ContextMenu` | The Menu key or Shift+F10. |
| `Char(char)` | A printable character, already resolved (shift and alt applied). `Debug` hides it. |

### `KeyCode`

```rust
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCode(/* private */);
pub const UNKNOWN: KeyCode        // and one constant for each key below
pub const fn from_usage(usage: u16) -> KeyCode
pub const fn usage(self) -> u16
```

Where a key is on the keyboard, whatever the layout types with it: `KeyCode::A` is the key at the place of A on a US keyboard, which types Q on a French one. `Key` is what the key types or does, and is what most shortcuts want.

The number is the key's usage on the USB HID keyboard page (0x04 to 0xE7), the same on every platform. `from_usage` gives `UNKNOWN` for a number outside the page, and `BACKSLASH` for 0x32, the key beside Enter on an ISO keyboard, as the hosts' tables do; and `usage` gives the number back (0 for `UNKNOWN`), for an app that saves a key. The constants are named after the W3C UI Events `code` values: `A` to `Z`, `DIGIT_0` to `DIGIT_9`, `F1` to `F24`, `ARROW_LEFT`, `PAGE_UP`, `SHIFT_LEFT`, `NUMPAD_1`, `INTL_BACKSLASH` and the rest of the keys the hosts' tables name. A key with no constant keeps its number.

A code tells what was typed as well as the character does, so its `Debug` prints `KeyCode(_)`. `usage` gives the number itself: keep it out of logs too.

Check for `UNKNOWN` before you save or compare a code: every key with no place on the page has it, so two of them are equal.

### `FieldKeyRules`

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FieldKeyRules { pub clipboard_keys: bool, pub alt_shortcuts: bool }
pub const fn new() -> FieldKeyRules                                          // neither rule
pub const fn with_clipboard_keys(self, clipboard_keys: bool) -> FieldKeyRules
pub const fn with_alt_shortcuts(self, alt_shortcuts: bool) -> FieldKeyRules
```

What keys do in a focused field where platforms differ. The host sets it with `App::set_field_key_rules`.

| Field | When true | When false (the default) |
| --- | --- | --- |
| `clipboard_keys` | Shift+Insert pastes, Ctrl+Insert copies and Shift+Delete cuts, each with no other modifier held: the same `MenuAction`s as Ctrl+V, Ctrl+C and Ctrl+X. | A field leaves Insert alone, and Shift+Delete deletes after the cursor. |
| `alt_shortcuts` | A character with Alt held, with Ctrl or without, is no text: a shortcut (`on_shortcut`) may take it, else `key_event` returns false. | A character with Alt alone is typed, as Option makes characters. |

A character AltGr made is text either way: a host sends no Alt with it.

### `KeyEvent` and `Modifiers`

```rust
#[non_exhaustive]
pub struct KeyEvent { pub key: Key, pub modifiers: Modifiers, pub repeat: bool, pub soft: bool, pub code: KeyCode }
pub const fn new(key: Key, modifiers: Modifiers) -> KeyEvent
pub const fn with_repeat(self, repeat: bool) -> KeyEvent
pub const fn with_soft(self, soft: bool) -> KeyEvent
pub const fn with_code(self, code: KeyCode) -> KeyEvent
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)] pub struct Modifiers { pub shift: bool, pub ctrl: bool, pub alt: bool, pub meta: bool }
```

| `KeyEvent` field | Meaning |
| --- | --- |
| `key` | The key. |
| `modifiers` | Modifiers held. |
| `repeat` | A repeat of a held key. A held Enter or Space clicks once; arrows and Backspace act on every repeat. |
| `soft` | Sent by a soft keyboard (`FLAG_SOFT_KEYBOARD`): its Up and Down never leave a field, its Tab moves only between text inputs. |
| `code` | Where the key is on the keyboard (`KeyCode`), whatever the layout. `KeyCode::UNKNOWN` unless the host sets it; the Linux host does. |

`KeyEvent::new` is a hardware press, not a repeat. `KeyEvent::with_repeat`, `KeyEvent::with_soft` and `KeyEvent::with_code` return a copy with that field set. All four are `const fn`. `KeyEvent` is `#[non_exhaustive]`: outside `framebind-core`, build it with `KeyEvent::new` and the three builders (or assign `repeat`, `soft` and `code` on it).

```rust
app.key_event(KeyEvent::new(Key::Down, Modifiers::default()).with_soft(true));
```

| `Modifiers` field | Effect |
| --- | --- |
| `shift` | Tab goes back; moves in a field extend the selection. |
| `ctrl` | Ctrl+X, C, V, A run text-menu actions; arrows move by word; Home and End go to the text's ends. |
| `alt` | Held; no effect of its own. |
| `meta` | Held; a field takes no character typed with Meta held (the system's shortcuts), and `key_event` returns false for them. |

### Back

```rust
pub fn on_back(&mut self, e: ElementId, enabled: Signal<bool>, f: impl FnMut(BackEvent) -> bool + 'static)
pub fn back(&mut self, e: BackEvent) -> bool
pub fn can_go_back(&self) -> bool
```

- `BuildCx::on_back`: makes `f` the back handler. `App::back` calls it with each event and returns what it returns (true: handled; false: the platform's turn, which leaves the app on Android). `enabled` says whether it would handle a back now; every event goes to `f` whatever `enabled` says. One handler is active: the one registered last whose element is alive. When `e` is removed, the one before takes over. Nested navigators are not supported.
- `App::back`: delivers one back event; false without a handler. A `Progress` fraction is clamped to 0..=1; a NaN one is dropped (false). Effects run before it returns.
- `App::can_go_back`: the active handler's `enabled` signal; false without one. The host reads it after every call that may have changed it.

### `BackEvent` and `BackEdge`

```rust
#[non_exhaustive]
pub enum BackEvent { Started { edge: BackEdge }, Progress { fraction: f32 }, Cancelled, Invoked }
```

A predictive back gesture sends `Started`, then `Progress` as the finger moves, then `Invoked` or `Cancelled`. A button, or an older platform, sends `Invoked` alone.

| Variant | Meaning |
| --- | --- |
| `Started { edge }` | A gesture started at `edge`. |
| `Progress { fraction }` | How far, 0..=1. |
| `Cancelled` | Abandoned: nothing goes back. |
| `Invoked` | Go back now. |

| `BackEdge` | Meaning |
| --- | --- |
| `Left` | A swipe in from the left edge. |
| `Right` | A swipe in from the right edge. |
| `None` | No side (3-button predictive back, or not said). |

## 10. Text input

A text field is an element with three parts: a text element turned into an **editor** with [`BuildCx::editable`](#editable), a **text input** registered with [`BuildCx::text_input`](#text_input) that the keyboard and keys edit while the element has the focus, and the widget's own handlers. Offsets crossing to the platform are UTF-16 code units; [`EditBuffer`](framebind-text.md) converts them. Most apps use the field widget in [`framebind-widgets.md`](framebind-widgets.md).

### `editable`

```rust
pub fn editable(&mut self, e: ElementId, buffer: Signal<EditBuffer>,
                masked: impl Fn() -> bool + 'static,
                caret_visible: impl Fn() -> bool + 'static,
                colors: impl Fn() -> EditColors + 'static) -> Editable
```

`BuildCx::editable` turns text element `e` into an editor over `buffer`. Its content follows the buffer (masked while `masked()` is true: it lays out and paints `EditBuffer::masked`). It paints, in order: selection boxes, glyphs, the composition underline (1 dp), then the caret (2 dp wide, at the selection's moving end) while `caret_visible()` is true. The caret is pushed even when its colour has alpha 0, and then paints no pixel: a blink that switches the colour keeps the quad's place in the draw order, so only its colour bytes change. Colours fade with the element's opacity. A text change relayouts; selection, composition, caret visibility and colours only repaint. The content given to `text` is ignored from now on. One editor per element: a later call replaces it, and the old handle answers `None`. `buffer` must outlive the element. For an `e` that is removed or not a text element, the handle answers `None`.

### `EditColors`

```rust
#[non_exhaustive]
pub struct EditColors { pub caret: Rgba, pub selection: Rgba, pub composing: Rgba }
pub const fn new(caret: Rgba, selection: Rgba, composing: Rgba) -> Self
```

Final colours (resolve theme roles first): `caret`, the caret (alpha 0 hides it but keeps its quad in the scene); `selection`, the highlight behind selected text; `composing`, the underline under composing text. Build with `EditColors::new`; change one colour with `with_caret`, `with_selection` or `with_composing` (all `const fn`).

### `Editable`

```rust
#[derive(Clone, Copy)]
pub struct Editable { /* private */ }
```

A `Copy` handle to ask the editor about positions. Every query answers from the layout of the element's last paint (it may be a frame behind an edit), in the element's local dp, with real-text byte offsets even while masked. `None` before the first paint and after the element is removed. Call inside the runtime. Queries read nothing reactively. Inside a paint callback they panic (the walk holds the tree).

| Method | Signature | Answer |
| --- | --- | --- |
| `Editable::offset_at` | `pub fn offset_at(&self, x: f32, y: f32) -> Option<usize>` | The byte nearest the point. `y` picks the line (clamped), `x` the nearest caret stop. |
| `Editable::line_motion` | `pub fn line_motion(&self, byte: usize, lines: i32, goal_x: Option<f32>) -> Option<(usize, f32)>` | The byte `lines` lines below (above when negative), nearest `goal_x` (the caret's x when `None`), and the goal for the next motion. Past the first line goes to the start, past the last to the end. |
| `Editable::line_edge` | `pub fn line_edge(&self, byte: usize, end: bool) -> Option<usize>` | Start (Home) or end (End) of the caret's line; a soft-wrapped line ends before the wrap. |
| `Editable::on_text` | `pub fn on_text(&self, x: f32, y: f32) -> Option<bool>` | Whether the point is on the text itself (between a line's start and its last glyph). Chooses between selecting a word and placing the caret. |
| `Editable::geometry` | `pub fn geometry(&self) -> Signal<EditGeometry>` | The geometry signal, written after each paint that changes it. Read only from the element's scope or below. |
| `Editable::id` | `pub fn id(&self) -> ElementId` | The element. |
| `Editable::with_text` | `pub fn with_text<R>(&self, f: impl FnOnce(&str) -> R) -> Option<R>` | Calls `f` with a copy of the buffer's text, no borrow held. The copy is wiped after the call when it is a secret's. `None` once the buffer is gone. |

### `EditGeometry`

```rust
#[derive(Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct EditGeometry { /* public fields below */ }
impl Debug for EditGeometry; // prints `EditGeometry { line_height, window_width, revision, .. }`
pub fn is_for(&self, b: &EditBuffer) -> bool
```

The editor's geometry in its local dp as laid out (whatever scale it is drawn at; `window_origin` and `zoom` say where that dp is drawn), published after each paint. Its `Debug` prints the line height, the window's width and the revision only: the caret's and the selection's places, the text's width and the selection's offsets measure the text.

| Field | Type | Meaning |
| --- | --- | --- |
| `caret` | `[f32; 4]` | The caret box at the selection's moving end (x, y, w, h), set whether or not it shows. |
| `selection_start` | `(f32, f32)` | Bottom of the selection's start end, for its handle. |
| `selection_end` | `(f32, f32)` | Bottom of the selection's end end, for its handle. |
| `selection_bounds` | `Option<[f32; 4]>` | Union of the selection's boxes; `None` for a caret. |
| `content_width` | `f32` | The text's width, trailing spaces included. |
| `window_origin` | `(f32, f32)` | Where the local origin (the border box's top-left) was painted, in window dp as drawn, transforms included. A local point shows at this plus `zoom` times the point. |
| `zoom` | `f32` | The factor the local dp is drawn larger or smaller by (a scale on the element or above it); 1 when there is none. |
| `window_width` | `f32` | The window's width in dp. |
| `scroller` | `Option<[f32; 4]>` | What shows of the nearest clipping scroller (x, y, w, h in window dp). |
| `line_height` | `f32` | One line's height as laid out (font scale included). |
| `revision` | `u64` | The buffer revision this paint showed (0 before the first paint). |
| `selection` | `(usize, usize)` | The selection this paint showed, real-text bytes (anchor, focus). |

`EditGeometry::is_for` tells whether this geometry is of `b`'s text and selection as they are now. It is false for the frame after an edit until the next paint: hide handles and menus then.

### `text_input`

```rust
pub fn text_input(&mut self, e: ElementId, config: TextInputConfig)
```

`BuildCx::text_input` makes `e` a text input: while `Env::focus` is `e`, the keyboard and keys edit `config.buffer`. The widget sets the focus itself, in its tap handler. One text input per element; a later call replaces it. If `e` has focus, input restarts when the keyboard would see a change (a different config, or the buffer at another revision). A removed `e` is ignored. A secret kind makes the editor's text a secret for good: laid out sensitive, every dropped copy wiped.

### `TextInputConfig`

```rust
#[non_exhaustive]
pub struct TextInputConfig { /* the fields below */ }
pub fn new(editable: Editable, buffer: Signal<EditBuffer>, input_config: impl Fn() -> InputConfig + 'static) -> TextInputConfig
pub fn with_on_action(self, on_action: impl FnMut(EnterAction) + 'static) -> Self
pub fn with_on_menu(self, on_menu: impl FnMut(MenuAction) + 'static) -> Self
```

It is `#[non_exhaustive]`: build it with `new`, which sets no handler, and the `with_` methods; the fields stay public to read and assign.

| Field | Type | Meaning |
| --- | --- | --- |
| `editable` | `Editable` | The element that shows `buffer`, for line motions. |
| `buffer` | `Signal<EditBuffer>` | Text, selection and composition the field edits. |
| `input_config` | `Box<dyn Fn() -> InputConfig>` | Read after every flush while focused; a change in what the keyboard is told restarts input. |
| `on_action` | `Option<Box<dyn FnMut(EnterAction)>>` | Enter in a one-line field, and the keyboard's editor action. |
| `on_menu` | `Option<Box<dyn FnMut(MenuAction)>>` | Cut, Copy, Paste, Select all. The widget decides what is allowed (a masked secret never copies) and does it with `clipboard_copy` and `clipboard_paste`. |

### `EditFilter` and `BuildCx::set_edit_filter`

```rust
#[non_exhaustive]
pub struct EditFilter { /* private */ }
pub const fn new() -> EditFilter
pub fn with_max_chars(self, n: usize) -> EditFilter
pub fn with_accept(self, accept: impl Fn(char) -> bool + 'static) -> EditFilter
pub fn set_edit_filter(&mut self, e: ElementId, filter: EditFilter) // BuildCx
```

Which characters a text input takes from the user, and how many characters it holds. `BuildCx::set_edit_filter` sets it on `e`, before or after `text_input`; a later call replaces it and the next insertion uses the new one (`EditFilter::new()` takes everything, with no limit). `EditFilter` is not `Copy`, so it is not part of `InputConfig`.

- **Where it runs.** On every insertion of the user's text into the focused field: the keyboard's `Commit` and `Compose` (`App::ime_edit`), a typed character (`App::key_event`) and `App::paste`. A read-only field refuses each of them before the filter runs. Deletes, moves and the app's own writes to the buffer are not filtered: a value the app sets stays as it is, even over the limit, and the field then takes no insertion until deletes bring it under. The buffer's byte limit (`EditBuffer::with_max_len`) still applies after the filter.
- **What it does.** The characters `accept` refuses are left out, then the insertion is cut so the field holds at most `max_chars` characters, keeping the insertion's first characters that fit. A character is a grapheme cluster, as Flutter's `maxLength` counts them: an emoji family, or a letter and a combining accent, is one, and is kept or left out whole. The text the insertion replaces (the selection, or the keyboard's composition for `Commit` and `Compose`) makes room. The count is made across the joins with the text on either side: an accent typed on its own onto the last letter of a full field is taken, and a regional indicator pairs with the one before the caret. An insertion the filter empties still replaces what it would have replaced. A refused or cut-off typed character is still the field's key (`App::key_event` returns true). A typed character or a paste the filter leaves nothing of, over an empty selection with nothing composing, changes nothing and tells the keyboard nothing.
- **The keyboard.** When the filter changes the text of a `Commit` or a `Compose`, the keyboard gets `StartInput` with `focus_moved: false` in place of `SelectionChanged`: its idea of the text is wrong, so it starts again from the field's own (a composition ends there, its text kept). Inside the keyboard's batch (`BeginBatch` to the outermost `EndBatch`, one edit to it) the restart waits for the batch's end, as a selection report does; a `Reset` (a new connection, which reads the field itself) drops a restart still waiting. A filtered paste or key is a selection report, as before.
- **Secrets.** `accept` gets one `char` by value. The keyboard's text is filtered in place (`retain`, then `truncate`), and for a secret field wiped over its whole capacity after the edit, an unwind included. A paste is inserted from the caller's text, or a prefix of it, unless a character is refused; then a copy without it, made with room for all of the text so it never grows, is inserted and wiped.
- **Panics.** `accept` runs inside the app's runtime, untracked, with no borrow held. A filter that panics leaves the buffer as it was; the call flushes, then the panic goes on to its caller. The filter is kept. A filter that disposes its field's buffer drops the edit, with no panic; a secret's text is wiped as after any edit.
- **`Debug`** prints whether `accept` is set and the limit, never a character.

### `InputConfig`

```rust
#[non_exhaustive]
pub struct InputConfig { pub kind: InputKind, pub action: EnterAction, pub suggestions: bool, pub capitalize: Capitalize, pub read_only: bool, pub copy_allowed: bool, pub autofill: Option<AutofillHint> }
pub const fn new(kind: InputKind, action: EnterAction, suggestions: bool, capitalize: Capitalize) -> Self
```

What the focused field asks of the keyboard. Build with `InputConfig::new`; change one setting with `with_kind`, `with_action`, `with_suggestions`, `with_capitalize`, `with_read_only`, `with_copy_allowed` or `with_autofill` (all `const fn`).

| Field | Meaning |
| --- | --- |
| `kind` | `InputKind`: picks the keyboard layout. |
| `action` | `EnterAction`: what Enter says and does in a one-line field. |
| `suggestions` | Whether the keyboard may suggest and correct. Keep false for a secret; a secret never asks for them anyway. |
| `capitalize` | `Capitalize`. |
| `read_only` | The field takes no edit (false from `new`). No `StartInput` or `ShowKeyboard` for it, and `HideKeyboard` once when a keyboard was up; `App::ime_edit` returns false for `Commit`, `Compose`, `ComposeRegion` and the two deletes; `App::key_event` leaves Backspace, Delete, characters and a multiline Enter unhandled; `App::paste` returns false; a cut confirmed after it turned read-only deletes nothing; a composition ends on the flip, its text kept; the accessibility node says read-only. Selection, moves, Copy, Select all, the Enter action and `SetTextSelection` work. Changing it restarts input as any change of the config does. |
| `copy_allowed` | Whether the field's text may be copied or cut (true from `new`). Where it is false, `App::ime_edit` returns false for `Menu(Copy)` and `Menu(Cut)`, `App::key_event` takes Ctrl+C and Ctrl+X and does nothing, so no shortcut of the app's runs in their place, `on_menu` hears of neither, a host disables both items of its menu, and the Apple host asks for no suggestions and no Writing Tools. A secret keeps its own rules either way. |
| `autofill` | What the field holds, for the user's password manager to fill it (`None` from `new`): see [`AutofillHint`](#autofillhint-autofillfield-and-autofillid). A change restarts input. |

### `AutofillHint`, `AutofillField` and `AutofillId`

```rust
pub enum AutofillHint { Username, Password, NewPassword, OneTimeCode, Email, Name, GivenName, FamilyName, Phone, StreetAddress, City, PostalCode, Country }
pub fn fits(self, kind: InputKind, secret_buffer: bool) -> bool   // AutofillHint
pub struct AutofillId(/* private */);
pub const fn new(raw: i32) -> Option<AutofillId>
pub const fn get(self) -> i32
#[non_exhaustive]
pub struct AutofillField { pub id: AutofillId, pub hint: AutofillHint, pub bounds: [f32; 4], pub config: InputConfig, pub focused: bool }
pub fn autofill_fields(&mut self, out: &mut Vec<AutofillField>)   // App
pub fn autofill(&mut self, id: AutofillId, text: &str) -> bool    // App
pub fn autofilled(&mut self, e: ElementId, buffer: Signal<EditBuffer>) -> Memo<bool> // BuildCx
```

Never hint a master password or a vault entry. `InputConfig::with_autofill(hint)` lets the user's password manager fill the field; a field without a hint tells the platform's autofill nothing. What a hint gives away is in [`security.md`](../security.md#autofill).

- `AutofillHint` is exhaustive, so a host handles every hint ([D-SEC-24](../decisions.md#d-sec-24)). `fits` says where one works: `Password` and `NewPassword` only on a field that holds a secret, which takes no other hint but `OneTimeCode`; a multiline field takes `StreetAddress` only. A hint that does not fit is ignored: `App::input_config`, `StartInput` and the list give none.
- `App::autofill_fields` is for hosts. It writes the hinted fields that can be filled now, in reading order: the app is in the foreground, and the field is attached, has a size, is not hidden, faded out, folded away, outside the window, behind an element marked `Semantics::modal`, disabled or read-only. An app that draws a cover of its own, a lock or a sheet, marks it modal, or hides or removes what is behind it. Otherwise a fill reaches the form behind it, and so do accessibility services. A field scrolled out of view counts. `bounds` is in window px; a secret's is as wide as the window. No text, no length. With room in `out` it allocates nothing.
- `App::autofill` is for hosts. It runs the same checks again, turns a secret field's buffer secret, runs the field's edit filter and replaces the whole text. False, with nothing changed, for an unknown id, a field that cannot be filled, an empty text and a text the filter leaves nothing of. The focus stays, no Enter action runs and nothing is revealed; the caller wipes `text`.
- `AutofillId` is a positive number, given once in the process at a field's first listing; each process starts at a random one. It outlives a mask and a reveal.
- `BuildCx::autofilled` is for a field widget: true from a fill to the next change of the text, so the field can draw a tint.

### `InputKind`

```rust
pub enum InputKind { Text, Multiline, Email, Url, Number, Secret { revealed: bool } }
pub fn holds_secret(self, secret_buffer: bool) -> bool
```

| Variant | Meaning |
| --- | --- |
| `Text` | One line of plain text. |
| `Multiline` | Several lines: Enter inserts a line break. |
| `Email` | An email address. |
| `Url` | A web address. |
| `Number` | Digits keyboard. Nothing filters what is typed or pasted. |
| `Secret { revealed }` | A password; while `revealed` the keyboard gets the visible-password variation. |

**`InputKind::holds_secret`** is the one rule that decides what is secret: a text input holds a secret when its kind is `Secret` or its buffer is a secret one (`EditBuffer::is_secret`). The keyboard, accessibility and the editor's own text all key on it, so a secret field over a plain buffer and a plain field over a secret buffer are both secrets. A field of a secret kind also turns its plain buffer secret (`EditBuffer::make_secret`): when it takes the keyboard, on each flush that finds a new plain value in it, before each edit the keyboard, a key or a paste makes, and before a menu action (Copy, Cut, Paste, Select all) reaches the field's `on_menu`, so its copy reads a secret buffer and is marked sensitive. After the first of these the kind and the buffer agree. A hardware key's character is encoded into a stack buffer that is wiped after the edit. A plain kind over a secret buffer changes nothing in the buffer. A widget that can hold a secret keys on it too for what it draws (`BuildCx::editable` masks only when its `masked` closure says so), for copying, a reveal button or an accessibility value (the component contract's one-secret rule). A secret is always one line to the keyboard: a `Multiline` config over a secret buffer is told as a one-line password.

### `EnterAction` and `Capitalize`

| `EnterAction` | Enter |
| --- | --- |
| `Default` | Whatever the keyboard picks. |
| `Done` | Finish editing. |
| `Next` | Move to the next field. |
| `Go` | Go to the address typed. |
| `Search` | Search for the text. |
| `Send` | Send the text. |

| `Capitalize` | Automatic capitals |
| --- | --- |
| `None` | None. |
| `Sentences` | First letter of each sentence. |
| `Words` | First letter of each word. |

### `MenuAction`

| Variant | Meaning |
| --- | --- |
| `Cut` | Copy the selection and delete it. |
| `Copy` | Copy the selection. |
| `Paste` | Replace the selection with the clipboard's text. |
| `SelectAll` | Select all. |

### Keyboard calls: `App::ime_*`

```rust
pub fn ime_edit(&mut self, edit: ImeEdit) -> bool
pub fn ime_text(&self, which: ImeText) -> Option<String>
pub fn ime_selection(&self) -> Option<(ImeSelection, usize)>
pub fn ime_rect(&self, start: usize, end: usize) -> Option<[f32; 4]>
pub fn ime_offset_at(&self, x_px: f32, y_px: f32) -> Option<usize>
pub fn ime_revision(&self) -> Option<u64>
pub fn input_config(&self) -> Option<InputConfig>
```

All are gated on the focused field the keyboard was started for; without one they change nothing and return false or `None`.

- `App::ime_edit`: applies one keyboard call, as Android's `BaseInputConnection` does, and returns true. After an edit the keyboard gets `SelectionChanged`, even when nothing moved; a restart only when the field's [edit filter](#editfilter-and-buildcxset_edit_filter) changed the text of a `Commit` or `Compose`. Inside `BeginBatch`/`EndBatch` (they nest) the report waits for the outermost end; an unbalanced `EndBatch` is ignored. `Action` and `Menu` go to `on_action` and `on_menu`. `Reset` finishes the composition, closes any open batch and reports nothing. With no field holding the keyboard it changes nothing, returns false and wipes the text of a commit or composition it drops.
- `App::ime_text`: up to `n` UTF-16 units before or after the selection (`Some("")` at an edge), the selected text (`None` when nothing is selected), or the text of a UTF-16 range (`ImeText::Range`, each end held to the text and, inside a surrogate pair, rounded down to the pair's start; an `end` before `start` gives `Some("")`). A secret answers `•` per UTF-16 unit.
- `App::ime_selection`: selection, composing range and length, UTF-16 units.
- `App::ime_rect`: the box of a UTF-16 range of the focused field's text, in physical window px as `[x, y, width, height]`, as the last paint drew it, through every transform and the scale. It is the range's part on its first line (a range that runs on ends where that line does); an empty range gives the caret's box; offsets past the text are held to it. `None` without a focused field the keyboard was started for, before the field's first paint, while it is not painted, and for an `end` before `start`. It allocates nothing.
- `App::ime_offset_at`: the UTF-16 offset nearest to a window point in physical px: the line under the point, the nearest caret stop on it. `None` for a point that is not finite, without a focused field, and before or while the field is not painted. It allocates nothing.
- **What a secret answers (D-SEC-20).** For a field that is a secret (its config's kind holds one or its buffer is one, the rule of `ime_text`), `ime_rect` answers `[0, y, 0, height]` (the window's left edge, the top of the field's border box, no width, the box's height; the same for any text and any range) and `ime_offset_at` the end of the selection, a number of UTF-16 units that `ime_text` already gives as bullets. The keyboard learns no glyph width or caret position of a password, masked or revealed, in any layout: a field's box follows its text's width in a row or a column aligned to the start or centre, so its width and the `x` of a centred or end-aligned one are left out. The height of a one-line field (a secret is always one line to the keyboard) is its padding and one line, or its minimum height, whatever the text. A candidate window or caret query lands at the left edge of the field's row, which costs nothing on iOS, where a secure field has none (the project's ruling, 2026-12-08).
- `App::ime_revision`: the buffer revision; changes with every change of the text, only then.
- `App::input_config`: the config as the keyboard is told it. A secret buffer makes it a masked `Secret` with no suggestions, one line.

### `ImeEdit`

Offsets and counts are UTF-16 units except where noted. `Debug` prints each variant's name only (`Commit { .. }`): an edit does not know whether its field is a secret, so it prints no text, no position and no length or count.

| Variant | Android call | Fields |
| --- | --- | --- |
| `Commit { text, cursor }` | `commitText` | Text to insert in place of composition or selection; `cursor` as `newCursorPosition`. |
| `Compose { text, cursor }` | `setComposingText` | New composing text; `cursor` as above. |
| `ComposeRegion { start, end }` | `setComposingRegion` | Region bounds. |
| `FinishComposing` | `finishComposingText` | — |
| `DeleteSurrounding { before, after }` | `deleteSurroundingText` | UTF-16 units before and after the selection. |
| `DeleteSurroundingCodePoints { before, after }` | `deleteSurroundingTextInCodePoints` | Code points. |
| `SetSelection { start, end }` | `setSelection` | Anchor and moving end. |
| `BeginBatch` | `beginBatchEdit` | — |
| `EndBatch` | `endBatchEdit` | — |
| `Action(EnterAction)` | `performEditorAction` | — |
| `Menu(MenuAction)` | `performContextMenuAction` | — |
| `Reset` | `onCreateInputConnection` | A new connection: composition ends (text stays), open batches close. |

### `ImeText` and `ImeSelection`

| `ImeText` | Query |
| --- | --- |
| `Before(usize)` | `getTextBeforeCursor(n)` |
| `After(usize)` | `getTextAfterCursor(n)` |
| `Selected` | `getSelectedText` |
| `Range { start, end }` | The text between two UTF-16 offsets (iOS `text(in:)`) |

`ImeText` is `#[non_exhaustive]`: a `match` on it outside `framebind-core` needs a wildcard arm.

| `ImeSelection` field | Meaning (UTF-16 units, start before end) |
| --- | --- |
| `start` | Selection start. |
| `end` | Selection end (equal to `start` for a cursor). |
| `composing` | `Option<(usize, usize)>`: the composing range while composing. |

`ImeSelection` is `#[non_exhaustive]`; `ImeSelection::new(start, end, composing)` makes one. Its `Debug` prints no field (`ImeSelection { .. }`): a selection does not know whether its field is a secret.

### `PlatformRequest`

Something the platform must do, taken with `App::take_requests`, in order. `Debug` never shows a copy's text; a sensitive copy shows no length, and a `StartInput` for a field of a secret kind shows its config and `focus_moved` only.

| Variant | Do this |
| --- | --- |
| `StartInput { config, selection, len_utf16, focus_moved }` | Focus moved to a field, its config changed, its text changed other than by the keyboard, or its edit filter changed the keyboard's commit or composition: (re)start input with this config, selection and length (UTF-16). `focus_moved` is true only when the focus came to the field; a host shows the keyboard only then. |
| `ShowKeyboard` | The focused field was tapped again: show the keyboard if closed. |
| `HideKeyboard` | Focus left the text inputs: hide it. |
| `SelectionChanged(ImeSelection)` | Tell the keyboard where selection and composition are now (`updateSelection`). |
| `Copy { text, sensitive, serial }` | Put `text` on the clipboard, marked sensitive (no preview) when `sensitive`. Then call `App::confirm_copy(serial)`. Serials only grow. |
| `ClearClipboard { serial }` | Clear the clipboard if it still holds the clip from that `Copy`. |
| `Paste` | Read the clipboard and hand its text to `App::paste`. |
| `FlingStart { id, speed, axis }` | Start a fling of the platform's scroller at `speed` dp/s forwards along `axis`, and report it with `App::report_fling` before each frame. Sent only while `Env::fling` says `FlingCurve::Host` ([Flings run by the host](#flings-run-by-the-host)). |
| `FlingStop { id }` | Stop that fling where it is and report no more for it. Not sent for a fling the host reported finished or dropped. |
| `OpenUrl { url }` | Open the link with the app that handles it, after checking its scheme against `URL_SCHEMES` again. Queued by `open_url` ([Host actions](#host-actions-open_url-share_text-haptic-open_app_settings)). `Debug` prints its length only. |
| `ShareText { text }` | Show the share sheet with the text. Queued by `share_text`. `Debug` prints its length only. |
| `Haptic(Haptic)` | Play the platform's feedback for this kind. Queued by `haptic`. |
| `OpenAppSettings` | Open the app's own page of the system settings. Queued by `open_app_settings`. |

### Clipboard and keyboard functions

```rust
pub fn clipboard_copy(text: &str, sensitive: bool)
pub fn clipboard_cut(buffer: Signal<EditBuffer>)
pub fn clipboard_paste()
pub fn show_keyboard()
pub fn paste(&mut self, text: &str) -> bool      // App
pub fn confirm_copy(&mut self, serial: u64) -> bool  // App
```

For handlers and effects; each panics outside the runtime.

- `clipboard_copy`: queues a `Copy`. A `sensitive` copy (a revealed password) is marked so, and 60 s later a `ClearClipboard` with its serial is queued. The clear is owned by the app, so it comes even when the field is gone.
- `clipboard_cut`: queues a plain `Copy` of `buffer`'s selection and deletes it only when the platform confirms with `App::confirm_copy`, if text and selection did not change in between. The cut belongs to the focused field whose buffer is `buffer`: it is dropped, deleting nothing, when no such field has the focus at the cut, or when that field loses the focus, turns `Semantics::disabled`, or gets a false `BuildCx::bind_enabled` value before the confirmation, even if it is focused and enabled again by then. Only the latest cut waits. Does nothing for an empty selection, a disposed buffer, or a secret buffer. A plain buffer that a field of a secret kind shows (`InputKind::holds_secret`) queues its copy, and the flush that follows withdraws it (its text wiped) and drops the cut, whether or not that field has the focus: the platform never sees it, and nothing is deleted. `App::confirm_copy` also keeps the text of a field that turned secret between the cut and its confirmation.
- `clipboard_paste`: queues `Paste`.
- `show_keyboard`: queues `ShowKeyboard`, for a tap on the field that already has focus.
- `App::paste`: pastes `text` over the focused field's selection, through the field's edit filter, as much as fits the buffer's limit; true. Empty text changes nothing. False without a focused field. A filter that panics leaves the buffer as it was, and the panic goes on after the flush.
- `App::confirm_copy`: the `Copy` with `serial` is on the clipboard. Completes a pending cut; true when a buffer changed.

```rust
// framebind-widgets field/mod.rs: the field's on_menu handler (`read` and `edit` are its helpers)
match m {
    MenuAction::Copy => read(buffer, |b| {
        let secret = secret || b.is_secret();
        if !b.selection().is_empty() && !(secret && !revealed.get_untracked()) {
            clipboard_copy(b.selected_text(), secret);
        }
    }),
    MenuAction::Cut => {
        if secret || read(buffer, EditBuffer::is_secret) {
            return;
        }
        clipboard_cut(buffer);
    }
    MenuAction::Paste => clipboard_paste(),
    MenuAction::SelectAll => edit(buffer, EditBuffer::select_all),
}
```

### Host actions: `open_url`, `share_text`, `haptic`, `open_app_settings`

```rust
pub const MAX_URL_BYTES: usize = 8_192;
pub const MAX_SHARE_TEXT_BYTES: usize = 65_536;
pub const URL_SCHEMES: [&str; 4] = ["https", "http", "mailto", "tel"];

pub fn open_url(url: &str) -> Result<(), ActionError>
pub fn share_text(text: &str) -> Result<(), ActionError>
pub fn haptic(kind: Haptic)
pub fn open_app_settings() -> Result<(), ActionError>

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Haptic { Tap, LongPress, Selection, ToggleOn, ToggleOff, Confirm, Reject, Threshold }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ActionError { Background, Empty, TooLong, BadText, SchemeNotAllowed }
```

One-shot actions the platform carries out, each with no result: a link nothing on the device opens fails without an error to the app. For handlers and effects; each panics outside the runtime. Each queues a [`PlatformRequest`](#platformrequest) and reads `Env::foreground` untracked: in the background `open_url`, `share_text` and `open_app_settings` answer `ActionError::Background` (so does a runtime with no app), and `haptic` drops the haptic. At most one request of each kind waits: a newer one replaces the older, and a replaced link or text is wiped before it drops. `App::set_foreground(false)` drops the requests still waiting, wiped the same way, and a request still waiting when the app drops is wiped too. `Ok` says the request was queued, not that it was carried out: the Apple hosts drop a link, a share or the settings page while the app is shown but not active (under a system alert, behind another app's window), a share while another is opening, and on the Mac the settings page always, and the app is not told.

- `open_url`: queues `OpenUrl`, its scheme in lower case (`HTTPS://example.com/A` is queued as `https://example.com/A`). Refused when empty (`Empty`), past `MAX_URL_BYTES` (`TooLong`), with any byte outside printable ASCII, 0x21 to 0x7E (`BadText`: no space, no control byte, nothing beyond ASCII; percent-encode them), with a `\` anywhere (`BadText`: parsers read `https://a.b\@evil.org/` apart, as host `a.b` or `evil.org`; write `%5C`), when the bytes before the first `:`, compared without case, are not one of `URL_SCHEMES` (`SchemeNotAllowed`; `intent:`, `file:`, `content:`, `javascript:`, `market:` and `data:` among them), and when an `https` or `http` link has no `//` and host, a bracketed host included that lacks its closing `]` (`BadText`). The whole link, query and fragment included, goes to the app that opens it: never put a token or a secret in it. The Apple hosts also refuse, with the platform's refusal feedback, a link that Foundation's `URL` would rewrite: a raw `"`, `<`, `>`, `[`, `]`, `^`, backtick, `{`, `|` or `}` after the host, a second `@` before the host, a second `#`, or a `%` without two hex digits; percent-encode them.
- `share_text`: queues `ShareText`. Refused when empty (`Empty`), past `MAX_SHARE_TEXT_BYTES` (`TooLong`) or holding NUL (`BadText`). The text goes to the app the user picks, and the sheet's preview shows its start; share a secret only on the user's explicit action.
- `haptic`: queues `Haptic(kind)`. `Haptic` names a feedback by its meaning (`Threshold`: a drag crossed the point where its action fires); it is exhaustive, so a host handles every kind.
- `open_app_settings`: queues `OpenAppSettings`, the way back for a permission the user refused for good.
- `ActionError`'s `Display` is a fixed sentence; it implements `std::error::Error`.

```rust
// A share button: the app shows a line when the share was refused (`note` is the text's signal).
let refused = signal(false);
cx.on_tap(share, move || {
    haptic(Haptic::Tap);
    refused.set(note.with(|t| share_text(t)).is_err());
});
```

## 11. Animation and time

Time comes only from the frame times given to `App::frame`, except the position of a fling the host runs, which follows the platform's clock through the host's reports ([Flings run by the host](#flings-run-by-the-host)). Each frame steps running animations by the time since the previous frame, at most 64 ms. An animation started while the clock is idle counts from the time of what is being handled (the event's inside `App::pointer`, the frame's inside `App::frame`), so its first frame already moves; started elsewhere (in `App::update`), its first frame steps by 0. A frame time that went back, or jumped more than 10 s ahead, is a new base. Everything here belongs to the current scope: disposing it stops the animation or drops the timer. Values shown are clamped to ±`f32::MAX`.

Widgets should slow or stop decorative motion while [`Env::power_saving`](#3-host-state-env) is true, and a widget that animates its own appearance skips the animation while [`Env::reduce_motion`](#3-host-state-env) is true. `reduce_motion` is the platform's setting unless the app set `Env::reduce_motion_override`. The dialog and the segmented control read it; the navigator, the snackbar and the other motion do not.

### `frame_time`

```rust
pub fn frame_time() -> Signal<i64>
```

The current frame time in ns: the latest time given to `App::frame`, written once per frame before effects run (0 before the first frame). A tracked read re-runs the reader every drawn frame, but asks for no frames by itself.

### `after`

```rust
pub fn after(delay_ms: u32, f: impl FnOnce() + 'static) -> Timer
```

Calls `f` once, at the first frame at least `delay_ms` after now. "Now" is the frame's time inside `App::frame`, the event's inside `App::pointer`; anywhere else the timer counts from the next frame (at most a frame late, never early) and `next_deadline_ns` reports it as due. Timers fire only inside `App::frame`, before layout.

The timer belongs to the current scope; disposing it drops `f` unrun. Set by a handler or ticker call, it belongs to the scope the handler or ticker was made in, so the next call does not cancel it; reach handles the call made with `try_set` / `try_get`. `f` runs in a fresh call scope below the timer's owner; what it creates lives until the next timer of that owner fires. A timer `f` sets belongs to the timer's own scope, so a self-rearming timer keeps going.

### `Timer`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timer { /* private */ }
pub fn cancel(self)
pub fn is_pending(self) -> bool
```

A handle to an `after` timer. Dropping it does not cancel. `Timer::cancel` drops the callback unrun; nothing once fired or cancelled. `Timer::is_pending`: neither fired nor cancelled nor lost its scope.

### `ticker` and `Ticker`

```rust
pub fn ticker(f: impl FnMut(f32) -> bool + 'static) -> Ticker
pub fn start(self)
pub fn stop(self)
pub fn sleep(self, delay_ms: u32)
pub fn sleep_until(self, wake_ns: i64)
pub fn is_running(self) -> bool
```

A per-frame callback for motion that is not a spring or tween (a fling's decay). It starts stopped. Once started, `f(dt_ms)` is called every frame with the ms since its previous call, and keeps frames coming until it returns false or is stopped. `dt_ms` is never negative and at most 64. The first call after a start gets the time since the start (since the event's time in a pointer handler, the frame's in a frame, 0 elsewhere). Tickers run in `App::frame` after animations step and before effects; one started there is first called next frame. Each call runs in a fresh call scope. A call that panics stops the ticker; the panic propagates from `App::frame` after the others ran. `dt_ms` is frame time only; a ticker that follows a fling the host runs (the scroll view's) takes the position from [`HostFling::sample`](#flings-run-by-the-host), which the platform's clock decides, and uses `dt_ms` only for a frame with no new report.

| Method | Behaviour |
| --- | --- |
| `Ticker::start` | Starts the calls. Nothing while it runs (asleep too) or once dead. |
| `Ticker::stop` | Stops the calls and the frames they asked for; drops a sleep. |
| `Ticker::sleep` | Skips calls until the first frame at least `delay_ms` after now, for motion that changes in steps. Usually called from the ticker's own callback, which then returns true; it may be called anywhere inside the runtime while the ticker runs, for example from an effect right after `start()` (building-an-app §12). While asleep it still runs but asks for no frame; `next_deadline_ns` reports its wake time. A later call replaces the wake time; `start` leaves it; `stop` drops it. 0 means the next frame calls it. Nothing while stopped or dead. Touches no heap. Outside a frame or event it counts from the next frame. |
| `Ticker::sleep_until` | `sleep` with an absolute wake time: skips calls until the first frame at or after `wake_ns`, on the clock of `frame_time` (the times passed to `App::frame`). The next step of motion on a fixed grid is then exact, which a delay in whole ms cannot be. A time already past wakes it at the next frame. Outside a frame or event it keeps its time (it does not count from the next frame). A later call or `sleep` replaces the wake time; `start` leaves it; `stop` drops it; a clock reset moves it back with the clock. Nothing while stopped or dead. Touches no heap. |
| `Ticker::is_running` | Whether it is started and alive. |

`Ticker::start` and `Ticker::sleep` may be called inside a paint callback (they make nothing); the progress spinner in `framebind-widgets` does so.

```rust
// framebind-widgets progress.rs, shortened: a spinner that moves in steps
let motion = ticker(move |_| {
    if !foreground.get_untracked() { return false; }
    let (next, next_step_ns) = steps.at(steps.now.get_untracked()); // `now` is frame_time()
    if let Some(me) = handle.get() { me.sleep_until(next_step_ns); }
    phase.set(next);
    true
});
```

### `spring`, `SpringConfig`

```rust
pub fn spring(target: impl Fn() -> f32 + 'static, config: SpringConfig) -> Animated
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SpringConfig { pub stiffness: f32, pub damping_ratio: f32 }
pub const fn new(stiffness: f32, damping_ratio: f32) -> SpringConfig
```

`spring` follows `target()`. It starts at the first target; when a signal the target reads changes, it moves to the new target keeping its velocity. A non-finite target is ignored. It integrates the exact damped solution in 4 ms substeps, so it is stable at any stiffness. It has settled within 0.01 of the target and slower than 0.01 per second; it then snaps and stops asking for frames.

A spring has unit mass: `x'' = −stiffness·(x − target) − c·x'`, `c = 2·damping_ratio·√stiffness`.

`SpringConfig` is `#[non_exhaustive]`: outside `framebind-core`, build one with `SpringConfig::new(stiffness, damping_ratio)` (a `const fn`; the values are kept as given and sanitised when the spring runs) or take a preset.

| Field | Meaning | Sanitising |
| --- | --- | --- |
| `stiffness` | Spring constant `k`: higher is faster. | Not finite or not positive becomes `SNAPPY`'s; then clamped to 25..=1e6. |
| `damping_ratio` | 1 is critically damped; below 1 it bounces. | Not finite or negative becomes 1; then clamped to 0.05..=10. |

| Preset | `stiffness` | `damping_ratio` | Use |
| --- | --- | --- | --- |
| `SpringConfig::SNAPPY` | 700 | 1.0 | Presses, toggles, scroll edges. |
| `SpringConfig::GENTLE` | 300 | 0.85 | Larger movements. |
| `SpringConfig::BOUNCY` | 400 | 0.6 | A visible bounce. |

| Method | Signature | Behaviour |
| --- | --- | --- |
| `SpringConfig::step` | `pub fn step(self, displacement: f32, velocity: f32, dt_ms: f32) -> (f32, f32)` | Moves a spring `dt_ms` on, exactly. For widgets driving their own motion in a ticker. Non-finite inputs count as 0, negative `dt_ms` as 0; results clamped to ±`f32::MAX`. Needs no runtime. |
| `SpringConfig::angular_frequency` | `pub fn angular_frequency(self) -> f32` | ω = √stiffness after clamping, rad/s. |
| `SpringConfig::is_settled` | `pub fn is_settled(self, displacement: f32, velocity: f32) -> bool` | The settle rule `spring` stops by, the same for every spring. |

### `tween`, `Tween`, `Easing`

```rust
pub fn tween(target: impl Fn() -> f32 + 'static, t: Tween) -> Animated
#[non_exhaustive]
pub struct Tween { pub duration_ms: u32, pub easing: Easing }
pub const fn new(duration_ms: u32, easing: Easing) -> Tween
#[non_exhaustive] pub enum Easing { Linear, EaseOut, EaseInOut, Standard, StandardAccelerate, FastOutSlowIn }
pub fn ease(self, t: f32) -> f32
```

`tween` starts at the first target; when the target changes it runs from where it is to the new target over `duration_ms` along `easing`. A non-finite target is ignored. A duration of 0 jumps to the target. `Tween` is `#[non_exhaustive]`: outside `framebind-core`, build it with `Tween::new(duration_ms, easing)` (a `const fn`).

| `Tween` field | Meaning |
| --- | --- |
| `duration_ms` | How long, ms. |
| `easing` | The curve. |

| `Easing` | Curve |
| --- | --- |
| `Linear` | Constant speed. |
| `EaseOut` | Cubic: fast, then slowing. |
| `EaseInOut` | Cubic: slow at both ends. |
| `Standard` | Material's standard curve, `cubic-bezier(0.2, 0, 0, 1)`. |
| `StandardAccelerate` | Material's standard accelerate curve, `cubic-bezier(0.3, 0, 1, 1)`: slow, then speeding up. |
| `FastOutSlowIn` | Compose's default `tween` curve (`FastOutSlowInEasing`), `cubic-bezier(0.4, 0, 0.2, 1)`: slow, fast, slow. |

`Easing::ease` maps progress to eased progress. `t` is clamped to 0..=1 and NaN is 0, so the ends are exact. Needs no runtime.

```rust
let t = tween(move || if forward.get() { 1.0 } else { 0.0 },
              Tween::new(300, Easing::Standard));
```

### `Animated`

```rust
#[derive(Clone, Copy, Debug)]
pub struct Animated { /* private */ }
```

An animated value. Read it like a signal; it follows its target over the frames. `Copy`; dies with the scope that made it. The hand-off methods do nothing on a dead animation.

| Method | Signature | Behaviour |
| --- | --- | --- |
| `Animated::get` | `pub fn get(&self) -> f32` | Current value; subscribes. Panics when disposed. |
| `Animated::get_untracked` | `pub fn get_untracked(&self) -> f32` | Without subscribing. |
| `Animated::is_alive` | `pub fn is_alive(&self) -> bool` | Its scope still exists. |
| `Animated::is_running` | `pub fn is_running(&self) -> bool` | Moving (and asking for frames); untracked. |
| `Animated::velocity` | `pub fn velocity(&self) -> f32` | Units per second: a spring's velocity, a tween's slope, 0 at rest or dead. |
| `Animated::set_position` | `pub fn set_position(&self, x: f32)` | Jumps to `x` now (readers see it at once), keeps a spring's velocity, animates on to the target. A tween restarts its full duration from `x`. Non-finite ignored. |
| `Animated::set_velocity` | `pub fn set_velocity(&self, v: f32)` | Sets a spring's velocity (a fling handed to an overscroll spring). Ignored by tweens and when not finite. |
| `Animated::snap_to_target` | `pub fn snap_to_target(&self)` | Ends the motion at the target now. |

### Flings run by the host

How a scroll view's fling moves is the host's choice (D-ANIM-06, D-IOS-10): one host-set value, `Env::fling`, read by a scroll view at each release, and by a swipe row for its release cap (`max_speed`). Under `FlingCurve::Spline` (the default, and every app whose host never sets it) the scroll view runs stock Android's spline in the framework. Under `FlingCurve::Host` the host runs each fling with its platform's own scroller and reports where it is before every frame; the Android host does so with `android.widget.OverScroller`. Code: `framebind-core/src/fling/mod.rs`, `fling/host.rs`, `fling/table.rs`.

The flow: the release calls `HostFling::start`, which queues `PlatformRequest::FlingStart { id, speed, axis }`; before each frame the host calls `App::report_fling` for every fling it runs; the follower's ticker reads `HostFling::sample` in that frame. A stop (`HostFling::stop`, the handle's scope going, the watchdog, `App::drop_host_flings`) queues `PlatformRequest::FlingStop { id }`. Nothing at rest: no request, no report, no frame. A report writes no signal and touches no heap; the frames come only from the follower's ticker.

**The watchdog.** At the start of each `App::frame`, a running fling with no report since the previous frame misses one; after 3 frames in a row with none it ends as `FlingState::Dropped` where it last was, and a `FlingStop` is queued. Frames are counted, not time. A host that sets `FlingCurve::Host` and never answers stops each fling after three frames.

#### `FlingConfig` and `FlingCurve`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FlingConfig { pub curve: FlingCurve, pub min_speed: f32, pub max_speed: f32 }
impl FlingConfig {
    pub const fn new(curve: FlingCurve, min_speed: f32, max_speed: f32) -> FlingConfig
    pub fn checked(self) -> FlingConfig
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlingCurve { Spline, Host, Decay }
```

| Item | Meaning |
| --- | --- |
| `FlingConfig.curve` | The motion a fling follows. |
| `FlingConfig.min_speed` | The slowest release that flings, dp/s. The Android host sends `ViewConfiguration`'s scaled minimum fling velocity. |
| `FlingConfig.max_speed` | The cap on release speeds, dp/s: a faster release flings at this speed. The Android host sends the scaled maximum fling velocity. |
| `FlingConfig::new` | Builds one outside the crate (it is `#[non_exhaustive]`); the values are kept as given. |
| `FlingConfig::checked` | The config with usable limits: both finite and above 0 and `min_speed <= max_speed`, or else both of the default's; the curve is kept. `App::set_fling_config` stores what it returns; read `Env::fling` through it, since an app can write the signal unchecked. |
| `Default` | `FlingCurve::Spline`, 20 and 8,000 dp/s. |
| `FlingCurve::Spline` | Stock Android's `OverScroller` spline, run in the framework (D-ANIM-03). The default. |
| `FlingCurve::Host` | The host runs each fling with its platform's scroller. A host that sets it promises to carry out `FlingStart` and `FlingStop` and to report every fling it runs before each frame. |
| `FlingCurve::Decay` | UIKit's normal deceleration: the speed is multiplied by 0.998 every millisecond. Left to run out, a fling travels about 0.4995 times its release speed (1,000 dp/s goes about 500 dp). The variant names the curve and holds the rate; no code in `framebind-core` runs the motion. The scroll view of `framebind-widgets` runs it in the framework, for touch and trackpad releases, until the speed is under 0.5 dp/s. |

`FlingCurve` is `#[non_exhaustive]`: a `match` outside the crate needs a wildcard arm, and a scroll view treats a curve it does not know as `Spline`.

#### `host_fling` and `HostFling`

```rust
pub fn host_fling() -> HostFling
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostFling { /* private */ }
pub const MAX_HOST_FLINGS: usize = 8;
```

`host_fling()` makes a handle owned by the current scope (made at build, beside the ticker that follows it). `Copy`; when its scope goes, a fling it was running is stopped. It asks for no frame by itself. Panics outside `Runtime::enter`, like every handle.

| Method | Behaviour |
| --- | --- |
| `HostFling::start` | `start(self, speed: f32, axis: FlingAxis) -> bool`. Asks the host to run a fling at `speed` dp/s (finite, above 0; the caller keeps the direction) along `axis`. True only while `Env::fling` says `FlingCurve::Host`, the app is in the foreground (both read untracked) and fewer than `MAX_HOST_FLINGS` run: then `FlingStart` is queued. False: nothing is queued, and the caller runs its own curve. A fling this handle was running is stopped first either way. The fling counts from the event's time in a pointer handler, the frame's inside a frame, else from the next frame. |
| `HostFling::sample` | The host's latest report on the running fling, or the final one of the fling that ended, kept until the next start or stop; `None` before the first report and after a stop. Copies a value. |
| `HostFling::stop` | Stops the running fling where it is: `FlingStop` is queued once, and later reports are ignored. Queues nothing when no fling runs. |
| `HostFling::is_running` | Started, and not finished, dropped or stopped. |
| `HostFling::start_time_ns` | The time the current or last fling counts from (ns, frame clock); `None` until the next frame for one started elsewhere, after a stop, and on a dead handle. |

`MAX_HOST_FLINGS` (8): how many flings the host runs at once. A slot is freed as soon as its fling ends, so finished views hold none; a ninth fling at once gets false and runs the spline.

#### `FlingSample`, `FlingState`, `FlingAxis` and `FlingId`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FlingSample { pub travelled: f32, pub speed: f32, pub time_ns: i64, pub state: FlingState }
impl FlingSample { pub const fn new(travelled: f32, speed: f32, time_ns: i64, state: FlingState) -> FlingSample }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlingState { Moving, Finished, Dropped }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlingAxis { Horizontal, Vertical }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FlingId(/* private */);
impl FlingId { pub const fn new(raw: u32) -> Option<FlingId>; pub const fn get(self) -> u32 }
```

| Item | Meaning |
| --- | --- |
| `FlingSample.travelled` | dp travelled since the start, forwards along the axis: never negative, never less than an earlier sample of the same fling. On a `Dropped` the app made, the last reported value, which a follower may already have passed. |
| `FlingSample.speed` | dp/s now, never negative. |
| `FlingSample.time_ns` | The frame time it is for (ns, frame clock); never less than an earlier sample's. |
| `FlingSample.state` | Moving, finished or dropped. |
| `FlingSample::new` | Builds one outside the crate (a scroll view's physics tests); values kept as given. |
| `FlingState::Moving` | More reports follow. |
| `FlingState::Finished` | The scroller came to rest: `travelled` is final. |
| `FlingState::Dropped` | It ended before coming to rest (the host dropped it, the watchdog, the background, a density change): the content stays where it shows. A follower treats a state it does not know as `Dropped`. |
| `FlingAxis::Horizontal`, `FlingAxis::Vertical` | The axis a fling moves along: a platform may tune the two differently (on the test phone the maker tuned only vertical flings). Exhaustive on purpose, as the host-facing enums are (D-PROC-14): it travels in `PlatformRequest::FlingStart`, so a host fails to compile on a new axis. |
| `FlingId::new` | The id numbered `raw`, as a host reads it back; `None` at 2^24 or above. A number no running fling holds is still an id: its report is ignored. |
| `FlingId::get` | Its number, below 2^24, so it is exact in an `f32`. An id packs a slot and a generation; it comes back only after 2^21 − 1 more flings in its slot. |

## 12. Accessibility

The `App` builds an [AccessKit](https://docs.rs/accesskit) tree from the last paint. Every painted element that is neither hidden nor faded to opacity 0 (nor under one) is a node with its painted box in dp, the role and properties of its `Semantics`, and the actions it supports. An element painted outside its scroll view's clip, or never painted, is absent, and so is one taken into a merged ancestor (below).

### `Semantics`

```rust
#[derive(Clone, PartialEq)]
pub struct Semantics { /* public fields below */ }   // Debug: written by hand, texts as lengths
pub fn bind_semantics(&mut self, e: ElementId, f: impl Fn() -> Semantics + 'static)
```

What an element tells accessibility services. `BuildCx::bind_semantics` binds it; a change marks the tree for a rebuild, without relayout or repaint. A binding replaces the defaults whole. A later binding on `e` replaces the earlier one, so a caller can hide or rename what a widget bound. What `f` reads must live as long as `e`; debug builds fail with "a semantics binding read a signal that its element outlives" otherwise.

Defaults without a binding: a `text` element is a `Label` whose value is its content (an editor gets its value from its text input); an element with `on_tap`, `on_tap_at` or `on_press_change` is a `Button` with no label (descendants name it); anything else is a `Group`. `Semantics::default()` is a `Group` with nothing set but `focus_ring: true`.

| Field | Type | Default | Behaviour |
| --- | --- | --- | --- |
| `role` | `Role` | `Group` | What kind of thing it is. Text inputs take their role from their `InputKind` instead. |
| `label` | `Option<String>` | `None` | The name read out. On a text input it is also the placeholder: platforms read it as a hint and drop the placeholder once there is text. |
| `value` | `Option<String>` | `None` | Read with the label (a status, a count, a progress). Text inputs get their value from the buffer. |
| `hidden` | `bool` | false | This element and its subtree are left out of the tree (and so out of the focus order). |
| `disabled` | `bool` | false | Shown but not usable: services say so, it leaves the focus order, and every accessibility action on it or its extra actions (or a page of a disabled scroller) is refused; the context-menu key skips it. **Touch handlers still run**: a disabled widget must drop or ignore its own handlers, or pass its enabled value to `BuildCx::bind_enabled` (section 8). |
| `toggled` | `Option<bool>` | `None` | On or off, for a `Switch` or a `Checkbox`; for a `Radio`, whether it is the chosen one. |
| `mixed` | `bool` | false | Partly on: a `Checkbox` over a set of which only some items are checked. The node is `Toggled::Mixed` while it is true and `toggled` is `Some`; with `toggled` at `None` it sets nothing. What a screen reader gets is the adapter's. The patched Android adapter ([`PATCHES.md`](../../vendor/accesskit_android/PATCHES.md)) gives the node the state description "Partially checked" from API 30 (English, as the adapter has no texts in the app's language), as Compose gives `ToggleableState.Indeterminate`, and from API 36 also the partial checked state (`setChecked(CHECKED_STATE_PARTIAL)`); below API 36 the node is not checked. The Apple mapping gives it the value "2", a mixed checkbox's accessibility value, where on is "1" and off "0". What TalkBack and VoiceOver say for either has not been checked on a device. |
| `selected` | `Option<bool>` | `None` | The selected one of a set (a `Tab`, a `ListBoxOption`). |
| `live` | `LiveRegion` | `Off` | Whether changes are announced without the user moving there. A change of a live element's semantics is an urgent change. |
| `set_size` | `Option<usize>` | `None` | On a `List`: the number of items, built or not; on a `RadioGroup` or a `TabList`, the number of radios or tabs. |
| `position` | `Option<usize>` | `None` | On a `ListItem`, a `Radio` or a `Tab`: its zero-based index. |
| `range` | `Option<RangeValue>` | `None` | On a `Slider` (or a `ProgressIndicator`): its value, its ends and its step as numbers (AccessKit's numeric value, min, max and step); `value` stays what is read out. A range whose value, min or max is not finite, or whose min is not below its max, puts none of the numbers on the node; the value is clamped into `min..=max`; a step that is not finite or not above 0 is left off. The patched Android adapter ([`PATCHES.md`](../../vendor/accesskit_android/PATCHES.md)) keeps the range beside a `value`: the node gets its `RangeInfo`, `ACTION_SET_PROGRESS` when it takes `SetValue`, and a range event when the number changes, and from API 30 the `value` is its state description (below API 30 the `value` stays in its content description after the label), as Android's `ProgressBar` keeps its `RangeInfo` beside a state description set on it. A text input with a `value` gets no `RangeInfo`. On an adjustable element (`BuildCx::on_adjust`) the same check decides whether the node offers `Increment`, `Decrement` and `SetValue`, and the range is what a set value is clamped into and what the adjustable keys read. |
| `focus_ring` | `bool` | true | Paint a focus ring while focused in key mode: by default 2 dp wide and 2 dp outside the box, in `Visual::focus_ring`'s colour (`Visual::focus_ring_width`, `focus_ring_offset` and `focus_ring_gap` set the rest). A `disabled` element shows none, even while it keeps the focus. Turn it off when the element shows focus itself. |
| `modal` | `bool` | false | While this element is shown (painted, and neither it nor an ancestor hidden or faded out), everything outside its subtree is left out of the accessibility tree and the focus order: a service can neither read nor act on it, and Tab and the arrows stay inside. When several are shown, the one painted last counts. It changes nothing on screen and nothing for touch: cover what is behind with a scrim. |
| `expanded` | `Option<bool>` | `None` | For a disclosure (an expander's row, a tree row, a button that opens a menu): `Some(true)` while it shows the part it opens, `Some(false)` while it does not. The node carries AccessKit's expanded state, and offers `Expand` while closed and `Collapse` while open when it is not disabled and a click runs something on it; `App::accessibility_action` carries out either as a `Click`, so the element's click handler toggles it. No host exposes the state or the actions; the element works through Click. |
| `error` | `Option<String>` | `None` | Shown but not accepted: the message a widget shows for this element (a field's validation error). The node gets it as its description and is marked invalid (`Invalid::True`); a text input keeps its name, placeholder and value. Services read it as an error of the element, not as its name. Never put the element's own text in it. A change marks the tree like any semantics change; announcing it is the widget's choice (`announce`). The patched Android adapter gives an invalid node `setContentInvalid(true)` and `setError(description)` ([`PATCHES.md`](../../vendor/accesskit_android/PATCHES.md)); those two calls have not run on a device, and whether a screen reader speaks the error is not verified. |

`Semantics`'s `Debug` prints every field, but `label`, `value` and `error` as their lengths only (`label_len`, `value_len`, `error_len`), so no text reaches a log. A `range` prints its numbers, which are no user text.

```rust
// examples/widget-pack badge.rs
cx.bind_semantics(line, move || Semantics {
    role: Role::Label,
    label: Some("Device".to_owned()),
    value: Some(line_text()),
    live: LiveRegion::Polite,
    ..Semantics::default()
});
```

### `Role`

`#[non_exhaustive]`, `Default` is `Group`.

| Variant | Meaning |
| --- | --- |
| `Group` | No meaning of its own: its children are read in its place. A merged element with a name (`BuildCx::set_merge_semantics`) is read as one group. |
| `Label` | Text that names or describes something. |
| `Heading` | A heading; screen readers move between them. |
| `Button` | Acts when activated. |
| `Switch` | On/off control; state in `toggled`. |
| `Image` | A picture or icon; `label` says what it shows. |
| `ScrollView` | A scrolling container. |
| `List` | A list; `set_size` gives the item count. |
| `ListItem` | An item of a `List`; `position` gives its index. |
| `Dialog` | A dialog over the rest of the screen. |
| `ProgressIndicator` | Something under way; `value` says how far. |
| `Checkbox` | A box checked or not; state in `toggled`, and `mixed` for a set of which only some are checked. AccessKit's `CheckBox`. |
| `RadioGroup` | A set of `Radio`s, at most one chosen; `set_size` gives the count. |
| `Radio` | One choice of a `RadioGroup`; `toggled` says whether it is chosen, `position` gives its index. AccessKit's `RadioButton`. |
| `Slider` | A value picked from a range; `range` gives the numbers, `value` the spoken value (on Android the state description: see the `range` row of `Semantics`). |
| `TabList` | A row of `Tab`s. The node is horizontal (`Orientation::Horizontal`), so the patched Android adapter gives its set one row ([`PATCHES.md`](../../vendor/accesskit_android/PATCHES.md)). |
| `Tab` | One tab of a `TabList`; `selected` says whether it is the shown one. The patched Android adapter gives it the role description "Tab" (English), as Compose gives `Role.Tab`, since no Android class names a tab. |
| `Menu` | A list of commands, made of `MenuItem`s. The patched Android adapter gives it the class `android.widget.ListView`, the class of the list in Android's own pop-up menu. |
| `MenuItem` | One command of a `Menu`. |
| `ListBox` | A list to choose from, made of `ListBoxOption`s. |
| `ListBoxOption` | One option of a `ListBox`; `selected` says whether it is chosen. The patched Android adapter gives it the class `android.widget.CheckedTextView`, the class of Android's own choice rows. |

No widget uses `Menu`, `MenuItem`, `ListBox` or `ListBoxOption` in this version; they are for an app's own controls.

### `RangeValue`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RangeValue { pub value: f32, pub min: f32, pub max: f32, pub step: Option<f32> }
pub const fn new(value: f32, min: f32, max: f32) -> RangeValue   // no step
pub const fn with_step(self, step: f32) -> RangeValue
```

Where a value sits between two ends, for `Semantics::range`. `#[non_exhaustive]`, so an outside crate builds it with `new` and `with_step` and reads its fields. The tree checks it as the `range` row above says; a range that fails the check is a widget's bug, and the tree is still built.

```rust
cx.bind_semantics(e, move || Semantics {
    role: Role::Slider,
    label: Some("Volume".to_owned()),
    value: Some(format!("{}%", (volume.get() * 100.0).round())),
    range: Some(RangeValue::new(volume.get(), 0.0, 1.0).with_step(0.05)),
    ..Semantics::default()
});
```

### `Adjust`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Adjust { Increment, Decrement, Set(f32) }
```

What a user asks of an adjustable element (`BuildCx::on_adjust`): `Increment` (a service's increment, Right or Up), `Decrement` (a service's decrement, Left or Down), or `Set(v)` (a service's set value clamped into the range, Home and End's ends, Page Up and Page Down's tenth of the range). The step of `Increment` and `Decrement` is the element's own: one `step` of its range, or what the widget chooses.

```rust
let volume = signal(0.5_f32);
cx.on_adjust(e, move |adjust| {
    let step = 0.05;
    volume.update(|v| {
        *v = match adjust {
            Adjust::Increment => (*v + step).min(1.0),
            Adjust::Decrement => (*v - step).max(0.0),
            Adjust::Set(to) => to,
            _ => *v,
        }
    });
});
```

### `LiveRegion`

`#[non_exhaustive]`, `Default` is `Off`.

| Variant | Meaning |
| --- | --- |
| `Off` | Changes are read only when the user reaches the element. |
| `Polite` | Announced when the user is idle (a status line, an error under a field). |

### Actions a service may take

```rust
pub fn on_scroll_page(&mut self, e: ElementId, f: impl FnMut(ScrollStep) -> bool + 'static)
pub fn accessibility_action(&mut self, e: ElementId, label: impl Fn() -> String + 'static, mut f: impl FnMut() + 'static)
```

- `BuildCx::on_activate` (section 9) is what a service's click runs.
- `BuildCx::on_scroll_page`: scrolls `e` by a page; `f` returns true when the view moved (false at its end). Keys page through it too.
- `BuildCx::accessibility_action`: adds an action on `e`, shown as a `Button` child with `e`'s bounds and the label `label` gives (a binding). Activating it calls `f`. For gesture-only actions (a swipe). The child's class name in the tree is `EXTRA_ACTION_CLASS` (`"framebind.extra_action"`), and no other node has one: a platform adapter offers such a node as a custom action where its platform has those, and leaves it out of hit tests, since it lies over `e`. A host runs it through `App::accessibility_action` (below). It is no element, so keyboard focus does not stop on it. Each call adds one action, kept as long as `e`; call it where `e` was built (debug builds assert this). While its label reads empty the action is not in the tree, so a service cannot ask for it: that is how one that is not always there goes and comes back.

### Merged semantics

```rust
pub fn set_merge_semantics(&mut self, e: ElementId, on: bool)
```

`BuildCx::set_merge_semantics` makes `e` one node with what it holds (`on`), or a node with its descendants' nodes below it again (`!on`), as Compose's `mergeDescendants` and Flutter's `MergeSemantics`: a card or a row is read and focused as one thing.

- **The name.** Without a bound `label`, `e`'s label is what its merged descendants say, joined with ", ": each one's `label`, then the `value` of a `Role::Label` (a text's text), depth first through the element tree, each element's on-top children after its others. Empty texts add nothing; with nothing to read, `e` has no label. A bound label wins. A descendant's other values (a control's `value`, `toggled`, `range`, `error`) are not merged. Painted, culled or scrolled out of its box, a descendant names `e` the same; a hidden or faded-out one, and all it holds, adds nothing.
- **`e`'s own semantics stay**: role, value, states and actions. A merged `e` with a name and no role of its own (`Role::Group`) is an AccessKit `Group` node, which services read, where an unmerged `Group` is a `GenericContainer` they pass through.
- **What keeps a node.** The descendants leave the tree, except those that stand on their own, which stay below `e` with their own nodes and add nothing to its name: an element with a tap or `on_activate` handler (disabled or not, so the shape does not follow the enabled state), an `on_adjust` or `on_scroll_page` element, a text input, an element with extra actions (`accessibility_action`), a `live` or `modal` one, a container of a set (`Role::List`, `RadioGroup`, `TabList`, `Menu` or `ListBox`, which keeps its set size and its items), another merged element (one node of its own, as Compose keeps a clickable child out of its parent's merge), and a text that may be a secret (`TextStyle::sensitive`, or the editor of a secret field or buffer). A secret's text and a text input's text and label never join a name. What such an element holds stays below it as it would without the merge, and what a merged-away element holds that keeps a node hangs under `e`. A merged `e` that gets no node in a build (clipped to nothing) merges nothing then: what is painted inside it is placed as without the merge.
- **Cost.** The flag changes only the accessibility tree: no relayout or repaint, and the next accessibility update carries the change, as a routine one, with no frame. The name is made when the tree is built (on a change only, never on a steady frame), in one buffer for the whole build that is dropped with it.

### `ScrollStep`

| Variant | Meaning |
| --- | --- |
| `Back` | One page back (up or left). |
| `Forward` | One page forward (down or right). |

`ScrollStep` is `#[non_exhaustive]`: a `match` on it outside `framebind-core` needs a wildcard arm. The framework's scroll views move nothing for a step they do not know.

### Reveal and scroll position

```rust
pub fn on_reveal(&mut self, e: ElementId, mut f: impl FnMut(f32, f32) + 'static)
pub fn bind_reveal_below(&mut self, e: ElementId, below: impl Fn() -> f32 + 'static)
pub fn bind_scroll_position(&mut self, e: ElementId, f: impl Fn() -> (f32, f32) + 'static)
```

- `BuildCx::on_reveal`: `e` scrolls to show a rect of a focused descendant: `f(top, bottom)` in `e`'s local dp along its scroll axis (x for a `Horizontal` `on_pan`, y otherwise), where the next paint puts it (a scale on the way multiplies the caret's box, as it is drawn). After each painted frame the app asks the nearest `on_reveal` ancestor of the focused field's editable to show the caret box plus 16 dp each way: when the focus moves to the field, after each buffer change, and when that ancestor gets shorter (the keyboard came up). Any other focused element gets its whole box shown once per focus move. The user's own scrolling never asks. A culled editable gives its whole box and is asked about again after the next paint.
- `BuildCx::bind_reveal_below`: a reveal of the text input `e`'s caret reaches `below()` dp further down than the caret plus 16 dp, for what the widget shows under the field (`TextField::error` binds its error line's room). Read untracked each time the reveal is worked out; a negative or non-finite value counts as 0; a horizontal reveal ignores it. It asks for no reveal by itself. One value per element: a later call replaces the earlier one.
- `BuildCx::bind_scroll_position`: tells services where an `on_scroll_page` scroller is: `f` gives `(offset, max)` in dp. The tree then offers a page back only past the start and forward only short of the end. Without it both ways are offered. A non-finite value counts as no position; `max` is at least 0 and `offset` is clamped to `0..=max`. A binding.

### The tree and its changes

```rust
pub fn accessibility_tree(&mut self) -> accesskit::TreeUpdate
pub fn take_accessibility_change(&mut self) -> bool
pub fn accessibility_urgency(&self) -> AccessibilityChange
pub fn accessibility_action(&mut self, req: accesskit::ActionRequest) -> bool
pub fn set_accessibility_active(&mut self, active: bool)
```

- `App::accessibility_tree`: the full tree from the last paint: a window root carrying the viewport scale, then the nodes; `focus` is the focused element's node, or the root. A text input's role follows its `InputKind`, its label is its semantics label, its value and selection come from its buffer, with one text run per painted line. A masked secret is a password input holding one `•` per grapheme, never its text. Node ids stay with their element and are never reused; a text input that turns masked gets new ids. Announcements made since the last build are handed over in it. Build only when a platform asks or `take_accessibility_change` says so.
- `App::take_accessibility_change`: takes the change: true once per change, as soon as the last paint shows it. A repaint a service cannot see (colours, borders, radii, other opacities, a caret blink) is no change. Taking a change takes its urgency too.
- `App::accessibility_urgency`: the change `take_accessibility_change` would report, without taking it, and how soon a service must hear of it.
- `App::accessibility_action`: carries out a service's action on a node of the last tree; true when something ran (effects have run). `Click` runs `on_activate`, else focuses a text input, else the tap handlers at the box's middle; it writes `Env::press` first. `Focus` moves `Env::focus` (a text input starts the keyboard). `ScrollUp`/`ScrollLeft` and `ScrollDown`/`ScrollRight` page the nearest `on_scroll_page` scroller (page units only). `Increment` and `Decrement` (no data) and `SetValue` (`ActionData::NumericValue`) on an adjustable element with a usable range call its `on_adjust` handler with `Adjust::Increment`, `Adjust::Decrement` or `Adjust::Set` of the number clamped into the range and narrowed to `f32`. `Expand` on a closed and `Collapse` on an open disclosure (`Semantics::expanded`) run what `Click` runs. `SetTextSelection` selects in a text input by the last tree's runs. An action that ran ends key mode. Refused (false): a target outside the last tree or no longer shown, another tree, anything on a disabled element, a `Click` on an element whose `bind_enabled` value reads false (section 8), a `Click` or `Focus` on what offers neither, an `Expand` or `Collapse` on what opens nothing or is already in that state, an `Increment`, `Decrement` or `SetValue` on an element with no adjust handler or no usable range or whose `bind_enabled` value reads false, a `SetValue` whose number is not finite, other actions, data that does not fit, a selection whose text changed.
- `App::set_accessibility_active`: whether a service is active (off by default). While off, `announce` keeps nothing; turning it off drops and wipes announcements.
- Announcements waiting for the next build are counted by `testing::AppCounts::pending_announcements` (section 2).

### `AccessibilityChange`

| Variant | Meaning |
| --- | --- |
| `None` | Nothing changed, or the change waits for the frame that paints it. |
| `Routine` | Layout, scroll positions, structure or semantics: may wait for the platform's interval (Android sends one update per 100 ms while things move). |
| `Urgent` | Focus, a text input's text, kind or selection, a live region, an announcement, or what an accessibility action did: send at once. |

### `announce` and `Urgency`

```rust
pub fn announce(text: impl Into<String>, urgency: Urgency)
```

Asks screen readers to speak `text` without the user moving to anything ("Copied", an error). Does nothing while no service is active, and keeps nothing while the app is in the background. Callable anywhere the runtime is current. The message goes out with the next tree build as an urgent change, as a live label node with a fresh id, and stays about 1 s (counted from the first frame after the build). At most 4 are kept, waiting or shown; past that the oldest goes. Texts over 1,000 characters are cut. An empty text is dropped. The text is never logged and is wiped when its node leaves the tree or it is dropped (a burst past 4, accessibility off, `clear_text_caches`, background, the app gone). Announce nothing secret: it is spoken aloud.

| `Urgency` | Spoken |
| --- | --- |
| `Polite` | Once the reader finishes what it is saying. |
| `Assertive` | At once, cutting off the reader (an error that blocks the user). |

## 13. The canvas

```rust
pub fn canvas(&mut self, style: LayoutStyle, paint: impl Fn(&mut Painter<'_>) + 'static) -> ElementId
```

`BuildCx::canvas` makes an element drawn by `paint`: a chart, a meter, a spinner. It is a layout leaf sized by `style` alone; children are not kept. `bind_layout`, `bind_visual` (background, border and shadow drawn under `paint`, and opacity) and the handlers work as on any element.

- `paint` runs every time the element is painted, inside the paint walk. It is tracked like a binding: a change to a signal or memo it read asks for a repaint (no relayout, rebuild or accessibility update). A canvas that reads nothing runs only with frames that paint anyway.
- `paint` may only read signals and memos. It must not create signals, memos, effects or scopes, register cleanups, or set signals (debug builds panic). What it reads must live as long as the element. It cannot reach the tree: an `Editable` query panics there, and a `within` test gives false.
- Read `Env::dark` inside `paint` to resolve colours, so a theme switch repaints it.
- A canvas has no role: give it `bind_semantics` (an `Image` with a label for a chart), or hide it.

```rust
// The crate's doc test: a bar `level` (0..=1) of the way across a 120 × 8 dp track.
fn meter(cx: &mut BuildCx, level: Signal<f32>) -> ElementId {
    let dark = cx.env().dark;
    let style = LayoutStyle { width: Dimension::Dp(120.0), height: Dimension::Dp(8.0), ..LayoutStyle::default() };
    cx.canvas(style, move |p| {
        let (track, bar) = if dark.get() {
            (Rgba(60, 60, 60, 255), Rgba(140, 180, 255, 255))
        } else {
            (Rgba(220, 220, 220, 255), Rgba(30, 90, 200, 255))
        };
        let (w, h) = p.size();
        p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [h / 2.0; 4], track);
        let filled = w * level.get().clamp(0.0, 1.0);
        p.fill_rect(PaintRect::new(0.0, 0.0, filled, h), [h / 2.0; 4], bar);
    })
}
```

### `Painter`

```rust
pub struct Painter<'a> { /* private */ }
```

Draws into a canvas element's box. Coordinates and sizes are dp, (0, 0) at the border box's top-left. The painter converts to physical px, applies the element's opacity and its ancestors' opacities and transforms, and clips to the box. Later calls draw over earlier ones. Colours are final; the element's and its ancestors' `Visual::darken` is applied by the scene to what the painter pushes, so a canvas under a darkened ancestor is darkened with no call of its own.

Every method drops geometry it cannot draw instead of panicking: a non-finite coordinate, size, radius or width; a negative size, radius or blur; a width of 0 or less. A colour that ends at alpha 0 draws nothing. Finite values are held to ±`MAX_DP` dp. A steady canvas draws each frame without touching the heap: a text's layout and a picture's cache entry are made at their first call and kept; those first calls and a picture's arrival may allocate. `Debug` shows the box and scale only.

| Method | Signature | Draws |
| --- | --- | --- |
| `Painter::size` | `pub fn size(&self) -> (f32, f32)` | The box's size in dp, the area that shows. |
| `Painter::fill_rect` | `pub fn fill_rect(&mut self, rect: PaintRect, radii: [f32; 4], color: Rgba)` | A filled rect, corners rounded by `radii` (TL, TR, BR, BL). |
| `Painter::stroke_rect` | `pub fn stroke_rect(&mut self, rect: PaintRect, radii: [f32; 4], width: f32, color: Rgba)` | An outline `width` dp wide, drawn inside the rect. Not filled. |
| `Painter::line` | `pub fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Rgba)` | A segment with round caps. Zero length is a dot `width` across. |
| `Painter::polyline` | `pub fn polyline(&mut self, points: &[(f32, f32)], width: f32, color: Rgba)` | Lines joining `points`, round joins. At most `MAX_POLYLINE_POINTS`. Fewer than two draw nothing; a segment with a non-finite end is left out. Translucent joins show darker. |
| `Painter::shadow` | `pub fn shadow(&mut self, rect: PaintRect, radius: f32, style: ShadowStyle)` | A drop shadow of `rect`, moved down by `style.dy`, blurred by `style.blur`. `radius` is one corner radius in dp, the same at every corner; a radius that is not finite or is negative draws nothing. Draw it first. |
| `Painter::text` | `pub fn text(&mut self, text: &str, at: (f32, f32), style: &TextStyle, color: Rgba)` | One line, top-left of its line box at `at`. No wrapping; a line break cuts with an ellipsis. Follows the user's font scale and bold text. A `sensitive` style is never cached and the canvas's copy is wiped. At most `MAX_PAINTER_TEXT_CHARS` chars. |
| `Painter::measure_text` | `pub fn measure_text(&mut self, text: &str, style: &TextStyle) -> (f32, f32)` | `(width, line height)` in dp of what `text` would draw. Shares `text`'s cache: a text measured then drawn with the same style within 8 text calls shares one layout. Empty text or a bad size measures `(0.0, 0.0)`. |
| `Painter::icon` | `pub fn icon(&mut self, icon: IconData, rect: PaintRect, color: Rgba)` | `icon` tinted `color`, as large as `rect`'s shorter side, centred. A refused icon draws nothing and warns once. |
| `Painter::image` | `pub fn image(&mut self, image: &Image, rect: PaintRect, radii: [f32; 4], fit: ImageFit)` | `image` fitted into `rect` by `fit`, corners rounded by `radii`, through the app's image cache, as an image element draws it: decoded off the UI thread at about `rect`'s size the first time. Nothing until its picture is on the GPU, or when it fails; the arrival's frame repaints the canvas, which draws it. A `rect` with no area asks the cache for nothing. A canvas at opacity 0 does not run `paint`, so its pictures are not asked for until it fades in (an image element asks even while faded out). At most `MAX_PAINTER_IMAGES` calls a paint draw. It reads and sets no signal. |
| `Painter::with_clip` | `pub fn with_clip(&mut self, rect: PaintRect, f: impl FnOnce(&mut Painter<'_>))` | Runs `f` with drawing clipped to `rect` (and the box). Coordinates stay the canvas's. A `rect` that cannot be drawn shows nothing and `f` does not run. |

Each `text` or `measure_text` call keeps its layout in the canvas by call order, even while it draws nothing, so a steady canvas lays nothing out.

### Caps

| Constant | Value | Effect |
| --- | --- | --- |
| `MAX_POLYLINE_POINTS` | 4096 | Points `polyline` draws; the rest are ignored. |
| `MAX_PAINTER_TEXT_CHARS` | 4096 | `char`s one `text` call draws or `measure_text` measures; the rest are cut on a `char` boundary. |
| `MAX_PAINTER_TEXTS` | 256 | `text` and `measure_text` calls per paint that keep a layout. Later calls draw nothing and measure `(0.0, 0.0)`, and the canvas raises one `CanvasTextsCut` warning in its life. |
| `MAX_PAINTER_IMAGES` | 64 | `image` calls per paint that draw. Later calls draw nothing, and the canvas raises one `CanvasImagesCut` warning in its life. |

### `PaintRect`

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PaintRect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
pub const fn new(x: f32, y: f32, w: f32, h: f32) -> PaintRect
impl From<LayoutFrame> for PaintRect
```

A rectangle in the canvas's dp: `x`, `y` its top-left from the canvas box's top-left, `w` × `h` its size. `PaintRect` is `#[non_exhaustive]`: outside `framebind-core`, `PaintRect::new` builds one. `From<LayoutFrame>` copies the four values unchanged: a frame of another element is in that element's parent's coordinates, so move it by where the canvas sits first.

### `Path`

```rust
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct Path { /* private */ }
impl Default for Path // Path::new()
pub const fn new() -> Path
pub fn move_to(&mut self, to: (f32, f32)) -> &mut Path
pub fn line_to(&mut self, to: (f32, f32)) -> &mut Path
pub fn quad_to(&mut self, control: (f32, f32), to: (f32, f32)) -> &mut Path
pub fn cubic_to(&mut self, control1: (f32, f32), control2: (f32, f32), to: (f32, f32)) -> &mut Path
pub fn close(&mut self) -> &mut Path
pub fn is_cut(&self) -> bool
pub fn bounds(&self) -> Option<PaintRect>
```

An outline of straight lines and quadratic and cubic curves, in the canvas's dp. Adding to a path allocates, so build it outside a paint callback. No `Painter` method draws a `Path` in this version.

- `move_to` starts a subpath; `line_to`, `quad_to` (one control point) and `cubic_to` (two) go on from the current point; `close` draws a straight line back to the subpath's first point and ends the subpath. A line, a curve or a close with no subpath open (before the first move, or after a close) is refused.
- An add with a point that is not finite is refused and the path stays as it was, except that a refused `move_to` ends the open subpath: a line, a curve or a close after it is refused until a `move_to` with a finite point. A finite point is held to ±`MAX_DP` dp, so `bounds` is always finite.
- A path can trace what a user drew, such as a signature, so it wipes its points and verbs (`zeroize`) when it drops. When it grows past its capacity it moves them into a new, larger block and wipes the old one, instead of letting the allocator move them and free the old block unwiped; a clone is a path of its own and wipes itself in the same way. The test `crates/framebind-test/tests/path_wipe.rs` watches the point bytes only: it does not show that the verbs are wiped, and the wipe does not reach the caller's own copies of the points or a command list made from the path.
- An add past `MAX_PATH_VERBS` or `MAX_PATH_POINTS` is refused: the path keeps what it had, refuses every later add, and `is_cut` is true.
- The add methods return the path, so calls chain: `path.move_to((0.0, 0.0)).line_to((10.0, 0.0)).close();`.
- `bounds` is the smallest rectangle that holds every point, control points included; `None` for an empty path.
- `Debug` shows the verb and point counts only, never a point.

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FillRule { NonZero, EvenOdd }
```

How a filled path decides which points are inside it. `NonZero` (the default): inside where the outline winds round the point a number of times other than zero, each turn counted by its direction, so an inner outline drawn the other way round cuts a hole. `EvenOdd`: inside where a ray from the point crosses the outline an odd number of times, so an inner outline cuts a hole whichever way it is drawn.

| Constant | Value | Effect |
| --- | --- | --- |
| `MAX_PATH_VERBS` | 1024 | Verbs (moves, lines, curves, closes) one `Path` holds; an add past it is refused and the path is cut. |
| `MAX_PATH_POINTS` | 4096 | Points one `Path` holds, refused the same way. A move or a line adds one point, a quadratic curve two, a cubic curve three and a close none, so a path at `MAX_PATH_VERBS` holds at most 3,072 points and the verb bound refuses first. |

## 14. Icons

```rust
pub fn icon(&mut self, icon: IconData, size: f32, color: impl Fn() -> Rgba + 'static) -> ElementId
```

`BuildCx::icon` makes a square element of `size` dp showing `icon` in `color`. `color` re-runs when what it reads changes; a change repaints only. Resolve theme roles inside `color` (reading `Env::dark`). The icon is drawn as large as the shorter side of the content box, centred. The element is `size` dp square and does not shrink. A `bind_layout` replaces that style; a width or height left on auto is still `size` plus padding, so added padding keeps the icon at `size`. A size that is not finite or positive draws nothing. Children are not kept. An icon has no role: give it `bind_semantics` (an `Image` with a label), or hide it when text beside it says the same.

`IconData` is re-exported from `framebind-text` ([`framebind-text.md`](framebind-text.md)): an icon's outline, rasterised once per pixel size into the glyph atlas and tinted when drawn. The bundled Lucide icons are in [`framebind-widgets.md`](framebind-widgets.md). An icon that cannot be drawn draws nothing and raises one warning, once per icon: `IconTooBig` (too big for the atlas) or `IconMalformed` (bad path data). The kinds come from `framebind-text`'s `IconProblem`, re-exported here: an app that draws an icon itself through `App::text_painter_mut().draw_icon(..)` gets one back as a value (`TooBig` or `Malformed`; `IconProblem::kind` gives the warning name). See [`framebind-text.md`](framebind-text.md#iconproblem).

## 15. Warnings

A warning is a fixed kind name and a count, queued for the host's log. On Android stderr goes nowhere, so widgets use warnings instead of `eprintln!`. A warning never carries text the app shows.

### `warn`

```rust
pub fn warn(kind: &'static str, count: u64)
```

Queues a warning of `kind` (a name fixed in code), adding `count` to any of that kind not drained so far (saturating). At most 32 entries are kept between drains: past 31 distinct kinds, each further new kind adds 1 to a `WarningsDropped` entry.

### `Warning`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Warning { pub kind: &'static str, pub count: u64 }
pub const fn new(kind: &'static str, count: u64) -> Warning
```

| Field | Meaning |
| --- | --- |
| `kind` | What happened: a name fixed in code. |
| `count` | How much: warnings of one kind between two drains add up. |

Taken with `App::take_warnings` after each frame.

| Kind | Raised by | Count means |
| --- | --- | --- |
| `CanvasImagesCut` | A canvas whose paint made more than `MAX_PAINTER_IMAGES` image calls (once per canvas). | 1 per canvas. |
| `CanvasTextsCut` | A canvas whose paint made more than `MAX_PAINTER_TEXTS` text calls (once per canvas). | 1 per canvas. |
| `GlassSecretsFull` | A glass element drawn as its fallback because its frame painted more than `MAX_GLASS_SECRETS` secrets before it (once per app). | 1. |
| `IconTooBig` | An icon too big for the glyph atlas (once per icon). | 1 per icon. |
| `IconMalformed` | An icon with malformed path data (once per icon). | 1 per icon. |
| `LayoutTooDeep` | A layout pass cut levels past the layout depth cap ([`framebind-layout.md`](framebind-layout.md)). | Levels cut. |
| `PluginEventsDropped` | Plugin events dropped from a full inbox (`MAX_PENDING_EVENTS`). | Events dropped. |
| `WarningsDropped` | More than 31 distinct kinds between two drains. | New kinds dropped. |
| `ListRowsCut`, `DialogButtonsCut`, `SnackbarWithoutHost` | Widgets in `framebind-widgets` ([`framebind-widgets.md`](framebind-widgets.md)). | See there. |

`FrameOutput::effects_capped` is not a warning; the Android host logs it as `EffectsCapped`.

## 16. The plugin channel

`framebind_core::plugin` (`pub mod plugin`) connects Rust to native platform code. A [`Channel`](#channel) is a name with calls (Rust sends a method and payload, later gets one reply), events (the native side sends them while Rust listens) and cancel. Its core, the [`PluginBridge`](#pluginbridge), is thread-safe. It has two front ends: callbacks and signals on the UI thread, and a [`BlockingChannel`](#blockingchannel) for other threads. The other end is a [`NativeSide`](#nativeside). A payload is never logged: `Debug` shows channel, method and length only, and no length for a sensitive call, payload or message. On a sensitive channel every buffer the channel held is wiped once delivered or dropped. Writing a plugin: [`docs/guides/writing-a-plugin.md`](../guides/writing-a-plugin.md).

Re-exported at `framebind_core::plugin`: `MAX_HELD_CALLS`, `MAX_PENDING_CALLS`, `MAX_PENDING_EVENTS`, `NativeSide`, `Outgoing`, `PluginBridge`, `PluginError` (from `bridge`); `BlockingChannel`, `CancelToken` (from `blocking`); `CallHandle`, `Channel`, `ListenHandle` (from `channel`); `DecodeError`, `Reader`, `Writer` (from `codec`, also `pub mod codec`); `Payload`; `PermissionState` (from `permission`); `check_outside_text`, `shows_something`, `OutsideTextError`, `LockScreen` (from `outside_text`); `TestNative` (also `pub mod testing`); `Zeroizing` (from `zeroize`).

### Limits

| Constant | Value | Meaning |
| --- | --- | --- |
| `MAX_PENDING_EVENTS` | 1024 | Events the UI thread's inbox holds. Past it the oldest is dropped and wiped, and the next delivery raises one `PluginEventsDropped` warning with the count. |
| `MAX_HELD_CALLS` | 256 | UI calls held while no native side is set. Past it a new call is answered `Missing` at the next delivery. |
| `MAX_PENDING_CALLS` | 4096 | Calls sent and not answered, cancelled or timed out, per bridge, UI and blocking together. Past it a new call is refused `Busy` and never sent: a UI call's callback gets it at the next delivery, a blocking call at once; a sensitive payload is wiped. |
| default message limit | 1 MiB | What a channel starts with; change it with `Channel::max_message`. |

### `Channel`

```rust
#[derive(Clone, Copy, Debug)]
pub struct Channel { /* private */ }
pub const fn plain(name: &'static str) -> Channel
pub const fn secret(name: &'static str) -> Channel
pub const fn max_message(self, bytes: usize) -> Channel
pub const fn name(&self) -> &'static str
pub const fn is_sensitive(&self) -> bool
pub const fn message_limit(&self) -> usize
```

A plugin's channel. Declare it once as a `const` in the plugin crate.

- `Channel::plain`: a channel named `name` (reverse-DNS style, `com.example.battery`) that carries no secret, 1 MiB limit. Its payloads are not wiped. For a password, a key, a token, or a user's own text or files, use `Channel::secret`.
- `Channel::secret`: the same for a channel that carries secrets (it is sensitive): every Rust buffer that held one of its payloads is wiped once delivered or dropped; replies come as self-wiping `Payload`s. Listeners on one name share the bridge's queue, which is sensitive if any of them is.
- `Channel::max_message`: the largest message either way, in bytes. A call over it is refused with `TooLarge` and not sent; a reply over it becomes `TooLarge`; an event over it is dropped. Must match the Kotlin side's `maxMessage` (and the sensitive flag its `sensitive`).
- `Channel::name`: the name the native side is registered under.
- `Channel::is_sensitive`, `Channel::message_limit`: the choice and the limit, for a host's checks and a plugin's tests.

```rust
// plugins/demo/rust/src/lib.rs
pub const CHANNEL: Channel = Channel::plain("framebind.demo");
```

#### `Channel::call`

```rust
pub fn call(&self, method: u32, payload: Vec<u8>,
            on_reply: impl FnOnce(Result<Payload, PluginError>) + 'static) -> CallHandle
```

UI thread, inside the runtime. `on_reply` runs once, in `App::deliver_plugin`, unless the calling scope ends first: then the native side gets `Outgoing::Cancel` and `on_reply` never runs. Every failure, even one known at once, is delivered the same way, never from inside `call`. A call made before the host ever set a native side is held, then sent by the first `set_native` in call order; a delivery while there is still none answers it `Missing`. Made by a handler, the call belongs to the scope the handler was made in, so the next tap does not cancel it. `on_reply` runs inside the scope the call belongs to: what it creates lives as long as that scope.

```rust
// plugins/demo/rust/src/lib.rs
pub fn slow(millis: u32, on_reply: impl FnOnce(Result<(), PluginError>) + 'static) -> CallHandle {
    let mut w = Writer::new();
    w.u32(millis);
    CHANNEL.call(SLOW, w.finish(), move |r| on_reply(r.and_then(empty)))
}
```

#### `Channel::call_signal`

```rust
pub fn call_signal(&self, method: u32, payload: Vec<u8>) -> Signal<Option<Result<Payload, PluginError>>>
```

`call` into a signal: `None` while pending, then the result. The signal and the call belong to the current scope (inside a handler, that call's scope). When it ends, a pending call is cancelled and the stored payload drops (wiped if sensitive). `get` clones the payload; each clone wipes itself.

#### `Channel::listen`

```rust
pub fn listen(&self, on_event: impl FnMut(u32, &[u8]) + 'static) -> ListenHandle
```

UI thread, inside the runtime. `on_event(event, payload)` runs for each event while the calling scope lives, or until `ListenHandle::stop`. The first listener on a channel sends `Outgoing::Listen`; the last one leaving sends `Unlisten`. Made by a handler, it belongs to the handler's registering scope, so listening on every tap adds a listener per tap. Each run gets a fresh call scope. A listener hears only events that arrived after it started, within its own channel's limit. The payload is wiped once every listener has seen it, on a plain channel too.

#### `Channel::blocking`

```rust
pub fn blocking(&self) -> BlockingChannel
```

UI thread, inside the runtime: a handle other threads may use.

### `CallHandle`

```rust
pub struct CallHandle { /* private */ }
pub fn cancel(self)
```

`CallHandle::cancel` cancels the call as the end of its scope would: the native side gets `Cancel` and the callback never runs. Nothing once it ran. Cancelling a held call sends nothing.

### `ListenHandle`

```rust
pub struct ListenHandle { /* private */ }
pub fn stop(self)
```

`ListenHandle::stop` stops the listener as the end of its scope would: it hears no more events, not even those waiting for the next delivery, and the last listener leaving sends `Unlisten`. Dropping the handle stops nothing. Nothing happens once the scope ended. From inside the listener, that run finishes, and what it made with `call` or `listen` lives on.

### `BlockingChannel`

```rust
#[derive(Clone, Debug)]
pub struct BlockingChannel { /* private */ }
pub fn call(&self, method: u32, payload: Vec<u8>, timeout: Duration) -> Result<Payload, PluginError>
pub fn call_with(&self, method: u32, payload: Vec<u8>, timeout: Duration,
                 token: &CancelToken) -> Result<Payload, PluginError>
```

`Send + Sync + Clone`. `BlockingChannel::call` parks the calling thread until the reply, `timeout`, or `close`. Never call it on the UI thread (a debug assertion). On timeout the native side gets `Cancel` and the result is `TimedOut`. A call that cannot go out (no native side, over the limit, after close) fails at once: it is never held.

`BlockingChannel::call_with` (milestone 2.5 part B) is `call`, ended early by `token`:

- If `token` was cancelled already, it fails `Cancelled` at once, with nothing sent, and `payload` is wiped whatever the channel. That check comes first, so it is `Cancelled` even on a closed bridge.
- Otherwise it fails or is sent as `call` is. When `CancelToken::cancel` runs while it waits, it wakes, sends the native side `Outgoing::Cancel` from this thread (after its `Call`), and returns `Cancelled`. A reply that arrived before the cancel is returned instead, and no `Cancel` is sent.
- A token serves one bridge (one `App`): the first it is used on, until that bridge is closed or gone. A call on another live bridge before then fails `Cancelled` in release builds, nothing sent and `payload` wiped; debug builds panic ("a `CancelToken` serves calls on one bridge"). A caller that must tell that release refusal from a cancel checks `CancelToken::is_cancelled` first.
- The check, the registration and the hand-off to the native side happen inside one hold of the token's lock (the lock order is the token's, then the bridge's; `plugin/blocking.rs`'s module comment states the invariants). So a native side must not use the token from inside `NativeSide::send`: debug builds panic instead of waiting for ever. The re-entry check holds one token per thread: while a `send` for one token makes a call with a second token on the same thread, a use of the first there is not caught.

### `CancelToken`

```rust
#[derive(Clone)]
pub struct CancelToken { /* private */ }   // also Default; Debug shows its number and state
pub fn new() -> CancelToken
pub fn cancel(&self)
pub fn is_cancelled(&self) -> bool
```

Ends work that runs off the UI thread (milestone 2.5 part B, 2026-11-17): a session's blocking plugin calls, and the calls of the image ports (section 18), which check `is_cancelled` between their steps. Make one per session or job, pass it to each `BlockingChannel::call_with` or port call of that work, and cancel it when the work is no longer wanted (sign-out, lock). A token that no blocking call has used is a flag: `cancel` sets it and `is_cancelled` reads it, with no bridge involved. `Send + Sync + Clone`: clones share one state. A cancelled token stays cancelled: make a new one for the next session.

- `CancelToken::new`: any thread; needs no runtime and no bridge. It allocates its shared state and takes its lock once, so a later `cancel` allocates nothing.
- `CancelToken::cancel`: any thread, the UI thread included. Every call of the token waiting for its answer wakes and fails `Cancelled` (each sends its own `Cancel` to the native side, on its own thread); every later call fails `Cancelled` with nothing sent. Once it returns, no `Call` of this token reaches the native side. A call already answered keeps its answer. Calling it again changes nothing. It allocates nothing on the calling thread (it frees the bridge only if it held the last reference), calls no native side and waits for no parked caller or network; it may wait for one call of this token whose `Call` is being handed to the native side (a queue push on Android).
- `CancelToken::is_cancelled`: whether `cancel` has run on this token or a clone. Any thread; it may wait as `cancel` may.

```rust
// on sign-out, on the UI thread
session_token.cancel();
```

### `PluginError`

```rust
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluginError { Missing, UnknownMethod, BadMessage, TooLarge, Plugin { code: i32, message: String }, Cancelled, TimedOut, HostGone, Busy }
```

Implements `Debug`, `Display` and `std::error::Error`. `Debug` prints the length of a plugin's message (`message_len`) and `Display` its code only, so neither shows what an outside plugin put there.

| Variant | Meaning |
| --- | --- |
| `Missing` | No native side is registered under the channel's name. |
| `UnknownMethod` | The native side does not know the method. |
| `BadMessage` | A message could not be decoded. Typed wrappers also return it for replies they reject. |
| `TooLarge` | A message is over the channel's limit. |
| `Plugin { code, message }` | The plugin's own failure: its code and a short message, sent as fields of the reply (on Android the exception's class name), never taken from a payload. |
| `Cancelled` | A blocking call made with a `CancelToken` that was cancelled, or, in release builds, refused because the token serves another live bridge (debug builds panic there). The app cancelled it; not the same as `HostGone`. A cancelled UI call's callback never runs, so a UI call never sees it. |
| `TimedOut` | A blocking call's timeout passed first. |
| `HostGone` | The host went away (bridge closed, app dropped, native side replaced) with the call pending, or the native side's `send` panicked with it. |
| `Busy` | A queue on the way to the plugin was full, so the call was refused and never reached it: `MAX_PENDING_CALLS` on this bridge, or a host's own queue (on Android 1,024 messages or 16 MiB waiting for the pump, or 1,024 calls or 16 MiB waiting for one plugin). The host is still there: a later call may go through. |

### `PermissionState`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PermissionState { Granted, Denied, Blocked, NotDeclared }
pub const fn to_wire(self) -> u8
pub fn from_wire(byte: u8) -> Result<PermissionState, PluginError>
```

The state of one runtime permission, as a capability plugin's platform half reports it. One permission belongs to the one plugin that needs it, which declares it in its own platform manifest, so an app carries only the permissions of the plugins it adds. The plugin's Rust half asks its platform half for the state and reads the reply's one byte with `from_wire`.

| Variant | Code | Meaning |
| --- | --- | --- |
| `Granted` | 1 | The capability may be used. A platform with no runtime permissions answers it. |
| `Denied` | 2 | Not granted; a request may show the system's dialog. |
| `Blocked` | 3 | Refused, and the system shows no dialog any more: only the app's settings page changes it, which `open_app_settings` opens ([Host actions](#host-actions-open_url-share_text-haptic-open_app_settings)). On a platform that cannot tell a permission never asked for from one refused for good without a request (Android), a check of the permission alone reads `Denied`, and only a request reads `Blocked`. The limit there: a permission the user blocked in the system settings, and never refused in this app, reads `Denied` until a request answers it, and that request, which shows no dialog, reads `Denied` too. A grant seen only through a check leaves an earlier refusal in the host's record, so after a later revoke in the system settings a dismissed dialog reads `Blocked`. |
| `NotDeclared` | 4 | The app does not declare the permission (on Android, its merged manifest lacks it): a build mistake, answered without asking. |

- `to_wire`: the state's code. No state has the code 0.
- `from_wire`: the state a byte names; any other byte, 0 among them, is `PluginError::BadMessage`, so a reply left zero-filled never reads as a grant.
- The codes are listed once, in `plugins/permission-states.txt`, which the Rust test and the Kotlin test of the twin constants (`dev.framebind.host.plugin.PermissionState`: `GRANTED`, `DENIED`, `BLOCKED`, `NOT_DECLARED`) both read.
- A platform half that guards its capability with an authorization of its own, with no permission names, maps that authorization's status to the four states.

### `check_outside_text`, `shows_something`

```rust
pub fn check_outside_text(text: &str, max_bytes: usize) -> Result<(), OutsideTextError>
pub fn shows_something(text: &str) -> bool

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutsideTextError { TooLong, BadCharacter }
```

The rule for a text a plugin hands to the system, which draws it outside the app and beside text of others. A plugin's Rust half checks each text before it sends it, and its platform half checks it again.

- `check_outside_text`: at most `max_bytes` UTF-8 bytes, checked first (`TooLong`), and no character that could hide, break or reorder the text (`BadCharacter`): control characters, U+2028 and U+2029, the characters that change the direction of text, and U+200B, U+2060, U+FEFF, U+00AD, U+3164, U+115F, U+1160 and U+FFA0. The joiners U+200C and U+200D pass, and so does an empty text. The check does not make a secret safe to show.
- `shows_something`: whether a text holds a character that shows something, which a title needs. White space, joiners, tag characters, variation selectors, U+180E, U+034F, U+2061 to U+2064 and U+2800 do not. It is a rule beside the check, not part of it.
- `OutsideTextError` implements `Display` (a fixed sentence) and `std::error::Error`, and never holds the text.
- `plugins/outside-text-vectors.txt` lists both sets of characters. The test reads it and walks every character there is.

### `LockScreen`

```rust
#[derive(Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum LockScreen {
    #[default]
    Hidden,
    ShownUnlessUserHidesContent { public_title: Option<&'static str> },
    Shown,
}
```

What the lock screen shows of what a plugin posts. `Debug` prints the length of a public title, never the title.

| Variant | Meaning |
| --- | --- |
| `Hidden` | Nothing on a locked screen; the default. A system with no certain way to keep one post off the lock screen gets the title and what the plugin's docs name beside it, and no other text. |
| `ShownUnlessUserHidesContent` | Everything, unless the user turned on the system's setting that hides content; then the app's icon and name, and `public_title`, meant for a text compiled into the app. |
| `Shown` | Everything. |

What each mode does on each system is in the docs of the plugin that takes it (`framebind-plugin-live-update`'s crate doc).

### `Payload`

```rust
pub struct Payload { /* private */ }   // Deref<Target = [u8]>, Clone, PartialEq, Eq
pub fn into_vec(mut self) -> Zeroizing<Vec<u8>>
pub fn is_sensitive(&self) -> bool
```

The bytes of a plugin reply. On a sensitive channel they are wiped when the `Payload` drops, wherever that happens, and for every clone. Read it as `&[u8]`. `Payload::into_vec` takes the bytes out in the same buffer, wrapped so that they are wiped when the value drops, on every channel; a copy made from them is the caller's to wipe. `Payload::is_sensitive` tells whether it came on a sensitive channel. `PartialEq` compares bytes, not in constant time: never use it to check a secret. `Debug` never shows the bytes, and shows the length only of a payload that is not sensitive.

### `PluginBridge`

```rust
#[derive(Clone)]
pub struct PluginBridge { /* private */ }
pub fn set_native(&self, native: Arc<dyn NativeSide>)
pub fn reply(&self, id: u64, result: Result<Vec<u8>, PluginError>) -> bool
pub fn event(&self, channel: &str, event: u32, payload: Vec<u8>) -> bool
pub fn close(&self)
```

The thread-safe core. One per `App` (`App::plugin_bridge`); `Clone` shares it. The host uses it; widget code uses `Channel`. Native input is treated as hostile: a reply or event for an unknown id or channel is dropped and its payload wiped.

| Method | Thread | Behaviour |
| --- | --- | --- |
| `PluginBridge::set_native` | UI thread, before the first frame (a debug assertion checks the thread) | Sets the native side. Replays `Listen` for channels that already have listeners (sorted by name), then sends held calls in call order with their ids. Set it once: replacing one ends every call sent to the old side with `HostGone`. Ignored after `close`. |
| `PluginBridge::reply` | any | Answers call `id`. Unknown, cancelled or already-answered ids are ignored (and wiped). True when a UI callback now waits for `deliver_plugin`. |
| `PluginBridge::event` | any | Queues an event for the UI thread. Dropped when nobody listens. True when queued. |
| `PluginBridge::close` | any | Ends every pending call with `HostGone`, wakes blocked callers, refuses new calls, lets go of the native side. Replies and events already queued stay. `App`'s drop calls it. |

### `NativeSide`

```rust
pub trait NativeSide: Send + Sync {
    fn send(&self, message: Outgoing);
}
```

The native end of every channel. The Android host forwards to Kotlin; tests use `TestNative`. `NativeSide::send` is called on whichever thread made the call, never with the bridge's lock held, so it may call `PluginBridge::reply` at once. It must not panic. A message may still arrive after `close` from a caller already on its way: ignore messages once the host is gone.

### `Outgoing`

```rust
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum Outgoing { Call { id, channel, method, sensitive, payload }, Cancel { id, channel }, Listen { channel }, Unlisten { channel } }
```

What Rust sends to the native side. `Debug` never prints a payload, and prints a call's payload length only when the call is not sensitive. A sensitive `Call`'s payload is wiped when the message drops: a native side that keeps the bytes takes them out (`std::mem::take`) and wipes its copy.

| Variant | Fields | Meaning |
| --- | --- | --- |
| `Call` | `id: u64`, `channel: &'static str`, `method: u32`, `sensitive: bool`, `payload: Vec<u8>` | Call `method`; answer once with `reply(id, ...)`. |
| `Cancel` | `id: u64`, `channel: &'static str` | Stop call `id`; its reply is no longer wanted. |
| `Listen` | `channel: &'static str` | The first listener arrived: start sending events. |
| `Unlisten` | `channel: &'static str` | The last listener left: stop. |

### The codec: `Writer` and `Reader`

The binary message format both sides speak (`plugin::codec`). Little-endian throughout. `u8`, `u32`, `u64`, `i64`, `f64` (IEEE bits) are fixed width; `bool` is one byte 0 or 1; `bytes` and `str` are a `u32` length then the data (`str` UTF-8); a list is a `u32` count then the items; an option is one byte, 0 (none) or 1 (some, value follows). The message carries no types: read fields in the order they were written. The Kotlin twin is tested against `plugins/codec-vectors.txt`.

```rust
pub struct Writer { /* private */ }   // Default, Debug (length only, none when sensitive)
```

| Method | Signature | Writes |
| --- | --- | --- |
| `Writer::new` | `pub fn new() -> Writer` | An empty, non-sensitive message. |
| `Writer::sensitive` | `pub fn sensitive() -> Writer` | A message whose buffer is zeroized on drop and when it regrows. |
| `Writer::u8` | `pub fn u8(&mut self, v: u8) -> &mut Writer` | One byte. |
| `Writer::u32` | `pub fn u32(&mut self, v: u32) -> &mut Writer` | LE `u32`. |
| `Writer::u64` | `pub fn u64(&mut self, v: u64) -> &mut Writer` | LE `u64`. |
| `Writer::i64` | `pub fn i64(&mut self, v: i64) -> &mut Writer` | LE `i64`. |
| `Writer::f64` | `pub fn f64(&mut self, v: f64) -> &mut Writer` | LE `f64` bits. |
| `Writer::bool` | `pub fn bool(&mut self, v: bool) -> &mut Writer` | 0 or 1. |
| `Writer::bytes` | `pub fn bytes(&mut self, v: &[u8]) -> &mut Writer` | `u32` length, bytes. Panics over `u32::MAX` bytes. |
| `Writer::str` | `pub fn str(&mut self, v: &str) -> &mut Writer` | `u32` length, UTF-8. Panics over `u32::MAX` bytes. |
| `Writer::list_len` | `pub fn list_len(&mut self, n: u32) -> &mut Writer` | A list's count; write the `n` items after it. |
| `Writer::none` | `pub fn none(&mut self) -> &mut Writer` | An absent option. |
| `Writer::some` | `pub fn some(&mut self) -> &mut Writer` | A present option; write the value after it. |
| `Writer::finish` | `pub fn finish(mut self) -> Vec<u8>` | The message. Handed to a call or a reply on a `Channel::secret`, it is wiped by the framework; never handed over, it is wiped by nobody, so hold it in a `Zeroizing` until then. |

The write methods chain: `w.u32(1).str("a")`.

```rust
pub struct Reader<'a> { /* private */ }   // Debug (position and length only)
```

Reads one message field by field. A failed read leaves the reader where it was. Decoding never panics and never trusts a length.

| Method | Signature | Reads |
| --- | --- | --- |
| `Reader::new` | `pub fn new(bytes: &'a [u8]) -> Reader<'a>` | A reader at the start. |
| `Reader::u8` | `pub fn u8(&mut self) -> Result<u8, DecodeError>` | One byte. |
| `Reader::u32` | `pub fn u32(&mut self) -> Result<u32, DecodeError>` | LE `u32`. |
| `Reader::u64` | `pub fn u64(&mut self) -> Result<u64, DecodeError>` | LE `u64`. |
| `Reader::i64` | `pub fn i64(&mut self) -> Result<i64, DecodeError>` | LE `i64`. |
| `Reader::f64` | `pub fn f64(&mut self) -> Result<f64, DecodeError>` | LE `f64`. |
| `Reader::bool` | `pub fn bool(&mut self) -> Result<bool, DecodeError>` | 0 or 1, else `BadBool`. |
| `Reader::bytes` | `pub fn bytes(&mut self) -> Result<&'a [u8], DecodeError>` | Length, then bytes borrowed from the message. |
| `Reader::str` | `pub fn str(&mut self) -> Result<&'a str, DecodeError>` | Length, then UTF-8 (`BadUtf8` otherwise). |
| `Reader::list_len` | `pub fn list_len(&mut self, min_item_bytes: usize) -> Result<u32, DecodeError>` | The count, refused (`TooLong`) when `count × min_item_bytes` exceeds what is left. Pass the real smallest item size (1 for `u8`, `bool` or an option tag; 4 for `bytes` or `str`): 0 checks nothing. |
| `Reader::option` | `pub fn option(&mut self) -> Result<bool, DecodeError>` | Whether a value follows; a tag other than 0 or 1 is `BadTag`. |
| `Reader::finish` | `pub fn finish(self) -> Result<(), DecodeError>` | `Trailing` when bytes are left. Always call it. |

```rust
// plugins/demo/rust/src/lib.rs: decoding an event
let mut r = Reader::new(payload);
if let Ok(seconds) = r.u64() && r.finish().is_ok() {
    on_tick(seconds);
}
```

### `DecodeError`

`#[non_exhaustive]`, `Copy`, implements `Display` and `std::error::Error`.

| Variant | Meaning |
| --- | --- |
| `Truncated` | The message ends inside a value. |
| `BadBool` | A `bool` byte other than 0 or 1. |
| `BadTag` | An option tag other than 0 or 1. |
| `BadUtf8` | A `str` that is not UTF-8. |
| `TooLong` | A list count larger than the bytes left could hold. |
| `Trailing` | Bytes left after the last value. |

### `TestNative`

```rust
pub struct TestNative { /* private */ }
pub fn install(app: &mut App) -> Arc<TestNative>
pub fn install_with(app: &mut App, set_answers: impl FnOnce(&TestNative)) -> Arc<TestNative>
pub fn take(&self) -> Vec<Outgoing>
pub fn answer(&self, channel: &'static str,
              f: impl Fn(u32, &[u8]) -> Result<Vec<u8>, PluginError> + Send + Sync + 'static)
```

A fake native side for tests, always compiled (`plugin::testing`). It holds the bridge weakly.

- `TestNative::install`: makes one and sets it as `app`'s native side. Calls held from the root's build are sent at install, before any `answer` can be set: they are recorded, not answered. To answer them, use `install_with`, or `take` them and answer each with `app.plugin_bridge().reply(id, ...)`.
- `TestNative::install_with`: `install`, with `set_answers` called on it first, so the answers it sets (`answer`) answer the calls held from the root's build as they are sent at install. The next frame or `deliver_plugin` delivers those answers.
- `TestNative::take`: what was sent since the last take, oldest first.
- `TestNative::answer`: answers every later `Call` on `channel` at once with `f(method, payload)`, through `reply`, so a UI callback still waits for `deliver_plugin`. Answered calls are recorded too.

```rust
// plugins/demo/rust/src/lib.rs tests
let mut app = app();
let native = TestNative::install(&mut app);
native.answer(CHANNEL.name(), |_, _| Ok(strings(&["Pixel", "16", "1.0"])));
app.update(|| device_info(s));
assert!(app.deliver_plugin());
```

## 17. Values from other threads

Milestone 2.5 part C ([D-PLUGIN-13](../decisions.md#d-plugin-13)). Another thread hands a value to the UI thread through a [`UiSender`](#uisender), made by [`ui_channel`](#ui_channel) on the UI thread. The value waits in the app's inbox until the next delivery, [`App::deliver_plugin`](#requests-warnings-and-resources) (which `App::frame` also runs first), and runs there in its receiver's `on_value`, after the plugin replies and events; then effects are flushed once. [`spawn`](#spawn) runs a job on a small pool and hands its result back the same way. Both reach an app at rest through the host's wake hook ([`App::set_wake`](#requests-warnings-and-resources)), so nothing polls while the work runs: a queued value asks for one delivery (on Android the plugin pump posts a delivery, and while a surface draws the host also asks for a frame now). There is no async runtime ([D-REUSE-03](../decisions.md#d-reuse-03)).

Re-exported at the crate root: `MAX_INBOX_VALUES`, `SPAWN_QUEUE_CAPACITY`, `SPAWN_THREADS`, `UI_CHANNEL_CAPACITY`, `UiSendError`, `UiSender`, `spawn`, `ui_channel` (from the private module `ui_channel`).

A value is moved, never copied, formatted or logged. It is delivered once; or handed back to the sender in a [`UiSendError`](#uisenderror); or, when nothing takes it any more (its receiver's scope ended, or the app was dropped), dropped once on the UI thread, where a value that wipes itself in its `Drop` (a `Zeroizing` buffer) is wiped. Two kinds of value drop on another thread instead: one handed back to the sender (it is the sender's again), and a `spawn` result the inbox refuses (its scope ended before `work` returned, the app was dropped, or the inbox is full), which drops on the pool thread. A value waits in a box of its own. Send a secret in a type that keeps its bytes on the heap and wipes them, such as `Zeroizing<Vec<u8>>`: a move then copies only a pointer. Each move of an inline value (a `[u8; 32]`, inside `Zeroizing` too) copies its bytes, and the copies a move leaves behind are not wiped.

### Limits of values from other threads

| Limit | Value | At the limit |
| --- | --- | --- |
| `UI_CHANNEL_CAPACITY` | 256 | Values waiting for one receiver between two deliveries. A send past it gets `UiSendError::Full` with its value back. |
| `MAX_INBOX_VALUES` | 4,096 | Values waiting in one app's inbox for all its receivers together, `spawn` results included. A send past it gets `UiSendError::Full` with its value back. |
| `SPAWN_THREADS` | 2 | `spawn` jobs running at once, each on its own pool thread, named `framebind-spawn`. |
| `SPAWN_QUEUE_CAPACITY` | 64 | `spawn` jobs waiting for a pool thread (not counting the running ones). A `spawn` past it returns false. |
| Pool thread keep-alive (crate-private) | 30 s | An idle pool thread ends after it. |

Both inbox counts drop to 0 at each delivery, so a refused value may be sent again after it. The code marks the three public values as placeholders; each one's doc comment gives the reason for its number.

### `UiSender`

```rust
pub struct UiSender<T: Send + 'static> { /* private */ }   // Send, Sync, Clone; Debug shows the receiver's id only
pub fn send(&self, value: T) -> Result<(), UiSendError<T>>
pub fn is_closed(&self) -> bool
```

The sending end of a `ui_channel`. It is `Send`, `Sync` and `Clone` for every `T: Send + 'static`, a `T` that is not `Sync` or `Clone` included. It holds the app's inbox weakly, so it may outlive its receiver's scope and the app; a send then hands the value back as `Closed`.

- `UiSender::send`: any thread, the UI thread included; needs no runtime. Queues `value` for the receiver's `on_value`, which runs it on the UI thread at the next delivery, never inside this call. Values from one sender, and from its clones on one thread, arrive in the order they were sent. The first send since the last delivery that queues a value or is refused as `Full` calls the host's wake hook on this thread, after letting go of the inbox's lock; later sends before that delivery call nothing. Errors: `Closed` with the value when the receiver's scope ended or the app was dropped; `Full` with the value when 256 values wait for this receiver or [`MAX_INBOX_VALUES`](#limits-of-values-from-other-threads) (4,096) wait in the app's inbox. Panics only when the host's wake hook panics: a value this send queued stays queued, and one refused as `Full` drops on this thread with the unwind.
- `UiSender::is_closed`: any thread. Whether a send would be refused as `Closed`. A worker thread reads it as its signal to stop.

### `UiSendError`

```rust
#[non_exhaustive]
pub enum UiSendError<T> { Closed(T), Full(T) }
pub fn into_inner(self) -> T
```

Why `UiSender::send` refused a value. Each variant hands the value back, untouched. `Debug` shows the variant only (`Closed(..)`, `Full(..)`) and `Display` a fixed sentence per variant, never the value; it implements `std::error::Error`, so `?` and `expect` work on it. It is `#[non_exhaustive]`: a `match` outside this crate needs a wildcard arm.

- `UiSendError::into_inner`: the refused value, whatever the variant, so a wildcard arm takes it back too: to send it again, or to wipe a sensitive value. Unless it is sent again, it drops on the thread that holds it, not on the UI thread.

| Variant | Meaning |
| --- | --- |
| `UiSendError::Closed` | The receiver never runs a value again: its scope ended, or the app was dropped. |
| `UiSendError::Full` | 256 values wait for this receiver, or [`MAX_INBOX_VALUES`](#limits-of-values-from-other-threads) (4,096) in the app's inbox. A send after the next delivery may succeed. |

### `ui_channel`

```rust
pub fn ui_channel<T: Send + 'static>(on_value: impl FnMut(T) + 'static) -> UiSender<T>
```

UI thread, inside the runtime (it panics outside `Runtime::enter`). Registers `on_value` as a receiver and returns the sender other threads use to reach it.

- **Its scope.** The receiver belongs to a new scope below the scope that owns what outlives the current handler call: the current scope, or, inside a tap handler's or ticker's call, the scope the handler was made in (a root scope when there is none). So a channel made by one tap still delivers after the next tap.
- **Each run.** Each run of `on_value` gets a fresh call scope, disposed at the next run, as a handler call does. What a run makes to last (an `after` timer, a channel, a plugin call, a listener) belongs to the receiver's scope and lives until that scope ends, so one made per value piles up. Make channels when the view is built, not per value.
- **When its scope ends**, the receiver goes: later sends are `Closed`, and values already queued for it drop at the next delivery, on the UI thread, unrun.
- **Made in a disposed scope** (by code still running in it), it registers nothing: `on_value` drops at once, and the sender is closed from the start (its `Debug` shows id 0).
- **Every sender dropped:** nothing happens. The receiver stays registered until its scope ends, and costs nothing at rest.

```rust
// In a view's build: a receiver for progress, and a thread that reports it.
let progress = signal(0_u32);
let tx = ui_channel(move |p: u32| progress.set(p));
std::thread::spawn(move || {
    for p in 1..=100_u32 {
        // ... one step of the work ...
        // Closed: the view is gone, so stop. A Full value is skipped; the next one follows.
        if let Err(UiSendError::Closed(_)) = tx.send(p) {
            break;
        }
    }
});
```

### `spawn`

```rust
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static,
                                done: impl FnOnce(T) + 'static) -> bool
```

UI thread, inside the runtime (it panics outside `Runtime::enter`). Runs `work` on a pool thread, then `done` with its result on the UI thread, at the next delivery.

- **False**, with nothing queued and nothing registered, when 64 jobs already wait, when no pool thread lives and the OS refuses to start one, when called by code still running in a disposed scope, or once the app is being dropped. `work` and `done` then drop on the UI thread before `spawn` returns.
- **`done`'s scope.** `done` belongs to the scope that owns what outlives the current handler call (as a `ui_channel` receiver does) and runs as a call of that scope: what it makes to last belongs to that scope; the signals and effects it makes for itself end with it. When that scope ends first, `done` never runs: the result drops on the pool thread if the scope ended before `work` returned, or at the next delivery, on the UI thread, if after.
- **The pool.** One per `App`, made at its first job. At most 2 jobs run at once and 64 wait. Jobs start in the order they were queued, but two may run at once, so no order is promised between their results or their `done` calls. Its threads are made on demand, end after 30 s idle, and end with the app.
- **A full inbox.** A result counts toward the inbox's [`MAX_INBOX_VALUES`](#limits-of-values-from-other-threads) (4,096) values, with no exemption. If the inbox is full at the moment `work` ends, the result drops on the pool thread and `done` never runs; its receiver stays registered until the scope that owns it ends (for a `spawn` called with no owning scope, until the app drops).
- **A panic in `work`** is caught on the pool thread, which lives on, and is re-raised on the UI thread by the delivery that would have run `done`, after that delivery's other callbacks and its effects ran; `done` does not run. It is dropped with the result instead of re-raised when the scope that owns `done` ended before its value ran, when the app is being dropped, or when the inbox is full at the moment `work` ends. Of several panics in one delivery only the first is re-raised. An abort ends the process.
- For results that must arrive in order, or for repeated or long-lived work (a session), make one worker thread and give it a `ui_channel` sender.

```rust
// In a handler: count the words of a long text off the UI thread, then show the count.
// `text` is a String owned by the handler call; `words` and `busy` are signals.
let started = spawn(move || text.split_whitespace().count(), move |n: usize| words.set(Some(n)));
// False: nothing was queued (64 jobs wait, or no thread could start), and nothing runs.
busy.set(!started);
```

## 18. Pictures: the image ports and the image cache

`framebind_core::image` holds the ports through which pictures reach the platform, the image error and the limits every picture source is held to. Core decodes and reads nothing itself: a host implements the three ports and installs them on the app. The ports are `Send + Sync`, so they can run off the UI thread, and each call takes the job's [`CancelToken`](#canceltoken) (`framebind_core::plugin::CancelToken`): a port checks it between its steps and answers `Cancelled` once it is cancelled, wiping what it made, while a platform call in progress runs to its end and its result is then wiped. The image cache (below) calls them from its own pool, for the pictures the image element ([`BuildCx::image`](#the-image-element-image-and-buildcximage)) draws; the hosts' decoders are separate pieces of work (the images spec, sections 5 to 8).

Every picture is user content. Encoded bytes and decoded pixels travel in `Zeroizing` buffers (re-exported as `image::Zeroizing`, so a host or a test needs no `zeroize` dependency), wiped when they drop. No `Debug` or `Display` here prints a pixel, an encoded byte or a path.

```rust
pub trait ImageDecoder: Send + Sync {
    fn header(&self, encoded: &[u8], cancel: &CancelToken) -> Result<ImageHeader, ImageError>;
    fn decode(&self, encoded: &[u8], ask: DecodeAsk, cancel: &CancelToken)
        -> Result<DecodedImage, ImageError>;
}
pub trait AssetReader: Send + Sync {
    fn read(&self, path: &AssetPath, max_bytes: usize, cancel: &CancelToken)
        -> Result<Zeroizing<Vec<u8>>, ImageError>;
}
pub trait FileReader: Send + Sync {
    fn read(&self, path: &FilePath, max_bytes: usize, cancel: &CancelToken)
        -> Result<Zeroizing<Vec<u8>>, ImageError>;
}

impl App {
    pub fn set_image_decoder(&mut self, decoder: Option<Arc<dyn ImageDecoder>>);
    pub fn set_asset_reader(&mut self, reader: Option<Arc<dyn AssetReader>>);
    pub fn set_file_reader(&mut self, reader: Option<Arc<dyn FileReader>>);
}
```

| Item | Meaning |
| --- | --- |
| `ImageDecoder::header` | The upright sides the picture's header declares, read with no pixel decoded, so a large source can be held back before its decode starts. `Cancelled` once its token is cancelled, as for every port call. |
| `ImageDecoder::decode` | The picture as premultiplied sRGB-encoded RGBA, at most at the ask's sides, scaled down with its aspect kept and never up past the source. Each call checks the header itself. A partial decode is refused. |
| `AssetReader::read`, `FileReader::read` | The bytes of an asset or a file, at most `max_bytes`: past it `TooLarge`, found before the whole is read; `NotFound` for none; `Io` for a failed read or, for a file, one that is not a regular file. |
| `App::set_image_decoder`, `set_asset_reader`, `set_file_reader` | The host's calls: `Some` at start, `None` at its end, before the host frees what the port uses. A later call replaces the port, and the app drops its clone of the old one; `None` drops the clone and installs nothing; the app keeps the port until then or until it drops. |
| `DecodeAsk` | `DecodeAsk::new(max_width_px, max_height_px)`, each side clamped to 1 to `MAX_IMAGE_SIDE_PX`; read with `max_width_px()` and `max_height_px()`. |
| `ImageHeader` | `ImageHeader::new(width_px, height_px)`: `Malformed` for a side of 0; `TooManyPixels` for a side past `MAX_SOURCE_SIDE_PX` or more than `MAX_SOURCE_PIXELS`. `width_px()`, `height_px()`, `pixels()`. |
| `DecodedImage` | `DecodedImage::new(width_px, height_px, opaque, pixels)`: rows of 4 bytes a pixel, top row first, no padding. `Malformed` for a side of 0 or a length other than width × height × 4; `TooManyPixels` for a side past `MAX_IMAGE_SIDE_PX` or more than `MAX_DECODED_IMAGE_BYTES`; a refused buffer is wiped as it drops. `width_px()`, `height_px()`, `is_opaque()` (the decoder found no alpha), `pixels()`, `into_pixels()` (moved out, no copy). Its `Debug` prints the sides, the flag and the length. |
| `AssetPath` | `AssetPath::new(path)`: relative, at most `MAX_ASSET_PATH_BYTES` (`TooLarge`, found before any copy), with no empty, `.` or `..` component, `/` and `\` both separating components, so no leading separator either, no control character (U+0000 to U+001F, U+007F) and no `:`, which on Windows could name a drive (`C:x`, `C:\x`) or an NTFS alternate data stream (`a.png:stream`) (`Malformed`). Names compare as written: an APK's assets are case-sensitive, and so is the asset reader of Linux and Windows, an Apple bundle on a case-insensitive volume is not, so name assets in one case. Split folders with `/`: Windows' reader refuses a `\`. `as_str()`. Wiped on drop; its `Debug` prints the length only. |
| `FilePath` | `FilePath::new(path)`: starts with `/` or with a drive and its root (`C:\` or `C:/`), holds no NUL (`Malformed`), at most `MAX_FILE_PATH_BYTES` (`TooLarge`). Both forms are taken on every system, and the host's reader refuses the one that is not its own (`Io`): a drive path where `/` is the root, and on Windows a path that starts with `/`, so `//server/share/x`, which Windows reads as a path to another machine, is never opened. Which file it names is the app's choice. `as_str()`. Wiped on drop; its `Debug` prints the length only. |
| `ImageError` | `#[non_exhaustive]`, `Copy`, a fixed `Display` sentence per case: `TooLarge`, `TooManyPixels`, `Malformed`, `Unsupported`, `Platform`, `OutOfMemory`, `Unavailable`, `NotFound`, `Io`, `Load`, `Cancelled`, `CacheFull`. A refused path is `TooLarge` or `Malformed`. |

### Limits of pictures

| Limit | Value | At the limit |
| --- | --- | --- |
| `MAX_ENCODED_IMAGE_BYTES` | 32 MiB | The bytes of one encoded picture: the cap the cache reads an asset or a file with, and past which it refuses a reader's or a loader's bytes `TooLarge`, wiped. |
| `MAX_SOURCE_SIDE_PX`, `MAX_SOURCE_PIXELS` | 32,768; 108,000,000 | `ImageHeader::new` refuses `TooManyPixels`. |
| `LARGE_DECODE_PIXELS` | 16,777,216 | A source above it decodes only while its job holds the cache's one large-decode permit; a second waits for it on its pool thread. |
| `MAX_DECODED_IMAGE_BYTES`, `MAX_IMAGE_SIDE_PX` | 16 MiB; 4,096 | `DecodedImage::new` refuses `TooManyPixels`; `DecodeAsk::new` clamps to the side. |
| `IMAGE_SIZE_STEP_PX` | 64 | The step the cache rounds a drawn size up to before it asks a decoder. |
| `MAX_ASSET_PATH_BYTES` | 1,024 | `AssetPath::new` refuses `TooLarge`. |
| `MAX_FILE_PATH_BYTES` | 4,096 | `FilePath::new` refuses `TooLarge`. |
| `MAX_IMAGE_ENTRIES` | 512 | The cache's entries in every state: a new one evicts the least recently drawn entry not drawn in the last two frames, failed and lost ones first; with none, it fails `CacheFull`. |
| `MAX_IMAGE_DECODE_THREADS` | 2 | The `framebind-image` threads, and the places of the cache's result queue a job reserves before it starts. |
| `MAX_PENDING_IMAGES` | 64 | Entries waiting for a job, newest first; a new one replaces the oldest not drawn in this frame, or waits with no job. |
| `MAX_IMAGE_CACHE_BYTES` | 32 MiB | Decoded pixels, each picture counted once wherever its pixels are; pictures not drawn in the last two frames are evicted; when every picture held is shown, `CacheFull`. A picture that fails `CacheFull` is tried again at a later draw once room was freed since or the pictures no longer shown hold enough to make room, and decodes nothing until then. |
| `MAX_IMAGES` | 128 | Pictures on the GPU, one renderer slot each; as the byte bound. |
| `MAX_IMAGE_UPLOAD_BYTES` | 8 MiB | Creates a frame; the rest waits for the next frame; a larger one goes alone. |
| `MAX_KEPT_ENCODED_BYTES` | 32 MiB | Encoded bytes the keep switch keeps; the least recently drawn are dropped first. |
| `MAX_IMAGE_KEY_BYTES` | 8,192 | A loader's key; longer is refused `TooLarge` when the source is made. |

### The image cache

The cache (`App`'s, UI thread only) owns every decoded picture: an entry is made the first time an element draws a picture, keyed by its source (an asset or file path or a loader key compared whole, a bundled slice by its address and length, held bytes and pixels by their handle), and drops, its key wiped, the frame after its last handle drops, at an eviction, on a lock and on the move to the background (with the keep switch, a shown picture keeps its key and encoded bytes). Jobs run on the cache's own pool, `framebind-image`, never on `spawn`'s: each reads its source (an asset or a file through the host's reader with `MAX_ENCODED_IMAGE_BYTES` as the cap, a loader on the pool), reads the header, takes the large-decode permit for a large source, decodes, and refuses a result wider or taller than its ask `TooManyPixels`, wiped. A job starts only with a place reserved in the result queue, so its result is never refused and needs no frame: it calls the host's wake hook as a `ui_channel` value does, at most once per delivery for both, and `App::deliver_plugin` (or `App::frame`) takes it. No frame is asked for while a job runs. The frame after a delivery moves the pixels into a `PictureUpload::Create` of a free slot (no copy), with the slot's next generation, within `MAX_IMAGE_UPLOAD_BYTES`. The cache's entries come from the image element (below): a delivery that leaves a picture failed asks for one frame, so the elements that draw it show the failure.

```rust
impl App {
    pub fn set_keep_pictures_in_background(&mut self, keep: bool);
    pub fn take_picture_uploads(&mut self) -> Vec<TextureUpload>;
    pub fn release_pictures(&mut self, keep_encoded: bool);
    pub fn wipe_text(&mut self);
    pub fn images_lost(&mut self);
    pub fn pictures_failed(&mut self, slots: SlotSet);
    pub fn image_stats(&self) -> ImageStats;
}
```

| Item | Meaning |
| --- | --- |
| `App::set_keep_pictures_in_background` | The host's call at start, from the app's config. While on, a picture read from an asset, a file or a loader keeps its encoded bytes, wiped, within `MAX_KEPT_ENCODED_BYTES`, so the release with `keep_encoded` and a new surface decode again from memory. Off by default. |
| `App::take_picture_uploads` | The picture steps queued since the last call, in order, for the frame packet after the text painter's uploads, or for the purge after a release. A create whose picture went before the host took it is taken back out, wiped, with no release. |
| `App::release_pictures` | The background's call, and the lock's through `wipe_sensitive`: cancels every running job, drops the waiting ones and the results not yet taken, wiped, and queues a release of every slot. With `keep_encoded`, each picture drawn in the last two frames that has kept bytes keeps them and its key; every other drops with its key. When it queued a release it asks for a purge (`App::take_purge_request`). |
| `App::wipe_sensitive` | The lock: `wipe_text`, then `release_pictures(false)` whatever the switch, so every key, pixel and kept byte drops. |
| `App::wipe_text` | The background's text wipe: what `wipe_sensitive` did before pictures, with no picture touched; a waiting `wipe_sensitive()` request stays for the lock's call. |
| `App::images_lost` | A new surface: every picture on the GPU is lost and decodes again when drawn, from kept bytes when there are some; the steps queued for the old surface drop. |
| `App::pictures_failed` | The renderer's failed slots: each picture is decoded and sent once more, then fails `OutOfMemory`. A frame is wanted after it, so the elements that draw those pictures show the change. No release is sent for a failed slot. A slot whose new create the host has not taken is skipped, since the report is about its earlier picture; a picture that leaves the GPU with a new surface or the background's release gets its one retry again. |
| `App::clear_text_caches` | Memory pressure, pictures too: evicts what the last frame did not draw and drops every kept byte. |
| `ImageStats` (`App::image_stats`) | `#[non_exhaustive]`, `Copy`: `decodes`, `decode_p50_us` and `decode_p95_us` (the last 64 decodes, timed on their pool thread: the decoder's header and decode calls only, or a `from_rgba` picture's copy, with no read, fetch or wait for the permit), `bytes_held` and `evictions`, read with no allocation. The upload time of the host's `images=` line is the frame report's. |

### The image element: `Image` and `BuildCx::image`

```rust
#[derive(Clone)]
pub struct Image { /* private */ }

impl Image {
    pub fn from_asset(path: &str) -> Result<Image, ImageError>;
    pub fn from_static(bytes: &'static [u8]) -> Result<Image, ImageError>;
    pub fn from_file(path: &str) -> Result<Image, ImageError>;
    pub fn from_bytes(bytes: impl Into<Zeroizing<Vec<u8>>>) -> Result<Image, ImageError>;
    pub fn from_rgba(width_px: u32, height_px: u32, pixels: impl Into<Zeroizing<Vec<u8>>>)
        -> Result<Image, ImageError>;
    pub fn from_rgba_opaque(width_px: u32, height_px: u32,
        pixels: impl Into<Zeroizing<Vec<u8>>>) -> Result<Image, ImageError>;
    pub fn from_loader(key: impl AsRef<[u8]>,
        loader: impl Fn(&CancelToken) -> Result<Zeroizing<Vec<u8>>, ImageError>
            + Send + Sync + 'static) -> Result<Image, ImageError>;
}

impl BuildCx<'_> {
    pub fn image(&mut self, image: Image, fit: ImageFit) -> ElementId;
    pub fn image_state(&mut self, e: ElementId) -> Memo<ImageState>;
}
```

`Image`, `ImageFit` and `ImageState` are at the crate root. An `Image` is the app's handle on a picture's source, cheap to clone and kept on the UI thread; every element and canvas (`Painter::image`) that draws a clone of one image shares one decoded picture, and the cache's entry for it drops at the first frame after the last clone is gone. What an image keeps (a path, bytes, pixels, a key) is the app's, wiped when its last clone drops; a lock does not drop it. Its `Debug` prints the kind of source and a length, never a path, a key, a byte or a pixel (`Image(Asset { len: 19 })`).

| Item | Meaning |
| --- | --- |
| `Image::from_asset` | One of the app's own assets, read through the host's asset reader. The path is an `AssetPath`: one that climbs (`..`), is absolute or holds a refused character is `Malformed`, a long one `TooLarge`. |
| `Image::from_static` | Bytes in the app's library (`include_bytes!`), with no reader. `TooLarge` past `MAX_ENCODED_IMAGE_BYTES`. |
| `Image::from_file` | A regular file at an absolute path (a `FilePath`), read through the host's file reader. |
| `Image::from_bytes` | Encoded bytes the app holds, kept behind the handle. `TooLarge` past `MAX_ENCODED_IMAGE_BYTES`, the bytes wiped. |
| `Image::from_rgba`, `from_rgba_opaque` | Premultiplied sRGB-encoded RGBA the app made, rows with no padding: no decoder needed, each upload copies them on the image pool. `Malformed` for a side of 0 or a length other than width × height × 4; `TooManyPixels` past 4,096 px a side or `MAX_DECODED_IMAGE_BYTES`. The opaque form says every alpha is 255; the claim is not checked, and a pixel with less is drawn with no blending too. |
| `Image::from_loader` | The app's own fetch, run on the image pool with the job's token; two images of one key share a picture. `TooLarge` for a key past `MAX_IMAGE_KEY_BYTES`; a result past `MAX_ENCODED_IMAGE_BYTES` fails `TooLarge`, wiped. |
| `ImageFit` | `#[non_exhaustive]`: `Cover` (aspect kept, covers the content box, centred, the rest cropped through the picture's source rectangle), `Contain` (aspect kept, inside the box, centred), `Fill` (stretched). |
| `ImageState` | `#[non_exhaustive]`, `Copy`: `Loading` (waiting, decoding, waiting for its upload, or decoding again after a lost texture), `Shown`, `Failed(ImageError)`. `Failed(CacheFull)` passes: the picture is tried again at a later draw once the cache has room, and the state goes back to `Loading` and on to `Shown`. |
| `BuildCx::image` | An element showing the image, fitted to its content box. No size of its own: the app's layout sizes it. A layout leaf. Its `Visual::radii` round the picture's corners and its opacity (with its ancestors') fades it; a background draws under it. Each paint that gives it a box of some area draws it in the cache, and pushes one `Picture` once the picture is on the GPU, with the slot's generation and the decoder's opaque flag; nothing before, nothing on failure. No accessibility node of its own: give it `bind_semantics` (`Role::Image` and a label), or hide it. |
| `BuildCx::image_state` | The element's state as a memo, written after each paint that finds it changed, before the frame ends (the effects it drives run then). Made with the element in its scope and disposed with it. For an element that is not an image element, a new memo that stays `Loading`. |

**The decoded size.** A picture decodes at the size it is drawn at: the content box in px, each side rounded up to `IMAGE_SIZE_STEP_PX`. Under `Cover` it is drawn past the box on one axis, so it decodes at that covering size: the source scaled by the larger of the two side ratios, never above the source, then scaled down with its aspect kept to fit `MAX_IMAGE_SIDE_PX` and `MAX_DECODED_IMAGE_BYTES` (a 2,048 by 1,024 picture in a 128 px `Cover` box decodes 256 by 128, in a `Contain` box 128 by 64). Elements that draw one image share its decode: the largest ask each side asks for while it waits, covering when any of them covers. **Limit:** a picture already on the GPU does not decode again when an element draws it larger later (a box that grows after its first paint, a zoom, a window resize): it stays at its first decode, scaled up, until it leaves the GPU (an eviction, a lost surface, the background's release).

A screen of pictures asks for no frame at rest, and none while a decode runs: the decode's end wakes the host, and the frame after it draws the picture. A steady frame with pictures on the GPU makes no heap operation (`framebind-widgets`'s `image_heap` tests pin it with 30 pictures).

## 19. Completeness

Counted on 2026-12-27: `docs/public-api/framebind-core.txt` has 1,495 items.

**What an item is.** One line of the list that is neither empty nor a `#` line: `command grep -cv -e '^#' -e '^$' docs/public-api/framebind-core.txt`. Since 2026-12-26 a line is `path: signature`, and these have a line of their own: each type, function and constant, each public field, variant and method, each `impl` of a trait for a public type, and each `pub use`. The counts of this section before that date were made on a list of names with no `impl` lines, so they do not compare with these.

**Where an item counts.** Once, in one of the sections 2 to 18:

1. An item goes by its type: `Key::Insert`, `Env.density` and `impl Drop for App` count with `Key`, `Env` and `App`. A method of `App` or `BuildCx` goes by its own name, since those methods are documented in many sections. A module prefix (`image::`, `plugin::`, `reactive::`, `testing::`) is left out.
2. The section is that of the last heading of level 3 to 5 that has the name in code, in either case.
3. With no such heading, it is the section with the most lines and code spans that hold the name, the first of them when two are equal.

| Section | Items |
| --- | --- |
| 1. Terms and ground rules | 0 |
| 2. The app and the host contract | 122 |
| 3. Host state: `Env` | 88 |
| 4. Reactive state | 65 |
| 5. Building views | 15 |
| 6. Layout and visuals | 119 |
| 7. Text | 11 |
| 8. Pointer input and gestures | 102 |
| 9. Focus, keyboard and Back | 225 |
| 10. Text input | 200 |
| 11. Animation and time | 80 |
| 12. Accessibility | 78 |
| 13. The canvas | 44 |
| 14. Icons | 2 |
| 15. Warnings | 5 |
| 16. The plugin channel | 136 |
| 17. Values from other threads | 18 |
| 18. Pictures: the image ports and the image cache | 104 |
| Not on this page | 81 |
| **Total** | **1,495** |

`scripts/check-doc-facts.sh` compares the total with the list. The rows are the output of this script, run from the repository's root with `python3`:

```python
import re
from collections import Counter

page, api = (open(path, encoding="utf-8").read().splitlines() for path in
             ("docs/reference/framebind-core.md", "docs/public-api/framebind-core.txt"))
section, fenced, headings, uses = 0, False, {}, {}
for line in page:
    fenced ^= line.startswith("```")
    if not fenced and (title := re.match(r"## (\d+)\. ", line)):
        section = int(title[1])
    if 2 <= section <= 18:
        for span in [line] if fenced else re.findall(r"`([^`]+)`", line):
            for word in set(re.findall(r"\w+", span)):
                uses.setdefault(word, Counter())[section] += 1
                if not fenced and line.startswith("###"):
                    headings[word.lower()] = section
count = Counter()
for item in (line for line in api if line and line[0] != "#"):
    path = re.sub(r"^(image|plugin|reactive|testing)::", "", item.split(": ")[0])
    owner, _, member = path.replace(".", "::").partition("::")
    name = member if member and owner in ("App", "BuildCx") else owner
    count[headings.get(name.lower()) or (uses[name].most_common(1)[0][0] if name in uses else 99)] += 1
for number, items in sorted(count.items()):
    print("not on this page" if number == 99 else number, items)
print("total", sum(count.values()))
```

**What the 1,495 are.** 92 are `impl` lines and 52 are `pub use` lines. 80 stand in the list's part for Framebind's own crates, outside the version promise, and 2 in its part for types that a signature names and no public path reaches.

**Not on this page: 80.** One is the constant `SENSITIVE_CLIP_MS`. 45 are the items of a desktop window's own frame, added on 2026-12-27 (`WindowRequest`, `ResizeEdge`, `WindowFrame`, `ButtonLayout`, `WindowButton`, `MAX_WINDOW_REQUESTS`, `MAX_SIDE_BUTTONS`, `Env::window_frame`, `App::take_window_requests`, `App::set_window_frame`, `BuildCx::window_drag_area` and `BuildCx::window_button`), described in their item docs and in `docs/host-contract.md`. The other 35 belong to `framebind_core::plugin`, the platform half of a plugin written in Rust: `PlatformHalf`, `HalfCall`, `HalfReply`, `HalfEvents`, `HalfEmitter`, `HalfAnswer`, `MAX_HALF_THREADS` and `HALF_FAILED_CODE`; [Writing a plugin](../guides/writing-a-plugin.md) describes such a half.

**What the count does not say.** It places an item by its type, so it does not show that each member is described. A search for each item's own last name finds 1,324 of the 1,495 on this page before this section. The other 131 are 112 constants of `KeyCode`, which section 9 describes as a group, 17 of the 35 above, `SENSITIVE_CLIP_MS`, and `App::mask_revealed_secrets`, which the Windows host turns on. The last reading item by item was on 2026-11-19, at 742 items.
