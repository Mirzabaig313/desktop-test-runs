# The component contract

The rules every widget in `framebind-widgets` meets, and that a widget in another crate should meet too. Review checks them; each rule says how to check it. The public API of `framebind-core` and `framebind-widgets` is all a widget crate needs; anything it would need that is not public is a bug in the framework. Its tests add three dev-dependencies: `framebind-text` (a `Font` for the test's `TextPainter`), `framebind-render` (to compare the scene's colours) and `accesskit` (the accessibility tree).

## The rules

### 1. Theme roles, never raw values

A widget takes theme roles, never colours or sizes: a `ColorRole` for a colour, a `TypeRole` for a text style, the `SPACE` steps for gaps and paddings, the `RADIUS` steps for corners, and the theme's `levels.raised.shadow` for a raised surface. It resolves a role inside a binding from a `ThemeSource` (`let source = theme_source(cx);` while building, `source.get().colors.get(role)` in the binding), so a theme or look switch repaints it. Sizes that a look or density sets (control height, smallest target, a button's shape) come from `source.get().controls`, and a see-through surface from a `MaterialRole` (`Flex::material`). A fixed size that is part of the design, such as a 1 dp divider, is a named constant with a comment.

Two values the caller picks may be numbers: the size of an icon or spinner (`Icon::size(dp)`, `Spinner::size(dp)`; rule 4 still sets its touch target), and a text's weight (`Text::weight(500)`), which keeps the role's size and line height and the user's bold text.

**Check:** the builder methods take roles, and the code has no `Rgba(…)` and no bare dp numbers. In tests, compare the scene's instance colours with `default_theme(false).colors` and `default_theme(true).colors`. The scene stores colours linear and premultiplied, so convert with `framebind_render::color::to_linear_premul` (see `dark_theme_switch_changes_colors_without_rebuild`).

### 2. An accessibility role and label by default

A widget sets `Semantics` on its root with the right `Role` and a `label`, without the caller asking. Text inside it that the label already says is hidden (`Semantics { hidden: true, .. }`), and so is decoration. An icon or a canvas has no role of its own: give it `Role::Image` with a label when it means something, or hide it.

On Android, the value of a node that is neither a text label nor a text field is read as part of its name ("Password strength, Weak, 1 of 4"). A `Role::Label` is named by its value, so put the whole text there.

**Check:** build it in an `App` and find exactly one node with the role and label in `App::accessibility_tree()` (`button_is_labelled_once_and_clickable`).

### 3. It works with the keyboard

Anything tappable is reached with Tab and activates with Enter and Space: an element with `on_tap`, `on_tap_at` or `on_activate`, and not `disabled`, takes the focus. A widget that draws its own focus turns the default ring off (`Semantics::focus_ring`). Otherwise it gives the ring the look's tokens: `ColorRole::Focus`, `Controls::focus_ring_width` and `focus_ring_offset`, and, when `Controls::focus_ring_gap` is true, a gap in the colour of the surface under the widget. A row that touches its neighbours keeps the offset at 0. Where a fill may be the ring's colour, use a role that reaches 3:1 on that fill.

**A set of choices is one Tab stop** (segmented control, chip row, tab bar, sidebar rows): call `BuildCx::set_focus_group` on the container. Tab enters at the selected member or the checked radio, else at the first (the last when going backwards), and leaves in one step. Arrows move inside and stop at the ends.

**A control beside a dialog's page waits for the dialog.** A touch is aimed at what the last frame painted, so one made as a dialog opens can still reach a tab bar or sidebar beside the page. Such a control asks `BuildCx::behind_modal` in its tap and press handlers and then does nothing. The framework's widgets do this for a `dialog` (`rows_wait_while_a_dialog_shows`).

**Claimed keys.** A widget that takes keys beyond Tab, Enter and Space claims them with `BuildCx::on_key` on its focusable element, names them in its docs, and returns false for every other key. No claim is offered Tab, and none is asked while a text input has the focus. A claim on a hidden or disabled element, or one behind a modal, is passed over. A claimed key comes before the arrows move the focus.

