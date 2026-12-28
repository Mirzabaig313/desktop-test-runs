# Testing

Two readers. If you write an app or a plugin, sections 1 to 8 and 12 show how to test it with the `framebind-test` crate, with no GPU and no phone. If you change the framework, sections 9 to 19 show how pinned values, golden images, the public API lists, shaders, fuzzing and the device scripts are run and updated.

You need [Building an app](building-an-app.md) first (views, signals, scopes). For widgets, the rules are in [`component-contract.md`](../component-contract.md). For plugins, see [Writing a plugin](writing-a-plugin.md).

A **steady frame** is a frame drawn while nothing is created or removed (an animation step, a repaint). **At rest** means the app wants no frame and has no deadline. A **pinned value** is an exact number recorded in a test, which fails when the number changes.

## 1. How the project tests

- `cargo test` runs on the development machine. The `App` builds, lays out, paints into a `Scene` (a list of quads, glyphs, lines, shadows and so on) and builds the accessibility tree without a GPU or Android. The renderer is tested apart, the Android host with a fake renderer.
- Time is a fake clock (`TestApp::now_ns`), so no test sleeps. The first frame is drawn at creation, so the clock reads `FRAME_NS` after `new`, `from_config` and `with_native`. Only the harness methods that draw, wait or send input move it. A fling the host runs follows the platform's clock on a phone; in a test you write its reports yourself (section 6).
- Assert on outputs: the scene's instances, layout boxes (`App::layout_of`), the accessibility tree, what was sent to a plugin, and counters.
- Write the failing test first. Never weaken a test to make it pass.

## 2. Where tests live

An app, widget or plugin crate adds the harness as a dev-dependency and copies no helper from the framework:

```toml
[dev-dependencies]
framebind-test = "=0.1.0" # the version of your other Framebind crates
```

`TestApp` owns one `App`, a fake clock and a Latin fixture font. The crate re-exports `accesskit`. The whole surface is in [the `framebind-test` reference](../reference/framebind-test.md). Keep it a dev-dependency: it carries a font and test code that an app does not need.

- **The font** is M+ 1p Regular, cut to Basic Latin, Latin-1 and general punctuation, with its licence in the crate. Text in another script shows as missing glyphs: pass your own `TextPainter` in `TestAppConfig::painter`. A test that builds its own `App` takes `framebind_test::painter()`.
- **The framework's own unit tests.** A crate's unit tests in `src/` are a second build of that crate, so their `App` and `Scene` types do not match the harness's. The `src/` tests of `framebind-core`, `framebind-text`, `framebind-layout` and `framebind-render` therefore use their own test modules. Their integration tests under `tests/`, and the tests of the other crates, can use the harness.

In the framework, unit tests sit in `src/` (often a `tests` folder beside the module), integration tests in `tests/`, and Kotlin tests in each module's `src/test/`.

## 3. The basic shape of a test

This is the test of `examples/widget-pack/src/tests/harness.rs`:

```rust
use framebind_core::{BuildCx, View};
use framebind_test::accesskit::Role;
use framebind_test::{Finder, TestApp};
use framebind_widgets::column;

use crate::strength_meter;

#[test]
fn the_meter_is_found_by_label_and_rests() {
    let mut app = TestApp::new(|| move |cx: &mut BuildCx| column((strength_meter(|| 3),)).build(cx));
    let meter = Finder::label("Password strength").and_role(Role::Image);
    assert_eq!(app.value_of(&meter).as_deref(), Some("Good, 3 of 4"));
    app.assert_steady();
}
```

- `TestApp::new(root)` builds the app at a phone's size (1080 by 2400 px at a scale of 2.75, about 393 by 873 dp), with no safe area, and draws the first frame. `TestApp::from_config(TestAppConfig { scale: 2.0, ..TestAppConfig::default() }, root)` changes the size, safe area or painter.
- A `TestApp` draws every new letter in the first frame that has it. A real host may spread a page of new glyphs over several frames; `TestAppConfig { first_draws_bounded: true, .. }` gives a test that behaviour.
- Positions are in dp. `tap(&Finder::label("Save"))` taps the middle of the one node with that label. There are also `tap_at`, `double_tap`, `secondary_click`, `long_press`, `drag(from, to, steps)`, `wheel` and `trackpad_scroll`. `hover` and `hover_end` move a mouse that is not pressed and draw no frame: call `settle` to see a hover fill, and `app.app().cursor()` for the cursor.
- Signals made in the `TestApp::new` closure live in the app's runtime. To reach one, put it in an `Rc<Cell<Option<Signal<T>>>>` there, then use `app.update(|| s.set(..))`.
- `update(f)` runs `f` in the runtime and flushes: effects and bindings run when it returns. Draw a frame (`frame`, `frames(n)` or `settle`) before you read the scene.
- The root fills the viewport. To measure a widget's own size, build it in a column and read its node's `bounds_dp` (absolute), or `app.app().layout_of(id)` (relative to its parent).
- To prove something did not rebuild, count builds with a counter in the root closure.

### What the harness lacks

`app.app_mut()` is the `App`, for raw events. Pointer positions there are physical pixels: `app.app_mut().pointer(PointerEvent::touch(PointerPhase::Down, 0, x_px, y_px, t_ns))` then `Up`; `app.app_mut().key_event(KeyEvent::new(Key::Tab, Modifiers::default()))` (also `Key::Enter` and `Key::Char(c)`); `app.app_mut().back(BackEvent::Invoked)`. Give raw events the time `app.now_ns()`, so the next frame is after them.

