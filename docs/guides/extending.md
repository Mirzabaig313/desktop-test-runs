# When something is missing: build it in your own app

The framework does not have every widget, layout, plugin or library an app needs. The framework team builds every missing capability itself, ranked by priority ([`roadmap.md`](../roadmap.md) §4.7 says when; [D-SCOPE-14](../decisions.md#d-scope-14)). If you need something sooner, build it yourself: this guide shows how to build the missing piece inside your own app, on the public API only, so you are not blocked, and how to package it so other apps can use it too. If your package meets the criteria in roadmap §2.1 (public API only, the component contract or the plugin rules, tests without a device, every supported platform, a compatible licence, kept current), the framework lists it and stops planning its own. Most app code is now written with a coding agent: every rule and step here is written so a person and their agent can follow it the same way. A short version for the agent is [`app-agent-brief.md`](app-agent-brief.md).

What you need first:

- [building-an-app.md](building-an-app.md), sections 2 to 4 (views, signals, scopes, layout).
- For widgets: [`docs/component-contract.md`](../component-contract.md). For plugins: [writing-a-plugin.md](writing-a-plugin.md). For tests: [testing.md](testing.md).
- The public API lists in [`docs/public-api/`](../public-api/): a name that is not in them is not yours to use.

Terms used here:

| Term | Meaning |
| --- | --- |
| public API | The items listed in `docs/public-api/*.txt` for `framebind-core`, `framebind-widgets`, `framebind-layout`, `framebind-text` and `framebind-render`, plus `framebind_android::app!` and `AppConfig`. Everything else is private, even when you can see its source. |
| app-local | Code that lives in your app's repository and crates, not in the framework. |
| package | A crate (and, for a plugin, a Gradle module) that other apps can add as a dependency. |
| composed widget | A widget built from existing widgets and elements. |
| canvas widget | A widget that draws itself with `BuildCx::canvas` and a `Painter`. |
| plugin | A channel between Rust and platform code, with a Rust half and a platform half for each system: Kotlin on Android, Rust on the others. |

The Rust examples of sections 3 to 8.2 were compiled and their tests run against the API of 2026-11-15. The `spawn` and `ui_channel` examples and tests of section 8.3 (written 2026-11-19, milestone 2.5 part C) are not compiled, except the `ui_channel` worker (`start_word_counter`), compiled on 2026-11-23 in a scratch crate with the build line under it. The Kotlin was not compiled (see section 7). Which guide examples were compiled, and when: [`../README.md`](../README.md), section "Guide examples compiled".

## 1. I need X: build it as Y

| I need | Build it as | Section |
| --- | --- | --- |
| A visual control that does not exist: a badge, a stepper | A composed widget in your app, built from existing widgets and elements | [3](#3-composed-and-wrapper-widgets) |
| A control that draws shapes: a rating bar, a chart, a gauge, a sparkline | A canvas widget in your app | [4](#4-canvas-widgets) |
| A variation of an existing widget: a button with a loading state, a text field with an error line | A wrapper widget in your app around the existing one; where the widget lacks an option, see 3.6 | [3](#3-composed-and-wrapper-widgets) |
| A layout the built-in containers cannot express, such as an overlay | Elements with your own `LayoutStyle`; know the limits first | [5](#5-layouts-the-containers-cannot-express) |
| An animation or motion effect | A spring, a tween, a ticker or a stepped (sleeping) ticker | [6](#6-animation-and-motion) |
| A platform feature: camera, files, sharing a file, biometrics, notifications, sensors, a vendor SDK (payments, analytics) | An app-local plugin: a Rust half and a platform half for each system (Kotlin on Android, Rust on the others) | [7](#7-platform-features-an-app-local-plugin) |
| Pure logic or data: an HTTP client, JSON, a database, crypto, state helpers | An ordinary Rust crate or module in your app; slow work off the UI thread through `spawn`, or on a thread of its own that sends its results through a `ui_channel` | [8](#8-pure-logic-and-data-a-rust-crate) |
| A native Android view inside a screen: a map, a WebView, a video player, an ad | Not supported. Launch an activity or system UI through a plugin instead | [9](#9-native-android-views-not-supported) |
| Pictures: photos, PNG, JPEG | The `image` widget | [10](#10-images) |
| The app on the iPhone, the Mac, Linux or Windows | All have a host; [status](../status.md#platforms) lists what each one lacks. A plugin needs a half for each system | [11](#11-more-than-one-platform) |

The order to try: compose existing widgets first, then draw on a canvas, then write a plugin. Ask for a framework change only when none of these can do it (section 15).

## 2. Rules that apply to everything you build

These come from [`AGENTS.md`](../../AGENTS.md) and the component contract. Each section below links the ones that matter for it.

1. **Public API only.** Check each name with `grep -n '<name>' docs/public-api/*.txt`. Never copy private framework code into your app: it depends on internals that change without notice.
2. **Build once, bind.** A view's `build` runs once; everything that changes is a closure that reads signals.
3. **No frame at rest, no heap operation per steady frame.** Animations ask for frames only while they move.
4. **Theme roles only.** `ColorRole`, `TypeRole`, `SPACE`, `RADIUS`, resolved inside a binding that reads `Env::dark`. No `Rgba(..)` in widget code.
5. **Every widget has a role and a label**, is usable with the keyboard, and has a touch target of at least `Controls::min_target` (48 dp at `Touch` in the default look).
6. **Struct-update syntax** for `LayoutStyle`, `Semantics`, `Edges`, `Offsets` and `Modifiers`: `..LayoutStyle::default()`.
7. **Never log user text, payloads or secrets.** Secret text follows the one-secret rule (`InputKind::holds_secret`).
8. **Tests first, without a device.** Everything here is tested with `App` on the development machine.
9. **No framework names with your app's name**, and no app names in code you mean to share.

## 3. Composed and wrapper widgets

### 3.1 When to choose it

When the control can be made from what exists: text, buttons, icons, rows and columns, boxes with a background, a border and a radius. A badge, a stepper (`−`, a number, `+`), a button with a loading state. `chip`, `avatar` and `segmented` are built-in widgets.

### 3.2 Steps

1. Write the test first: the role and label in the accessibility tree, the touch target (`Controls::min_target` (48 dp at `Touch` in the default look)), the keyboard, the behaviour (3.4).
2. Write a builder struct and a constructor. The constructor takes what the widget cannot do without; options are chained methods that take a theme role or a closure.
3. Implement `View`: make the elements once, then bind layout, look and meaning to closures that read signals.
4. Set `Semantics` on the root: a role and a label. Hide inner text the label already says.
5. If the widget can be disabled, drop or ignore its own handlers while disabled: `Semantics::disabled` does not stop a touch.
6. Run the contract's checks (3.5).

### 3.3 Worked example: a loading button

A filled button that runs its action, except while a `loading` signal is true. While loading it shows a spinner beside it, ignores taps, and screen readers hear "Save, Loading" and that it is disabled.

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

What this shows:

- A widget's `build` returns its root `ElementId`; `button(..).build(cx)` gives you the button's element, and a later `cx.bind_semantics` on it replaces the button's own semantics ([D-VIEW-06](../decisions.md#d-view-06)).
- `cx.bind_children` swaps children when what it reads changes. Reading a `memo` instead of the signal limits rebuilds to real changes.
- The spinner is built only while loading. A spinner that exists keeps a ticker; one that does not costs nothing.

### 3.4 Test it without a device

A test kit shared by the examples in this guide, written on the raw `App` so each example stands alone. Your own crate's tests need none of it: add `framebind-test` under `[dev-dependencies]` and use `TestApp`, its finders and `assert_steady` (see [testing.md](testing.md#2-where-tests-live)). The kit keeps a TTF and its licence among the crate's test fixtures (`framebind-text` ships no font), and the contract's dev-dependencies: `framebind-text`, `framebind-render`, `accesskit`.

```rust
use std::cell::Cell;
use std::rc::Rc;

use framebind_core::testing::{AppCounts, instances};
use framebind_core::{
    App, BuildCx, ElementId, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Signal,
    TextPainter, View, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_text::Font;
use framebind_widgets::{column, default_theme};

const FONT: &[u8] = include_bytes!("../tests/fixtures/MPLUS1p-Latin.ttf");
const FRAME_NS: i64 = 16_666_667;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// An app whose root is a column holding `make(input)`, with the input signal made in the
/// app's runtime and the view's element recorded. Viewport scale 2: layout numbers are dp.
struct Built<T: 'static> {
    app: App,
    input: Signal<T>,
    id: Rc<Cell<Option<ElementId>>>,
    builds: Rc<Cell<u32>>,
}

fn build<T: Clone + 'static, V: View + 'static>(
    initial: T,
    make: impl Fn(Signal<T>) -> V + 'static,
) -> Built<T> {
    let id: Rc<Cell<Option<ElementId>>> = Rc::default();
    let builds = Rc::new(Cell::new(0));
    let input: Rc<Cell<Option<Signal<T>>>> = Rc::default();
    let (slot, b, i) = (id.clone(), builds.clone(), input.clone());
    let mut app = App::new(painter(), move || {
        let s = signal(initial);
        i.set(Some(s));
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            let view = make(s);
            let slot = slot.clone();
            let probe = move |cx: &mut BuildCx| {
                let e = view.build(cx);
                slot.set(Some(e));
                e
            };
            column((probe,)).build(cx)
        }
    });
    app.set_viewport(800, 1600, 2.0);
    app.frame(0).expect("first frame");
    let input = input.get().expect("made");
    Built { app, input, id, builds }
}

fn settle(app: &mut App, now: &mut i64) {
    for _ in 0..600 {
        *now += FRAME_NS;
        match app.frame(*now) {
            Some(f) if f.wants_next => {}
            _ => return,
        }
    }
    panic!("never idle");
}

/// `(label, value, disabled)` of each node with `role`.
fn nodes(app: &mut App, role: accesskit::Role) -> Vec<(Option<String>, Option<String>, bool)> {
    app.accessibility_tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == role)
        .map(|(_, n)| {
            (
                n.label().map(str::to_owned),
                n.value().map(str::to_owned),
                n.is_disabled(),
            )
        })
        .collect()
}

/// A tap at a point given in dp (the viewport scale is 2).
fn tap(app: &mut App, x_dp: f32, y_dp: f32, t: i64) {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x_dp * 2.0, y_dp * 2.0, t));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x_dp * 2.0, y_dp * 2.0, t + 50_000_000));
}

fn key(app: &mut App, k: Key) -> bool {
    app.key_event(KeyEvent::new(k, Modifiers::default()))
}
```

Add this `assert_steady` to the kit (it is the step-pinning method of [testing.md, section 5](testing.md#no-heap-operations-the-step-pinning-method); `TestApp::assert_steady` does the same):

```rust
fn assert_steady(app: &mut App) {
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += FRAME_NS;
        app.repaint_all();
        let drawn = app.frame(now).expect("invalidated");
        assert!(!drawn.wants_next, "asks for no next frame");
        let seen = (drawn.scene.instance_counts(), drawn.scene.instance_capacities());
        app.recycle_scene(drawn.scene);
        seen
    };
    // Warm up: the first frames lay the text out, subscribe the reads, grow the scene.
    frame(app);
    let seen = frame(app);
    let before = AppCounts::of(app);
    for _ in 0..10 {
        assert_eq!(frame(app), seen, "the same scene, in the same room");
    }
    let after = AppCounts::of(app);
    assert_eq!(after.live_reactive_nodes, before.live_reactive_nodes, "no reactive node made");
    assert_eq!(after.measure_calls, before.measure_calls, "nothing measured again");
    assert_eq!(after.layout_passes, before.layout_passes, "nothing laid out again");
    assert!(app.frame(now + FRAME_NS).is_none(), "no frame at rest");
}
```

The loading button's tests:

```rust
fn loading_app() -> (Built<bool>, Rc<Cell<u32>>) {
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let b = build(false, move |loading| {
        let t = t.clone();
        loading_button(|| "Save".to_owned(), loading, move || t.set(t.get() + 1))
    });
    (b, taps)
}

#[test]
fn loading_button_is_one_labelled_button_of_48_dp_that_the_keyboard_can_use() {
    let (mut b, taps) = loading_app();
    let frame = b.app.layout_of(b.id.get().unwrap()).unwrap();
    assert!(frame.h >= 48.0, "touch target: {frame:?}");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Button),
        [(Some("Save".to_owned()), None, false)]
    );
    assert!(key(&mut b.app, Key::Tab));
    assert!(key(&mut b.app, Key::Enter));
    assert_eq!(taps.get(), 1);
    tap(&mut b.app, 20.0, 24.0, 1_000_000_000);
    assert_eq!(taps.get(), 2);
}

#[test]
fn while_loading_taps_are_ignored_and_the_state_is_read_out() {
    let (mut b, taps) = loading_app();
    let mut now = 0;
    b.app.update(|| b.input.set(true));
    for _ in 0..5 {
        // The spinner steps for as long as it loads: draw a few frames only.
        now += FRAME_NS;
        b.app.frame(now);
    }
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Button),
        [(Some("Save".to_owned()), Some("Loading".to_owned()), true)]
    );
    assert!(
        nodes(&mut b.app, accesskit::Role::ProgressIndicator).is_empty(),
        "the spinner is not read twice"
    );
    tap(&mut b.app, 20.0, 24.0, now);
    assert_eq!(taps.get(), 0, "a tap while loading is ignored");
    key(&mut b.app, Key::Tab);
    key(&mut b.app, Key::Enter);
    assert_eq!(taps.get(), 0, "so is Enter");

    b.app.update(|| b.input.set(false));
    settle(&mut b.app, &mut now);
    assert_eq!(b.app.next_deadline_ns(), None, "no spinner left ticking");
    assert!(b.app.frame(now + FRAME_NS).is_none(), "nothing at rest");
    assert_eq!(b.builds.get(), 1, "no rebuild");
}

#[test]
fn loading_button_follows_dark_mode_without_rebuild_and_is_steady_at_rest() {
    let (mut b, _) = loading_app();
    let light = to_linear_premul(default_theme(false).colors.primary);
    let dark = to_linear_premul(default_theme(true).colors.primary);
    let fills = |app: &mut App| -> Vec<_> {
        app.repaint_all();
        let f = app.frame(0).expect("frame");
        instances(&f.scene).quads.iter().map(|q| q.fill).collect()
    };
    assert!(fills(&mut b.app).contains(&light));
    b.app.set_system_dark(true);
    assert!(fills(&mut b.app).contains(&dark));
    assert_eq!(b.builds.get(), 1);
    assert_steady(&mut b.app);
}
```

Without the `if !loading.get_untracked()` check in the handler, the second test fails at "a tap while loading is ignored": that is the `Semantics::disabled` trap, caught.

### 3.5 Rules that apply

The component contract's [rules](../component-contract.md#the-rules): 1 (theme roles), 2 (role and label), 3 (keyboard; disabled does not stop touch), 4 (the touch target, `Controls::min_target`), 5 (dark mode, font scale, bold text without rebuild), 6 (nothing at rest), 7 (the one-secret rule, if it shows text a user typed), 8 (tests; a gallery page applies to framework widgets, not app widgets). How to write a widget step by step: [the chip example](../component-contract.md#how-to-write-a-widget).

### 3.6 When the existing widget lacks an option

Some options cannot be added from outside today. Here is what an app can and cannot do, honestly:

| You want | Today | Workaround |
| --- | --- | --- |
| A helper line under a `TextField` | No helper slot (the error line is `TextField::error`, [building-an-app.md §10](building-an-app.md#10-forms)) | A `text` in `ColorRole::OnSurfaceMuted` under the field |
| A different look for a framework widget (colours, padding) | Widgets resolve the installed look through `theme_source(cx)`; a modified `Theme` value you hold changes nothing on screen (install a look with `set_look`, or adjust one with `Look::with_adjust`) | A look for colours and control sizes; for anything else, override `bind_visual` on the widget's root (you then replace its pressed look too), or write your own widget |
| A width, height, minimum or maximum on `row`/`column` | `Flex` has no such options | Wrap it in your own element with `bind_layout` (section 5) |

These are recorded in the backlog (app-author gaps). When none of the workarounds is good enough, ask for the option (section 15).

### 3.7 Mistakes that are easy to make

- Relying on `Semantics::disabled` to block taps. It does not.
- Making a signal inside a handler or an effect run and reading it in a binding: the signal dies at the next call.
- Reading a value once in `build` (`let n = count.get();`) and closing over the copy: it never changes.
- Giving a row that holds text a fixed height: large text then overflows.
- Leaving a spinner or a ticker alive while hidden: it keeps asking for frames.
- Reading the inner text twice: hide text the root's label already says.

### 3.8 Checklist

- [ ] One node with the right role and label in `App::accessibility_tree()`.
- [ ] Tab reaches it; Enter and Space run it.
- [ ] `layout_of(root).h` is at least `Controls::min_target` at scale 2, in both densities.
- [ ] Dark mode, font scale 2 and bold text change the output with a build count of 1.
- [ ] `assert_steady` passes; nothing is wanted at rest.
- [ ] Disabled or busy states ignore taps in the handler.
- [ ] Only names from `docs/public-api/*.txt`; no `Rgba(..)`; struct-update syntax.

### 3.9 State one app keeps: `app_local`

Most state lives in the widget's signals. Some has to be found with no handle: a registry a free function walks, or a value every copy of a widget shares. Keep that in `framebind_core::app_local::<T>()`, which returns the current app's value of type `T`, made with `T::default()` the first time and dropped with the app. Two apps on one thread (two Android activities of one process, two desktop windows) each get their own. Never use a thread-local for it: it reaches the other app's state.

The widget pack's device badge keeps the device model per app, so a badge built after the plugin answered shows it at once and asks nothing (`examples/widget-pack/src/badge.rs`):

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

Two traps:
- **A shared key type.** The type is the key. `app_local::<RefCell<Vec<String>>>()` is the same value for every crate that picks that type; wrap your state in a type of your own.
- **A strong `Rc` in a long-lived closure.** A handler that holds the `Rc` keeps the value alive until the element goes, which can be after the app's runtime is gone. Call `app_local` again inside the handler, or keep a `Weak`.

Keep no key material in an app-local value. It lives until the app drops, and a lock does not clear it: `wipe_sensitive` reaches neither an app-local value nor the app's signals. Keep a handle to a store that the lock clears, and secret text in a `Signal` of an `EditBuffer::new_secret()` that the lock sets to a new one.

A value for one part of the app, not for all of it, is `provide` and `inherited` ([`building-an-app.md`](building-an-app.md) §3, "Values a subtree inherits").

## 4. Canvas widgets

### 4.1 When to choose it

When the control is a drawing: stars, bars, a chart, a gauge, a meter. A canvas draws rectangles (filled or stroked, with rounded corners), lines, polylines, shadows, single-line text and icons. It has no arc or path primitive, so a ring or a pie is not possible; a filled shape that never changes can be an `IconData` (section 10).

### 4.2 Steps

1. Write the tests first (4.4).
2. Pick a size in dp. Each tappable part needs at least `Controls::min_target` (48 dp at `Touch` in the default look).
3. `cx.canvas(style, paint)`: the paint callback reads signals and draws; it never creates or sets a signal and never allocates.
4. Take `let source = theme_source(cx);` while building and resolve colours inside the callback from `source.get()`.
5. Add input: `on_tap_at` for touch, `on_activate` for Enter, Space and a screen reader's click, `BuildCx::accessibility_action` for actions a screen reader cannot do with a gesture.
6. Give it `Semantics`: a canvas has no role. Use a role and a label, and put the reading in `value`.

### 4.3 Worked example: a star rating

Five stars, tappable, adjustable from the keyboard and by a screen reader, in theme colours, with a value for screen readers.

```rust
use std::rc::Rc;

use framebind_core::{
    Adjust, BuildCx, Dimension, ElementId, LayoutStyle, PaintRect, RangeValue, Role, Semantics,
    Signal, View, Visual,
};
use framebind_widgets::{MIN_TOUCH_DP, RADIUS, icons, theme_source};

/// The number of stars.
pub const STARS: u8 = 5;
/// The size each star is drawn at, in dp; each star's touch box is `MIN_TOUCH_DP` square.
const STAR_ICON: f32 = 24.0;

/// A row of five stars the user taps to rate: see [`star_rating`].
pub struct StarRating {
    label: Rc<dyn Fn() -> String>,
    value: Signal<u8>,
}

/// Five stars, `value` (0..=5) of them filled in `Primary`, the rest in `Outline`.
/// A tap on a star sets `value` to that star's number. Enter, Space and a screen reader's
/// click step it on by one (after 5 comes 0, "not rated"). A screen reader's swipe up and
/// down, Right and Up, Left and Down move it a star; Home and End go to 0 and 5; Page Up and
/// Page Down move it at least a star. Read as a slider, "<label>, 3 of 5 stars".
pub fn star_rating(label: impl Fn() -> String + 'static, value: Signal<u8>) -> StarRating {
    StarRating {
        label: Rc::new(label),
        value,
    }
}

fn clamp(v: u8) -> u8 {
    v.min(STARS)
}

impl View for StarRating {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let StarRating { label, value } = self;
        let source = theme_source(cx);
        let style = LayoutStyle {
            width: Dimension::Dp(MIN_TOUCH_DP * f32::from(STARS)),
            height: Dimension::Dp(MIN_TOUCH_DP),
            shrink: 0.0,
            ..LayoutStyle::default()
        };
        // The paint callback only reads: theme and value. No allocation in it.
        let stars = cx.canvas(style, move |p| {
            let c = source.get().colors;
            let filled = clamp(value.get());
            let inset = (MIN_TOUCH_DP - STAR_ICON) / 2.0;
            for i in 0..STARS {
                let ink = if i < filled { c.primary } else { c.outline };
                let x = f32::from(i) * MIN_TOUCH_DP + inset;
                let at = PaintRect::new(x, inset, STAR_ICON, STAR_ICON);
                p.icon(icons::STAR, at, ink);
            }
        });
        cx.bind_visual(stars, move || {
            Visual::default()
                .radii([RADIUS.s; 4])
                .focus_ring(source.get().colors.primary)
        });
        // Touch: the star under the finger (x is in the canvas's own dp).
        cx.on_tap_at(stars, move |x, _y| {
            let star = (x / MIN_TOUCH_DP).floor().clamp(0.0, f32::from(STARS - 1));
            value.set(star as u8 + 1);
        });
        // Keyboard and screen-reader click: one more, wrapping to 0 after 5.
        cx.on_activate(stars, move || {
            value.set((clamp(value.get_untracked()) + 1) % (STARS + 1));
        });
        // A screen reader's swipes and set value, and the arrow, Home, End and page keys.
        cx.on_adjust(stars, move |adjust| {
            let now = clamp(value.get_untracked());
            value.set(match adjust {
                Adjust::Increment => clamp(now.saturating_add(1)),
                Adjust::Decrement => now.saturating_sub(1),
                // Core clamps `v` into 0..=5. Rounded away from the value it had, so a page
                // step (half a star) moves at least one star.
                Adjust::Set(v) if v < f32::from(now) => v.floor() as u8,
                Adjust::Set(v) => clamp(v.ceil() as u8),
                _ => now,
            });
        });
        // A semantics binding is not the paint callback: `format!` is fine here.
        cx.bind_semantics(stars, move || {
            let filled = clamp(value.get());
            Semantics {
                role: Role::Slider,
                label: Some(label()),
                value: Some(format!("{filled} of {STARS} stars")),
                range: Some(
                    RangeValue::new(f32::from(filled), 0.0, f32::from(STARS)).with_step(1.0),
                ),
                ..Semantics::default()
            }
        });
        stars
    }
}
```

The stars are the bundled Lucide `STAR` outline in two colours. A filled star needs a filled icon of your own (`IconData::new` with `stroke: None`, section 10).

**What this example leaves out.** `BuildCx::on_adjust` gives one handler a screen reader's increment, decrement and set value, and the arrows, Home, End, Page Up and Page Down while the stars have the focus; the `Role::Slider` node with its `range` tells the screen reader where the value is. A key the handler should not take this way (a widget that wants Page Up to jump to 5, say) is claimed with `BuildCx::on_key`, which is asked first. The example was compiled on 2026-12-14.

### 4.4 Test it without a device

With the test kit of 3.4:

```rust
#[test]
fn star_rating_is_a_labelled_button_with_a_value_and_48_dp_stars() {
    let mut b = build(3_u8, |v| star_rating(|| "Rating".to_owned(), v));
    let frame = b.app.layout_of(b.id.get().unwrap()).unwrap();
    assert_eq!((frame.w, frame.h), (240.0, 48.0));
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Button)
            .into_iter()
            .filter(|(l, _, _)| l.as_deref() == Some("Rating"))
            .collect::<Vec<_>>(),
        [(Some("Rating".to_owned()), Some("3 of 5 stars".to_owned()), false)]
    );
}

#[test]
fn star_rating_paints_filled_stars_in_primary_and_follows_dark_mode() {
    let mut b = build(2_u8, |v| star_rating(|| "Rating".to_owned(), v));
    let count = |app: &mut App, dark: bool| {
        app.repaint_all();
        let f = app.frame(0).expect("frame");
        let c = default_theme(dark).colors;
        let g = &instances(&f.scene).glyphs;
        (
            g.iter().filter(|g| g.color == to_linear_premul(c.primary)).count(),
            g.iter().filter(|g| g.color == to_linear_premul(c.outline)).count(),
        )
    };
    assert_eq!(count(&mut b.app, false), (2, 3));
    b.app.update(|| b.input.set(5));
    assert_eq!(count(&mut b.app, false), (5, 0));
    b.app.set_system_dark(true);
    assert_eq!(count(&mut b.app, true), (5, 0));
    assert_eq!(b.builds.get(), 1, "no rebuild");
}

#[test]
fn a_tap_sets_the_star_under_the_finger() {
    let mut b = build(0_u8, |v| star_rating(|| "Rating".to_owned(), v));
    tap(&mut b.app, 48.0 * 3.5, 24.0, 0);
    assert_eq!(b.app.update(|| b.input.get_untracked()), 4);
    tap(&mut b.app, 5.0, 24.0, 1_000_000_000);
    assert_eq!(b.app.update(|| b.input.get_untracked()), 1);
}

#[test]
fn enter_steps_the_rating_and_wraps_to_zero() {
    let mut b = build(4_u8, |v| star_rating(|| "Rating".to_owned(), v));
    assert!(key(&mut b.app, Key::Tab));
    assert!(key(&mut b.app, Key::Enter));
    assert_eq!(b.app.update(|| b.input.get_untracked()), 5);
    assert!(key(&mut b.app, Key::Char(' ')));
    assert_eq!(b.app.update(|| b.input.get_untracked()), 0);
}

#[test]
fn screen_readers_can_increase_and_decrease() {
    let mut b = build(2_u8, |v| star_rating(|| "Rating".to_owned(), v));
    let find = |app: &mut App, label: &str| {
        app.accessibility_tree()
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .map(|(id, _)| *id)
            .expect("action node")
    };
    let act = |app: &mut App, id| {
        app.accessibility_action(accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: id,
            data: None,
        })
    };
    let up = find(&mut b.app, "Increase");
    assert!(act(&mut b.app, up));
    assert_eq!(b.app.update(|| b.input.get_untracked()), 3);
    b.app.frame(0);
    let down = find(&mut b.app, "Decrease");
    assert!(act(&mut b.app, down));
    b.app.frame(0);
    let down = find(&mut b.app, "Decrease");
    assert!(act(&mut b.app, down));
    assert_eq!(b.app.update(|| b.input.get_untracked()), 1);
}

#[test]
fn star_rating_is_steady_at_rest() {
    let mut b = build(3_u8, |v| star_rating(|| "Rating".to_owned(), v));
    assert_steady(&mut b.app);
}
```

Icons drawn on a canvas are glyph instances in the scene (`instances(&scene).glyphs`, from `framebind_core::testing`), so their colours are compared there; rectangles are `quads`.

### 4.5 Rules that apply

The [canvas rules](../component-contract.md#how-to-write-a-custom-drawn-widget): the callback only reads; it repaints when what it read changes; coordinates are dp in the canvas's box; colours are final, so resolve the theme inside; no `format!` or `Vec` on the steady path; a canvas needs semantics. Limits: 4,096 points per polyline, 256 `text` calls per paint, 4,096 characters per text.

A widget you share as a package takes every word a user sees or hears as an `impl Into<TextValue>` option, with a default, so an app in another language passes its own: `Sparkline::label`, `no_data` and `describe`, and `StrengthMeter::label`, `words` and `describe` in `examples/widget-pack` do; a sentence built from numbers is a closure the app passes. Read the words in a binding (the semantics, a text element), not in the paint.

### 4.6 Mistakes that are easy to make

- `format!` inside the paint callback: it allocates on every repaint. Put strings in `Semantics` (a binding) or keep `&'static str` per state, as the contract's strength meter does.
- Setting a signal from the paint callback: a debug build panics.
- Reading `default_theme(..)` in a widget instead of `theme_source(cx)`: it follows no installed look, density, override or contrast setting, and `default_theme(false)` never repaints for dark mode.
- A canvas with no semantics: a screen reader sees an empty group.
- Hard-coding pixels: `Painter` works in dp; `p.size()` is the box in dp.

### 4.7 Checklist

The checklist of 3.8, plus:

- [ ] The paint callback creates nothing and sets nothing.
- [ ] `assert_steady` passes with the canvas painted.
- [ ] Every action a gesture offers is also reachable by `on_activate` or `BuildCx::accessibility_action`.

## 5. Layouts the containers cannot express

### 5.1 What the layout engine supports

A flexbox subset in dp ([architecture §5](../architecture.md#5-layout), [`framebind-layout` reference](../reference/framebind-layout.md)): rows and columns; `gap`, `padding`, `margin`; `width`, `height`, `min_*`, `max_*`, `basis` as `Auto`, `Dp` or `Percent`; `grow` and `shrink`; `align_items`, `align_self`, `justify`; wrapping rows; absolute positioning with `inset` inside the parent's padding box. Not supported: wrapping columns (a column with `FlexWrap::Wrap` does not wrap), `auto` margins, baseline alignment, `align-content`, `z-index` (paint order is tree order, plus `BuildCx::set_on_top` for menus and handles), and a layout algorithm of your own.

### 5.2 How far composition goes

- **Sizes `Flex` cannot set**: wrap the content in your own element and `bind_layout` it.
- **A grid**: `grid` for a few cells inside a page, `virtual_grid` for many (below).
- **Overlays and badges on a corner**: `position: Position::Absolute` with `inset: Offsets { top: Some(..), end: Some(..), ..Offsets::default() }` in a parent with a size.
- **Something sized from another element**: `cx.frame_signal(e)` gives `e`'s laid-out frame as a signal; a binding that reads it can size or place something else. The layout runs again at most 3 rounds per frame, and the next frame goes on with one that still moves, for at most 8 frames in a row: a long chain of such feedback shows its steps on the screen, and one that never settles stops there.
- **Long content**: `scroll_view`, or `virtual_list` for thousands of rows (one fixed row height, or each row's own with `.measured()`).

### 5.3 Grids

Use the framework's own grids; do not build one from wrapping rows.

- **A few cells inside a page:** `grid(columns, children)` gives them equal columns, keeps the columns' width in a last row that is not full, and makes each row as tall as its tallest cell.
- **Hundreds or thousands of cells:** `virtual_grid(len, columns, cell_height, cell)` scrolls and builds only the rows near the viewport. `GridColumns::Adaptive { min_dp }` gives a wider window more columns and keeps the cell at the top in view.

```rust
use framebind_core::View;
use framebind_widgets::{GridColumns, SPACE, card, grid, text, virtual_grid};

/// `n` cards in two columns, as tall as their rows.
pub fn two_column_cards(n: usize) -> impl View {
    let cards: Vec<_> = (0..n)
        .map(|i| card((text(move || format!("Tile {i}")),)))
        .collect();
    grid(2, cards).gap(SPACE.s)
}

/// Ten thousand square tiles, each at least 96 dp wide.
pub fn many_tiles() -> impl View {
    virtual_grid(
        || 10_000,
        GridColumns::Adaptive { min_dp: 96.0 },
        0.0,
        |i| text(format!("Tile {i}")),
    )
    .square()
    .gap(SPACE.xs)
}
```

A wrapping row (`Flex::wrap`) is for parts that keep their own widths and flow onto the next line, such as chips. Cells that span columns, and rows of a lazy grid with different heights, are not supported.

### 5.4 Where the limit is

When a layout needs something in 5.1's "not supported" list, composition cannot make it. Ask for a layout feature (section 15); the files it touches are listed in [architecture §15](../architecture.md#15-where-to-change-what), and it is framework work, not app work.

### 5.5 Mistakes and checklist

- A wrapping row without a width stays on one line where CSS would wrap; a percentage child of a content-sized row is measured from its content. Give the row a width.
- A scroll view or a virtual list inside a scroll view gets no height: use `.fit()` or `.extent(dp)`.
- Deep nesting: past 256 levels children get no size (`LayoutTooDeep` warning).
- [ ] Laid out at font scale 2 with nothing cut. [ ] `layout_of` checked in a test. [ ] No fixed heights around text.

## 6. Animation and motion

### 6.1 When to choose which

| Motion | Use |
| --- | --- |
| Follow a target smoothly (a press, a toggle, a drawer) | `spring(target, SpringConfig::SNAPPY)` |
| A fixed-length change (fade, slide in 300 ms) | `tween(target, Tween::new(300, Easing::Standard))` |
| Motion computed per frame (a fling, a physics step) | `ticker(f)`; return false to stop |
| Motion in steps (a blinking caret, a spinner) | A ticker that calls `Ticker::sleep(ms)` between steps |
| Something once, later | `after(ms, f)` |

Bind the value to `bind_transform` (a translation and a uniform scale; there is no rotation), to `bind_visual` (opacity, colours), or read it in a canvas. The whole reference with examples is [building-an-app.md §12](building-an-app.md#12-timers-and-animation).

### 6.2 The rules

1. **No frames at rest.** A spring or tween stops by itself once settled. A ticker returns false or sleeps. Test it: after `settle`, `app.frame(t)` is `None` and `app.next_deadline_ns()` is `None`.
2. **No heap operation per steady step.** A signal write allocates; keep a step animation's phase in a `Cell` and let the frame repaint (the blinking dot in [building-an-app.md §12](building-an-app.md#12-timers-and-animation)). Springs and tweens still allocate a little per frame today (backlog).
3. **Stop when unseen.** Stop on `Env::foreground` false. While `Env::power_saving` is true, step less often or not at all, but never change what the screen means.
4. **Handles belong to scopes.** A ticker or spring made in a handler belongs to that handler call's scope and dies at the next call; make them in `build` and start them from the handler. An `after` timer made in a handler belongs to the registering scope, so it survives the next tap; use `try_set` in it.
5. **`Ticker::sleep` and `after` called outside a frame count from the next frame.**

### 6.3 Test it without a device

[testing.md §6](testing.md#6-time-and-animation): change the target in `App::update`, draw frames until idle, check the end value and that no frame is wanted after; for a stepped ticker draw each frame at `app.next_deadline_ns()` and check that a frame between steps returns `None`.

### 6.4 Checklist

- [ ] At rest: no frame, no deadline. [ ] Stops in the background. [ ] Slower or off under power saving. [ ] No signal written per step in a steady animation. [ ] Handles made in `build`.

## 7. Platform features: an app-local plugin

### 7.1 When to choose it

When only the platform can do it: sensors, system settings, sharing a file, files outside the app, biometrics, notifications, a vendor SDK. Not for work Rust can do, and not for text input or the clipboard (the host does those).

An app-local plugin is the same as a framework plugin ([writing-a-plugin.md](writing-a-plugin.md)) with two differences: its channel name is under your app's own reverse-DNS name (`com.example.notes.locale`), not `framebind.*`, which belongs to the framework; and on Android its Kotlin half may live in your app's own Kotlin module instead of a module of its own (move it to its own module when you share it, section 13).

This section writes the Android half. On the iPhone, the Mac, Linux and Windows the half is written in Rust ([writing-a-plugin.md §4](writing-a-plugin.md#a-platform-half-written-in-rust), section 11). Opening a link and sharing a text need no plugin on Android, the iPhone and the Mac (Linux and Windows do not carry them out): `open_url` and `share_text` do it.

### 7.2 Steps

1. Choose the channel name, the methods and events, each message's layout, a small `max_message`, and whether it carries secrets (`Channel::secret`) or not (`Channel::plain`).
2. Write the Rust half: one `const CHANNEL`, one typed function per method, decoders that check every length, range and trailing byte.
3. Write its tests with `TestNative` (7.5), including bad replies, the limit and cancel.
4. Write the view that calls it, with pending and failure states, and test it.
5. Write the Kotlin half, modelled on `plugins/demo/android/.../DemoPlugin.kt`. Validate the payload; never log.
6. Register it: the Kotlin class in your activity's `plugins` list (7.6).
7. If it needs a permission or an Android library, read 7.7 first.
8. Build it and check it on a device.

### 7.3 Worked example: the user's language and clock

Method 1 replies the user's first language as a BCP 47 tag ("en-GB") and whether they chose 24-hour time. No Android permission is needed.

The Rust half (in your app crate, as a module or its own crate):

```rust
//! The Rust half of an app-local plugin on channel `com.example.notes.locale`. Its native
//! half is the Kotlin class `com.example.notes.LocalePlugin` in the app's own module.
//!
//! Method 1 ([`locale`]): no payload; replies `str tag, bool uses_24_hour`, where `tag`
//! is a BCP 47 language tag ("en-GB") of 1 to 64 ASCII letters, digits and hyphens.

use framebind_core::plugin::{CallHandle, Channel, Payload, PluginError, Reader};

/// The channel. The Kotlin `LocalePlugin.channel` is the same string and its
/// `maxMessage` the same limit; it is a plain channel, and the Kotlin
/// `sensitive` is false.
pub const CHANNEL: Channel = Channel::plain("com.example.notes.locale").max_message(128);

const LOCALE: u32 = 1;
const MAX_TAG_LEN: usize = 64;

/// What [`locale`] answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locale {
    /// The user's first language, as a BCP 47 tag ("en-GB").
    pub tag: String,
    /// Whether the user chose 24-hour time.
    pub uses_24_hour: bool,
}

/// Method 1: the user's language and clock setting. A reply that does not decode, or a
/// tag that is empty, too long or not plain ASCII, is [`PluginError::BadMessage`]. UI
/// thread, inside the runtime; the call belongs to the calling scope.
pub fn locale(on_reply: impl FnOnce(Result<Locale, PluginError>) + 'static) -> CallHandle {
    CHANNEL.call(LOCALE, Vec::new(), move |r| on_reply(r.and_then(|p| decode(&p))))
}

fn decode(payload: &Payload) -> Result<Locale, PluginError> {
    let mut r = Reader::new(payload);
    let tag = r.str().map_err(|_| PluginError::BadMessage)?;
    let uses_24_hour = r.bool().map_err(|_| PluginError::BadMessage)?;
    r.finish().map_err(|_| PluginError::BadMessage)?;
    let plain = tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if tag.is_empty() || tag.len() > MAX_TAG_LEN || !plain {
        return Err(PluginError::BadMessage);
    }
    Ok(Locale {
        tag: tag.to_owned(),
        uses_24_hour,
    })
}
```

A view that shows it, with pending, missing and failure states and a "Try again" button:

```rust
use framebind_core::plugin::PluginError;
use framebind_core::{
    Align, BuildCx, Direction, ElementId, LayoutStyle, LiveRegion, Role, Semantics, View, effect,
    memo, signal,
};
use framebind_widgets::{ButtonVariant, SPACE, button, text};

#[derive(Clone, Debug, PartialEq)]
enum State {
    Asking,
    Ready(Locale),
    /// The app was built without the plugin's native half.
    Missing,
    /// Anything else: worth another try.
    Failed,
}

impl State {
    fn line(&self) -> String {
        match self {
            State::Asking => "Language: asking…".to_owned(),
            State::Ready(l) => {
                let clock = if l.uses_24_hour { "24-hour" } else { "12-hour" };
                format!("Language: {}, {clock} clock", l.tag)
            }
            State::Missing => "Language: not available in this build".to_owned(),
            State::Failed => "Language: could not be read".to_owned(),
        }
    }
}

/// One line showing the user's language and clock, with "Try again" after a failure.
pub fn locale_line() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let state = signal(State::Asking);
        let attempt = signal(0_u32);
        // The call lives in the effect's run: a new attempt cancels the old call, and the
        // view going cancels the last one.
        effect(move || {
            attempt.get();
            state.set(State::Asking);
            let _call = locale(move |reply| {
                state.set(match reply {
                    Ok(l) => State::Ready(l),
                    Err(PluginError::Missing) => State::Missing,
                    Err(_) => State::Failed,
                });
            });
        });
        let line = text(move || state.with(State::line)).build(cx);
        cx.bind_semantics(line, move || Semantics {
            role: Role::Label,
            label: Some("Language".to_owned()),
            value: Some(state.with(State::line)),
            live: LiveRegion::Polite,
            ..Semantics::default()
        });
        let failed = memo(move || state.with(|s| *s == State::Failed));
        let retry = cx.element();
        cx.bind_children(retry, move |cx| {
            if !failed.get() {
                return Vec::new();
            }
            let b = button(|| "Try again".to_owned())
                .variant(ButtonVariant::Plain)
                .on_tap(move || attempt.update(|n| *n += 1))
                .build(cx);
            vec![b]
        });
        let root = cx.element();
        cx.set_children(root, &[line, retry]);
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

Why the call is made in an `effect` and not in the button's handler: the button is built inside `bind_children`, whose children are disposed when the state changes. A call made in that button's handler would belong to that disposed scope and be cancelled at once. The effect's run scope lives until the next attempt, which is the life the call needs.

The Kotlin half, `LocalePlugin.kt`, in your app's Kotlin module (for example `android/notes/src/main/java/com/example/notes/LocalePlugin.kt`). **Not compiled.** It is modelled line by line on `DemoPlugin.kt`; build it with `scripts/build-android.sh debug` before you rely on it.

```kotlin
package com.example.notes

import android.text.format.DateFormat
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The native half of the app's locale plugin, on channel `com.example.notes.locale`; its Rust
 * half documents the method. Everything runs on the main thread, so nothing needs locking.
 * The tag is checked here against the Rust side's limit, so a reply never fails its checks.
 */
class LocalePlugin : Plugin {
    override val channel = "com.example.notes.locale"
    override val runsOnMain = true
    override val maxMessage = 128
    override val sensitive = false

    private var host: PluginHost? = null

    override fun onAttach(host: PluginHost) {
        this.host = host
    }

    override fun onDetach() {
        host = null
    }

    override fun onCall(call: PluginCall) {
        when (call.method) {
            METHOD_LOCALE -> locale(call)
            else -> call.unknownMethod()
        }
    }

    private fun locale(call: PluginCall) {
        if (call.payload.isNotEmpty()) return call.badMessage()
        val activity = host?.activity ?: return call.error(1, "detached")
        val locales = activity.resources.configuration.locales
        if (locales.isEmpty) return call.error(2, "no locale")
        val tag = locales.get(0).toLanguageTag()
        if (tag.isEmpty() || tag.length > MAX_TAG_LEN) return call.error(3, "bad tag")
        val uses24Hour = DateFormat.is24HourFormat(activity)
        call.reply(MessageWriter().str(tag).bool(uses24Hour).finish())
    }

    private companion object {
        const val METHOD_LOCALE = 1
        const val MAX_TAG_LEN = 64
    }
}
```

### 7.4 Rules that apply

[writing-a-plugin.md §7](writing-a-plugin.md#7-security-rules): validate every message on both sides; never log payloads or anything decoded from them; error messages are fixed short texts; say on both sides that a channel carries secrets (`Channel::secret`, `sensitive = true`); least privilege; cap what you send. The limit and the sensitive flag must match on both sides, and a call whose flags differ is refused with `PluginError::BadMessage`, while nothing compares the limits at run time: write both in the doc comment of the Rust `CHANNEL`, as above. Threading: [writing-a-plugin.md §6](writing-a-plugin.md#6-threading-rules).

### 7.5 Test it without a device

The Rust half and the view, with `TestNative` ([writing-a-plugin.md §8](writing-a-plugin.md#8-testing-the-rust-half-with-testnative)):

```rust
use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::plugin::{Outgoing, PluginError, TestNative, Writer};
use framebind_core::{App, BuildCx, TextPainter};

fn bare_app() -> App {
    App::new(painter(), || |cx: &mut BuildCx| cx.element())
}

fn reply(tag: &str, h24: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.str(tag).bool(h24);
    w.finish()
}

type Seen = Rc<RefCell<Vec<Result<Locale, PluginError>>>>;

#[test]
fn locale_decodes_the_reply() {
    let mut app = bare_app();
    let native = TestNative::install(&mut app);
    native.answer(CHANNEL.name(), |method, payload| {
        assert_eq!((method, payload.len()), (1, 0));
        Ok(reply("en-GB", true))
    });
    let seen: Seen = Rc::default();
    let s = Rc::clone(&seen);
    app.update(|| locale(move |r| s.borrow_mut().push(r)));
    assert!(seen.borrow().is_empty(), "nothing before the delivery");
    app.deliver_plugin();
    assert_eq!(
        *seen.borrow(),
        [Ok(Locale { tag: "en-GB".to_owned(), uses_24_hour: true })]
    );
}

#[test]
fn a_bad_reply_is_a_bad_message() {
    let mut trailing = reply("en", false);
    trailing.push(0);
    let long = "a".repeat(65);
    let mut not_bool = reply("en", false);
    *not_bool.last_mut().unwrap() = 2;
    for bad in [
        reply("", true),
        reply(&long, true),
        reply("en GB", true),
        reply("é", true),
        trailing,
        not_bool,
        vec![1, 0, 0],
    ] {
        let mut app = bare_app();
        let native = TestNative::install(&mut app);
        native.answer(CHANNEL.name(), move |_, _| Ok(bad.clone()));
        let seen: Seen = Rc::default();
        let s = Rc::clone(&seen);
        app.update(|| locale(move |r| s.borrow_mut().push(r)));
        app.deliver_plugin();
        assert_eq!(*seen.borrow(), [Err(PluginError::BadMessage)]);
    }
}

#[test]
fn a_reply_over_the_limit_is_too_large() {
    let mut app = bare_app();
    let native = TestNative::install(&mut app);
    native.answer(CHANNEL.name(), |_, _| Ok(vec![0; 129]));
    let seen: Seen = Rc::default();
    let s = Rc::clone(&seen);
    app.update(|| locale(move |r| s.borrow_mut().push(r)));
    app.deliver_plugin();
    assert_eq!(*seen.borrow(), [Err(PluginError::TooLarge)]);
}

fn values(app: &mut App) -> Vec<String> {
    app.accessibility_tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Language"))
        .filter_map(|(_, n)| n.value().map(str::to_owned))
        .collect()
}

fn line_app() -> App {
    let mut app = App::new(painter(), locale_line);
    app.set_viewport(800, 1600, 2.0);
    app
}

/// The call made while the root was built: sent at `install`, before any answer is set.
fn the_held_call(native: &TestNative) -> u64 {
    let sent = native.take();
    let [Outgoing::Call { id, channel, .. }] = sent.as_slice() else {
        panic!("one call: {sent:?}")
    };
    assert_eq!(*channel, CHANNEL.name());
    *id
}

#[test]
fn the_line_shows_asking_then_the_answer() {
    let mut app = line_app();
    let native = TestNative::install(&mut app);
    let id = the_held_call(&native);
    app.frame(0);
    assert_eq!(values(&mut app), ["Language: asking…"]);
    assert!(app.plugin_bridge().reply(id, Ok(reply("de-DE", true))));
    app.frame(16_666_667);
    assert_eq!(values(&mut app), ["Language: de-DE, 24-hour clock"]);
}

#[test]
fn without_the_native_half_the_line_says_so() {
    let mut app = line_app();
    app.frame(0); // no native side: the first delivery answers `Missing`
    app.frame(16_666_667);
    assert_eq!(values(&mut app), ["Language: not available in this build"]);
}

#[test]
fn a_failure_offers_try_again_which_asks_once_more() {
    let mut app = line_app();
    let native = TestNative::install(&mut app);
    let id = the_held_call(&native);
    let failure = PluginError::Plugin { code: 1, message: "detached".to_owned() };
    assert!(app.plugin_bridge().reply(id, Err(failure)));
    app.frame(0);
    assert_eq!(values(&mut app), ["Language: could not be read"]);
    native.answer(CHANNEL.name(), |_, _| Ok(reply("fr", false)));
    let retry = app
        .accessibility_tree()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Try again"))
        .map(|(id, _)| *id)
        .expect("a Try again button");
    assert!(app.accessibility_action(accesskit::ActionRequest {
        action: accesskit::Action::Click,
        target_tree: accesskit::TreeId::ROOT,
        target_node: retry,
        data: None,
    }));
    app.frame(16_666_667);
    app.frame(33_333_334);
    assert_eq!(values(&mut app), ["Language: fr, 12-hour clock"]);
}

#[test]
fn the_call_is_cancelled_when_the_line_goes_before_the_answer() {
    use std::cell::Cell;
    use framebind_core::{Signal, View, signal};
    let shown: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let s = Rc::clone(&shown);
    let mut app = App::new(painter(), move || {
        let on = signal(true);
        s.set(Some(on));
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_children(e, move |cx| {
                if on.get() { vec![locale_line().build(cx)] } else { Vec::new() }
            });
            e
        }
    });
    let native = TestNative::install(&mut app);
    let id = the_held_call(&native);
    let on = shown.get().unwrap();
    app.update(|| on.set(false));
    assert_eq!(native.take(), [Outgoing::Cancel { id, channel: CHANNEL.name() }]);
    // A late answer is dropped: nothing runs, nothing panics.
    app.plugin_bridge().reply(id, Ok(reply("en", true)));
    app.frame(0);
}
```

The trap these tests handle: calls made while the root is built are held, and `TestNative::install` sends them before any `answer` can be set. `the_held_call` takes the call and the test replies by hand.

The Kotlin half is tested in JVM unit tests with `:host`'s test fixtures: `PluginTesting` builds and runs real `PluginCall`s, and `TestPluginHost` records what the plugin asks of the host ([writing-a-plugin.md §8](writing-a-plugin.md#8-testing-the-rust-half-with-testnative), [testing.md §12](testing.md#12-kotlin-unit-tests)). Work that needs the main looper or the platform (a `Handler` post, a system service) is checked on a device.

### 7.6 Register it with the host

The host attaches the plugins your activity lists, once, at start-up (`HostActivity.plugins`, `android/host/src/main/java/dev/framebind/host/HostActivity.kt`). In your activity (today the one app module's `MainActivity.kt`):

```kotlin
override val plugins = listOf(DemoPlugin(), LocalePlugin())
```

A Kotlin half that lives in the app module needs nothing else in Gradle. A Kotlin half in its own Gradle module is wired as in [writing-a-plugin.md §5.4](writing-a-plugin.md#54-register-both-halves) and section 13.2. Either way, these are changes to your app's build configuration: review them as such.

### 7.7 Wrapping an Android library from Maven, and its permissions

A vendor SDK (payments, analytics, a scanner) is a Maven library used by the Kotlin half. The Rust half stays the same shape: typed functions over the channel.

1. **Check it first.** A new Gradle dependency is a new third-party dependency. Look at its licence, its maintainer, the exact version, what data it sends and where.
2. **Put it in the Kotlin half's module**, pinned to an exact version: `implementation("com.vendor:sdk:1.2.3")` in that module's `dependencies`. Prefer a module of its own for the plugin over the app module, so the SDK is easy to find and remove.
3. **Repositories.** `android/settings.gradle.kts` allows only `google()` and `mavenCentral()` and refuses project-level repositories (`FAIL_ON_PROJECT_REPOS`). An SDK hosted elsewhere needs that file changed: a build-configuration change.
4. **Permissions.** A library's manifest is merged into the app's. The permissions the app may request are the `permission.<full name> = true` keys of its manifest file, `android/gallery/framebind-app.properties`. The Gradle plugin `dev.framebind.app` (in `android/build-logic`) registers `checkPermissions<Variant>` and `checkFinalManifest<Variant>` for each build variant, and each fails the build naming every permission the merged manifest requests that no key lists ([writing-a-plugin.md §3](writing-a-plugin.md#3-the-kotlin-side)). Today the file lists five: the two notification permissions of the Live Updates plugin (`POST_NOTIFICATIONS` and `POST_PROMOTED_NOTIFICATIONS`), `HIDE_OVERLAY_WINDOWS`, `INTERNET` for the HTTPS plugin and `ACCESS_NETWORK_STATE` for the connectivity plugin. Add only what the feature needs. Ask for a runtime permission at the moment it is needed, through `PluginHost.requestPermission`.
5. **Activities and results.** Use `PluginHost.activity` (main thread only, never after `onDetach`) and `PluginHost.startForResult(intent) { resultCode, data -> }`; request codes 0x7000 to 0xFFFF belong to the bridge. At most 36,864 permission requests and activity results are pending at once, all plugins together (`MAX_PENDING_REQUESTS`, one per code); past that, a permission request is answered at once with `false` and an activity result with `RESULT_CANCELED` and null data, and nothing is asked or started.
6. **Threads.** SDK callbacks may come on any thread: `PluginCall.reply` and `PluginHost.emit` are safe from any thread. Do not block the main thread. A `runsOnMain = false` plugin runs its calls on threads of its own, at most `Plugin.concurrency` at once, and its `onCancel`, `onListen` and `onUnlisten` on the bridge's one `plugin-control` thread, which every background plugin shares: return from those hooks promptly ([writing-a-plugin.md §6](writing-a-plugin.md#6-threading-rules)).
7. **Release builds shrink code** (`isMinifyEnabled = true` in `android/gallery/build.gradle.kts`). An SDK that uses reflection needs its keep rules; most ship them as consumer rules. Test a release build.
8. **Data.** Write down what the SDK sends off the device. An SDK that collects data is a new data flow: tell your users about it.

### 7.8 Mistakes that are easy to make

- Making a call in a handler of a button that is rebuilt (inside `bind_children`): it is cancelled at once. Make it in an effect or in the build, as above.
- Calling a plugin's `on_*` listener in a handler that runs on every tap: each call adds a listener.
- Showing `PluginError::Plugin { message }` to users: it is a fixed diagnostic text, not a user message.
- A `maxMessage` or `sensitive` that differs between the halves.
- Logging the payload "just while debugging".
- Forgetting the `Missing` state: an app built without the Kotlin half answers every call `Missing`.

### 7.9 Checklist

- [ ] Channel under your app's reverse-DNS name; limit and sensitive flag written in both halves.
- [ ] Every reply checked: lengths, ranges, UTF-8, trailing bytes.
- [ ] `TestNative` tests: success, each bad reply, too large, the held call, cancel when the view goes.
- [ ] The view shows pending, success, missing and failure.
- [ ] Kotlin validates the payload and never logs.
- [ ] Permissions and Maven dependencies approved; a `permission.*` key in `framebind-app.properties` for each permission.
- [ ] Checked on a device, or listed as not checked.

## 8. Pure logic and data: a Rust crate

### 8.1 When to choose it

For anything that does not draw and does not need the platform: parsing, JSON, a database, crypto, an HTTP client's logic, date maths, state helpers. It is ordinary Rust: a module in your app crate, a crate of your own, or a crate from crates.io (a new dependency needs a reason, an exact pinned version and a licence check with `cargo deny check`).

Keep the logic free of `framebind-*` types. Test it as plain Rust, then connect it to the UI in a thin layer: signals hold its results, handlers call it, effects react to it.

### 8.2 Worked example: counting words with a crate from the lock file

`unicode-segmentation` is already in the workspace (`Cargo.lock`, 1.13.3), so this adds no dependency. A note field with a live count under it:

```rust
use framebind_core::{BuildCx, EditBuffer, ElementId, View, signal};
use framebind_widgets::{ColorRole, SPACE, TypeRole, column, text, text_field};
use unicode_segmentation::UnicodeSegmentation;

/// Words and user-perceived characters in a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Words, by the Unicode word rules.
    pub words: usize,
    /// Extended grapheme clusters: what a reader counts as characters.
    pub characters: usize,
}

/// Plain Rust, no UI: test it like any function.
pub fn count(text: &str) -> Counts {
    Counts {
        words: text.unicode_words().count(),
        characters: text.graphemes(true).count(),
    }
}

/// A note field with a live "3 words, 14 characters" line under it.
pub fn note_with_counts() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        // Made in the build, so they live as long as the view.
        let note = signal(EditBuffer::new(""));
        let counts = signal(Counts::default());
        let field = text_field(note)
            .placeholder("Note")
            .multiline(3, Some(8))
            // A handler: call the crate, write the result into a signal.
            .on_change(move |t| counts.set(count(t)));
        let line = text(move || {
            let c = counts.get();
            format!("{} words, {} characters", c.words, c.characters)
        })
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted);
        column((field, line)).gap(SPACE.xs).build(cx)
    }
}

#[test]
fn count_counts_words_and_graphemes() {
    assert_eq!(count(""), Counts::default());
    assert_eq!(count("Hello, wörld! 👋🏽"), Counts { words: 2, characters: 15 });
}

#[test]
fn typing_updates_the_count_line() {
    let mut app = App::new(painter(), note_with_counts);
    app.set_viewport(800, 1600, 2.0);
    app.frame(0);
    assert!(key(&mut app, Key::Tab), "the field takes the focus");
    app.frame(FRAME_NS);
    for c in "two words".chars() {
        key(&mut app, Key::Char(c));
    }
    app.frame(2 * FRAME_NS);
    let labels: Vec<_> = app
        .accessibility_tree()
        .nodes
        .iter()
        .filter_map(|(_, n)| n.value().map(str::to_owned))
        .collect();
    assert!(labels.iter().any(|v| v == "2 words, 9 characters"), "{labels:?}");
}
```

The same shape works from a button: `button(..).on_tap(move || result.set(my_crate::compute(input.get_untracked())))`.

### 8.3 Slow work: what is supported today

The UI thread must stay free: a frame has about 8 ms on a 120 Hz phone. Anything that may take longer (a large parse, a key derivation, a database query, network) goes off the UI thread. What exists today, from the code:

| Way | Supported | How |
| --- | --- | --- |
| Slow platform work in the Kotlin half | Yes | `onCall` hands the work to a thread and calls `call.reply(..)` from there; the Rust callback runs on the UI thread. A `runsOnMain = false` plugin has its own threads (`Plugin.concurrency` of them), so a long `onCall` holds back only that plugin's later calls; use your own executor when its calls must not wait for each other. |
| Your own Rust thread calling a plugin | Yes | `CHANNEL.blocking()` (made on the UI thread) returns a `BlockingChannel` (`Send + Sync`); its `call(method, payload, timeout)` parks your thread. Never on the UI thread. |
| A job off the UI thread, its result back on it | Yes | `spawn(work, done)` runs `work` on a pool thread and `done(result)` on the UI thread. |
| Your own Rust thread returning results to the UI | Yes | `ui_channel(on_value)` (made on the UI thread) returns a `UiSender`; any thread sends through it, and `on_value` runs each value on the UI thread. |
| Touching a signal from another thread | No | Signals, scopes and elements are `!Send`: it does not compile. Send plain data through a `UiSender` and set the signal in `on_value`. |
| A wake of the UI thread from another thread | Yes, built in | A value sent while the app is at rest calls the host's wake hook, and the host runs a delivery, with or without a surface ([D-PLUGIN-13](../decisions.md#d-plugin-13)). Nothing polls. |
| An async runtime (`tokio`, `async-std`) | No | Not used by design ([D-REUSE-03](../decisions.md#d-reuse-03)): plain threads and bounded channels. |

Both ways are milestone 2.5 part C; their reference is [framebind-core §17](../reference/framebind-core.md#17-values-from-other-threads).

**One job: `spawn`.** `spawn(work, done)` runs `work` on one of the app's pool threads and `done` with its result on the UI thread, at the next delivery. It returns false when nothing was queued: 64 jobs already wait, no pool thread lives and the OS refuses to start one, it was called by code still running in a disposed scope, or the app is being dropped. Then neither closure runs, and both are dropped on the UI thread before `spawn` returns. A button that sums a range off the UI thread:

```rust
use framebind_core::{BuildCx, ElementId, View, signal, spawn};
use framebind_widgets::{button, column, text};

/// A button that sums 1 to 10,000,000 on a pool thread, and the result under it.
pub fn sum_button() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let sum = signal(None::<u64>);
        let refused = signal(false);
        let start = button("Sum").on_tap(move || {
            let queued = spawn(
                || (1..=10_000_000_u64).sum::<u64>(),
                move |total: u64| sum.set(Some(total)),
            );
            // False: nothing was queued, and nothing runs. Tap again later.
            refused.set(!queued);
        });
        let line = text(move || match (sum.get(), refused.get()) {
            (_, true) => "Busy: try again".to_owned(),
            (Some(total), false) => format!("Sum: {total}"),
            (None, false) => String::new(),
        });
        column((start, line)).build(cx)
    }
}
```

`done` belongs to the scope that owns what outlives the handler call (here the view's scope), so a later tap does not cancel it. When that scope ends first, `done` never runs and the result is dropped. Two jobs may run at once, so `spawn` promises no order between results: for results that must arrive in order, or for repeated work, use one worker thread.

**A long-lived worker: `ui_channel`.** `ui_channel(on_value)`, called on the UI thread, registers `on_value` as a receiver and returns a `UiSender`, which is `Send`, `Sync` and `Clone`. Any thread may keep it and send through it; each value runs in `on_value` on the UI thread at the next delivery, in the order one sender sent them. A worker that counts the words of each text it is given:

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

In the build: `let jobs = start_word_counter(count);`, then `text_field(note).on_change(move |t| { jobs.send(t.to_owned()).ok(); })`. `UiSendError` is `#[non_exhaustive]`, so a `match` on it needs a wildcard arm; `into_inner` takes the refused value back in that arm (a secret refused this way is the sender's to wipe). `back.is_closed()` tells a worker that waits on something else that its receiver is gone.

**Test it without a device.** A test sets a counting wake hook with `App::set_wake`, as a host sets its own, and sends from a thread it joins, so no timing is involved. With the test kit of section 3.4 (its `painter` and its imports, `Cell`, `Rc`, `App`, `BuildCx`, `Signal` and `signal` among them):

```rust
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use framebind_core::{UiSender, spawn, ui_channel};

/// A wake hook that counts its calls and sends `()` for each.
fn counting_hook(app: &mut App) -> (Arc<AtomicUsize>, mpsc::Receiver<()>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let (tx, woke) = mpsc::channel();
    let c = Arc::clone(&calls);
    app.set_wake(Arc::new(move || {
        c.fetch_add(1, Ordering::SeqCst);
        tx.send(()).ok(); // the test may have stopped listening
    }));
    (calls, woke)
}

#[test]
fn values_from_a_thread_wake_the_host_once_and_run_on_the_ui_thread() {
    type Made = (UiSender<u32>, Signal<Vec<u32>>);
    let made: Rc<RefCell<Option<Made>>> = Rc::default();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let seen = signal(Vec::new());
        let tx = ui_channel(move |v: u32| seen.update(|s| s.push(v)));
        *m.borrow_mut() = Some((tx, seen));
        |cx: &mut BuildCx| cx.element()
    });
    app.set_viewport(400, 800, 2.0);
    app.frame(0);
    let (calls, _woke) = counting_hook(&mut app);
    let (tx, seen) = made.borrow_mut().take().expect("built");
    // A thread of its own, joined before the test goes on.
    std::thread::spawn(move || (1..=3).for_each(|v| tx.send(v).expect("queued")))
        .join()
        .expect("the thread ends");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "three sends, one wake");
    assert!(app.update(|| seen.get_untracked()).is_empty(), "nothing runs before a delivery");
    assert!(app.deliver_plugin(), "the delivery ran the values");
    assert_eq!(app.update(|| seen.get_untracked()), [1, 2, 3]);
    assert_eq!(app.next_deadline_ns(), None, "nothing polls");
}

#[test]
fn a_spawned_job_runs_done_on_the_ui_thread() {
    let mut app = App::new(painter(), || |cx: &mut BuildCx| cx.element());
    app.set_viewport(400, 800, 2.0);
    app.frame(0);
    let (_calls, woke) = counting_hook(&mut app);
    let shown: Rc<Cell<Option<u64>>> = Rc::default();
    let s = shown.clone();
    let queued = app.update(move || spawn(|| (1..=10_u64).sum::<u64>(), move |n| s.set(Some(n))));
    assert!(queued);
    // The pool thread's send calls the hook; the timeout only stops a broken build hanging.
    woke.recv_timeout(Duration::from_secs(10)).expect("the result woke the host");
    assert!(app.deliver_plugin());
    assert_eq!(shown.get(), Some(55));
}
```

A hook is called at most once per delivery: by the first send since the last delivery that queues a value or is refused as `Full`. It carries no value. More patterns, and the pool's own test seam: [testing.md §8](testing.md#8-plugins).

**Limits of `ui_channel` and `spawn`:**

- **Bounds.** At most `UI_CHANNEL_CAPACITY` (256) values wait for one receiver between two deliveries, and 4,096 in one app's inbox for all its receivers together, `spawn` results included. A send past either bound gets `UiSendError::Full` with its value back; one to a receiver whose scope ended, or to an app that was dropped, gets `UiSendError::Closed` with its value back. Both counts drop to 0 at each delivery, so a `Full` value may be sent again after it.
- **The pool.** At most `SPAWN_THREADS` (2) jobs run at once and `SPAWN_QUEUE_CAPACITY` (64) wait; a `spawn` past that returns false. The threads (`framebind-spawn`) are made on demand, end after 30 s idle, and end with the app.
- **A full inbox loses a `spawn` result.** The results of `spawn` get no exemption from the 4,096 bound: if the inbox is full at the moment `work` ends, the result is dropped on the pool thread and `done` never runs.
- **Where values drop.** A value that nothing takes any more (its receiver's scope ended, or the app was dropped) drops once on the UI thread, unrun; a value that wipes itself in its `Drop` is wiped there. A refused send hands the value back to the sender, on the sender's thread. A `spawn` result the inbox refuses drops on the pool thread.
- **Panics.** A panic in `on_value` does not stop the other values of the delivery; `deliver_plugin` re-raises the first panic after everything ran. A panic in `work` is caught on the pool thread and re-raised by the delivery that would have run `done`, unless `done`'s scope ended first, the app is being dropped, or the inbox was full when `work` ended: then it is dropped with the result.
- **Secrets.** A value is moved, never copied, formatted or logged, but it waits in a box of its own, and each move of an inline value copies its bytes. Send a secret in a type that keeps its bytes on the heap and wipes them, such as `Zeroizing<Vec<u8>>`, so a move copies only a pointer. An inline array (`[u8; 32]`, inside `Zeroizing` too) leaves unwiped copies of its bytes behind.
- **One receiver per view, not per value.** What one run of `on_value` makes to last (a channel, an `after` timer, a plugin call) belongs to the receiver's scope until that scope ends, so one made per value piles up. Make channels when the view is built.

### 8.4 Mistakes and checklist

- Blocking the UI thread: a sync network call, a big parse, `BlockingChannel::call` on the UI thread (a debug assertion).
- Moving a `Signal` into a thread: it does not compile; send plain data back instead.
- A `Signal` or `Rc` in a value sent through a `UiSender` or returned by a `spawn` job: it does not compile (a value must be `Send`); send plain data.
- Making a `ui_channel` in each run of `on_value`, or in a handler that runs on every tap: each one lives until the view's scope ends. Make it when the view is built.
- Ignoring `spawn`'s `false`: nothing was queued and nothing runs.
- Polling a `std::sync::mpsc` receiver from a ticker, which draws frames while it waits: a `ui_channel` value asks the host for one delivery, and nothing runs while the work runs.
- Logging the data you parse: user text never goes to logs.
- Adding a crates.io dependency without asking: pick from `Cargo.lock` first.
- [ ] Logic tested as plain Rust. [ ] The UI layer tested through `App`. [ ] Nothing slow on the UI thread. [ ] New dependencies approved, pinned and passing `cargo deny check`.

## 9. Native Android views: not supported

Embedding a native Android view in a screen (a map, a WebView, a video player, an ad view) is **not supported**. It is roadmap item 4, "Embedded native views", planned (roadmap); it needs touch routing, accessibility and `FLAG_SECURE` designed first.

What an app can do today, with its limits:

| Instead | How | Limits |
| --- | --- | --- |
| Open a web page | `open_url(url)` of `framebind-core`, with no plugin | Leaves the app for the browser; Windows and Linux do not carry it out |
| Show a map, play a video, pay | A plugin that starts the vendor's or the system's full-screen activity with `PluginHost.startForResult`, and replies with the result | Full screen only; nothing of yours drawn over it; the user returns with Back |
| Share text | `share_text(text)` of `framebind-core`, with no plugin | Full-screen system sheet; Windows and Linux do not carry it out |
| Share a file | A plugin that starts `Intent.createChooser(..)` | Full-screen system sheet |
| A static map or chart | Draw it yourself on a canvas from data | No tiles, no gestures beyond what you build |

Never pass secrets in an intent's extras to another app.

## 10. Images

What exists today, from the code:

- **Pictures**: the `image(..)` widget shows an `Image` from an asset, bytes in the library, a file, bytes or pixels in memory, or the app's own loader ([building-an-app.md, "Images"](building-an-app.md#images)). Android, the iPhone and the Mac decode picture files with the platform's decoder. On Linux and Windows a decoder in Rust reads PNG, JPEG, WebP and the first frame of a GIF, and no HEIF or AVIF; pixels given to `Image::from_rgba` need no decoder.
- **Vector icons**: `IconData::new(name, view_box, paths, stroke)` takes SVG path data (`M L H V C S Q T A Z`) and draws it stroked (`Some(width)`) or filled (`None`), in one colour you pass. Draw it with `cx.icon(icon, size, color)` or `Painter::icon` on a canvas. It is a `const fn`, so icons are compiled-in constants; limits are 4,096 path commands and 64 KiB of path data per icon ([`framebind-text` reference](../reference/framebind-text.md#icondata)).
- **Colour emoji** in text draw in colour.

What an app does with vector art:

- Logos, illustrations and filled shapes: convert the SVG's paths to `IconData` constants. `illustration()` stacks up to 8 of them, each in its own colour.
- Avatars: `avatar(initials)`, which also takes a picture.

## 11. More than one platform

Framebind has hosts for Android, the iPhone, the Mac, Linux and Windows. Nothing is released, and [status](../status.md#platforms) lists what each one lacks. What that means for what you build:

- **Widgets, layouts, animations and Rust logic** are the same on every platform: they use only `framebind-core` and `framebind-widgets`.
- **A plugin has one Rust half for the app and a platform half for each system.** On Android the platform half is a Kotlin class (section 7). On Apple systems, Linux and Windows it is Rust, registered in the app's `app!` line; `plugins/https/apple` is the example. Every half reads and writes the same messages.
- So: keep the Rust half platform-neutral, document the wire format in the Rust crate, and keep each platform half thin. A call for a channel that has no half on a platform is answered "missing", so an app can say so.

## 12. Where app code lives and how it is wired

**An app made with `framebind create`** ([building-an-app.md §1](building-an-app.md#1-create-an-app)) is a Cargo workspace of its own: a views crate (your widgets, plugins' Rust halves, logic) and one small crate for each platform with one `app!` line. App-local extensions live in the views crate as modules, or in crates of their own beside it. The workspace names every Framebind crate at one exact version from crates.io, 0.1.0 being the first.

**An app on a checkout of the framework,** to use a change that is not released, depends on the framework's crates by path or git, pinned to a revision (section 13.2).

**What such an app takes.** An app in a folder of its own edits no framework file ([building-an-app.md §1.6](building-an-app.md#16-an-app-in-a-folder-of-its-own)).

1. Its own Cargo workspace (or two new members in `Cargo.toml`, for an app that lives in the framework's workspace): the views crate and the `cdylib`.
2. `framebind-app.properties` (copy the gallery's): `app.rust.crate` names your `cdylib`, and the other `app.*` keys name the application id, the Gradle root and module and the Cargo workspace. `scripts/build-android.sh --app <folder>` reads it; the script has no crate name of its own.
3. Its own Gradle root with an app module that applies `dev.framebind.app`: `settings.gradle.kts` (the build logic and `:host` from the framework's folder), `build.gradle.kts` (`:host`'s build folder moved into the app's root), the module's `build.gradle.kts`, its `AndroidManifest.xml` and a `MainActivity` that sets `nativeLibrary` and `plugins`. Adding a plugin edits this root's settings and module dependencies, the activity's `plugins` and the manifest's `plugin.*` lines (steps 3 and 4 of section 13.2).
4. `scripts/measure.sh` measures the gallery only.

Every file of these is the app's own, and they are the app's own.

## 13. Sharing what you built

The framework's plan is to build every missing capability, in the order of [`roadmap.md`](../roadmap.md) §4.7; most of them are not built. If you need one sooner, build it yourself; if your package meets the covering criteria of roadmap §2.1, the framework lists it (R-PKG-4) and stops planning its own, and if your package later falls behind, the item returns to the framework's list. This section says how to share a package, as far as the framework allows today.

### 13.1 What a shareable package is, by kind

| Kind | What it is | The model in this repository |
| --- | --- | --- |
| Widget package | An ordinary Rust library crate that depends only on `framebind-core` and `framebind-widgets`, with the dev-dependencies `framebind-text`, `framebind-render` and `accesskit` for tests, and its own test font with its licence | [`examples/widget-pack`](../../examples/widget-pack/) (crate `framebind-widget-pack-example`, font in `tests/fixtures/` with `OFL.txt`) |
| Plugin package | A Rust crate (the typed channel wrapper, depending on `framebind-core` only), an Android Gradle library module (the Kotlin half, depending on `:host`) and a Rust crate for the half of each other system it supports. The channel name, its message limit and its sensitive flag are stated in every half | [`plugins/demo`](../../plugins/demo/): `rust`, `android`, `apple` and `desktop` |
| Logic package | A plain Rust crate with no `framebind-*` dependency | None in this repository |

Start an app-local extension in this shape (its own crate, and its own Gradle module for a plugin's Kotlin half) and sharing it later is a move, not a rewrite.

### 13.2 How an app adds someone else's package today

For an app made with `framebind create`, `framebind add` adds the crate and, for a plugin that Framebind publishes, prints what else the app needs, and `framebind add --plugin <folder>` adds a plugin with a Kotlin half ([building-an-app.md §1](building-an-app.md#1-create-an-app)). The steps below are by hand, as an app on a checkout of the framework does them.

1. **The Rust crate.** Add it to the views crate's `[dependencies]` as a path or git dependency:

   ```toml
   [dependencies]
   framebind-core = { path = "../framebind-core" }
   framebind-widgets = { path = "../framebind-widgets" }
   star-rating = { git = "https://example.org/star-rating.git", rev = "<commit>" }
   ```

   A package depends on `framebind-core` and `framebind-widgets` by version from crates.io once 0.1.0 is published there, and by path or git before that. The package and the app must resolve **the same** `framebind-core` (the same path, or the same git URL and revision); two copies would be two different crates, and the package's widgets would not fit the app's views.
2. **A plugin's Kotlin half.** Include its Gradle module in the settings of the app's Gradle root (`android/settings.gradle.kts` for the gallery's), the way `:plugin-demo` is:

   ```kotlin
   include(":plugin-locale")
   project(":plugin-locale").projectDir = file("../path/to/locale/android")
   ```

   then depend on it from the app module (`android/gallery/build.gradle.kts` for the gallery): `implementation(project(":plugin-locale"))`. No Kotlin module is published on Maven. The HTTPS plugin's is set up for Maven Central ([writing-a-plugin.md §5.4](writing-a-plugin.md#54-register-both-halves), "A published plugin").
3. **Register it with the host, and in the manifest.** Add the plugin's class to the activity's `plugins` list (`MainActivity.kt` in `android/gallery`, read once by `HostActivity` at start-up), with its import, and its two lines to `framebind-app.properties`: `plugin.<crate>.module` and `plugin.<crate>.class`. The crate's `Cargo.toml` needs a `[package.metadata.framebind]` table (`kind`, `channel`, `sensitive`, `max-message`). The build fails when a plugin crate in the app's dependency tree has no entry, or an entry has no crate. With JUnit declared in the app module (`testImplementation("junit:junit:4.13.2")`), the unit tests compare the class's `channel`, `maxMessage` and `sensitive` with the crate's table ([writing-a-plugin.md §5.4](writing-a-plugin.md#54-register-both-halves)).
4. **Permissions.** Every permission the module's manifest requests is merged into the app's, and the build fails until each has a `permission.<full name> = true` key in `android/gallery/framebind-app.properties` (section 7.7). Add a permission only when a feature needs it.
5. **The build script.** If the package is the app crate's only change, `scripts/build-android.sh` needs nothing; it builds whatever the app's `cdylib` links.
6. **Check.** `cargo deny check` for the new crate's licence and sources (`deny.toml` has `unknown-git = "deny"`, so a git source must be added to its allowed list), the package's tests in your workspace, `scripts/build-android.sh debug`.

Steps 1 to 4 change your app's build configuration.

### 13.3 A checklist for a package others can trust

- [ ] **Only public API**: every name is in `docs/public-api/*.txt`; nothing copied from framework internals.
- [ ] **Widgets meet the [component contract](../component-contract.md)**, with a test per rule.
- [ ] **Plugins follow the [plugin rules](writing-a-plugin.md#7-security-rules)**: every message validated on both sides; no payload logged; limit and sensitive flag equal on both sides; only the permissions it needs, asked for when needed; a statement of what data it touches and whether anything leaves the device.
- [ ] **Tests that run without a device**: `cargo test` passes with its own test font.
- [ ] **Docs with one complete example**, and the wire format for a plugin.
- [ ] **A licence** (the framework is `MIT OR Apache-2.0`; a package compatible with it is easiest to use and to contribute back).
- [ ] **No app-specific names** in crate names, modules, types, channels or log lines.
- [ ] **The framework revision it was built and tested against**, stated in its README and pinned in its manifest.

### 13.4 Versions and stability, stated truthfully

- The first public release is 0.1.0, and every crate has that version. Decided on 2026-11-16 ([D-API-12](../decisions.md#d-api-12)): at the first public release, 0.1.0 on all five platforms ([D-OSS-21](../decisions.md#d-oss-21)), all framework crates share one version, starting at 0.1.0; from then on a patch version breaks no app, while before 1.0 a minor version may, and every break is listed in a changelog. When 1.0 comes is not decided.
- What that covers is stated once, in `framebind-core`'s crate doc, "What is promised" (`cargo doc -p framebind-core`). In short: every public name, apart from what only Framebind's own crates use. The doc of such an item says "outside the version promise", and the lists in `docs/public-api/` hold them in a part of their own: do not build on them.
- `docs/public-api/*.txt` records every public item of the published crates with its signature, and each crate's `public_api` test fails when one is added, removed, renamed or changed without its list ([D-API-04](../decisions.md#d-api-04)). What the lists do not see is in [testing.md §10](testing.md#10-the-recorded-public-api).
- So a package pins the framework revision it was tested against (a git `rev`), and moves forward on purpose, running its tests at each step.
- What the framework already does so packages keep working as it grows:
  - Structs that may grow are `#[non_exhaustive]` with a constructor (`ShadowStyle::new`, `IconData::new`, `KeyEvent::new`, `SpringConfig::new`, `Tween::new`, `PaintRect::new`), or are built from `Visual::default()` with builder methods ([D-API-03](../decisions.md#d-api-03)). A new field then breaks nobody.
  - Field-bag structs (`LayoutStyle`, `Semantics`, `Edges`, `Offsets`, `Modifiers`) are plain `Default` structs; code that builds them with `..Default::default()` keeps compiling when a field is added ([D-API-01](../decisions.md#d-api-01)). Code that lists every field breaks: that is why the rule exists.
  - Ten host-facing enums (`PlatformRequest`, `ImeEdit`, `InputKind`, `EnterAction`, `Capitalize`, `MenuAction`, `AccessibilityChange`, `FlingAxis`, `Haptic`, `AutofillHint`) stay exhaustive on purpose, so that each of our hosts must handle a new case ([D-API-02](../decisions.md#d-api-02)). A new variant may come in any 0.1.x release and is not counted as a break: an app makes these values and has no need to match on them all. If yours does match on one, leave a `_` arm for the rest.
  - Every other public enum of the five framework crates is `#[non_exhaustive]` (`PanPhase`, `Axis`, `ScrollStep`, `SwipeEdge`, `Role`, `ColorRole` and the rest), so a `match` on one needs a wildcard arm, and a new variant breaks nobody ([D-PROC-14](../decisions.md#d-proc-14)).

### 13.5 What is missing for a real package ecosystem

For the maintainer's roadmap. Each line says what an author does by hand today.

| Missing | Plan | By hand today |
| --- | --- | --- |
| Framework crates published under their final name | Roadmap items 6 (name and rename) and 7 | Depend by path or git, pinned to a revision |
| A package index or listing | Roadmap item 7 (a curated list in the README first) | Share a repository link |
| A command-line tool to create a package from a template | Proposed: [`roadmap.md`](../roadmap.md) R-PKG-3. `framebind create` makes an app for all five platforms, and `framebind add` adds a package to it ([Building an app](building-an-app.md#1-create-an-app)) | Copy `examples/widget-pack` or `plugins/demo` |
| Adding an app or a plugin without editing the framework's build script and Kotlin app module | Built (milestone 2.5 part A, [roadmap](../roadmap.md) R-PKG-2): `framebind-app.properties`, the Gradle plugin `dev.framebind.app`, `scripts/build-android.sh --app <folder>` | Nothing to edit in the framework; the app's own manifest, Cargo and Gradle files (sections 12 and 13.2) |
| A generator for both halves of a plugin's interface | Roadmap item 3 | Write the encoding twice and keep it in step |
| A check that the two halves' channel, limit and sensitive flag agree | Built: a generated unit test compares the companion constants `CHANNEL`, `MAX_MESSAGE_BYTES` and `SENSITIVE` of each plugin class with the crate's `[package.metadata.framebind]`, without building the plugin; the rest waits for the plugin generator (roadmap item 3) | The crate's own unit test ties its table to its `Channel` through the getters `name`, `is_sensitive` and `message_limit` |
| Embedded native views | Roadmap item 4 | Full-screen activities through a plugin (section 9) |
| Decoding HEIF and AVIF on Linux and Windows | Not in 0.1.0 ([D-RENDER-30](../decisions.md#d-render-30)) | A JPEG or WebP file, or `Image::from_rgba` with pixels the app decoded |
| Semantic versioning and a compatibility promise for the public API | Planned: one version from 0.1.0 with a changelog (D-API-12; roadmap R-PKG-6); when 1.0 comes is open | Pin a revision |

### 13.6 Contributing a package back into the framework

It makes sense when many apps need it, it fits the framework's scope (no app logic, no vendor lock-in), and the framework team agrees to maintain it. What it needs:

1. It meets the component contract (widgets) or the plugin rules (plugins), with the tests for each rule.
2. It moves into `framebind-widgets` (with a gallery page) or `plugins/<name>/` with channel `framebind.<name>`, renamed with no app names.
3. Every public item has a doc comment, and the `docs/public-api/*.txt` lists are regenerated and the diff reviewed ([testing.md §10](testing.md#10-the-recorded-public-api)).
4. The guides and the reference are updated, and the full check list in [`AGENTS.md`](../../AGENTS.md#verify-a-change-before-calling-it-done) passes.

## 14. Keeping an app-local extension easy to contribute back

From the first line: public API only; theme roles; the contract's tests; no app names in the code; its own crate (and Gradle module) as in 13.1; docs with the example and, for a plugin, the wire format. An extension written this way can be shared (13.2) or moved into the framework (13.6) without changes to its logic.

## 15. Asking for a framework change

Ask when the public API truly cannot do it: composition, a canvas, a plugin and an app crate have all been tried. Include:

1. **The use case**: what the user sees and does, and which app needs it.
2. **What you tried** and why each way fails (for example: "a widget cannot take a key while a text field inside it has the focus; `on_key` is not asked then").
3. **The smallest API that would allow it**: one function, field or variant, with its signature and doc comment, and which crate it belongs in.
4. **Why composition cannot do it**, in one sentence.
5. **The tests that would prove it** (contract rules, no frame at rest, the accessibility tree).
6. **The workaround you use meanwhile**, so others can use it too.

The maintainer records accepted requests in the review backlog or the roadmap.

## 16. Known limits today

Copied from the backlog's app-author gaps, with the workaround where one exists.

| Limit | Workaround |
| --- | --- |
| `TextField` has no helper text slot (its error slot is `TextField::error`) | A `text` in `ColorRole::OnSurfaceMuted` under it |
| `Flex` has no width, height, min or max options | Wrap it in an element with `bind_layout` |
| A sleeping ticker's callback is not given its own handle, and its step state must live in a `Cell` | An `Rc<Cell<Option<Ticker>>>` filled after `ticker` returns (the blinking dot in building-an-app §12) |
| Effects run only at a flush; a signal written outside `App::update` or a handler is seen at the next one | Write signals from handlers, effects or `App::update` in tests |
| Text is laid out left to right only: no bidirectional text (planned in tier 2, the start and end API before the first release: roadmap R-CORE-18) | None |
| A `virtual_list` of fixed rows does not clip a row's content to its row | Keep row content inside the row (`max_lines`), or size rows by their content with `.measured()` |
| `Transform` has a uniform scale and a translation, no rotation; a pan's distances and velocity are in screen dp under a scale (divide by `PanEvent::zoom` to move content by the finger) | Divide those distances by `PanEvent::zoom`; for a size that is not a scale, animate it through `bind_layout` (relayouts) |
| A running spring allocates every frame (`Clock::step` returns a `Vec`) | Accept it while it moves; it stops at rest. For steady stepped motion use a sleeping ticker with a `Cell` |

Found while writing this guide, for the maintainer's roadmap (not in the backlog when this guide was written):

| Limit | Workaround |
| --- | --- |
| Linux and Windows decode no HEIF and no AVIF ([D-RENDER-30](../decisions.md#d-render-30)) | A JPEG, PNG or WebP file, or vector `IconData` |
| No embedded native views (roadmap item 4) | Full-screen activities through a plugin |
| A plugin's channel name has no checked convention for app-local plugins | Use your app's reverse-DNS name; `framebind.*` is the framework's |