**Rows and columns.** A container such as a grid takes arrows with `BuildCx::on_arrow_key`, not with a claim: it is asked only when an arrow is about to move the focus, so a slider or focus group in a child keeps its own keys. It answers with `move_focus`.

**A value a user raises or lowers** (slider, stepper, rating) uses `BuildCx::on_adjust` with `Role::Slider` and a `Semantics::range`. One handler then takes a screen reader's increment, decrement and set value, and the arrows, Home, End, Page Up and Page Down.

**`Semantics::disabled` does not stop a touch.** A disabled element leaves the focus order and takes no accessibility actions, but a tap still runs its `on_tap`. A disabled widget removes its tap handler, ignores it, or passes its enabled value to `BuildCx::bind_enabled`.

One exception: pull to refresh has no key, as on Android. A screen that needs one puts a refresh button beside it.

**Check:** send `Key::Tab`, then `Key::Enter` and `Key::Char(' ')` with `App::key_event`, and assert the tap ran (`enter_and_space_activate_a_focused_button`). Send each claimed key, then one the widget does not claim.

### 4. A touch target of at least the look's minimum

Anything tappable has a tap area of at least `Controls::min_target` on its short side, read from `theme_source(cx).get().controls` in a binding. The default look uses 48 dp at `Density::Touch` and 24 dp at `Density::Compact`. A theme cannot set less than 44 dp and 24 dp. A small visual keeps a box of that size around it with padding. A control may draw smaller than the target when it sets a hit outset that reaches it (`BuildCx::bind_hit_outset`), as `button`, `icon_button` and the text field do.

**Check:** `App::layout_of(id)` of the root at a viewport scale of 2, so the number is dp, against the token and not a literal, in both densities (`targets_meet_each_density_floor`).

### 5. Dark mode, font scale and bold text, with no rebuild

Theme, look, density, font scale and bold text reach a widget through its bindings, never through a rebuild. Read the theme through a `ThemeSource` inside bindings; text follows the font scale and bold setting by itself. A widget sized around text lets the text's height drive it: no fixed heights for text rows.

The same holds for the window's width when the content is the same at every width. A part with no room hides or shows over the rest, and the rest keeps its elements, so typed text, focus, scroll position and an open dialog stay. Build another child for another width only when the content differs.

**Check:** count the builds of the root closure, call `App::set_density(Density::Compact)`, `set_system_dark(true)`, `set_font_scale(2.0)` and `set_font_weight_adjustment(300)`, draw a frame after each, and assert the count stayed at 1 and the output changed (`density_switch_changes_controls_without_rebuild`).

### 6. Nothing allocated per frame at rest

A widget that is not changing draws a frame without touching the heap and asks for no frames. An animation asks for frames only while it runs and is painted. An animation that changes in steps sleeps between them (`Ticker::sleep`), as the spinner does at 8 steps a second; the progress bar's sweep is drawn at 32 a second. While `Env::power_saving` is true, an animation uses less (the sweep drops to 16) or stops, without changing its meaning.

**Check**, one of two ways:

- In a crate that forbids `unsafe`, pin each thing that could allocate over a run of frames: `live_reactive_nodes`, `measure_calls` and `layout_passes` of `framebind_core::testing::AppCounts`, and the scene's `instance_counts()` and `instance_capacities()` with the scene handed back by `App::recycle_scene`. At rest `App::frame` returns `None`, and a drawn frame's `wants_next` is false. See `a_steady_canvas_allocates_nothing_per_frame` in `crates/framebind-core/src/canvas/tests.rs`.
- For an exact count, use a counting global allocator: `a_steady_canvas_touches_the_heap_on_neither_thread` in `crates/framebind-android/src/host/tests/frames.rs`.

### 7. The one-secret rule

A widget that can hold a secret treats its text as secret when its kind or its buffer says so (`InputKind::holds_secret`), before it shows, copies, announces or hands on the text. It asks again each time, since a buffer can turn secret later.

