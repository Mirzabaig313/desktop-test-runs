# When something is missing: build it in your own app

The framework does not have every widget, layout or plugin an app needs. You can build the missing piece in your app, on the public API only, and share it as a package. A short version of these rules for a coding agent is [`app-agent-brief.md`](app-agent-brief.md).

Read first: [Building an app](building-an-app.md), sections 2 to 4. For widgets also the [component contract](../component-contract.md), for plugins [Writing a plugin](writing-a-plugin.md), for tests [Testing](testing.md).

The **public API** is what [`docs/public-api/`](../public-api/) lists. Everything else is private, even when you can read its source.

## 1. I need X: build it as Y

| I need | Build it as | Section |
| --- | --- | --- |
| A control made of existing parts: a badge, a stepper | A composed widget | [3](#3-composed-and-wrapper-widgets) |
| A control that draws shapes: a chart, a gauge, a sparkline | A canvas widget | [4](#4-canvas-widgets) |
| A variation of a widget: a button with a loading state | A wrapper widget | [3](#3-composed-and-wrapper-widgets) |
| A layout the containers cannot express | Elements with your own `LayoutStyle` | [5](#5-layouts-the-containers-cannot-express) |
| Motion | A spring, a tween or a ticker | [6](#6-animation-and-motion) |
| A platform feature: camera, biometrics, a vendor SDK | A plugin of your app | [7](#7-platform-features-an-app-local-plugin) |
| Pure logic: parsing, a database, crypto | An ordinary Rust crate | [8](#8-pure-logic-and-data-a-rust-crate) |
| A map, a web view or a video player inside a screen | Not supported | [9](#9-native-android-views-not-supported) |
| Pictures | The `image` widget | [10](#10-images) |

Try in this order: compose widgets, then draw on a canvas, then write a plugin.

## 2. Rules that apply to everything you build

1. **Public API only.** Never copy private framework code into your app: what it depends on changes without notice.
2. **Build once, bind.** A view's `build` runs once; what changes is a closure that reads signals.
3. **No frame at rest, no heap operation per steady frame.**
4. **Theme roles only:** `ColorRole`, `TypeRole`, `SPACE`, `RADIUS`. No `Rgba(..)` in widget code.
5. **Every widget has a role and a label,** works with the keyboard and has a touch target of at least `Controls::min_target` (48 dp for touch in the default look).
6. **Struct-update syntax** for `LayoutStyle`, `Semantics`, `Edges`, `Offsets` and `Modifiers`: `..LayoutStyle::default()`.
7. **Never log user text, payloads or secrets.** Secret text stays masked and wiped (`InputKind::holds_secret` says what is secret).
8. **Test without a device.**

## 3. Composed and wrapper widgets

### 3.1 When to choose it

When text, buttons, icons, rows, columns and boxes can make the control. `chip`, `avatar` and `segmented` are built in, so look first.

### 3.2 Steps

1. Write the test first: role and label in the accessibility tree, touch target, keyboard, behaviour.
2. Write a builder struct and a constructor. The constructor takes what the widget cannot do without; options are chained methods.
3. Implement `View`: make the elements once, then bind layout, look and meaning to closures that read signals.
4. Set `Semantics` on the root, and hide inner text that the label already says.
5. If it can be disabled, ignore its handlers while disabled: `Semantics::disabled` does not stop a touch.

### 3.3 Worked example: a loading button

A filled button that ignores taps while `loading` is true, shows a spinner beside it, and is read as "Save, Loading", disabled.

```rust
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Direction, ElementId, LayoutStyle, Role, Semantics, Signal, View, memo,
};
use framebind_widgets::{SPACE, button, spinner};

/// A button that shows a spinner beside it and ignores taps while `loading` is true:
/// see [`loading_button`].
pub struct LoadingButton {
    label: Rc<dyn Fn() -> String>,
    loading: Signal<bool>,
    on_tap: Box<dyn FnMut()>,
}

/// A filled button named `label` that runs `on_tap`, except while `loading` is true.
/// While loading, a spinner shows beside it, and screen readers hear
/// "<label>, Loading" and that it is disabled.
pub fn loading_button(
    label: impl Fn() -> String + 'static,
    loading: Signal<bool>,
    on_tap: impl FnMut() + 'static,
) -> LoadingButton {
    LoadingButton {
        label: Rc::new(label),
        loading,
        on_tap: Box::new(on_tap),
    }
}

impl View for LoadingButton {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let LoadingButton {
            label,
            loading,
            mut on_tap,
        } = self;
        let read = Rc::clone(&label);
        let pressable = button(move || read())
            .on_tap(move || {
                // `Semantics::disabled` does not stop a touch: ignore it here.
                if !loading.get_untracked() {
                    on_tap();
                }
            })
            .build(cx);
        // A later semantics binding replaces the button's own: the same role and label,
        // plus the loading state.
        cx.bind_semantics(pressable, move || {
            let busy = loading.get();
            Semantics {
                role: Role::Button,
                label: Some(label()),
                value: busy.then(|| "Loading".to_owned()),
                disabled: busy,
                ..Semantics::default()
            }
        });
        // The spinner exists only while loading, so no ticker runs at rest. The memo
        // rebuilds the slot only when the state really changes.
        let busy = memo(move || loading.get());
        let slot = cx.element();
        cx.bind_children(slot, move |cx| {
            if !busy.get() {
                return Vec::new();
            }
            let s = spinner().size(24.0).build(cx);
            // The button already says "Loading": do not read it twice.
            cx.bind_semantics(s, || Semantics {
                hidden: true,
                ..Semantics::default()
            });
            vec![s]
        });
        let root = cx.element();
        cx.set_children(root, &[pressable, slot]);
        cx.bind_layout(root, || LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            gap: SPACE.s,
            ..LayoutStyle::default()
        });
        root
    }
}
```

Use it in a screen:

```rust
let saving = signal(false);
loading_button(|| "Save".to_owned(), saving, move || {
    saving.set(true);
    // start the work; set `saving` back to false in its callback
})
```

- `button(..).build(cx)` gives the button's element, and a later `cx.bind_semantics` on it replaces the button's own.
- `cx.bind_children` swaps children when what it reads changes. Reading a `memo` limits that to real changes.
- A spinner that exists keeps a ticker; building it only while loading costs nothing at rest.

### 3.4 Test it without a device

Add `framebind-test` under `[dev-dependencies]` and use `TestApp`: finders over the accessibility tree, taps, and `assert_steady` ([Testing](testing.md)). For this button check that there is one button named "Save" at least 48 dp high, that Tab and Enter run it, that a tap and Enter do nothing while loading, and that nothing asks for a frame once loading ends. The crate [`examples/widget-pack`](../../examples/widget-pack/) has compiled widgets with their tests.

### 3.5 Rules that apply

The component contract's [rules](../component-contract.md#the-rules), and its [step-by-step widget](../component-contract.md#how-to-write-a-widget).

### 3.6 When the existing widget lacks an option

| You want | Workaround |
| --- | --- |
| A helper line under a `TextField` (errors have `TextField::error`) | A `text` in `ColorRole::OnSurfaceMuted` under the field |
| Other colours or sizes on a framework widget | A look: `set_look`, or `Look::with_adjust`. Changing a `Theme` value you hold changes nothing on screen. For anything else, `bind_visual` on the widget's root (which replaces its pressed look too), or your own widget |
| A width, height, minimum or maximum on `row` or `column` | Wrap it in your own element with `bind_layout` |

### 3.7 Mistakes that are easy to make

- Relying on `Semantics::disabled` to block taps.
- Making a signal inside a handler or effect and reading it in a binding: it dies at the next call.
- Reading a value once in `build` and using the copy: it never changes.
- Giving a row with text a fixed height: large text overflows.
- Leaving a spinner or ticker alive while hidden.

### 3.8 Checklist

- [ ] One node with the right role and label in `App::accessibility_tree()`.
- [ ] Tab reaches it; Enter and Space run it.
- [ ] It is at least `Controls::min_target` high, in both densities.
- [ ] Dark mode, font scale 2 and bold text work without a rebuild.
- [ ] Nothing is wanted at rest (`assert_steady`).
- [ ] Disabled and busy states ignore taps in the handler.

### 3.9 State one app keeps: `app_local`

State that has to be found with no handle (a registry, a value all copies of a widget share) goes in `framebind_core::app_local::<T>()`. It returns the current app's `T`, made with `T::default()` the first time and dropped with the app. Never use a thread-local: two apps on one thread (two activities, two windows) would share it.

The widget pack's device badge keeps the device model this way (`examples/widget-pack/src/badge.rs`):

```rust
use std::cell::RefCell;

use framebind_core::app_local;

/// The model the plugin gave this app. A private type: it is the key.
#[derive(Default)]
struct KnownModel(RefCell<Option<String>>);

// In `build`:
let known = app_local::<KnownModel>().0.borrow().clone();
// ...and in the plugin's reply, which runs in the same app:
*app_local::<KnownModel>().0.borrow_mut() = Some(model.clone());
```

- **The type is the key.** `app_local::<RefCell<Vec<String>>>()` is one value for every crate that picks that type, so wrap your state in a type of your own.
- **A handler that holds the `Rc`** keeps the value alive as long as its element. Call `app_local` inside the handler, or keep a `Weak`.
- **Keep no key material there.** A lock does not clear it: `wipe_sensitive` reaches neither an app-local value nor your signals. Keep a handle to a store that the lock clears.

A value for one part of the app is `provide` and `inherited` ([Building an app](building-an-app.md#3-state)).

## 4. Canvas widgets

### 4.1 When to choose it

When the control is a drawing. A canvas draws filled and stroked rounded rectangles, lines, polylines, shadows, single lines of text, icons and pictures. It has no arc or path, so no ring or pie; a filled shape that never changes can be an `IconData` ([section 10](#10-images)).

### 4.2 Steps

1. Write the tests first.
2. Pick a size in dp. Each tappable part needs `Controls::min_target`.
3. `cx.canvas(style, paint)`: the paint callback reads signals and draws. It never creates or sets a signal and never allocates.
4. Take `let source = theme_source(cx);` while building and resolve colours in the callback from `source.get()`.
5. Add input: `on_tap_at` for touch, `on_activate` for Enter, Space and a screen reader's click, `on_adjust` for a value that goes up and down, `accessibility_action` for what a screen reader cannot do with a gesture.
6. Give it `Semantics`: a canvas has no role. Put the reading in `value`.

### 4.3 Worked example: a star rating

The two compiled canvas widgets to copy are the password-strength meter and the sparkline of [`examples/widget-pack`](../../examples/widget-pack/src/meter.rs). For a rating, or any control a user raises and lowers, add to such a canvas:

- `cx.on_tap_at(e, |x, y| ..)`: `x` is in the canvas's own dp, so it gives the star under the finger.
- `cx.on_activate(e, f)`: Enter, Space and a screen reader's click, one step on.
- `cx.on_adjust(e, f)`: `f` gets `Adjust::Increment`, `Decrement` or `Set(v)` from a screen reader's swipes and set value, and from the arrows, Home, End, Page Up and Page Down. A key the handler should not take this way is claimed with `cx.on_key`, which is asked first.
- `Semantics` with `role: Role::Slider`, a `value` such as "3 of 5 stars" and `range: Some(RangeValue::new(3.0, 0.0, 5.0).with_step(1.0))`.
- `Visual::default().focus_ring(..)` with `cx.bind_visual`, so keyboard users see the focus.

### 4.4 Test it without a device

With `TestApp`: check the role, label, value and size, tap a point, send keys, and `assert_steady`. The widget pack's tests show how to check colours: rectangles are `quads` in the scene, and icons and text are `glyphs` (`framebind_core::testing`).

### 4.5 Rules that apply

The [canvas rules](../component-contract.md#how-to-write-a-custom-drawn-widget). Limits of one paint: 4,096 points in a polyline, 256 `text` calls, 4,096 characters in a text, 64 pictures.

A widget you share takes every word a user sees or hears as an option (`impl Into<TextValue>`) with a default, so an app in another language passes its own; a sentence built from numbers is a closure. `StrengthMeter::label`, `words` and `describe` in the widget pack show it. Read the words in a binding, not in the paint.

### 4.6 Mistakes that are easy to make

- `format!` in the paint callback: it allocates on every repaint. Put strings in `Semantics`, or keep a `&'static str` for each state.
- Setting a signal in the paint callback: a debug build panics.
- `default_theme(..)` in a widget in place of `theme_source(cx)`: it follows no installed look, density or contrast setting.
- A canvas with no semantics: a screen reader sees an empty group.

### 4.7 Checklist

The checklist of 3.8, plus: the paint callback creates and sets nothing, and every gesture's action is also reachable without the gesture.

## 5. Layouts the containers cannot express

### 5.1 What the layout engine supports

A part of flexbox, in dp ([reference](../reference/framebind-layout.md)): rows and columns; `gap`, `padding`, `margin`; `width`, `height`, `min_*`, `max_*` and `basis` as `Auto`, `Dp` or `Percent`; `grow`, `shrink`; `align_items`, `align_self`, `justify`; wrapping rows; absolute placement with `inset`.

Not supported: wrapping columns, `auto` margins, baseline alignment, `align-content`, `z-index` (paint order is tree order; `set_on_top` raises menus and handles), and a layout algorithm of your own.

### 5.2 How far composition goes

- **A size `Flex` cannot set:** wrap the content in your own element and `bind_layout` it.
- **A badge on a corner:** `position: Position::Absolute` with `inset` in a parent that has a size.
- **A size taken from another element:** `cx.frame_signal(e)` gives `e`'s laid-out frame as a signal. A chain of such feedback that never settles stops after a few frames.
- **Long content:** `scroll_view`, or `virtual_list` for thousands of rows.

### 5.3 Grids

`grid(columns, children)` gives a few cells equal columns, each row as tall as its tallest cell. `virtual_grid(len, columns, cell_height, cell)` scrolls thousands and builds only those near the view; `GridColumns::Adaptive { min_dp }` gives a wider window more columns. A wrapping row (`Flex::wrap`) is for parts that keep their own widths, such as chips. Cells that span columns are not supported.

### 5.4 Where the limit is

A layout that needs something 5.1 does not support cannot be composed. It is work on the framework ([architecture](../architecture.md#15-where-to-change-what)).

### 5.5 Mistakes and checklist

- A wrapping row with no width of its own may stay on one line where CSS would wrap: give it a width.
- A scroll view or list inside a scroll view gets no height: use `.fit()` or `.extent(dp)`.
- Past 256 levels of nesting, children get no size (`LayoutTooDeep` warning).
- [ ] Laid out at font scale 2 with nothing cut, checked with `layout_of` in a test.

## 6. Animation and motion

### 6.1 When to choose which

| Motion | Use |
| --- | --- |
| Follow a target | `spring(target, SpringConfig::SNAPPY)` |
| A fixed-length change | `tween(target, Tween::new(300, Easing::Standard))` |
| Computed each frame | `ticker(f)`; return false to stop |
| In steps, such as a blink | A ticker that calls `Ticker::sleep(ms)` |
| Once, later | `after(ms, f)` |
| Show, hide, cross-fade, resize | The crate `framebind-motion` |

Bind the value to `bind_transform` (translation and uniform scale) or `bind_visual`, or read it in a canvas ([Building an app](building-an-app.md#12-timers-and-animation)).

### 6.2 The rules

1. **No frames at rest.** After a test settles, `app.frame(t)` and `app.next_deadline_ns()` are `None`.
2. **No signal write per step** in a steady animation: keep the phase in a `Cell`. A running spring still allocates each frame.
3. **Stop when unseen** (`Env::foreground` false). Step less while `Env::power_saving` is true, without changing what the screen means.
4. **Make tickers and springs in `build`,** and start them from a handler: one made in a handler dies at the handler's next call. An `after` made in a handler survives the next tap; use `try_set` in it.
5. `Ticker::sleep` and `after` called outside a frame count from the next frame.

### 6.3 Test it without a device

Change the target in `App::update`, draw frames until idle and check the end value ([Testing](testing.md)). For a stepped ticker, draw at `app.next_deadline_ns()`.

### 6.4 Checklist

- [ ] No frame and no deadline at rest. [ ] Stops in the background. [ ] Slower under power saving. [ ] Handles made in `build`.

## 7. Platform features: an app-local plugin

### 7.1 When to choose it

When only the platform can do it. Not for work Rust can do, and not for text input or the clipboard, which the host does. Opening a link (`open_url`) and sharing a text (`share_text`) need no plugin on Android, the iPhone and the Mac; Linux and Windows do not carry them out.

An app-local plugin is built like any other ([Writing a plugin](writing-a-plugin.md)), with two differences. Its channel is under your own reverse-DNS name (`com.example.notes.locale`), not `framebind.*`. And its Kotlin half may live in your app's own module; move it into a module of its own when you share it. On the iPhone, the Mac, Linux and Windows the platform half is written in Rust.

### 7.2 Steps

1. Choose the channel name, the methods and events, each message's layout, a small `max_message`, and `Channel::secret` or `Channel::plain`.
2. Write the Rust half: one `const CHANNEL`, one typed function per method, decoders that check every length, range and trailing byte.
3. Test it with `TestNative`, including bad replies, the limit and cancel.
4. Write the view that calls it, with pending and failure states, and test it.
5. Write the platform half. For Android, model it on `plugins/demo/android/.../DemoPlugin.kt`. Validate the payload; never log it.
6. Register it (7.6) and check it on a device.

### 7.3 Worked example: the user's language and clock

The full example of a plugin, both halves and their tests, is in [Writing a plugin](writing-a-plugin.md) and in [`plugins/demo`](../../plugins/demo/). One thing to watch in your view: a call made in the handler of a button that is rebuilt (one inside `bind_children`) belongs to that button's scope and is cancelled when the button goes. Make the call in an `effect` that reads an attempt counter, and let the button raise the counter.

### 7.4 Rules that apply

The plugin guide's security rules: validate every message on both sides, never log a payload, keep error messages fixed and short, say on both sides that a channel carries secrets (`Channel::secret`, `sensitive = true`), ask only for the permissions you need. The limit and the sensitive flag must match on both sides. A call whose flag differs is refused with `PluginError::BadMessage`; nothing compares the limits as the app runs, so write both in the doc comment of the Rust `CHANNEL`.

### 7.5 Test it without a device

`TestNative` stands in for the platform half ([Writing a plugin](writing-a-plugin.md)). Calls made while the root is built are held, and `TestNative::install` sends them before you can set an answer: take such a call with `native.take()` and reply with `app.plugin_bridge().reply(..)`. Kotlin halves are tested in JVM unit tests with `:host`'s fixtures `PluginTesting` and `TestPluginHost` ([Testing](testing.md)); what needs the platform is checked on a device.

### 7.6 Register it with the host

On Android the activity lists its plugins (`HostActivity.plugins`), which the host attaches once at start. In an app made by `framebind create` the list comes from `framebindPlugins()`, a file that `framebind add` writes. To add a class of your app's own module, extend the list in `MainActivity.kt`, for example:

```kotlin
override val plugins = listOf(DemoPlugin(), LocalePlugin())
```

A Kotlin half in the app module needs nothing else in Gradle. One in a module of its own is added with `framebind add --plugin <folder>`, or by hand (13.2). On the other systems the half is registered in the app's `app!` line with `AppConfig::platform_half`.

### 7.7 Wrapping an Android library from Maven, and its permissions

A vendor SDK is a Maven library used by the Kotlin half; the Rust half is unchanged.

- Put it in the Kotlin half's module, at an exact version. A module of its own makes the SDK easy to find and remove.
- The app's Gradle settings allow `google()` and `mavenCentral()` and refuse repositories declared by a module, so an SDK hosted elsewhere needs the settings file changed.
- A library's manifest is merged into the app's. Each permission needs a `permission.<full name> = true` key in `framebind-app.properties`, or the build fails and names it. Ask for a runtime permission when it is needed, with `PluginHost.requestPermissionState`.
- For activities and results use `PluginHost.activity` (main thread only, never after `onDetach`) and `PluginHost.startForResult`. Request codes 0x7000 to 0xFFFF belong to the bridge.
- `PluginCall.reply` and `PluginHost.emit` are safe from any thread. Do not block the main thread ([threading rules](writing-a-plugin.md)).
- Release builds shrink code: an SDK that uses reflection needs keep rules. Test a release build.
- Write down what the SDK sends off the device.

### 7.8 Mistakes that are easy to make

- Calling a plugin's `on_*` listener in a handler that runs on every tap: each call adds a listener.
- Showing `PluginError::Plugin { message }` to users: it is a diagnostic.
- Forgetting `PluginError::Missing`: an app with no platform half answers every call with it.
- A `maxMessage` or `sensitive` that differs between the halves.

### 7.9 Checklist

- [ ] Channel under your own name; limit and sensitive flag written in both halves.
- [ ] Every reply checked.
- [ ] `TestNative` tests: success, bad replies, too large, the held call, cancel when the view goes.
- [ ] The view shows pending, success, missing and failure.
- [ ] The platform half validates and never logs.
- [ ] Permissions declared and listed. Checked on a device, or said to be unchecked.

## 8. Pure logic and data: a Rust crate

### 8.1 When to choose it

For whatever does not draw and does not need the platform. It is ordinary Rust: a module, a crate of yours or one from crates.io.

Keep the logic free of `framebind-*` types and test it as plain Rust. Connect it to the UI in a thin layer: signals hold results, handlers call it, effects react.

### 8.2 Worked example: counting words with a crate from the lock file

A live word count under a note field is the pattern in one line: `text_field(note).on_change(move |t| counts.set(count(t)))`, with a `text` that reads `counts`. The same from a button: `button(..).on_tap(move || result.set(my_crate::compute(input.get_untracked())))`.

### 8.3 Slow work: what is supported today

The UI thread must stay free: a frame has about 8 ms at 120 Hz. Anything longer (a large parse, key derivation, a query, the network) runs elsewhere.

| Way | How |
| --- | --- |
| Slow platform work in a Kotlin half | `onCall` hands it to a thread and calls `call.reply(..)` from there. A `runsOnMain = false` plugin has its own threads (`Plugin.concurrency`) |
| Your own Rust thread calling a plugin | `CHANNEL.blocking()`, made on the UI thread, gives a `BlockingChannel`; its `call(method, payload, timeout)` parks your thread. Never on the UI thread |
| One job, its result back on the UI thread | `spawn(work, done)` |
| A long-lived thread sending values to the UI | `ui_channel(on_value)` |
| A signal touched from another thread | Not possible: signals, scopes and elements are `!Send`. Send plain data |
| An async runtime (`tokio`, `async-std`) | Not used, by design: plain threads and bounded channels |

A value sent while the app is at rest wakes the host, which delivers it with or without a surface. Nothing polls. The [reference](https://docs.rs/framebind-core/0.1.0/framebind_core/) has the details.

**`spawn`.** `spawn(work, done)` runs `work` on a pool thread of the app and `done` with its result on the UI thread. It returns `false` when nothing was queued, and then neither closure runs: 64 jobs already wait, the OS refuses the first pool thread, the calling scope is disposed, or the app is being dropped. `done` belongs to the scope that outlives the handler call, so a later tap does not cancel it; when that scope ends first, the result is dropped. Two jobs may run at once, so results come in no promised order: use one worker thread where order matters.

**`ui_channel`.** Called on the UI thread, it returns a `UiSender`, which is `Send`, `Sync` and `Clone`. Each value sent runs `on_value` on the UI thread, in the order one sender sent them. A worker that counts the words of each text:

```rust
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use framebind_core::{Signal, UiSendError, ui_channel};

/// How long the worker waits before it sends a refused count again: about one frame, since
/// the UI thread's queue frees at each delivery.
const RETRY_AFTER: Duration = Duration::from_millis(16);

/// Starts a thread that counts the words of each text sent on the returned channel and
/// shows the count in `count`. Call it in a view's build: the receiver belongs to the view's
/// scope, and its sends are refused as `Closed` once the view is gone.
pub fn start_word_counter(count: Signal<Option<usize>>) -> mpsc::Sender<String> {
    let back = ui_channel(move |n: usize| count.set(Some(n)));
    let (jobs, texts) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        // A count refused as `Full`: sent again after `RETRY_AFTER`, unless a newer text
        // comes first, whose count replaces it (only the latest count is shown).
        let mut held: Option<usize> = None;
        // Ends when every `jobs` sender is dropped (the view's handler went with the view),
        // or at its first send after the view is gone.
        loop {
            let next = match held {
                Some(_) => texts.recv_timeout(RETRY_AFTER),
                None => texts.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let n = match next {
                Ok(text) => text.split_whitespace().count(),
                Err(RecvTimeoutError::Timeout) => held.take().expect("waits only while held"),
                Err(RecvTimeoutError::Disconnected) => break,
            };
            match back.send(n) {
                Ok(()) => held = None,
                Err(UiSendError::Closed(_)) => break,
                // Full (`UI_CHANNEL_CAPACITY` for this receiver, or `MAX_INBOX_VALUES` in
                // the app's inbox): the count comes back and is kept.
                Err(refused) => held = Some(refused.into_inner()),
            }
        }
    });
    jobs
}
```

In the build: `let jobs = start_word_counter(count);`, then `text_field(note).on_change(move |t| { jobs.send(t.to_owned()).ok(); })`. `UiSendError` is `#[non_exhaustive]`; `into_inner` gives the refused value back.

**Test it** by setting a counting wake hook with `App::set_wake`, sending from a thread you join, and calling `app.deliver_plugin()` ([Testing](testing.md)).

**Limits:**

- At most `UI_CHANNEL_CAPACITY` (256) values wait for one receiver and 4,096 for one app, `spawn` results included. A send past that returns `UiSendError::Full` with the value; after the receiver's scope ended, `Closed`.
- At most `SPAWN_THREADS` (2) jobs run at once and `SPAWN_QUEUE_CAPACITY` (64) wait.
- **A full inbox loses a `spawn` result:** `done` never runs.
- A panic in `work` or `on_value` is raised again at the delivery.
- **Secrets:** a value is moved into the queue, and moving an inline array leaves unwiped copies. Send a secret in a type that keeps its bytes on the heap and wipes them, such as `Zeroizing<Vec<u8>>`.
- Make a channel when the view is built. One made per value or per tap lives until the view's scope ends.

### 8.4 Mistakes and checklist

- Blocking the UI thread: a synchronous network call, a big parse, `BlockingChannel::call`.
- Ignoring `spawn`'s `false`.
- Polling an `mpsc` receiver from a ticker, which draws frames while it waits: use `ui_channel`.
- Logging the data you parse.
- [ ] Logic tested as plain Rust. [ ] Nothing slow on the UI thread.

## 9. Native Android views: not supported

A native view cannot be placed inside a screen: no map, web view, video player or ad view. What an app can do:

| Instead | How | Limits |
| --- | --- | --- |
| Open a web page | `open_url(url)` | Leaves the app; not on Linux or Windows |
| Share a text | `share_text(text)` | The system's sheet; not on Linux or Windows |
| Show a map, play a video, pay | A plugin that starts a full-screen activity with `PluginHost.startForResult` | Full screen only, nothing of yours over it |
| A static chart | Draw it on a canvas | No gestures beyond what you build |

Never pass secrets to another app in an intent's extras.

## 10. Images

- **Pictures:** `image(..)` shows an asset, a file, bytes, pixels or a loader of your own ([Building an app](building-an-app.md#images)). Android, the iPhone and the Mac decode with the system's decoder; Linux and Windows read PNG, JPEG, WebP and a GIF's first frame, not HEIF or AVIF.
- **Vector icons:** `IconData::new(name, view_box, paths, stroke)` takes SVG path data and draws it stroked (`Some(width)`) or filled (`None`) in one colour. It is a `const fn`. Limits: 4,096 path commands and 64 KiB of path data ([reference](https://docs.rs/framebind-text/0.1.0/framebind_text/)).
- **Logos and illustrations:** convert the paths to `IconData`; `illustration()` stacks up to 8, each in its own colour.

## 11. More than one platform

Framebind has hosts for Android, the iPhone, the Mac, Linux and Windows; what each lacks is in the [`README.md`](../../README.md#what-works-where).

- Widgets, layouts, animations and Rust logic are the same everywhere.
- A plugin has one Rust half for the app and a platform half for each system: Kotlin on Android, Rust elsewhere, registered in the app's `app!` line (`plugins/https/apple` is an example). Every half reads and writes the same messages.
- A call on a channel with no half answers "missing", so keep the Rust half neutral and let the app say so.

## 12. Where app code lives and how it is wired

An app made with `framebind create` is a Cargo workspace: a views crate, and one small crate for each platform with one `app!` line. Your widgets, plugins' Rust halves and logic live in the views crate, or in crates of their own beside it ([Building an app](building-an-app.md#1-create-an-app)). The workspace names every Framebind crate at one exact version.

To build an app on a checkout of the framework in place of the published crates, see [an app in a folder of its own](building-an-app.md#16-an-app-in-a-folder-of-its-own).

## 13. Sharing what you built

### 13.1 What a shareable package is, by kind

| Kind | What it is | Model |
| --- | --- | --- |
| Widget package | A library crate that depends only on `framebind-core` and `framebind-widgets`, with `framebind-test` for its tests | [`examples/widget-pack`](../../examples/widget-pack/) |
| Plugin package | A Rust crate with the typed channel, a Gradle library module for the Kotlin half, and a Rust crate for the half of each other system. Each half states the channel, limit and sensitive flag | [`plugins/demo`](../../plugins/demo/) |
| Logic package | A Rust crate with no `framebind-*` dependency | any library |

Start an app-local extension in this shape, and sharing it later is a move.

### 13.2 How an app adds someone else's package today

In an app made with `framebind create`, `framebind add <crate>` adds a Rust crate, and `framebind add --plugin <folder>` adds a plugin with a Kotlin half. By hand:

1. **The Rust crate**, in the views crate:

   ```toml
   [dependencies]
   framebind-core = { path = "../framebind-core" }
   framebind-widgets = { path = "../framebind-widgets" }
   star-rating = { git = "https://example.org/star-rating.git", rev = "<commit>" }
   ```

   The package and the app must resolve **the same** `framebind-core` (the same version, path, or git revision). Two copies are two different crates, and the package's widgets do not fit the app's views.
2. **A plugin's Kotlin half.** Include its Gradle module in the app's `android/settings.gradle.kts`:

   ```kotlin
   include(":plugin-locale")
   project(":plugin-locale").projectDir = file("../path/to/locale/android")
   ```

   then add `implementation(project(":plugin-locale"))` to the app module. Of Framebind's own plugins, connectivity, file picker, HTTPS, notifications and secure store publish their Kotlin halves to Maven Central, and `framebind add` prints the line.
3. **Register it.** Add the class to the activity's `plugins`, and `plugin.<crate>.module` and `plugin.<crate>.class` to `framebind-app.properties`. The plugin's `Cargo.toml` needs a `[package.metadata.framebind]` table (`kind`, `channel`, `sensitive`, `max-message`). The build fails for a plugin crate with no entry and an entry with no crate. With JUnit in the app module, generated unit tests compare the class's `channel`, `maxMessage` and `sensitive` with the table.
4. **Permissions.** Each permission the module requests needs its `permission.*` key.
5. **Check** the licence and source of the new crate, its tests, and a build.

### 13.3 A checklist for a package others can trust

- [ ] Only public API.
- [ ] Widgets meet the [component contract](../component-contract.md), with a test for each rule.
- [ ] Plugins validate every message on both sides, log no payload, ask only for the permissions they need, and say what data they touch and what leaves the device.
- [ ] Tests run without a device.
- [ ] One complete example in the docs, and the wire format of a plugin.
- [ ] A licence (the framework is `MIT OR Apache-2.0`).
- [ ] No app names in crates, types, channels or log lines.
- [ ] The framework version it was tested against, stated and pinned.

### 13.4 Versions and stability, stated truthfully

- From 0.1.0 on, all framework crates share one version. A patch version breaks no app. A minor version may, and the changelog says how to move.
- The exact promise is in `framebind-core`'s crate doc, "What is promised" (`cargo doc -p framebind-core`). In short it covers every public name, with two exceptions: items marked "outside the version promise", which only Framebind's own crates use, and new variants of ten enums (`PlatformRequest`, `ImeEdit`, `InputKind`, `EnterAction`, `Capitalize`, `MenuAction`, `AccessibilityChange`, `FlingAxis`, `Haptic`, `AutofillHint`). Those are exhaustive so that each host handles every case; if you match on one, leave a `_` arm.
- Each published crate's `public_api` test fails when a public item changes without its list in `docs/public-api/` ([Testing](testing.md)).
- Structs that may grow are `#[non_exhaustive]` with a constructor or builder, or plain `Default` structs: build those with `..Default::default()` and a new field breaks nothing.

### 13.5 What is missing for a real package ecosystem

There is no package index, no tool that creates a package from a template, and no generator for the two halves of a plugin: copy `examples/widget-pack` or `plugins/demo`, write the encoding twice and keep it in step.

### 13.6 Contributing a package back into the framework

It makes sense when many apps need it and it holds no app logic or vendor lock-in; ask first. It needs the component contract or the plugin rules with their tests, a gallery page for a widget, no app names (a plugin moves to `plugins/<name>/` with channel `framebind.<name>`), doc comments on every public item, the regenerated public API lists, updated guides, and the checks in [`AGENTS.md`](../../AGENTS.md).

## 14. Keeping an app-local extension easy to contribute back

From the first line: public API only, theme roles, the contract's tests, no app names, a crate (and Gradle module) of its own. Then it can be shared or moved into the framework without changing its logic.

## 15. Asking for a framework change

Ask when composition, a canvas, a plugin and a crate of your own have all failed. Open an issue with:

1. What the user sees and does.
2. What you tried and why each way fails.
3. The smallest API that would allow it, with its signature.
4. Why composition cannot do it.
5. The tests that would prove it.
6. Your workaround.

## 16. Known limits today

| Limit | Workaround |
| --- | --- |
| `TextField` has no helper text slot | A muted `text` under it |
| `Flex` has no width, height, min or max | Wrap it in an element with `bind_layout` |
| A ticker's callback is not given its own handle, so a sleeping ticker cannot reach itself directly | An `Rc<Cell<Option<Ticker>>>` filled after `ticker` returns |
| Effects run at a flush, so a signal written outside `App::update` or a handler is seen at the next one | Write signals from handlers, effects or `App::update` |
| Text is laid out left to right only | none |
| A `virtual_list` of fixed rows does not clip a row's content | Keep it inside the row (`max_lines`), or use `.measured()` |
| `Transform` has no rotation; a pan's distances are in screen dp under a scale | Divide by `PanEvent::zoom` |
| A running spring allocates every frame | For stepped motion use a sleeping ticker with a `Cell` |
| No HEIF or AVIF on Linux and Windows | JPEG, PNG, WebP or `Image::from_rgba` |
