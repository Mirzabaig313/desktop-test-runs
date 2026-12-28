# framebind-test reference

`framebind-test` is the test harness for apps, widgets and plugins built on Framebind. A test
builds a `TestApp`, which owns one `App`, a fake clock and a Latin fixture font. The test draws
frames, settles with a bound, taps, drags and long-presses in dp, finds accessibility nodes by label
and role, clicks them as a screen reader does, and checks rule 8 of `AGENTS.md` (`assert_steady`,
`assert_at_rest`). An optional counting allocator gives exact heap counts. How to write tests with it
is in [`guides/testing.md`](../guides/testing.md); this page lists the whole surface.

Add it under `[dev-dependencies]` and nowhere else: it carries the font and test code, so an app
does not link it. It uses `framebind-core`, `framebind-text` (for `Font`), `accesskit` and `accesskit_consumer`
(every tree is built into a consumer tree, which panics on a malformed one). It does not use
`framebind-widgets`, so a widgets test can take it as a dev-dependency without linking two copies of
the widgets.

`unsafe` is in two places: the `GlobalAlloc` implementations of the `heap` and `free_spy` modules. The
crate root is `#![deny(unsafe_code)]` and each of those modules carries one `#[expect(unsafe_code)]`.

Terms used on this page:

| Term | Meaning |
| --- | --- |
| dp | Logical pixel. Every position a test gives is in dp; the harness converts to physical pixels with the scale it set. |
| the clock | `TestApp::now_ns`: `FRAME_NS` after creation (the first frame is drawn then), then only what the harness's methods move it by. There is no wall clock. |
| a frame | One `App::frame` call at the clock, after the clock moved by `FRAME_NS`. |
| the tree | The `accesskit::TreeUpdate` the Android adapter would receive. A change of semantics shows in it at once; a change of layout, text or scroll position waits for the frame that paints it. |

## Contents