- A masked secret is never copied. A revealed one copies as sensitive. A secret never reaches the accessibility tree as text, and is never cut.
- A field of a secret kind over a plain `EditBuffer` turns the buffer secret when it takes the keyboard and before each edit, so its bytes are wiped from then on. A buffer built with `EditBuffer::new_secret` is secret from the start.
- A `TextValue` is for labels: it is not wiped and it reaches the accessibility tree. A secret goes in a field whose kind holds a secret.
- Decrypted content goes through a sensitive text element: `Text::sensitive`, with a closure that reads the content where it is kept.
- A canvas or picture that shows a secret is marked with `BuildCx::mark_secret`, so no glass shows it.

**Check:** test a secret buffer under a plain kind and a plain buffer under a secret kind (`masked_secret_menu_has_no_copy`, `revealed_secret_copy_is_sensitive`, `crates/framebind-widgets/src/tests/fields/secret_buffer.rs`).

### 8. Unit tests and a gallery page

A widget has unit tests for these rules and its own behaviour, and is shown in the gallery (`crates/framebind-gallery`), listed in `navigate_to_each_page_and_back` and covered by `every_gallery_page_is_labelled`.

### 9. A native comparison

A widget has a twin built with the platform's own toolkit in `benchmarks/` and a recorded result against it: frame time, CPU, memory, battery, start-up and size, release build against release build. A measure that reads behind the twin is a defect to fix until it is level or ahead, unless an exception is accepted and recorded.

**Check:** the results file is under `benchmarks/results/`, the twin page exists, and no measure reads behind without a recorded exception.

### A widget under a mouse pointer

A tappable widget shows `ColorRole::Hover` while a mouse or trackpad pointer is over it, from one `BuildCx::on_hover_change` handler. Hover changes no meaning: no app state, no focus, nothing in the accessibility tree. The framework's widgets fade it over 120 ms, also with reduced motion, since it is a change of colour; showing it at once also meets the rule.

A press replaces it. A disabled widget shows none, and checks its enabled value itself, since the handler is called for a disabled element too. A widget with its own fill uses its hover role (`DangerHover`, `SwitchOffHover`, `FieldBorderHover`), or goes half way to the pressed fill. A chosen part whose fill is its state keeps that fill. A text field sets `Cursor::Text` (`BuildCx::set_cursor`); a button inside it and a disabled field show `Cursor::Default`.

**Check:** with `TestApp::hover` and `hover_end`: the colour shows after `settle`, is gone after the pointer leaves, gives way to the pressed colour, never shows when disabled, and a move inside the widget does no heap operation (`crates/framebind-widgets/src/tests/hover.rs`).

### Scroll widgets and scroll input

A widget that scrolls handles wheel and trackpad input with `BuildCx::on_scroll_input` along its axis, as well as a pan. On `AxisScroll::Begin { delta_dp }` it returns true when it can move that way, and so holds the trackpad scroll, and false at that edge, so the element around it gets the input. A `delta_dp` of 0 means no direction: take it if there is content to scroll. A wheel `Step` moves the content by its delta, clamped to the range.

**Check:** through `App::scroll_input`, a `Step` at an edge moves nothing, the handler returns false, and an outer scroller gets the input.

### The public surface is recorded

Every public item of a published crate is listed with its signature in `docs/public-api/<crate>.txt`, and the crate's `public_api` test fails when the list is stale. After a deliberate change, regenerate it and review the diff ([testing guide](guides/testing.md#10-the-recorded-public-api)):

```sh
UPDATE_PUBLIC_API=1 cargo test -p framebind-widgets --test public_api
```

