# The component contract

The rules every widget in `framebind-widgets` meets, and that a widget in another crate should meet too. Review checks them; each rule says how to check it. The rules come from the components design (spec §5.4). Everything below uses only the public API of `framebind-core` and `framebind-widgets`: a widget crate needs nothing else to build its widgets, and anything it would need that is not public is a bug in the framework. Its tests also use three dev-dependencies: `framebind-text` (a `Font` for the test's `TextPainter`), `framebind-render` (`to_linear_premul` and the scene's instances, to compare colours) and `accesskit` (the accessibility tree).

## The rules

### 1. Theme roles, never raw values

A widget takes theme roles, never colours or sizes: a `ColorRole` for a colour, a `TypeRole` for a text style, the `SPACE` steps for gaps and paddings, the `RADIUS` steps for corners, and the theme's `levels.raised.shadow` for a raised surface's shadow. It resolves a role inside a binding from a `ThemeSource` (`let source = theme_source(cx);` while building, `source.get().colors.get(role)` in the binding), which reads the installed look and the app's dark setting, density and display settings, so a theme or look switch repaints it. Sizes that a look or a density sets (the control height, the smallest target, a button's shape) come from `source.get().controls`, and a see-through surface from a `MaterialRole` (`Flex::material`). Fixed sizes that are part of the design (a 1 dp divider) are named constants with a comment. One exception: a glyph-like element's own size may be given in dp, as `Icon::size(dp)` and `Spinner::size(dp)` take it, since an icon or a spinner is drawn at the size the caller picks (its touch target, if it has one, still follows rule 4). Another: a text's weight, as `Text::weight(500)` takes it, is a design value the caller picks; the text keeps the role's size and line height, and the user's bold text still adds to it.

**How to check it:** in review, the widget's builder methods take roles, and the widget's code has no `Rgba(…)` and no bare dp numbers outside named constants. In tests, compare the scene's instance colours with `default_theme(false).colors` and `default_theme(true).colors`, the default look's tokens (as `dark_theme_switch_changes_colors_without_rebuild` in `crates/framebind-widgets/src/tests/mod.rs` does): the scene stores colours linear and premultiplied, so convert the theme's with `framebind_render::color::to_linear_premul` (`framebind-render` as a dev-dependency).

### 2. An accessibility role and label by default

A widget sets `Semantics` on its root with the right `Role` and a `label`, without the caller asking. Text inside it that the label already says is hidden (`Semantics { hidden: true, .. }`), so a screen reader reads it once. Decoration is hidden. An icon or a canvas has no role of its own: give it `Role::Image` with a label when it means something, or hide it. On Android a value on a node that is neither a text label nor a text field (an image, a progress bar) is read as part of its name: TalkBack hears the content description "label, value" ("Password strength, Weak, 1 of 4"), as the patched AccessKit adapter builds it (`vendor/accesskit_android/PATCHES.md`); a `Role::Label` is named by its value, so put the whole text in its value; a label that also has a name of its own (`Text::name`) is read as "name, value".

**How to check it:** build it in an `App`, take `App::accessibility_tree()` (an `accesskit::TreeUpdate`; add `accesskit` as a dev-dependency) and find exactly one node with the role and label (`button_is_labelled_once_and_clickable`). The gallery's `every_gallery_page_is_labelled` walks every page.

### 3. It works with the keyboard

Anything tappable is reachable with Tab and activates with Enter and Space: an element with `on_tap`, `on_tap_at` or `on_activate` (and not `disabled`) takes the focus, and Enter or Space on it runs its tap. A widget that shows its focus itself turns the default focus ring off (`Semantics::focus_ring`); otherwise it gives the ring the look's tokens: `ColorRole::Focus` (`Visual::focus_ring`), `Controls::focus_ring_width` and `focus_ring_offset` (`Visual::focus_ring_width`, `focus_ring_offset`), and, when `Controls::focus_ring_gap` is true, `Visual::focus_ring_gap` in the colour of the surface the widget sits on. A row that touches its neighbours keeps the offset at 0. A part whose fill may be the colour of the ring, such as a sidebar's selected row, gives its ring another role that reaches 3:1 on that fill.