### `settle`: frames until idle

`app.settle()` draws a frame every `FRAME_NS` (16.67 ms) of test time until a frame says `wants_next == false` or none is drawn, and returns the last scene. It **fails if the app still asks after `MAX_SETTLE_FRAMES` (600 frames, 10 s)**, so a test that settles also proves the app goes idle. `settle_within(n)` sets another bound. It does not wait for a timer or a sleeping ticker: `advance_ms(ms)` moves the clock there, and the next frame fires it.

## 4. Testing a widget against the component contract

One test or more for each of the contract's [rules](../component-contract.md#the-rules).

| Rule | How to test it |
| --- | --- |
| 1. Theme roles | Compare instance colours with the theme's, converted as the scene stores them: `to_linear_premul(default_theme(false).colors.primary)` (from `framebind_render::color`, a dev-dependency of its own). Then `app.app_mut().set_system_dark(true)`, draw, and compare with `default_theme(true)`. |
| 2. Role and label | `app.node(&Finder::label("Work").and_role(Role::Button))` finds exactly one. Check the inner text is not read twice: `app.nodes(&Finder::label("Work")).len() == 1`. |
| 3. Keyboard | `key_event` with `Key::Tab` returns true when something took the focus; then `Key::Enter` and `Key::Char(' ')` run the tap. Assert on the handler's effect. |
| 4. Touch target | Read the node's `bounds_dp`: its height is at least the look's `Controls::min_target` (`theme_source(cx).get().controls`; 48 dp at `Touch` in the default look), in both densities, and its width for an icon-sized target. |
| 5. Dark, font scale, bold, no rebuild | Count root builds. Call `set_system_dark(true)`, `set_font_scale(2.0)`, `set_font_weight_adjustment(300)` on `app_mut()`, with a frame after each. Colours change, the height grows, the glyphs change (their atlas `uv`s), and the build count stays 1. See `strength_meter_follows_text_and_theme_without_rebuild` in `examples/widget-pack/src/tests/mod.rs`. |
| 6. Nothing at rest | `assert_steady()` and `assert_at_rest()`: section 5. |
| 7. One secret | Build over a secret buffer with a plain kind and a plain buffer with a secret kind. The text must never reach the tree, the keyboard (`App::ime_text`) or a copy request (`App::take_requests`). See `masked_secret_menu_has_no_copy` and `revealed_secret_copy_is_sensitive` in `crates/framebind-widgets/src/tests/fields/mod.rs`. |
| 8. Tests and a gallery page | For a widget of the framework, add its page to the gallery, to `navigate_to_each_page_and_back` (`crates/framebind-gallery/src/tests/mod.rs`) and to `every_gallery_page_is_labelled` (`src/tests/accessibility/mod.rs`). |

**A control that can be disabled needs one test for each of three paths.** `BuildCx::bind_enabled` covers all three, but a widget that drops its handlers itself can miss one.

1. **Touch.** `tap` (for a field also `double_tap` and `long_press`): the handler did not run and no pressed colour showed.
2. **Keyboard.** Tab does not reach it. With the focus put on it through `Env::focus`, `Key::Enter` and `Key::Char(' ')` return false and run nothing.
3. **Accessibility action.** The node's `disabled` is true and `app.accessibility_action(&find, Action::Click)` returns false.

Then enable it again without a rebuild and check all three run. The models are the `a_disabled_button_*` tests in `crates/framebind-widgets/src/tests/form/button_enabled.rs`, and `field_enabled.rs` beside it for a text field.

## 5. "Nothing at rest" and "no heap operations per steady frame"

### At rest

`assert_at_rest` fails when the next frame would be drawn, or when `next_deadline_ns()` is not `None`:

```rust
app.settle();
app.assert_at_rest();
```

For an animation that sleeps between steps, at rest means no frame before the next step: `next_deadline_ns()` is the wake time, a frame before it returns `None`, and the frame at it has `wants_next == false`.

### No heap operations: the step-pinning method

`app.assert_steady()` draws three warm-up frames and then ten more, each repainted from scratch. Over the ten, nothing may ask for a next frame; the reactive nodes, measure calls and layout passes may not change; and the scene may not change its instance counts or grow its buffers. Then it calls `assert_at_rest`. `app.counts()` gives the same numbers as `framebind_core::testing::AppCounts`; compare two snapshots of one test, because the values change between versions.

### No heap operations: the exact count