- A public struct or enum that may grow is `#[non_exhaustive]`, with a constructor or starting value: `Visual::default()` and its methods, `TextStyle::new`.
- `LayoutStyle`, `Semantics`, `Edges`, `Offsets` and `Modifiers` are plain `Default` structs. Build them as `LayoutStyle { grow: 1.0, ..LayoutStyle::default() }`, never with every field listed and never destructured without `..`; a new field is then a minor change.
- Enums that a platform host must handle in full, such as `PlatformRequest` and `InputKind`, are exhaustive on purpose ([the list](architecture.md#public-enums)).

## How to write a widget

A worked example: a chip, a tag the user can turn on and off. It follows the pattern of the framework's widgets (see `crates/framebind-widgets/src/button.rs`). A whole crate written this way from outside the framework is [`examples/widget-pack`](../examples/widget-pack/src/lib.rs): a strength meter, a sparkline and a badge over the demo plugin, with tests, shown on the gallery's Widgets page.

**1. A builder struct and a constructor.** The struct holds what the caller gives, as closures where the value may change. The constructor takes what the widget cannot do without; each option is a chained method that takes a theme role or a closure.

For text, the framework's widgets take `impl Into<TextValue>`, so a caller writes `"Save"`, a `String` or a closure. Your widget can do the same: pass the value on to `text(..)`, or read it with `TextValue::get` or `TextValue::into_reader`. The chip takes `impl Fn() -> String`.

```rust
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, LayoutStyle, Role, Semantics, View,
    Visual, signal,
};
use framebind_widgets::{ColorRole, RADIUS, SPACE, TypeRole, theme_source};

/// A tag the user can turn on and off: see [`chip`].
pub struct Chip {
    label: Rc<dyn Fn() -> String>,
    color: ColorRole,
    selected: Rc<dyn Fn() -> bool>,
    on_tap: Option<Box<dyn FnMut()>>,
}

/// A chip named `label`, filled with `Primary` while selected.
pub fn chip(label: impl Fn() -> String + 'static) -> Chip {
    Chip {
        label: Rc::new(label),
        color: ColorRole::Primary,
        selected: Rc::new(|| false),
        on_tap: None,
    }
}

impl Chip {
    /// The fill while selected: a theme role, never a colour.
    pub fn color(mut self, role: ColorRole) -> Self {
        self.color = role;
        self
    }

    /// Whether the chip is on, following what `f` reads.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Rc::new(f);
        self
    }

    /// Called when the chip is tapped, clicked by a screen reader, or activated with Enter or
    /// Space. Without it the chip is disabled.
    pub fn on_tap(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(Box::new(f));
        self
    }
}
```

**2. The `View` impl.** `build` runs once. It makes the elements, then binds layout, look and meaning to closures that read signals; a later change reruns only what reads it. Resolve theme roles and sizes inside the closures.

```rust
impl View for Chip {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Chip { label, color, selected, on_tap } = self;
        let source = theme_source(cx);
        let pressed = signal(false);
        let hovered = signal(false);
        let disabled = on_tap.is_none();
        let root = cx.element();

        // The label: the type role becomes the text engine's style with `TypeStyle::text_style`.
        let (read, on) = (Rc::clone(&label), Rc::clone(&selected));
        let text = cx.text(
            move || read(),
            move || {
                let t = source.get();
                let ink = if on() { t.colors.on_primary } else { t.colors.on_surface };
                (t.type_scale.get(TypeRole::Label).text_style(), ink)
            },
        );
        cx.set_children(root, &[text]);

        // Layout: spacing from the SPACE steps, and the look's touch target (`controls.min_target`).
        cx.bind_layout(root, move || LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            padding: Edges { start: SPACE.m, end: SPACE.m, ..Edges::ZERO },
            min_height: Dimension::Dp(source.get().controls.min_target),
            ..LayoutStyle::default()
        });

        // Look: colours from roles, radius from RADIUS, the look's focus ring. The framework's own
        // widgets fade the hover colour in; this one shows it at once.
        let on = Rc::clone(&selected);
        cx.bind_visual(root, move || {
            let t = source.get();
            let (c, k) = (t.colors, t.controls);
            let fill = match (on(), pressed.get(), hovered.get() && !disabled) {
                (true, _, _) => c.get(color),
                (false, true, _) => c.surface_pressed,
                (false, false, true) => c.hover,
                (false, false, false) => c.surface,
            };
            Visual::default()
                .background(fill)
                .border((1.0, c.outline))
                .radii([RADIUS.full; 4])
                .focus_ring(c.focus)
                .focus_ring_width(k.focus_ring_width)
                .focus_ring_offset(k.focus_ring_offset)
                .focus_ring_gap(k.focus_ring_gap.then_some(c.surface))
        });

        // Input: a tap handler also makes the chip focusable with Tab and activated by
        // Enter and Space.
        cx.on_press_change(root, move |down| pressed.set(down));
        cx.on_hover_change(root, move |over| hovered.set(over));
        if let Some(f) = on_tap {
            cx.on_tap(root, f);
        }

        // Meaning: a button named by its label, selected or not; its text is not read twice.
        cx.bind_semantics(root, move || Semantics {
            role: Role::Button,
            label: Some(label()),
            selected: Some(selected()),
            disabled,
            ..Semantics::default()
        });
        cx.bind_semantics(text, || Semantics { hidden: true, ..Semantics::default() });
        root
    }
}
```

What a binding reads must live as long as its element: make signals in `build` or above it, not in a handler or an effect. A debug build checks this for semantics bindings and canvases.

State that belongs to one app and is found with no handle goes in `framebind_core::app_local`, keyed by a private type, as the snackbar host and the widget pack's device badge do. Other state goes in signals. Never use a thread-local: several `App`s can run on one thread.

**3. Tests.** Drive the widget through an `App` with a real font, at a viewport scale of 2 so layout numbers are dp. The root fills the viewport, so to measure the widget's own height, build it inside a column (`column((widget,))`).

```rust
#[test]
fn a_chip_is_a_labelled_button_of_48_dp_that_the_keyboard_can_use() {
    let id = Rc::new(Cell::new(None));
    let taps = Rc::new(Cell::new(0));
    let (slot, t) = (id.clone(), taps.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let e = chip(|| "Work".to_string()).on_tap(move || t.set(t.get() + 1)).build(cx);
            slot.set(Some(e));
            e
        }
    });
    app.set_viewport(400, 800, 2.0);
    app.frame(0).expect("frame");

    let frame = app.layout_of(id.get().expect("built")).expect("alive");
    assert!(frame.h >= 48.0, "dp, whatever the scale");

    let tree = app.accessibility_tree();
    let named = tree.nodes.iter().filter(|(_, n)| {
        n.role() == accesskit::Role::Button && n.label() == Some("Work")
    });
    assert_eq!(named.count(), 1, "one button named by its label");

    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    assert!(app.key_event(tab), "it takes the focus");
    assert!(app.key_event(KeyEvent::new(Key::Enter, Modifiers::default())));
    assert_eq!(taps.get(), 1);
}
```

`Rc`, `Cell`, `App`, `Key`, `KeyEvent` and `Modifiers` come from `std` and `framebind_core`. `painter()` makes a `TextPainter`: take `framebind_test::painter()`, which carries a Latin font, or load your own with `Font::from_bytes` ([Testing](guides/testing.md#2-where-tests-live)); `framebind-text` ships none. Add the test of rule 5, the check of rule 6 and a gallery page.

### Layout: wrapping rows

`row(...).wrap()`, or `FlexWrap::Wrap` in `LayoutStyle::wrap`, wraps children onto further lines. The `gap` separates lines too, and a line is as tall as its tallest child. Columns do not wrap.

- A wrapping row whose children fit on one line is laid out as the same row without wrap.
- Unlike CSS, a wrapping row with no width of its own, whose children fit the width offered but not its content width, stays on one line and fills the offered width.

A percentage child of a content-sized row is measured from its content, so text that wraps can need more height than its frame gives. Give such a row a width.

## How to write a custom-drawn widget

A chart, meter or spinner draws with a canvas: `BuildCx::canvas(style, paint)` makes an element whose `paint` callback draws through a `Painter`: `fill_rect`, `stroke_rect`, `line`, `polyline`, `shadow`, `text`, `measure_text`, `icon`, `image` and `with_clip`. An icon is an `IconData` (the bundled set is `framebind_widgets::icons`); `BuildCx::icon` makes an icon element of its own.

```rust
use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, PaintRect, Role, Semantics, Signal};
use framebind_widgets::{TypeRole, icons, theme_source};

/// A password-strength meter: four segments, `level` (0..=4) of them filled, with the
/// level's word centred under them. The caller passes every word a user sees or hears, so an
/// app in another language passes its own: `label` names the meter, `words[n]` is the word
/// for level `n` (`["Too weak", "Weak", "Fair", "Good", "Strong"]` in English).
pub fn strength_meter(
    cx: &mut BuildCx,
    level: Signal<u8>,
    label: &'static str,
    words: [&'static str; 5],
) -> ElementId {
    let source = theme_source(cx);
    let style = LayoutStyle {
        width: Dimension::Percent(100.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    };
    let meter = cx.canvas(style, move |p| {
        // Colours are final: resolve the theme here, so a theme switch repaints.
        let t = source.get();
        let n = level.get().min(4);
        let (w, _) = p.size();
        let gap = 4.0;
        let seg = (w - 3.0 * gap) / 4.0;
        for i in 0..4_u8 {
            let ink = if i < n { t.colors.primary } else { t.colors.outline };
            let x = f32::from(i) * (seg + gap);
            p.fill_rect(PaintRect::new(x, 0.0, seg, 6.0), [3.0; 4], ink);
        }
        let word = words[usize::from(n)];
        let style = t.type_scale.get(TypeRole::Caption).text_style();
        let (tw, _) = p.measure_text(word, &style);
        p.text(word, ((w - tw) / 2.0, 14.0), &style, t.colors.on_surface_muted);
        if n == 4 {
            let tick = PaintRect::new(w - 16.0, 14.0, 16.0, 16.0);
            p.icon(icons::CHECK, tick, t.colors.primary);
        }
    });
    cx.bind_semantics(meter, move || Semantics {
        role: Role::Image,
        label: Some(label.to_owned()),
        value: Some(words[usize::from(level.get().min(4))].to_owned()),
        ..Semantics::default()
    });
    meter
}
```

The canvas rules:

- **The callback only reads.** It runs inside the paint walk. It may read signals and memos, but must not create signals, memos, effects or scopes, register `on_cleanup` or set a signal; a debug build panics. Do that work in `build` or in a handler.
- **It repaints when what it read changes**, with no relayout or rebuild. A canvas that reads nothing paints only with frames that paint anyway.
- **Coordinates are dp, relative to the element's box.** `Painter::size()` is its size, and drawing is clipped to it.
- **Colours are final.** Resolve theme roles inside the callback, so the read is tracked and a theme switch repaints.
- **Centre labels with `measure_text`.** It returns the size a `text` call with the same text and style takes, font scale included.
- **Limits.** `MAX_POLYLINE_POINTS` (4,096) points per polyline and `MAX_PAINTER_TEXT_CHARS` (4,096) characters per `text` or `measure_text`; the rest are ignored. After `MAX_PAINTER_TEXTS` (256) text calls in one paint, further calls draw nothing, `measure_text` returns `(0.0, 0.0)` and the canvas raises one `CanvasTextsCut` warning. There is no arc or path primitive: draw a spinner as dots.
- **A steady repaint does no heap operation.** No `format!` or `Vec` in the callback on that path: use a fixed array, a `&'static str` per state, or a string made in `build`. Check it as in rule 6.
- **Accessibility.** Give a canvas `Role::Image` with a label, and a value if it has one, or hide it. A `Semantics` binding is not the paint callback, so `format!` is fine there.

### Announcements

`announce(text, Urgency)` asks a screen reader to speak a message without the user moving to anything. `Urgency::Polite` waits for the reader to finish; `Urgency::Assertive` cuts in, for an error that blocks the user.

- It is dropped while no accessibility service is active (`App::set_accessibility_active(false)`, the default) and while the app is in the background.
- The text is cut at 1,000 characters. At most four are kept: past that the oldest shown one goes first, then the oldest waiting one.
- The text is never logged, and the kept copy is wiped when it leaves the tree. Announce nothing secret: it is spoken aloud.

To assert one, call `app.set_accessibility_active(true)`, then read `AppCounts::of(&app).pending_announcements`, which counts those waiting for the next tree build. `App::accessibility_tree()` hands them over and the count returns to 0, so read the count first, or find the live label with that text in the tree.