- [Making an app: `TestApp`, `TestAppConfig`](#making-an-app)
- [Time and frames](#time-and-frames)
- [Pointer input](#pointer-input)
- [Finders and the accessibility tree](#finders-and-the-accessibility-tree)
- [The scene, state and rest](#the-scene-state-and-rest)
- [Plugins](#plugins)
- [Plugin checks: `plugin`, `wire_vectors`](#plugin-checks)
- [Pictures: `images`](#pictures)
- [Heap counting: `heap`](#heap-counting)
- [Freed secrets: `free_spy`](#freed-secrets)
- [The fixture font](#the-fixture-font)
- [Limits](#limits)

## Making an app

```rust
pub const FRAME_NS: i64 = 16_666_667;
pub const MAX_SETTLE_FRAMES: u32 = 600;

pub struct TestAppConfig {
    pub width_px: u32, pub height_px: u32, pub scale: f32,
    pub safe_area: Edges,
    pub painter: Option<TextPainter>,
    pub first_draws_bounded: bool,
}
impl Default for TestAppConfig { /* 1080 x 2400 at 2.75, no safe area, the fixture font */ }

impl TestApp {
    pub fn new<V: View>(root: impl FnOnce() -> V) -> TestApp
    pub fn from_config<V: View>(config: TestAppConfig, root: impl FnOnce() -> V) -> TestApp
    pub fn with_native<V: View>(root: impl FnOnce() -> V, set_answers: impl FnOnce(&TestNative))
        -> (TestApp, Arc<TestNative>)
    pub fn with_host_values<V: View>(values: HostValues, root: impl FnOnce() -> V) -> TestApp
}
```

`new` and `from_config` build the `App`, set the viewport and the safe area, and draw the first
frame at `FRAME_NS`, so a finder works at once. The default viewport is the gallery's phone, about
393 by 873 dp. `TestAppConfig` is a field bag: build it with `..TestAppConfig::default()`.
`painter` is `None` for the fixture font; pass a `TextPainter` for text in a script the fixture
font lacks. `first_draws_bounded` is off, so every line is in the first frame that has it; on, a page
of many new letters comes over several frames, as on a host (`App::set_first_draws_bounded`).
`with_native` is [Plugins](#plugins), `with_decoder` [Pictures](#pictures).

`with_host_values` builds the app at the default config on the host's values
(`App::with_host_values`), so `app_folders()`, `device_info()` and `app_version()` answer from them
in the root's build and after, as on a host that sets them; the other constructors give
`HostValues::new()`, and those readers answer `None`. A test of code that keeps files gives it
folders under a temporary folder of its own:

```rust
let dir = std::env::temp_dir().join("my-test");
let folders = AppFolders::new(dir.join("files"), dir.join("cache"), dir.join("no_backup"))?;
let app = TestApp::with_host_values(HostValues::new().with_folders(folders), my_root);
```

`FRAME_NS` is one vsync at 60 Hz. Nothing is kept in a thread-local or a static (except the heap
counter's, which counts a thread), so two `TestApp`s on one thread are independent.

## Time and frames

| Method | Does | Fails |
| --- | --- | --- |
| `frame(&mut self) -> bool` | Moves the clock by `FRAME_NS` and runs `App::frame`; true when it drew, and the scene is then the new one (the old one goes back to the app with `recycle_scene`). | never |
| `frames(&mut self, n: u32)` | `frame` `n` times. | never |
| `advance_ms(&mut self, ms: u32)` | Moves the clock without drawing. A timer that falls due fires at the next frame. | never |
| `settle(&mut self) -> &Scene` | Frames until one says `wants_next == false` or none is drawn; returns the last scene. A timer or sleeping ticker whose time has not come does not keep it going. | After `MAX_SETTLE_FRAMES`: "the app never went idle: frames still wanted after 600 frames (10 s)". |
| `settle_within(&mut self, max_frames: u32) -> &Scene` | `settle` with the caller's bound, for a long animation. | As `settle`, naming the bound. |
| `close_window(&mut self)` | Closes the window as a desktop does: `Env::foreground` turns false, the `on_window_close` handlers run, and their holds are waited for up to `MAX_CLOSE_WAIT_MS`. The app stays, so the test can look at what was saved. | With the first panic of a handler. |
| `now_ns(&self) -> i64` | The clock. | never |

## Pointer input

Positions are in dp from the viewport's top left. One finger, pointer 0; `secondary_click`, `hover` and `hover_end` are a mouse's.

| Method | Does | Fails |
| --- | --- | --- |
| `tap(&mut self, find: &Finder)` | Finds one node, presses at its middle, holds 30 ms, lifts; the tap's handler runs at the lift. Draws no frame. When the previous tap lifted less than `DOUBLE_TAP_NS` ago, the clock first moves past that time, so two taps on an element with a double-tap handler stay two taps. | The finder's failures, and "the node with ... has no size on screen to touch". |
| `tap_at(&mut self, x_dp: f32, y_dp: f32)` | The same at a point. | never |
| `double_tap(&mut self, find: &Finder)` | Two taps at the node's middle, the second 100 ms after the first lifted; an element with a double-tap handler gets it on the second. | As `tap`. |
| `secondary_click(&mut self, find: &Finder)` | A right click at the node's middle: the mouse's secondary button goes down, stays down 30 ms and lifts; the `on_secondary_click_at` handler runs at the lift. Draws no frame. | As `tap`. |
| `hover(&mut self, x_dp: f32, y_dp: f32)` | A mouse pointer that is not pressed moves to a point (`App::hover` at the clock): the `on_hover_change` handlers of the element it leaves and the one it comes over run, and `app().cursor()` then answers for the point. Draws no frame; `settle` draws a hover fill to its end. | never |
| `hover_end(&mut self)` | The pointer leaves the window (`App::hover_end`): the hovered element's handler gets `false`, and the cursor is the default one. Draws no frame. | never |
| `drag(&mut self, from_dp: (f32, f32), to_dp: (f32, f32), steps: u32)` | Down at `from_dp`, `steps` moves one `FRAME_NS` apart with a frame drawn after each, up at `to_dp`. A pan sees its start, updates and end. | `steps == 0`: "a drag needs at least one step". |
| `wheel(&mut self, at_dp: (f32, f32), delta_dp: (f32, f32))` | One wheel notch at `at_dp`: a `ScrollInputPhase::Step` of `delta_dp` (a negative y moves the content up), then a frame. The innermost scroll view under the point whose handler takes it moves; a view at its edge passes it outwards. | never |
| `trackpad_scroll(&mut self, at_dp: (f32, f32), deltas_dp: &[(f32, f32)], release_dp: (f32, f32))` | A `Begin` with the first delta (it picks the axis), one `Update` per delta one `FRAME_NS` apart with a frame drawn after each, then an `End` with `release_dp`, the release velocity in dp/s. No frame after the end: a fling it starts runs in the frames the test draws. | `deltas_dp` empty: "a trackpad scroll needs at least one move". |
| `long_press(&mut self, find: &Finder)` | Down, frames until the clock is `LONG_PRESS_MS` plus one frame past the press (the long press is a timer that fires from a frame), up, then one frame. | As `tap`. |

Raw events stay possible through `app_mut()`.

## Finders and the accessibility tree

```rust
pub struct Finder { /* a label, a role, or both */ }
impl Finder {
    pub fn label(label: &str) -> Finder
    pub fn role(role: accesskit::Role) -> Finder
    pub fn and_role(self, role: accesskit::Role) -> Finder
}

#[non_exhaustive]
pub struct FoundNode {
    pub id: accesskit::NodeId, pub role: accesskit::Role, pub label: Option<String>,
    pub bounds_dp: accesskit::Rect, pub disabled: bool,
}
impl FoundNode { pub fn middle_dp(&self) -> (f32, f32) }

impl TestApp {
    pub fn tree(&mut self) -> &accesskit::TreeUpdate
    pub fn node(&mut self, find: &Finder) -> FoundNode      // exactly one
    pub fn nodes(&mut self, find: &Finder) -> Vec<FoundNode> // any number
    pub fn shows(&mut self, find: &Finder) -> bool
    pub fn value_of(&mut self, find: &Finder) -> Option<String>
    pub fn accessibility_click(&mut self, find: &Finder)
    pub fn accessibility_action(&mut self, find: &Finder, action: accesskit::Action) -> bool
}
```

A finder matches a node whose label equals the given one exactly and whose role is the given one.
The role is an `accesskit::Role`, the role the tree carries; the crate re-exports `accesskit`, so a
test needs no dependency of its own. `bounds_dp` is the node's painted box in absolute dp, or an
empty rectangle for a node with no size (an announcement).

- `tree` builds `App::accessibility_tree` the first time it is asked for, and again whenever the app
  reports a change of it (`App::take_accessibility_change`); the build is kept until then. A change of
  semantics is in the next `tree` at once; a change of layout, text or scroll position waits for the
  frame that paints it. Each build is checked as the platform adapter would take it
  (`accesskit_consumer::Tree::new` panics on a malformed tree). Building hands the waiting
  announcements over, as on a phone: read `counts().pending_announcements` before any finder. For the same reason it takes the app's note of a change and its urgency: a test of `take_accessibility_change` or `accessibility_urgency` reads them through `app_mut()` before any finder.
- `node` fails with the labels or the nodes of that role the tree has, never a node's value: "no
  node with label \"Save\" and role Button; 3 nodes have role Button: \"Cancel\", \"Open\",
  \"Delete\"", "no node with label \"Save\"; labels in the tree: ...", or "2 nodes with label
  \"Save\"; give a role to pick one". At most 12 labels are listed.
- `value_of` returns the value of the one node found, for the test to compare. A failure message
  never prints it, so a test log holds no field text.
- `accessibility_click` sends `Action::Click` through `App::accessibility_action` and fails with "the
  click on label \"Save\" was refused" when the app refuses it (a disabled element, or one that is not
  clickable). `accessibility_action` returns the app's answer: false when it refuses, for the negative
  tests of a rejected action.

## The scene, state and rest

| Method | Does | Fails |
| --- | --- | --- |
| `scene(&self) -> &Scene` | The last drawn scene. | never |
| `app(&self) -> &App`, `app_mut(&mut self) -> &mut App` | The `App`, for anything the harness lacks. | never |
| `update<R>(&mut self, f: impl FnOnce() -> R) -> R` | `App::update`: runs `f` in the app's runtime and flushes. | As `App::update`. |
| `counts(&self) -> framebind_core::testing::AppCounts` | `AppCounts::of` the app. | never |
| `assert_at_rest(&mut self)` | The next frame is not drawn and `next_deadline_ns()` is `None`. | "a frame is wanted at rest", "a deadline is set at rest: N ns". |
| `assert_steady(&mut self)` | Three warm-up frames, then ten, each after `repaint_all` and each scene handed back. Each must show the same scene: the last warm-up frame's instance counts, and the capacities of the frame two before it, which was drawn in the same of the two scene buffers the frames take turns in, ask for no next frame, and leave the reactive-node, measure and layout-pass counts where they were; with `heap::CountingAllocator` installed, each also counts 0 heap operations. Then `assert_at_rest`. | The first thing that changed, naming it and the frame number. |

## Plugins

`TestNative` stays at `framebind_core::plugin::TestNative`; the crate re-exports it.

```rust
impl TestApp {
    pub fn install_native(&mut self, set_answers: impl FnOnce(&TestNative)) -> Arc<TestNative>
    pub fn with_native<V: View>(root: impl FnOnce() -> V, set_answers: impl FnOnce(&TestNative))
        -> (TestApp, Arc<TestNative>)
}
```

- `install_native` calls `TestNative::install_with(app, set_answers)` and draws one frame, so the
  answers are delivered. It answers calls made after it, by a handler, say.
- A call the root's build makes is held until a native side is set, and the first frame answers it
  `Missing`. `TestApp` draws that frame at creation, so `install_native` is too late for it:
  `with_native` installs the native side before the first frame, which delivers the answers.

## Plugin checks

The checks a plugin crate's tests share, so each crate writes its tests and not the scaffolding.
They are the Rust twins of `:host`'s Kotlin test fixtures (`WireVectors`, `MainSources`).

```rust
impl TestApp {
    pub fn bare() -> TestApp
    pub fn install_announcing_native(&mut self, set_answers: impl FnOnce(&TestNative))
        -> (Arc<TestNative>, Receiver<()>)
    pub fn deliver_plugins(&mut self)
}

pub mod plugin {
    pub fn assert_channel_contract(channel: Channel, manifest: &str)
    pub fn assert_channel_limit(app: &mut TestApp, channel: Channel, method: u32)
    pub fn assert_blocking_limit(app: &mut TestApp, handle: BlockingChannel, channel: Channel, method: u32)
    #[non_exhaustive]
    pub struct SentCall<'a> { pub id: u64, pub channel: &'static str, pub method: u32, pub sensitive: bool, pub payload: &'a [u8] }
    pub fn sent_calls(sent: &[Outgoing]) -> Vec<SentCall<'_>>
    pub fn delivered(channel: Channel, method: u32, reply: Vec<u8>) -> Payload
    pub fn assert_no_logging(src: &Path, extra_needles: &[&str]) -> Vec<PathBuf>
}
```

| Item | What it does | Fails |
| --- | --- | --- |
| `TestApp::bare()` | An app whose root is one empty element, with no native side. | never |
| `install_announcing_native(set_answers)` | `install_native` behind a native side that sends `()` on the receiver for each message, after the `TestNative` recorded it. A test on another thread waits on it with `recv_timeout` instead of polling. | "install_announcing_native needs an app with no held call and no listener", when the app sent anything as it was installed: use it on an app such as `bare`'s. |
| `deliver_plugins()` | `App::deliver_plugin` until nothing ran, those queued by a callback included, at most 32 times; after the 32nd it only asks `App::plugin_work_pending`. | "deliveries still waiting after 32 of them". |
| `assert_channel_contract(channel, manifest)` | Reads the `[package.metadata.framebind]` table of `manifest` (pass `include_str!("../Cargo.toml")`), skipping blank lines and `#` comments in it, and needs exactly `kind = "plugin"`, `channel`, `sensitive` and `max-message`, in that order, each as `key = value` and equal to `Channel::name`, `is_sensitive` and `message_limit`. A value elsewhere in the file, in a comment or with more digits does not pass. | The key and both values. |
| `assert_channel_limit(app, channel, method)` | Replaces the native side with one that answers the channel's calls with an empty reply, and sets aside what the app sent before (a listening root's `Listen`), then from the UI thread (`Channel::call`) and from another thread (`Channel::blocking`): a message of the channel's limit on `method` is sent alone, on the channel, with its flag and whole length, and answered; one a byte longer is refused `TooLarge`. | What differed, and which form. |
| `assert_blocking_limit(app, handle, channel, method)` | The blocking form on a handle a client made from `channel`. The call at the limit is checked as the native side gets it, before its reply. | As above; also, at once, when the handle calls another channel. |
| `sent_calls(sent)` | The `Call`s among what `TestNative::take` returned, borrowed: the payload is not copied, so a sensitive one is still wiped. `SentCall`'s `Debug` prints the payload's length only. | never |
| `delivered(channel, method, reply)` | `reply` as a blocking call on `channel` returns it: the `Payload` holds `reply`'s own buffer, and the app and fake native side it used are gone, so a test that counts wiped or freed blocks sees only the reply's. | When the call fails. |
| `assert_no_logging(src, extra_needles)` | Reads every `.rs` file under `src` at test time and fails on a printing macro, `dbg!`, the `log` crate, the standard streams or one of `extra_needles` (an Apple half passes the system's log functions), at the start of a name, on any line, comments included. Returns the files it read. | Each line as `path:line`; also when the walk did not find `src/lib.rs`. |

```rust
pub mod wire_vectors {
    pub struct Vector<'a> { pub name: &'a str, pub line: &'a str, pub fields: &'a str, pub hex: &'a str, pub reason: &'a str }
    #[non_exhaustive]
    pub enum VectorError { BadLine { line: usize }, OddLength, NotLowerHex, BadRepeat, NotAPair }
    pub fn sections(text: &str) -> Result<(Vec<Vector<'_>>, Vec<Vector<'_>>), VectorError>
    pub fn hex_bytes(hex: &str) -> Result<Vec<u8>, VectorError>
    pub fn hex_field(value: &str) -> Result<Vec<u8>, VectorError>
    pub fn hex_text(bytes: &[u8]) -> String
    pub fn text_field(value: &str) -> Result<String, VectorError>
    pub fn pairs(fields: &str) -> Result<Vec<(&str, &str)>, VectorError>
}
```

- `sections` reads the three-part form: `name => fields => hex` before the comment line
  `# invalid`, `name => hex => reason` after it, comments and blank lines skipped, the separator
  exactly ` => `. A line with another number of parts is `BadLine` with its number, counted from 1.
- `hex_bytes` is the one hex rule: lower-case digits, two a byte, nothing else. An upper-case
  digit, a sign or any other character is `NotLowerHex`, an odd count `OddLength`. A file of
  another form (the HTTPS plugin's `name => hex`) reads its own lines and uses it.
- `hex_field` is a hex field of the three-part form: `-` is no bytes, and `{n}` after a byte
  stands for it n times in all (`61{3}` is `616161`). `text_field` is the same for a text field,
  with `{n}` after a character. A `{n}` with nothing before it, no `}`, a count of 0 or not a
  number, or a value past 64 MiB is `BadRepeat`.
- `hex_text` writes bytes as `hex_field` reads them (`-` for none); `pairs` splits a valid line's
  fields at ` | `, then each at its first `=` (`NotAPair` without one).
- Every error's `Display` is a fixed sentence; a test names the line in its own message.

### A platform half with no host: `plugin::half`

```rust
pub mod half {
    pub struct HalfDriver;    // closes the half when it drops
    impl HalfDriver {
        pub fn new(half: Arc<dyn PlatformHalf>) -> HalfDriver
        pub fn call(&self, method: u32, payload: Vec<u8>) -> CallTicket
        pub fn cancel(&self, ticket: &CallTicket)
        pub fn listen(&self) -> EventLog
        pub fn unlisten(&self)
        pub fn close(&self)
        pub fn wait_for_calls(&self)
        pub fn wait_for_hooks(&self)
    }
    pub struct CallTicket;
    impl CallTicket {
        pub fn id(&self) -> u64
        pub fn answer(&self) -> Result<Vec<u8>, PluginError>
        pub fn try_answer(&self) -> Option<Result<Vec<u8>, PluginError>>
    }
    pub struct EventLog;
    impl EventLog {
        pub fn wait_next(&self) -> SentEvent
        pub fn take(&self) -> Vec<SentEvent>
    }
    #[non_exhaustive]
    pub struct SentEvent { pub event: u32, pub payload: Vec<u8> }
    impl SentEvent { pub const fn new(event: u32, payload: Vec<u8>) -> SentEvent }
}
```

`HalfDriver` runs one `PlatformHalf` with the threads and the order a host gives it: calls on
`concurrency` threads named `framebind-plugin`, in arrival order; `cancel`, `listen`, `unlisten` and
`close` on one thread named `framebind-plugin-control`, in the order asked. Its methods queue the
work and return, as a host does; only the ones below that wait do.

| Item | What it does | Fails |
| --- | --- | --- |
| `call(method, payload)` | Queues a call, marked as the half's channel says. One over the channel's limit is answered `TooLarge` and one after the close `HostGone`, unseen by the half. | never |
| `cancel(ticket)` | A call no thread took never reaches the half; one the half has gets its flag set, then the half's `cancel`; one that was answered is left alone, its answer still in the ticket. No answer comes after it returned. | never |
| `listen()`, `unlisten()` | Queue the hook. Events go to the newest `EventLog` between the two, whichever listen's `HalfEvents` sent them, as a host delivers them, so a half that sends an ended watch's event is caught. An event over the limit is dropped. | A second `listen`, or an `unlisten` with none. |
| `close()` | Ends every pending call `HostGone`, then queues `cancel` for each call the half has and `close`. Once; a dropped driver closes too. | never |
| `wait_for_calls()` | Waits until each queued call's `call` returned. | After 10 s. |
| `wait_for_hooks()` | Waits until each queued hook returned. | When a hook panicked since the last wait (a host ignores it), naming it; after 10 s. |
| `CallTicket::answer()` | Waits for the answer: a reply over the limit is `TooLarge`, a `call` that panicked is `HALF_FAILED_CODE`. | For a cancelled call; after 10 s. |
| `CallTicket::try_answer()` | The answer, if it came: after `wait_for_calls`, `None` shows that a cancelled call answers nothing. | never |
| `EventLog::wait_next()`, `take()` | The next event, waited for; every event that came so far. `SentEvent`'s `Debug` prints the payload's length only. | `wait_next` after 10 s, or once nobody listens. |

The driver's queues have no bound, so it never answers `Busy`, its threads end with the close and
not when idle, and it hands an error's message over uncut. Three things a host does stay unseen
under it. Two calls, or two hooks, can run on different threads, since a host's thread ends after
30 s idle: a half that sets a thread up once sets up each thread it is called on. A `cancel` is
dropped when 1,024 wait or the OS refuses the control thread: the half then sees only
`HalfCall::is_cancelled`. When the OS refuses that thread at the close, `close` never runs.
A test of the close calls `close()`, then `wait_for_hooks()`: a panic in the close of a dropped
driver fails no test.

## Pictures

The fake image ports, so a test shows pictures with no platform. The ports are
`framebind_core::image`'s ([`framebind-core`](https://docs.rs/framebind-core/0.1.0/framebind_core/)).

```rust
pub mod images {
    pub struct FakeDecoder;   // implements ImageDecoder; Default
    impl FakeDecoder {
        pub fn new() -> FakeDecoder
        pub fn encode(width_px: u32, height_px: u32, rgba: [u8; 4]) -> Vec<u8>
        pub fn fail_next_header(&self, error: ImageError)
        pub fn fail_next_decode(&self, error: ImageError)
        pub fn headers(&self) -> u32
        pub fn decodes(&self) -> u32
        pub fn close_gate(&self) -> Gate
    }
    pub struct Gate;
    impl Gate {
        pub fn wait_parked(&self, timeout: Duration) -> bool
        pub fn open(self)
    }
    pub struct FakeAssets;    // implements AssetReader; Default
    impl FakeAssets {
        pub fn new() -> FakeAssets
        pub fn insert(&self, path: &str, bytes: Vec<u8>)
        pub fn fail(&self, path: &str, error: ImageError)
        pub fn reads(&self) -> u32
    }
}

impl TestApp {
    pub fn with_decoder<V: View>(root: impl FnOnce() -> V, decoder: Arc<dyn ImageDecoder>)
        -> TestApp
}
```

- `FakeDecoder` reads a 16-byte test format, `encode`'s: `FBTI`, the width and the height as
  little-endian `u32`s, and one straight RGBA colour. So a test declares any sides, past the caps
  too, in 16 bytes. `header` checks the sides as `ImageHeader::new` does; other bytes are
  `Malformed` (wrong length) or `Unsupported` (another magic). `decode` scales the sides down to fit
  the ask with the aspect kept, never up, and fills every pixel with the colour premultiplied; the
  picture is opaque when the alpha is 255.
- `fail_next_header` and `fail_next_decode` queue errors that answer the next calls of that kind,
  in order; `headers` and `decodes` count the calls, scripted and parked ones included.
- Each call is counted, then answers `Cancelled` if its token is cancelled, with no scripted error
  used; then a scripted error answers. A decode then passes the gate and checks its token again,
  so a token cancelled while the gate holds the decode answers `Cancelled` when the gate opens.
- `close_gate` parks every later decode, before it decodes, until the `Gate` is opened or dropped,
  so a test can hold work on another thread. `wait_parked` waits for one more decode to park, at
  most `timeout`, which is a hang guard. A decode parked past 30 s panics.
- `FakeAssets` answers `Cancelled` for a read with a cancelled token, `NotFound` for a path with
  no bytes, `TooLarge` past the cap, and a path's scripted error on every read of it. Its `Debug`
  prints counts only.
- `with_decoder` installs `decoder` before the first frame. Keep a clone of a `FakeDecoder` to
  script it and read its counts.

## Heap counting

```rust
pub mod heap {
    pub struct CountingAllocator;
    pub fn count<R>(f: impl FnOnce() -> R) -> (R, u64)
    pub fn is_installed() -> bool
}
```

An opt-in global allocator that wraps the system's and counts the allocations, zeroed allocations,
reallocations and frees of the calling thread while `count` runs. Counting per thread keeps parallel
tests apart with no lock, and the UI thread is the thread that rule is about; work on other threads is
not counted.

```rust
// in the test crate's root, or under #[cfg(test)] in its lib.rs:
#[global_allocator]
static HEAP: framebind_test::heap::CountingAllocator = framebind_test::heap::CountingAllocator;

// in a test:
let (drawn, ops) = framebind_test::heap::count(|| app.app_mut().frame(now));
```

- `count` panics with "framebind_test::heap::CountingAllocator is not this test binary's global
  allocator" when it is not installed, so a test cannot pass by measuring nothing. `is_installed` is
  true once the allocator served a call. Counts do not nest: a `count` while this thread already counts panics ("heap::count calls do not nest"), so a `count` around `assert_steady`, which counts too, panics.
- `MUTEX_BOX_OPS` is what a `std::sync::Mutex` costs at its first lock, and again at its drop: 1 on
  Apple systems, 0 on the others. An exact count with it added for each such lock and drop holds on
  every system.
- `assert_steady` counts `App::frame` and nothing else: the clock step, `repaint_all`, the
  comparisons and `recycle_scene` run outside the count.
- `framebind_android::app!` installs its own global allocator (`ZeroOnFree`), and a binary holds one:
  put the counter in the test binary of the app's UI crate (an `rlib`), not in the `cdylib` with the
  `app!` line. A crate that forbids `unsafe` can install it.

## Freed secrets

```rust
pub mod free_spy {
    pub struct FreeSpy;
    pub fn watch<R>(marker: &'static str, f: impl FnOnce() -> R) -> (R, u32)
    pub fn watch_every_thread<R>(marker: &'static str, f: impl FnOnce() -> R) -> (R, u32)
    pub fn boxed_secret_frees() -> u32
}
```

An opt-in global allocator for a test that pins an order: a secret's bytes must be wiped before their
block is freed. `watch` runs `f` and returns its value with the number of blocks the calling thread
freed while it ran that held `marker` (a `'static` literal, so the heap copies of it are the code
under test's own). A buffer that wipes itself frees zeros, so it counts none; a plain `String` that
reallocates or drops counts one. A reallocation is a new block, a copy and a free of the old block,
so a growing buffer always frees its old bytes.

```rust
// in the test binary's root:
#[global_allocator]
static SPY: framebind_test::free_spy::FreeSpy = framebind_test::free_spy::FreeSpy;

// in a test:
let (ran, freed) = framebind_test::free_spy::watch("hunter2", || app.ime_edit(edit));
assert_eq!(freed, 0);
```

- `watch` panics when the marker is empty (it would match every block), and when `FreeSpy` is not
  this binary's global allocator: it frees a control block first and checks it is counted, so a test
  cannot pass by watching nothing. Watches do not nest.
- `watch_every_thread` counts what any thread of the binary frees while `f` runs, for code that hands
  a text to a thread of its own. Its calls take turns, and each test has a marker of its own.
- A binary holds one global allocator: it installs `FreeSpy` or `heap::CountingAllocator`, not both.
  Put the spy in its own test binary, as `framebind-test/tests/secret_order.rs` and
  `framebind-widgets/tests/secret_collapse.rs` do. A crate that forbids `unsafe` can install it.
- `boxed_secret_frees` boxes a 32-byte marker secret, lends it to a reader, drops it and returns how
  many freed blocks held it: 1 when the build keeps the box on the heap, 0 when a compiler moved it
  off the heap (forge's `heap2stack`). It lives in the library because forge inlines the allocator
  shim into the crate that declares the `#[global_allocator]`. `tests/boxed_secret_freed.rs` asserts
  1, in its own binary with `FreeSpy` installed. It panics as `watch` does when `FreeSpy` is not
  this binary's global allocator.

## The fixture font

```rust
pub const FIXTURE_FONT: &[u8]
pub fn painter() -> TextPainter
```

`FIXTURE_FONT` is M+ 1p Regular subset to Basic Latin, Latin-1 and general punctuation (35,016
bytes), under the SIL Open Font License 1.1; `crates/framebind-test/fonts/` holds the font, its
licence and a README with the subset command and the hash. `painter()` builds a `TextPainter` over it
for a test that builds its own `App`. The path of the font stays inside the crate's folder, so
`cargo package` includes it.

## Limits

- **Latin only.** Text in other scripts shapes to missing glyphs; pass your own painter.
- **Unit tests of the lower crates.** The `src/` unit tests of `framebind-core`, `framebind-text`,
  `framebind-layout` and `framebind-render` cannot use the harness: a crate's unit tests are a second
  build of that crate, so the harness's `App` is a different type. Their integration tests under
  `tests/` can.
- **A change of layout, text or scroll position is in the tree after the frame that paints it.** A change of semantics shows at once. A test that changed layout calls `frame` or `settle` first.
- **600 frames is short for a long animation:** `settle_within` takes the bound.
- **The counting allocator is per binary.** It is opt-in, and not in an app's `cdylib`.