`framebind_test::heap` counts allocations, reallocations and frees of the calling thread. Install the allocator once in the test binary (the test crate's root, or under `#[cfg(test)]` in `lib.rs`):

```rust
#[global_allocator]
static HEAP: framebind_test::heap::CountingAllocator = framebind_test::heap::CountingAllocator;
```

and count in a test:

```rust
let (drawn, ops) = framebind_test::heap::count(|| app.app_mut().frame(now));
assert_eq!(ops, 0, "a steady frame makes no heap operation");
```

With it installed, `assert_steady` also requires 0 heap operations in each of its ten frames. Only `App::frame` is counted. Hand the old scene back to the app (`TestApp::frame` does) before a frame you count yourself, or the frame builds a new scene. `count` panics when `CountingAllocator` is not the global allocator, so a test cannot pass by measuring nothing. Work on other threads is not counted.

A binary has one global allocator, and `framebind_android::app!` installs its own (`ZeroOnFree`): put the counter in the tests of the app's UI crate (an `rlib`), not in the `cdylib` that holds the `app!` line.

Common causes of a failure: a `format!` or `Vec` in a paint callback, a signal written on each step, a binding that makes a reactive node, and a content closure that returns a new string each time.

The standard library boxes a `Mutex` at its first lock on Apple systems only. Add `heap::MUTEX_BOX_OPS` for each `Mutex` the counted code locks for the first time or drops.

**The framework's host tests** count both threads another way (`framebind_host::testing::heap`):

```rust
let _serial = heap::exclusive(); // the counters are global: one such test at a time
heap::mark(heap::Role::Ui);      // this thread counts as the UI thread
let (ui, render) = heap::measure(|| {
    for n in 0..120 {
        host.frame(n * FRAME_NS);
    }
});
assert_eq!(ui, 0, "UI-thread heap operations");
```

They attach a `FakeBackend` that gives each scene back (`fake.recycles = true`), warm up, measure 120 frames, and skip a frame in which the host wrote its statistics line. To prove that a new widget's frames make no heap operation on the real host path, add a test like those in `crates/framebind-android/src/host/tests/frames.rs`. Values from other threads are pinned in `host/tests/ui_channel.rs` beside it: a delivery frees one box for each value and grows nothing.

### An area budget: overdraw and area per class

`Scene::cost(surface)` gives what a scene costs the GPU as area per shader class ([cost model](https://docs.rs/framebind-render/0.1.0/framebind_render/), with its limits), so a test can pin that a change draws no more than before. It needs `framebind-render` under `[dev-dependencies]` for its `Size`. The result has a count and an area per class, and `overdraw()`. The surface is in physical pixels (`framebind_render::geometry::Size`):

```rust
let cost = scene.cost(Size { w: 1080, h: 2400 });
assert_eq!(cost.shadow.instances, 0);
assert!(cost.overdraw() < 0.9, "{cost:?}");
```

`crates/framebind-gallery/src/tests/gpu_energy.rs` is the worked example. A changed font or row height moves an area, so write the reason beside the expected number.

## 6. Time and animation

- **Frames are the clock.** `app.frame()` moves it by one `FRAME_NS` and steps animations by the time since the last frame, capped at 64 ms. `frames(n)` repeats it. `advance_ms(ms)` moves the clock without drawing.
- **Timers** fire only inside `App::frame`, at the first frame at or after their deadline. One set in `App::update` counts from the next frame. From `crates/framebind-core/src/animation/tests.rs`:

  ```rust
  assert_eq!(app.next_deadline_ns(), Some(500 * MS));
  assert!(app.frame(FRAME).is_none(), "a far timer wants no frames");
  assert!(app.frame(499 * MS).is_some(), "due within a frame: wanted");
  app.frame(500 * MS);
  assert_eq!(fired.get(), 1);
  ```

- **Springs and tweens.** Change the target in `app.update`, draw until idle, check the value ends exactly on the target and no frame is wanted after. The first frame after idle does not move the value; the second does.
- **Stepped animations** (a ticker that sleeps): draw each frame at `app.next_deadline_ns()`.
- **Gestures need event times.** The harness gives them: a tap is held 30 ms, two taps never become a double tap, `long_press` holds past `LONG_PRESS_MS` (500 ms) and draws meanwhile, `drag` sends moves one frame apart. Raw events need the times from you.
- **A fling the host runs.** By default a fling runs the framework's own curve. To test the host-run path, set `FlingCurve::Host` with `app.set_fling_config` (take `FlingConfig::default()` and set `curve`). After the flick, take `PlatformRequest::FlingStart { id, speed, axis }` from `app.take_requests()`, then before each `app.frame(t)` call `app.report_fling(id, travelled, speed, FlingState::Moving, t)`, and end with `Finished` or `Dropped`. A frame with no report moves on at the last speed; three in a row drop the fling and queue a `FlingStop`. The model is `FakeHost` in `crates/framebind-widgets/src/scroll/view/tests/mod.rs`.
- **Power saving:** `app_mut().set_power_saving(true)`. **Background:** `app_mut().set_foreground(false)` must stop motion: no frame is wanted after the next one.

## 7. Accessibility without a device

`app.tree()` returns the `accesskit::TreeUpdate` a platform adapter receives. Each build of it is checked by building an `accesskit_consumer::Tree`, which panics on a malformed tree. A change of semantics shows in the next `tree()`; a change of layout, text or scroll position needs a frame first.

- `Finder::label(..)`, `Finder::role(..)` and `.and_role(..)` find nodes. `node` wants exactly one, and on failure lists the labels in the tree, never a value. There are also `nodes`, `shows` and `value_of`. A `FoundNode` has `id`, `role`, `label`, `bounds_dp` and `disabled`; read anything else through `tree()`.
- `accessibility_click(&find)` acts as a screen reader and panics when the app refuses. `accessibility_action(&find, action)` returns the answer, for tests of a refused action.
- **Announcements:** call `app.app_mut().set_accessibility_active(true)` first, or they are dropped. **Read `app.counts().pending_announcements` before any finder**: a finder builds the tree, which hands the announcements over. The same holds for `take_accessibility_change` and `accessibility_urgency`.
- For a whole screen, walk the tree and check that each button and text input has a name, as `every_gallery_page_is_labelled` does.

These tests do not replace listening to your app with a screen reader.

## 8. Plugins

Test a plugin's Rust half, and any view that calls one, with `TestNative` ([Writing a plugin](writing-a-plugin.md#8-testing-the-rust-half-with-testnative)).

**The trap:** a call that the root's build makes is held until a native side is set, and the first frame answers it `Missing`. Use `TestApp::with_native(root, |native| native.answer(..))`, which installs before that frame. `app.install_native(..)` installs later: it answers calls made after it, draws one frame and returns the `Arc<TestNative>` whose `take` shows what was sent.

**An app that keeps secrets** is tested with `framebind_plugin_secure_store::testing::MemoryStore`, a store in memory that wipes its values as they drop ([Building an app](building-an-app.md#test-it-without-a-store)). It exists only in builds with debug assertions.

For a plugin crate's own tests, `framebind-test` has [plugin checks](../reference/framebind-test.md#plugin-checks):

- `plugin::assert_channel_contract(CHANNEL, include_str!("../Cargo.toml"))` reads the crate's `[package.metadata.framebind]` table against the `Channel`.
- `plugin::assert_channel_limit(&mut TestApp::bare(), CHANNEL, method)` sends a message at the size limit and one a byte over.
- `plugin::assert_no_logging(&src, &[])` scans the sources for printing and logging calls.
- `wire_vectors` reads a `wire-vectors.txt`. `install_announcing_native`, `deliver_plugins`, `plugin::sent_calls` and `plugin::delivered` cover other setups.

A platform half written in Rust runs under [`plugin::half::HalfDriver`](../reference/framebind-test.md#a-platform-half-with-no-host-pluginhalf) with a fake of the platform behind it; see `plugins/connectivity/rust/src/platform/tests.rs`.

**Other threads.** `call_with` parks its thread, so run it on a spawned thread and drive the native side from the test thread. A value from `ui_channel` or `spawn` runs only at a delivery: send, then call `app.deliver_plugin()` or draw a frame. Join the sending thread, or hold it with a `Barrier` or channel; never sleep. For `spawn`, set a wake hook with `app.set_wake(..)` and wait for it with `recv_timeout`, used only as a hang guard. Assert the order of one sender's values, never the order of two `spawn` results. [Extending](extending.md) has worked tests.

## 9. Pinned values

The main pinned value is `home_controls_stay_where_the_scripts_tap` in `crates/framebind-gallery/src/tests/mod.rs`: the pixel boxes of five controls of the gallery's home screen and its scroll range. Device scripts and host tests tap those places.

When it fails:

1. Find out why the numbers moved. If you did not mean to change the layout, fix the code.
2. If the change is meant, record the new numbers and say in the test's doc comment what changed and why.
3. Check the other users of those places: the host tests in `crates/framebind-android`, and `LIST_TAB_STOPS` in `scripts/measure.sh`, which opens the List page with that many Tab presses and Enter (`list_row_is_the_scripts_tab_stop` checks it).

## 10. The recorded public API

`docs/public-api/<crate>.txt` lists what an app can reach in each published library crate, one line per item with its signature, sorted. Each crate's `tests/public_api.rs` reads the sources as text, so the list is the same on every system, and fails when an item is added, removed, renamed or changed. After a meant change, regenerate and review the diff:

```sh
UPDATE_PUBLIC_API=1 cargo test -p <crate> --test public_api
```

[`AGENTS.md`](../../AGENTS.md#commands), "Regenerate public-API lists", has the line for every crate.

How to read a list, and what the scan does not see, is in the module doc of `crates/framebind-core/tests/surface/mod.rs`. In short:

- ` { .. }` ends a struct with private fields, and a trait method with a body.
- The last parts of a list are outside the [version promise](extending.md) or need a look: items for Framebind's own crates, types a signature names that no public path reaches, and hidden items.
- A changed or removed line breaks apps. A new one can too: a trait method without a body, a variant of an enum without `#[non_exhaustive]` (except the few host-facing enums kept exhaustive on purpose), or a public field of a struct an app can write out.
- The scan does not see what a macro writes, or a trait such as `Send` that a type gains or loses through a private field. Review those yourself.

A new published crate needs its own record: copy `crates/framebind-layout/tests/public_api.rs`, add it to `exclude` in the crate's `Cargo.toml`, add the crate to the line in `AGENTS.md`, and generate the list.

## 11. Generated files and shader layouts

- **Icons.** `crates/framebind-widgets/src/icons/mod.rs` is written by `bun scripts/gen-icons.ts` from the SVGs in `crates/framebind-widgets/assets/lucide/`. Never edit it by hand. `icons_rs_is_up_to_date` fails while it is stale.
- **Shader layouts.** `crates/framebind-render/tests/shader_layout.rs` checks each vertex shader's instance inputs against the Rust structs, and that every shader validates. `spirv_is_embedded` (`src/shaders/tests.rs`) checks the embedded SPIR-V. A mismatch would draw garbage with no error.

### The reference renderer

`framebind_render::testing::reference` draws a `Scene` on the CPU as the shaders do, so two ways of drawing one scene can be compared byte for byte. It does not prove what a GPU computes. Its module doc has the rules of coverage and blending.

  ```rust
  use framebind_render::testing::reference::{ReferenceAtlases, compare_rgba, render};

  let mut atlases = ReferenceAtlases::new();
  atlases.apply(&uploads); // the TextureUpload steps, in order, as the backend gets them
  let rendered = render(&scene, clear, Size { w: 100, h: 200 }, &atlases);
  let image = rendered.image; // rendered.hidden_writes counts the hidden writes
  let diff = compare_rgba(&image.pixels, &other.pixels, image.width);
  assert_eq!(diff.differing_pixels, 0, "{diff:?}");
  ```

Glyphs need their atlas uploads from the first frame: call `app.text_painter_mut().take_uploads()` after each frame and apply them in order. Each copy of a WGSL function in the reference has a snapshot test of the shader's source: when it fails, bring the copy in line first.

`render_ordered` draws the opaque path's two orderings (depth and runs), which must give the same bytes as painter's order. `render_glass` (feature `glass`) runs the glass pass; `render` draws glass as its solid fallback.

`SimulatedSwapchain` draws a sequence of scenes over several images and compares partial redraw with a full one:

  ```rust
  use framebind_render::testing::reference::SimulatedSwapchain;

  let mut swapchain = SimulatedSwapchain::new(3, Size { w: 100, h: 200 });
  for scene in &scenes {
      let frame = swapchain.draw(scene, clear, &uploads_of_this_frame);
      assert_eq!(frame.difference.differing_pixels, 0, "{:?}", frame.difference);
      // frame.region: None for a full redraw, else the box that holds the redrawn rectangles
  }
  ```

Pass each frame's uploads once. The first frame of each image is full damage, so assert `region` only after those, and assert it where the point is that a region was used.

### Golden images

The gallery draws the frames of its scene set through `App` and the reference, at 1268 by 2756 and 1080 by 2400 px in both themes, and keeps numbers in `screenshots/reference/scene-set.txt`: an `image` line (size, hash, hidden writes, and `glass_hash` for glass), a `cost` line (`Scene::cost`) and `modelled` lines (the GPU time under the cost model with one phone's weights). The harness is `crates/framebind-gallery/src/tests/scene_set/`.

- The lines are keyed by target triple, because the shadow maths uses the platform's `exp` and `sqrt`. There are lines for `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`; other targets fail with the message to make them.
- A few frames with round icon strokes differ between the two, because the systems' `sin`, `cos` and `acos` differ by a last digit. Any other difference between them is a finding.
- A failing frame is written as a PPM to `tmp/framebind-scene-set/` in Cargo's target folder, and the test prints the path. At most 8 are written per run.
- **To accept a change**, update both sets in the same change: run `UPDATE_SCENE_SET=1 cargo test -p framebind-gallery scene_set` on an Apple silicon Mac and on x86_64 Linux. Each run rewrites its own target's lines only. The same frames must change in both, and `cost`, `modelled` and hidden counts stay equal across them. Read the whole diff: a changed hash with no reason is a defect.

### Random scenes

`crates/framebind-render/src/testing/reference/fuzz.rs` builds scenes from a seed, with NaN, infinite, huge and negative values among them, and tests draw them in the different ways and compare. A seed that once failed is kept in `testing/reference/tests/seeds.txt`: the seed, the date, `generate(seed, false).signature()` in hex, and what it found. `every_kept_seed_still_passes` draws them again. When the generator changes, a kept seed's signature fails: check the seed still shows its failure (break the code it guards), then record the new signature. Fix a failure with a unit test of its own, and keep the seed.

## 12. Kotlin unit tests

The `:host` module has JVM tests (JUnit 4, no device) under `android/host/src/test/`, among them the plugin codec against `plugins/codec-vectors.txt` (the Rust codec reads the same file) and the plugin bridge against a fake native side.

```sh
(cd android && ./gradlew :host:testDebugUnitTest)
```

The first run downloads dependencies. A codec change on either side must keep both sides' vector tests green.

A plugin module tests its Kotlin half with `:host`'s test fixtures (`PluginTesting`, `PluginAnswer`, `TestPluginHost`; see [Writing a plugin](writing-a-plugin.md)). They never reach the app's build. `plugins/demo/android` shows them in use:

```sh
(cd android && ./gradlew :host:testDebugUnitTest :plugin-demo:testDebugUnitTest)
```

Code that posts to the main looper throws in a JVM test, so check it on a device.

## 13. The full check list

Before a change to the framework is done, run the checks of [Working on the framework](working-on-the-framework.md), and report a failure exactly as printed. While you work, run one crate's tests, for example `cargo test -p framebind-widgets`.

## 14. Measuring on a device

Before any `adb` tap, swipe or key, check that the app is the focused window, and stop if it is not:

```sh
adb shell dumpsys window | grep mCurrentFocus
```

`scripts/measure.sh debug` (or `release`) installs the gallery's APK, opens the List page, flings it, and reads memory, GPU memory and whether frames are drawn at rest. It checks the focus before every input. Build the APK first with `scripts/build-android.sh debug` (add `--codegen llvm` without forge). Compare only runs of the same build type.

It prints stats lines (`frames=`, `ui_avg_us`, `ui_p99_us`, `render_avg_us`, `render_p99_us`, `atlas`), `idle = no frames: PASS|FAIL` (FAIL means something asks for frames at rest), memory lines, and one `SUMMARY` line. `ui_*` is the UI thread's time per frame and `render_*` the render thread's. The `*_settled_*` numbers are read back on the Home page; measure memory after a fling, because just after launch it reads higher.

### Accessibility on a device

`scripts/a11y-check.sh` reads the installed gallery as a screen reader does and performs its actions, with no screen reader on. Run it after a change of the Android accessibility adapter (`vendor/accesskit_android`), of `jni` or of the code that calls them: only a device shows that every JNI call still works. Install the release gallery built with `--allow-screenshots`, unlock the phone and leave it alone. It prints `ok`, `FAIL` or `SKIP` lines and a `SUMMARY`, and exits 1 on a failure or when something could not be put back. It does not show how a screen reader speaks or orders what it reads.

`scripts/glass-weight.sh` measures the glass pass's cost for the cost model, on an installed release gallery built with `--allow-screenshots`. It prints a `glass: Some(GlassWeights { .. }),` line that replaces the `glass` field of `POCO_WEIGHTS` in `crates/framebind-gallery/src/tests/scene_set/weights.rs`; then update the golden lines (section 11). Only `modelled` lines of glass frames may change.

## 15. Fuzzing

The decoders of outside input have fuzz targets in `fuzz/`, a workspace of its own that the other checks never build. Run a target when a change adds or alters code that reads bytes from outside the process.

Setup, once: `cargo install cargo-fuzz --version 0.13.2 --locked` and `rustup toolchain install nightly-2026-11-15 --profile minimal`. `fuzz/rust-toolchain.toml` selects it inside `fuzz/`.

| Targets | What they read | Seeds (scripts in `fuzz/`) |
| --- | --- | --- |
| `codec_reader` | the plugin codec's `Reader` | `seed-codec-vectors.sh` |
| `fonts_xml` | Android's `fonts.xml` and the font chain | the commands below |
| `colr`, `font_open`, `shape`, `outline` | a font file: color glyphs, opening it, shaping and layout, outlines | `seed-font-targets.sh` |
| `strike_png` | decoding and scaling a color bitmap | `seed-font-targets.sh` |
| `ime_edit`, `decode_utf16` | keyboard edits and UTF-16 from the platform | none for `ime_edit`; below |
| `https_reply`, `https_request` | the HTTPS plugin's two readers | `seed-https-vectors.sh` |
| `file_picker_reply`, `file_picker_request` | the file picker's readers | `seed-file-picker-vectors.sh` |
| `live_update_show`, `notifications_show` | what those plugins' platform halves read | `seed-live-update-vectors.sh`, `seed-notifications-vectors.sh` |
| `secure_store_reply`, `secure_store_request` | the secure store's readers | `seed-secure-store-vectors.sh` |
| `secure_store_blob` | a secret's file on Windows | `seed-secure-store-blobs.sh` |
| `settings_file` | a settings file | `seed-settings-files.sh` |
| `image_plan`, `image_io` | Android's decode sizes; Apple's ImageIO decoder (a Mac only) | `seed-image-io.sh` |
| `image_profile`, `image_decode` | the desktop picture decoder | `seed-image-profile.sh`, `seed-image-decode.sh` |
| `portal_answer`, `network_status`, `file_dialog_response` | answers of the Linux desktop portal | `seed-bus-messages.sh` |
| `keyring_answer`, `app_call`, `host_bus_message` | a keyring's answers, taps and system signals on Linux's buses | `seed-bus-messages.sh` |
| `toast_launch` | the launch text of a Windows notification | `seed-bus-messages.sh` |

Each target checks more than "no panic"; its source in `fuzz/fuzz_targets/` says what. The 1 MiB UTF-16 limit of `decode_utf16` and `ime_edit` is past a useful input length, so only unit tests cover it.

Run from `fuzz/`:

```sh
./seed-codec-vectors.sh
./seed-https-vectors.sh
./seed-settings-files.sh
./seed-secure-store-vectors.sh
./seed-secure-store-blobs.sh
./seed-file-picker-vectors.sh
./seed-live-update-vectors.sh
./seed-notifications-vectors.sh
./seed-font-targets.sh
./seed-image-io.sh          # on a Mac: the image_io target runs ImageIO there only
./seed-image-profile.sh
./seed-image-decode.sh
./seed-bus-messages.sh
mkdir -p corpus/fonts_xml corpus/decode_utf16
cp ../crates/framebind-android/tests/fixtures/fonts.xml corpus/fonts_xml/
awk 'BEGIN { print "<familyset>"; for (i = 0; i < 2048; i++) print "<family><font>a.ttf</font></family>"; print "</familyset>" }' > corpus/fonts_xml/many-families    # 2,048 families, the limit
printf 'h\x00\xe9\x00\x3d\xd8\x4d\xdc' > corpus/decode_utf16/valid    # "h", "e acute", a surrogate pair
printf 'a\x00\x00\xd8' > corpus/decode_utf16/lone-high                  # "a", a high surrogate alone
printf '\x3d\xd8a\x00\x4d\xdc' > corpus/decode_utf16/split-pair        # a high surrogate, "a", a low surrogate

cargo fuzz run codec_reader -- -max_total_time=600 -timeout=30
cargo fuzz run fonts_xml -- -max_total_time=600 -timeout=30 -max_len=262144
cargo fuzz run colr -- -max_total_time=600 -timeout=30 -max_len=65536
cargo fuzz run font_open -- -max_total_time=600 -timeout=30 -max_len=262144
cargo fuzz run shape -- -max_total_time=600 -timeout=30 -max_len=65536
cargo fuzz run outline -- -max_total_time=600 -timeout=30 -max_len=262144
cargo fuzz run strike_png -- -max_total_time=600 -timeout=30 -max_len=65536
cargo fuzz run ime_edit -- -max_total_time=600 -timeout=30
cargo fuzz run decode_utf16 -- -max_total_time=600 -timeout=30
cargo fuzz run https_reply -- -max_total_time=600 -timeout=30
cargo fuzz run https_request -- -max_total_time=600 -timeout=30
cargo fuzz run image_plan -- -max_total_time=600 -timeout=30
cargo fuzz run image_io -- -max_total_time=600 -timeout=30    # on a Mac
cargo fuzz run file_picker_reply -- -max_total_time=600 -timeout=30
cargo fuzz run file_picker_request -- -max_total_time=600 -timeout=30
cargo fuzz run live_update_show -- -max_total_time=600 -timeout=30
cargo fuzz run notifications_show -- -max_total_time=600 -timeout=30
cargo fuzz run secure_store_reply -- -max_total_time=600 -timeout=30 -max_len=16600
cargo fuzz run secure_store_request -- -max_total_time=600 -timeout=30 -max_len=16600
cargo fuzz run secure_store_blob -- -max_total_time=600 -timeout=30 -max_len=33000
cargo fuzz run settings_file -- -max_total_time=600 -timeout=30 -max_len=70000
cargo fuzz run image_profile -- -max_total_time=600 -timeout=30
for format in png jpeg webp gif; do
  cargo fuzz run image_decode corpus/image_decode/$format -- -max_total_time=600 -timeout=30 -max_len=300000
done
for target in portal_answer network_status file_dialog_response keyring_answer app_call host_bus_message; do    # on Linux
  cargo fuzz run $target -- -max_total_time=600 -timeout=30 -dict=dictionaries/bus_message.dict
done
cargo fuzz run toast_launch -- -max_total_time=600 -timeout=30
```

`-max_len` is at or above each target's largest seed: libFuzzer cuts a longer seed, which would remove the tail a font target reads. `-timeout=30` turns an input that takes longer into a `timeout-*` finding. `fuzz/dictionaries/` holds the words of each format, for `-dict=`; the first line of a file names its targets. `corpus/`, `artifacts/` and `target/` are git-ignored; delete them when you are done.

Private decoders are reached through `fuzz_entry` modules that exist only under `cfg(fuzzing)`, so no stable check compiles them. After you rename or change a decoder, compile them on stable, in a separate target folder that you delete afterwards: `RUSTFLAGS="--cfg fuzzing" CARGO_TARGET_DIR=<a scratch folder> cargo check -p <crate>`.

`fuzz/Cargo.lock` is kept equal to the root lock for every shared package. After the root lock changes: `cp Cargo.lock fuzz/Cargo.lock && (cd fuzz && cargo metadata --format-version 1 > /dev/null)`, then check with `diff Cargo.lock fuzz/Cargo.lock` that no third-party package has another version.

When a run fails, `artifacts/<target>/` holds the input, and `cargo fuzz run <target> <that file>` reproduces it (`cargo fuzz tmin` shrinks it). Write a failing unit test with those bytes in the main workspace, fix the code, and run the target again for 60 s without the crash file. A target must call the code the framework calls (for fonts `Font::from_bytes`, not a parser directly).

## 16. Metal tests on a Mac

The Metal renderer's tests (`crates/framebind-render/src/metal/tests/`) draw on the Mac's GPU: `CARGO_INCREMENTAL=0 cargo test -p framebind-render metal`.

- **No device, no pass.** Without a Metal device, device tests fail with `Unsupported("metal")`. `FRAMEBIND_METAL_TESTS=skip`, that exact value, lets each print a line and return. Such a run proves nothing about Metal.
- **From another crate:** `framebind_render::testing::metal::Renderer` (Apple targets). `Renderer::new` returns `Ok(None)` under the opt-out.
- **The bound.** A frame matches when no pixel differs from the CPU reference by more than 4 levels in any channel. The fuzzed tests leave out scenes with NaN or infinite values and drawn edges within 1/256 px of a pixel centre; the gallery's scene set leaves out nothing.
- **The scene set.** `cargo test --workspace` on a Mac runs `poco_frames_stay_within_the_metal_bound` (one phone size). When Metal code, the instance code, a shader, the reference or a scene changes, also run `CARGO_INCREMENTAL=0 cargo test -p framebind-gallery every_frame_stays_within_the_metal_bound -- --ignored`. A failure prints one line of counts per frame, never a pixel.
- **The heap test runs in release only**, because `objc2`'s debug checks allocate: `CARGO_INCREMENTAL=0 cargo test -p framebind-render --release a_steady_frame_allocates_nothing`.
- **Without the `glass` feature:** `cargo test --workspace` builds the renderer with it, so run `cargo test -p framebind-render --test metal_without_glass` on its own.
- **Validation:** `MTL_DEBUG_LAYER=1` before the command; the only expected output is the banner "Metal API Validation Enabled".
- **Measuring runs**, ignored by default, print numbers and assert nothing: `metal_spread_by_scene` and `glass_gpu_time` in `framebind-gallery` (`glass_gpu_time` with `--release`), and:

```sh
CARGO_INCREMENTAL=0 cargo test -p framebind-render --release fuzz_spread_by_input_class -- --ignored --nocapture
CARGO_INCREMENTAL=0 cargo test -p framebind-render --release fuzz_spread_by_rule -- --ignored --nocapture
```

## 17. The Catalyst run on a Mac

`scripts/build-apple.sh catalyst --check` builds the gallery as a Mac Catalyst app and runs it; `mac --check` does the same for the native Mac app. Run them after a change to the Apple host, the Swift shell (`apple/`) or the script.

A pass proves that the layer was accepted, drawables came and frames were committed with no error. It does not prove that the picture is right, that resizing redraws or that input works: open the app under `target/apple/` and look. `MTL_DEBUG_LAYER=1` before the command adds Metal's validation.

`ipa [--release]` packs the gallery for an iPhone and `sim [--release]` for the Simulator. Neither runs the app: a pass proves the build and the bundle's layout and checks, not that it starts. `scripts/build-apple-test.sh` tests the script's own decisions with stub tools and needs no Xcode.

### A lab start on the Mac and the iPhone

The gallery takes the launch argument `--lab`: `report=0` turns the frame report off and `open=<page>` picks a start page (`list`, `list_flings`, `text`, `fields`, `images`, `https`, or a frame such as `s2`). Build with `scripts/build-apple.sh mac --release`, then start the executable so its lines reach the terminal:

```sh
"target/apple/macos/Framebind Gallery.app/Contents/MacOS/FramebindGallery" --lab report=0,open=list_flings
```

Every 4 s it writes a `lab` line of numbers, explained in the [host contract](../host-contract.md), section 15. Keep the window in view: a covered one draws nothing. `lab_error=BadValue` means the value was refused.

An app of your own has no `--lab`. It needs `framebind-apple`'s `lab` feature, the Swift condition `FRAMEBIND_LAB` and `RendererConfig::with_lab_override(true)`. **An app that ships to users turns none of these on:** on a Mac any unsandboxed process of the user can pass `--lab`, and a lab root replaces the app's root, unlock screen included.

## 18. Linux and the container

Run the tests on your own Linux machine or in the container. x86_64 has golden lines and raster pins; on arm64 Linux, which the container on an Apple silicon Mac is, the golden-image tests and `raster_corpus_hashes_are_pinned` fail with the message to record them.

### The container

`scripts/desktop/run-container.sh <command>` needs Podman (on a Mac, a Podman machine). It builds the image of `scripts/desktop/Containerfile` (Debian 13 pinned by digest, with the Rust toolchain of `rust-toolchain.toml`, Mesa's lavapipe, weston and Xvfb) and runs the command under a headless weston and Xvfb. The source is mounted read-only; a run that rewrites a checked file (`UPDATE_SCENE_SET=1`, `UPDATE_PUBLIC_API=1`) fails there. Pass `--locked` to Cargo. Output goes to `target/container`.

```sh
scripts/desktop/run-container.sh scripts/build-desktop.sh linux --check
scripts/desktop/run-container.sh cargo test --locked --workspace
```

`build-desktop.sh linux --check` builds the desktop gallery, checks that the binary links only the allowed system libraries, and runs it. It passes when a frame was presented, nothing was drawn and no CPU used at rest, and the app closed cleanly. It does not prove that the picture is right, says nothing about a hidden window, and lavapipe's speed says nothing about a GPU. The host drops font folders its process can write, and the container runs as root, so a pass does not prove that fonts are mapped. `scripts/build-desktop-test.sh` tests both scripts with stubs.

## 19. Vulkan tests on a device

`framebind-render`'s Vulkan tests draw through the backend with no window, on a device that has `VK_EXT_headless_surface`, such as Mesa's lavapipe. They run on Linux only. They hold each glass frame to the CPU reference (at most 4 levels in any channel), partial redraw, the depth pass, and that no image read shows a secret's color.

- **No device, no pass:** they fail with `no headless Vulkan device`. `FRAMEBIND_VULKAN_TESTS=skip`, that exact value, lets each return after one line.
- **Numbers:** `cargo test --locked -p framebind-render --features glass --lib -- vulkan::glass --nocapture`.
- **Validation layer:** a debug build uses `vulkan-validationlayers` when the loader finds it. Its messages go to standard output and fail no test, so run with `--nocapture` and read them. `VK_LAYER_VALIDATE_SYNC=1` checks barriers, and `VK_LAYER_SYNCVAL_SHADER_ACCESSES_HEURISTIC=1` adds what shaders sample. It did not report hazards between two submissions in our runs, so silence does not prove those waits. `VUID-VkSwapchainCreateInfoKHR-imageFormat-01273` is expected from the headless surface.
- **What they cannot show:** lavapipe is not a tile-based GPU. Speed, tile memory and a driver's rounding need a phone.