**A set of choices is one Tab stop.** A widget whose parts are one control (a segmented control, a row of chips, a tab bar, a sidebar's rows) calls `BuildCx::set_focus_group` on its container: Tab enters at the member whose `Semantics::selected` is true, or at the `Role::Radio` whose `Semantics::toggled` is true (else the first), also when a scroller has it out of view, and leaves in one step, paging no scroller of its own, and the arrow keys move inside the group and stop at its ends. Enter and Space still choose the focused member. The accessibility tree is unchanged, so every member stays reachable for a service. Check it: Tab from the element before the group lands on the selected member, the next Tab leaves it, and an arrow at the last member moves nothing (`segmented`'s `the_segments_are_one_stop_entered_at_the_choice`, `radio_group`'s `the_group_is_one_stop_at_the_choice`).

**A control beside a dialog's page waits for the dialog.** A dialog covers the window, but a touch is aimed at what the last frame painted, so one made as the dialog opens can still reach a tab bar or a sidebar beside its page, which would take the page away from under it. Such a control asks in its tap and press handlers whether a dialog shows and holds it back (`held_by_dialog` in `framebind-widgets`, over `BuildCx::behind_modal`), and then does nothing. Only a `dialog` counts: a modal element of an app's own holds no tab, row or button, so a control beside one asks `BuildCx::behind_modal` itself. Check it: with a dialog open in the page a tap changes nothing and shows no press, the same control inside the dialog works, and so does one beside a page that covers the dialog's (`rows_wait_while_a_dialog_shows`, `sidebar_inside_a_dialog_works`, `dialog_of_a_covered_page_holds_nothing`).

**Keys a widget claims.** A widget that takes keys beyond Tab, Enter and Space (a slider's arrows, a picker's Page Up and Page Down) claims them with `BuildCx::on_key` on its focusable element, says in its docs which keys it takes, and returns false for every other key, so the focus moves, Enter and Space, and shortcuts go on. It leaves Tab alone: no claim is ever offered Tab. A claim runs after the focused field's own keys and before the arrows move the focus, so a claimed arrow inside a focus group moves nothing. A claim on a disabled element, or one whose `bind_enabled` value reads false, is passed over. Check it: focus the widget, send each claimed key and see it act, then send a key it does not claim and see the focus move as before.

**One exception: pull to refresh has no key.** `refresh` on a scroll view or a list is reached without its gesture through the accessibility action alone, as on Android, where neither Compose's `PullToRefreshBox` nor a list offers a key (the maintainer, 2026-12-12). A screen that expects a keyboard gets a refresh button beside it, as the gallery's Pull to refresh screen has.

**Children in rows and columns.** A container such as a grid takes the arrows with `BuildCx::on_arrow_key`, not with a claim: it is asked only when an arrow is about to move the focus, so a slider or a focus group in a child keeps its own. It answers with `move_focus`, and says true only for a key it took. Check it: each arrow inside, at each edge, and with a slider in a child (`arrows_go_by_row_and_column`, `arrows_leave_the_grid_at_its_edges`, `controls_in_a_cell_keep_their_arrows`).

**A value a user raises or lowers.** A slider, a stepper or a rating uses `BuildCx::on_adjust` with `Role::Slider` and a `Semantics::range`, not a claim of the arrows and two extra accessibility actions: one handler then takes a screen reader's increment, decrement and set value, and the arrows, Home, End, Page Up and Page Down while it has the focus (after any claim, before the arrows move the focus). The widget picks its own step and keeps `range` and `value` following the value. Check it: an Increment, a Decrement and a SetValue past the range through `App::accessibility_action` (the last arrives clamped), and each key with the focus on it.

**`Semantics::disabled` does not stop a touch.** A disabled element leaves the focus order and takes no accessibility actions, but a pointer tap still runs its `on_tap`: a disabled widget removes its tap handler (as the chip below does) or ignores it while disabled.

A widget that can be disabled passes its enabled value to `BuildCx::bind_enabled`, or drops its handlers itself.

**How to check it:** `App::key_event(KeyEvent::new(Key::Tab, Modifiers::default()))`, then the same with `Key::Enter` and `Key::Char(' ')`, and assert the tap ran (`enter_and_space_activate_a_focused_button`, `tab_cycles_through_buttons_and_fields`).

### 4. A touch target of at least the look's minimum

Anything tappable has a tap area of at least `Controls::min_target` on its short side, read from `theme_source(cx).get().controls` inside a binding. A look sets the token, and the floor holds by construction: the app's `ThemeSource`, and a `theme_override`'s, raises a `min_target` under 44 dp at `Density::Touch` or under 24 dp at `Density::Compact`, or one that is not finite, to that floor. The default look uses 48 dp and 24 dp. A small visual (a 24 dp icon) keeps a box of that size around it with padding. A control may draw smaller than the target (a button at `Controls::control_height`, Apple's 34.5 dp in a 44 dp target) when it sets a hit outset that reaches the target (`BuildCx::bind_hit_outset`); `button`, `icon_button` and the text field do.

**How to check it:** `App::layout_of(id)` of the widget's root, at a viewport scale of 2, so the number is dp and not pixels, against the token and not a literal, in both densities (`targets_meet_each_density_floor`; `a_look_cannot_set_a_target_under_the_floor` is the floor itself, `the_target_floor_holds_under_an_override` the same under an override; `button_min_height_48dp` is the `Touch` value).

### 5. Dark mode, font scale and bold text, with no rebuild

Theme, look, density (`Env::density`: the control heights and targets come from the look's `Controls`), font scale and bold text reach a widget through its bindings, never through a rebuild: read the theme through a `ThemeSource` (or `Env.dark`) inside bindings; text follows the font scale and the bold-text setting by itself. A widget sized in dp around text lets the text's height drive it (no fixed heights for text rows).

The same holds for the window's width where the content is the same at every width: a part that has no room hides, can be shown over the rest when asked, and the rest keeps its elements, so typed text, the focus, the scroll position and an open dialog stay (decided 2026-12-17; `sidebar`'s pane, `narrow_window_hides_the_pane_and_builds_nothing`). Building another child for another width is for content that differs by width, and drops the old child's state.

**How to check it:** count the builds of the root closure, then `App::set_density(Density::Compact)` (`density_switch_changes_controls_without_rebuild`), `App::set_system_dark(true)`, `App::set_font_scale(2.0)` and `App::set_font_weight_adjustment(300)` (the platform's bold-text setting), draw a frame after each, and assert the build count stayed at 1 and the output changed (`dark_theme_switch_changes_colors_without_rebuild`). The gallery's `pages_buttons_wrap_inside_their_card_at_font_scale_2` checks a page at font scale 2.

### 6. Nothing allocated per frame at rest

A widget that is not changing draws a frame without touching the heap, and asks for no frames at all. An animation asks for frames only while it runs and only while it is painted, and its frames allocate nothing beyond its own state. An animation that changes in steps asks for frames at its step rate, not the display's: its ticker sleeps between steps (`Ticker::sleep`), as the spinner's does (8 a second). Motion that looks continuous may be drawn in even steps at a capped rate for the battery, as the progress bar's sweep is (32 a second, so its steps fall on the spinner's). While `Env::power_saving` is true (the battery saver, or a low-memory device), an animation should use less: a lower step rate (the sweep's 16), or none, never a change of meaning.

**How to check it:** two ways.
- In a crate that forbids `unsafe` (all the framework's widget crates), pin each step that could allocate over a run of frames: `AppCounts::of(&app).live_reactive_nodes` (no reactive node made), `AppCounts::measure_calls` and `AppCounts::layout_passes` (nothing measured or laid out again; `AppCounts` is `framebind_core::testing::AppCounts`), and the scene's `instance_counts()` and `instance_capacities()` (each `[shadows, quads, pictures, lines, glyphs, color_glyphs]`) with the scene handed back by `App::recycle_scene` (the same scene in the same room). That is `a_steady_canvas_allocates_nothing_per_frame` in `crates/framebind-core/src/canvas/tests.rs`. At rest, `App::frame` returns `None`, and a drawn frame's `wants_next` is false.
- For an exact count, a host test with a counting global allocator: `a_steady_canvas_touches_the_heap_on_neither_thread` in `crates/framebind-android/src/host/mod.rs` counts the UI thread's heap operations over 120 steady frames (with `test_support::heap`) and asserts 0.

### 7. The one-secret rule

A widget that can hold a secret treats its text as a secret when either its kind or its buffer says so, the rule `kind.holds_secret(buffer.is_secret())` states (`InputKind::holds_secret`), before it shows, copies, announces or hands on that text. The framework's text field asks both when it is built, so any field over a secret buffer is a password field, with the mask, the eye and the secret kind; it asks the buffer again each time it shows, selects or copies the text, so one that turns secret later is masked too. A masked secret never copies; a revealed one copies as sensitive; a secret never reaches the accessibility tree as text. A field of a secret kind over a plain buffer: the framework turns the app's plain buffer secret (`EditBuffer::make_secret`) when the field takes the keyboard, before each edit and menu action, and before a one-line secret field collapses a line break in it, so the bytes are wiped from then on (an app that builds the buffer with `EditBuffer::new_secret` has it from the start). A field of a secret kind never cuts: `clipboard_cut` over its plain buffer is withdrawn. A `TextValue` never carries text that `InputKind::holds_secret` or `TextStyle::sensitive` would cover: it is for labels, it is not wiped on drop and it reaches the accessibility tree. A secret goes in a field whose kind holds a secret, and decrypted content goes through a sensitive text element: `Text::sensitive`, given a closure that reads the content where it is kept (a fixed text is not wiped). What shows a secret and is no text, such as a canvas or a picture, is marked with `BuildCx::mark_secret`, so no glass shows it.

**How to check it:** tests over a secret buffer under a plain kind and a plain buffer under a secret kind (`secret_field_over_a_plain_buffer_hides_its_text_from_the_keyboard`, `masked_secret_menu_has_no_copy`, `revealed_secret_copy_is_sensitive`, and the tests of `fields/secret_buffer.rs`).

### 8. Unit tests and a gallery page

Each widget has unit tests for the rules above and its own behaviour, and is shown in the gallery (`crates/framebind-gallery`).

**How to check it:** the widget's tests in its crate; the gallery page is listed in `navigate_to_each_page_and_back` and `every_gallery_page_is_labelled`.

### The public surface is recorded

Every public item of a published crate (types, functions, constants, fields, variants, methods and `pub use` re-exports) is listed with its signature in `docs/public-api/<crate>.txt`; the `framebind-layout`, `framebind-text` and `framebind-render` lists hold the fields, variants and methods of the types `framebind-core` re-exports (`LayoutStyle`, `TextStyle`, `EditBuffer`, `Scene`, `IconData`, …). The `public_api` test of each crate fails when an item is added, removed, renamed or changed, so a change to the API is a deliberate one. After a deliberate change, regenerate the crate's list and review its diff ([testing guide, section 10](guides/testing.md#10-the-recorded-public-api)):

```sh
UPDATE_PUBLIC_API=1 cargo test -p framebind-widgets --test public_api
```

Public structs and enums that may grow are `#[non_exhaustive]`, with a constructor or a starting value: build a `Visual` from `Visual::default()` and its builder methods, a `TextStyle` with `TextStyle::new`, a `ShadowStyle`, `EditColors`, `InputConfig` or `IconData` with its `new` (a `const fn`), and change the fields of a `default_theme(dark)` (the theme tokens cannot be built from scratch).

Two decisions (2026-11-14):
- **Field-bag structs use struct-update syntax.** `LayoutStyle`, `Semantics`, `Edges`, `Offsets` and `Modifiers` stay plain `Default` structs, not `#[non_exhaustive]`: build them from their default, `LayoutStyle { grow: 1.0, ..LayoutStyle::default() }`, never with every field listed and never destructured without `..`. That is the rule; adding a field to one of them is a minor change for callers that follow it.
- **Host-facing enums stay exhaustive.** `PlatformRequest`, `ImeEdit`, `InputKind`, `EnterAction`, `Capitalize`, `MenuAction` and `AccessibilityChange` are matched by the platform host, which must handle every case: a new request or edit then fails to compile in each host until it is handled, on purpose.

### 9. A native comparison

Every widget has a native twin (the same widget built with the platform's own views, in `benchmarks/`) and a recorded benchmark against it: frame time, CPU, memory, battery, start-up and size, release build against release build (D-TEST-09, roadmap R-DX-7).

A measure that reads "behind" the native twin is a defect to fix, not a note: optimise until it reads level or ahead, or the maintainer accepts a recorded exception (D-TEST-09).

**How to check it:** the widget's results file exists under `benchmarks/results/`, the twin page is in the native app, and no measure in the file reads "behind" without a recorded exception.

### A widget under a mouse pointer

A widget that can be tapped shows `ColorRole::Hover` while a mouse or trackpad pointer is over it, from one `BuildCx::on_hover_change` handler, and the hover changes no meaning: it writes no state of the app, moves no focus, and is not in the accessibility tree. The framework's widgets fade it in and out over 120 ms, ease-out, with reduced motion too, since it is a change of colour; a widget that shows it at once meets the rule too. A press replaces it. A disabled widget shows none: the core calls the handler of a disabled element too, so the widget checks its enabled value itself. A widget with a fill of its own uses the role its look has for it (`DangerHover`, `SwitchOffHover`, `FieldBorderHover`), or goes half way to its pressed fill where there is none. A chosen part whose fill is its state keeps that fill. A text field sets `Cursor::Text` (`BuildCx::set_cursor`), and a button inside it, and a disabled field, show `Cursor::Default`. A touch is never a hover, so no widget checks the density.

**How to check it:** with `TestApp::hover` and `TestApp::hover_end`: the hover colour is drawn after `settle`, gone after the pointer leaves, replaced by the pressed colour while the mouse button is down, and never drawn while the widget is disabled; a pointer move inside the widget makes 0 heap operations, and the app is at rest once the fill is (`crates/framebind-widgets/src/tests/hover.rs`).

### Scroll widgets and scroll input

A widget that scrolls its content handles scroll input ([`reference/framebind-core.md`](reference/framebind-core.md), "Scroll input") as well as a pan, with `BuildCx::on_scroll_input` along its axis, so a mouse wheel and a trackpad move it as a drag does. Its handler returns true on `AxisScroll::Begin { delta_dp }` when it can move the way `delta_dp` goes (so it holds the trackpad scroll), and false at the edge that move points at, so the element around it gets the input (scroll chaining). A `delta_dp` of 0 means no direction (the begin had no move, or no handler took it with its move and the core offers it once more to the handlers along the axis, outermost first, moving inwards until one takes it): the widget takes it when it has content to scroll. A wheel `Step` moves the content by its delta, clamped to the range. Scroll input is not a pointer event, so a scroll widget never needs a tap or press handler for it.

**How to check it:** through `App::scroll_input`, a `Step` at an edge moves nothing and the handler returns false, and an outer scroller gets the input.

## How to write a widget

A worked example: a chip, a tag the user can turn on and off. The pattern is the one every widget in `framebind-widgets` follows (see `crates/framebind-widgets/src/button.rs`).

A whole crate written this way from outside the framework is [`examples/widget-pack`](../examples/widget-pack/src/lib.rs) (`framebind-widget-pack-example`): a custom-drawn strength meter, a sparkline and a badge that wraps the demo plugin, with the tests for each rule, using only the public API of `framebind-core`, `framebind-widgets` and `framebind-plugin-demo` and the three dev-dependencies above. The gallery shows them on its Widgets page ("From an outside crate").

**1. A builder struct and a constructor.** The struct holds what the caller gives, as closures where the value may change (they are read inside bindings, so a change repaints). The constructor takes what the widget cannot do without; every option is a chained method that takes a theme role or a closure.

Text arguments: the framework's own widgets take `impl Into<TextValue>`, so a caller writes `"Save"`, a `String` or a closure ([`reference/framebind-widgets.md`](reference/framebind-widgets.md), `TextValue`). A widget outside `framebind-widgets` can take `impl Into<TextValue>` too: it passes the value on to `text(..)`, or reads it with `TextValue::get` (the current text) or `TextValue::into_reader` (a closure to hand on to a binding, such as an accessibility label). The chip below takes `impl Fn() -> String`, which works as well.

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

**2. The `View` impl.** `build` runs once. It makes the elements, then binds their layout, look and meaning to closures that read signals; later changes reach only the closures that read them. Resolve theme roles and sizes inside the closures, from a `ThemeSource`, so a theme, look or density switch repaints without a rebuild.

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

What a binding reads must live as long as its element: make signals in the widget's `build` (or above it), not inside a handler or an effect run. A debug build checks this for semantics bindings and canvases.

State that belongs to one app and that code must find with no handle (a registry a free function such as `show_snackbar` walks, a value every copy of a widget shares) goes in `framebind_core::app_local`, keyed by a private type of the widget's crate; other state goes in the widget's signals. Never in a thread-local: tests, Android activities and desktop windows run several `App`s on one thread, and a thread-local reaches the other app's state. The snackbar host (`snackbar.rs`: `SnackbarHosts`) and the widget pack's device badge (`badge.rs`: `KnownModel`) do this.

**3. Tests.** Drive the widget through an `App` with a real font (the dev-dependencies are `framebind-text` for `Font` and `accesskit` for the tree), at a viewport scale of 2 so layout numbers are dp. The app's root fills the viewport, so a widget built as the root is as big as the screen: to measure the widget's own height, build it inside a column (`column((widget,))`) and read its element's layout:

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

(`Rc`, `Cell`, `App`, `Key`, `KeyEvent` and `Modifiers` come from `std` and `framebind_core`; `painter()` makes a `TextPainter` from a font the test brings: `framebind-text` ships no font, so a widget crate keeps its own TTF (with its licence) among its test fixtures and loads it with `Font::from_bytes`, as `examples/widget-pack/tests/fixtures/` does, or takes `framebind_test::painter()`, which carries a Latin font: [testing.md](guides/testing.md#2-where-tests-live).) Add the theme, font-scale and bold-text test from rule 5, the allocation check from rule 6, and a gallery page.

### Layout: wrapping rows

A row may wrap its children onto further lines (`row(...).wrap()`, or `LayoutStyle::wrap` with `FlexWrap::Wrap`): chips and tags use it. Lines fill in order, the `gap` separates lines too, and each line is as tall as its tallest child. Columns do not wrap. Two rules to know:

- A wrapping row whose children fit on one line is laid out exactly as the same row without wrap.
- A deliberate difference from CSS: a wrapping row with no width of its own (sized to its content) whose children fit at the width offered to it, but not at its content width, stays on one line and fills the offered width. CSS would wrap it at its content width. The rule keeps the measuring pass and the layout pass in agreement.

A child sized as a percentage of a content-sized row is measured from its content, so text at, say, 25 % that wraps can need more height than its frame gives it; give such a row a width.

## How to write a custom-drawn widget

A chart, a meter or a spinner draws its own content with a canvas: `BuildCx::canvas(style, paint)` makes an element whose `paint` callback draws through a `Painter`: `fill_rect`, `stroke_rect`, `line`, `polyline`, `shadow`, `text`, `measure_text`, `icon` and `with_clip`. An icon is an `IconData` (the bundled Lucide set is `framebind_widgets::icons`, such as `icons::CHECK`); `BuildCx::icon(icon, size, color)` makes an icon element of its own, and `Painter::icon` draws one inside a canvas.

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

The canvas rules, each one learnt the hard way:

- **The callback only reads.** It runs inside the paint walk, so it may read signals and memos but must not create signals, memos, effects or scopes, register cleanups (`on_cleanup`) or set a signal. A debug build panics if it does. Do that work in `build`, or in a handler, and let the callback read the result.
- **It repaints when what it read changes.** Every signal or memo the callback reads is tracked, as a binding's reads are; a change to one asks for a repaint (never a relayout, a rebuild or an accessibility update). A canvas that reads nothing paints only with frames that paint anyway. What it reads must live as long as the canvas (a debug build checks).
- **Coordinates are dp, relative to the element's box.** `(0, 0)` is the canvas's top-left; `Painter::size()` is its width and height in dp. What it draws is clipped to its box.
- **Colours are final.** The painter draws the `Rgba` it is given: resolve theme roles inside the callback (`source.get()`, with `source` from `theme_source(cx)`), so the read is tracked and a theme or look switch repaints.
- **Centre labels with `measure_text`.** It returns the width and height a `text` call with the same text and style would take (the user's font scale included); a measure followed by the draw shares one layout.
- **Limits.** At most `MAX_POLYLINE_POINTS` (4,096) points per polyline and `MAX_PAINTER_TEXT_CHARS` (4,096) characters per `text` or `measure_text`; the rest are ignored. At most `MAX_PAINTER_TEXTS` (256) `text` and `measure_text` calls per paint keep a layout: a later call in the same paint draws nothing, `measure_text` returns `(0.0, 0.0)`, and the canvas raises one `CanvasTextsCut` warning. There is no arc or path primitive (R-CORE-13): draw a spinner as dots.
- **A steady frame does zero heap operations.** A canvas repainted with nothing changed must not allocate: no `format!` or `Vec` in the callback on the steady path (a fixed array of points, a `&'static str` per state as above, or a string built in `build` and read). Check it with rule 6: the step-pinning test in `crates/framebind-core/src/canvas/tests.rs`, or the heap-counting host test `a_steady_canvas_touches_the_heap_on_neither_thread` in `crates/framebind-android/src/host/mod.rs`.
- **Accessibility.** A canvas is a group with nothing in it: give it `Role::Image` with a label (and a value, as above) when it means something, or hide it when it only decorates. Remember that the `Semantics` binding is not the paint callback: there, `format!` is fine.

### Announcements

`announce(text, Urgency)` asks a screen reader to speak a message ("Copied", an error, a dialog that opened) without the user moving to anything. `Urgency::Polite` waits for the reader to finish; `Urgency::Assertive` cuts in, for an error that blocks the user.

- An announcement is dropped while no accessibility service is active (`App::set_accessibility_active(false)`, the default) and while the app is in the background (`App::set_foreground(false)`): nothing could speak it, and it would be stale on return.
- The text is cut at 1,000 characters, and at most four are kept, waiting and shown together: past that, the oldest shown one is dropped first, then the oldest waiting one.
- The text is never logged, and the copy kept for the screen reader is wiped when it leaves the tree.

To assert one in a test, turn accessibility on first (`app.set_accessibility_active(true)`), then read `AppCounts::of(&app).pending_announcements` (`framebind_core::testing::AppCounts`), which counts the announcements waiting for the next tree build without showing their text. Building the tree (`App::accessibility_tree()`) hands the waiting ones over, so the count goes back to 0: read the count before any `accessibility_tree()` call in the same test step, or find the announcement in that build (a live label under the root whose value is the text).
