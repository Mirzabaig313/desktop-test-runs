# Building on Framebind: brief for coding agents

> **For the developer:** copy this file whole into your app's repository as `AGENTS.md` or `CLAUDE.md`. It describes Framebind **0.1.0**; check it against the version you use before relying on it. The links are relative to `docs/guides/` of <https://github.com/Framebind/Framebind>; in your own repository, replace them with URLs.

You are working on an app built with Framebind, a cross-platform UI framework in Rust that draws its own UI on the GPU and is hosted by a thin platform layer: Kotlin on Android, Swift on the iPhone and the Mac, Rust on Linux and Windows. Read this whole file before writing code. It is a rulebook and a set of recipes; the details are in the linked guides.

## 1. What it is, and the mental model

- An app is Rust: a views crate (screens, widgets, logic) and a small crate for each platform with one `app!` line (`framebind_android::app!`, `framebind_apple::app!`, `framebind_desktop::app!`).
- The framework crates: `framebind-core` (signals, elements, layout, input, animation, accessibility, canvas, plugin channel), `framebind-widgets` (theme and widgets); `framebind-layout`, `framebind-text`, `framebind-render` underneath. `framebind-test` is the test harness: add it under `[dev-dependencies]` only, never `[dependencies]`.
- Platform features come through **plugins**: a Rust half for the app and a half for each platform (Kotlin on Android, Rust on the others), talking over a named channel.
- **Build once.** A view's `build` runs once and returns an `ElementId`. Nothing is rebuilt when state changes.
- **Bind to signals.** Everything that changes is a closure that reads a `Signal`; when it changes, only that closure runs.
- **Paint is read-only.** A canvas paint callback reads signals; it never creates or sets one.
- **The UI thread must stay free.** No blocking, no slow work on it, and no frame requested at rest.
- Sizes are dp. Colours, type and spacing come from theme roles and tokens.

## 2. Rules you must never break

1. **No frames at rest, no heap operation per steady frame.** Check: `app.assert_at_rest()` and `app.assert_steady()` from `framebind-test`'s `TestApp` (after settling, the next frame is not drawn and `next_deadline_ns()` is `None`; [testing.md §5](testing.md#5-nothing-at-rest-and-no-heap-operations-per-steady-frame)). Reason: battery and frame time.
2. **Never log user text, payloads or secrets**, on either side of JNI; Kotlin never logs. Reason: logs leave the device.
3. **Secrets:** use `secret_field` over `EditBuffer::new_secret()`; read inside `with`, clear with `set_text("")`; never in a `String` you keep, a label, a snackbar or `Debug`. One rule decides what is secret: `InputKind::holds_secret`. Reason: masking and wiping depend on it.
4. **Every widget has an accessibility role and label** (`Semantics`); hide decoration and text the label already says. Reason: screen readers.
5. **Touch targets are at least `Controls::min_target`** (48 dp at `Touch` in the default look; read it from `theme_source(cx).get().controls`). Reason: usability rules.
6. **Theme roles only**: `ColorRole`, `TypeRole`, `SPACE`, `RADIUS`, resolved inside a binding that reads `Env::dark`. Never `Rgba(..)` in app or widget code. Reason: dark mode without rebuild.
7. **Struct-update syntax** for `LayoutStyle`, `Semantics`, `Edges`, `Offsets`, `Modifiers`: `..LayoutStyle::default()`. Reason: new fields are added.
8. **Only public API.** The lists in Framebind's [`docs/public-api/`](../public-api/), one file for each crate, are the truth: look a name up there, or in the docs `cargo doc -p framebind-core -p framebind-widgets` builds, before you use it. Never reach into framework internals or copy private framework code. Reason: internals change without notice.
9. **Tests first**, run on the development machine with `framebind-test`'s `TestApp` (no device); copy no helper from the framework. Never weaken a test to make it pass.
10. **`Semantics::disabled` does not stop touch handlers.** A disabled widget drops or ignores its own `on_tap`, or passes its enabled value to `BuildCx::bind_enabled`. Reason: it only removes focus and accessibility actions.
11. **A dialog is built in a screen's root column**, never inside a scroll view. Reason: it covers the window from anywhere in a screen, but goes with the scrolled content when that is scrolled out of view.
12. **One `snackbar_host` per screen that shows snackbars**; never show one while a dialog is open. Reason: it goes to the last live host and cannot be reached under a dialog.
13. **Plugin limits match on both sides**: Kotlin `maxMessage` equals Rust `Channel::max_message`, and `sensitive` is `true` for a `Channel::secret` and `false` for a `Channel::plain`. A call whose flags differ fails with `PluginError::BadMessage`; nothing compares the limits at run time.
14. **Never call `BlockingChannel::call` on the UI thread** (a debug assertion). Reason: it parks the thread.
15. **Make signals, tickers and springs in `build`**, not in a handler or effect run: a handler call's scope is disposed at the next call. Write to signals from handlers.
16. **No app names in code meant to be shared**, and no new dependency (crates.io, Maven, Gradle) without the app owner's approval.

## 3. Recipes

All snippets compile against the current API (2026-11-15). Imports come from `framebind_core`, `framebind_core::plugin` and `framebind_widgets`.

**State: signal, memo, effect, cleanup.**
```rust
let count = signal(0_u32); // made in the build: lives as long as the view
let even = memo(move || count.get().is_multiple_of(2)); // notifies only when it flips
effect(move || {
    let _now_even = even.get(); // tracked: runs again when `even` changes
    on_cleanup(|| {}); // before the next run, and when the view goes
});
row((
    text(move || count.get().to_string()).style(TypeRole::Title),
    button(|| "+1".to_owned()).on_tap(move || count.update(|n| *n += 1)),
))
```

**A screen with layout.**
```rust
column((
    text(|| "Settings".to_owned()).style(TypeRole::Title),
    scroll_view((column((
        text(|| "Account".to_owned()).style(TypeRole::Headline),
        text(|| "Signed in".to_owned()).color(ColorRole::OnSurfaceMuted),
    ))
    .gap(SPACE.s)
    .padding(SPACE.l),)),
))
.grow(1.0) // the screen fills the height; the scroll view takes what is left
```

**A list of thousands of rows** (one fixed row height, or `.measured()` for rows as tall as their content; only visible rows are built). Pull to refresh is `.refresh(..)`, headers that stay at the top are `.sticky_rows(..)`, and tiles in columns are `virtual_grid`; do not build them by hand ([building-an-app.md §9](building-an-app.md#9-lists-with-thousands-of-rows)).
```rust
virtual_list(
    move || items.with(Vec::len),
    56.0,
    move |i| text(move || items.with(|v| v.get(i).map(|n| n.1.clone()).unwrap_or_default())).max_lines(1),
)
.key(move |i| items.with(|v| v.get(i).map(|n| n.0))) // key by id when items move
```

**A form with validation and a secret field.**
```rust
let email = signal(EditBuffer::new(""));
let password = signal(EditBuffer::new_secret());
let error: Signal<Option<&'static str>> = signal(None);
let submit = move || {
    if !email.with(|b| b.text().contains('@')) {
        error.set(Some("Enter your email.")); // the field shows and announces it
        return;
    }
    error.set(None);
    password.update(|b| b.set_text("")); // clear the secret once used
};
column((
    text_field(email)
        .placeholder("Email")
        .kind(InputKind::Email)
        .error(move || error.get().map(str::to_owned)),
    secret_field(password).placeholder("Password").on_enter(EnterAction::Go, submit),
    button(|| "Sign in".to_owned()).on_tap(submit),
))
```

This form was compiled on 2026-11-17 inside a function returning `impl View` (a scratch test, `cargo test --no-run`: no error); it was not run.

**Navigation and Back.** One navigator per app; the root closure receives its handle.
```rust
let (nav, screens) = navigator(|nav| home(nav));
// In a pushed screen's build, to ask before leaving:
cx.on_back(e, signal(true), move |event| {
    if event == BackEvent::Invoked {
        if dirty.get_untracked() {
            ask.set(true); // opens a "Discard changes?" dialog
        } else {
            nav.pop();
        }
    }
    true
});
```

**A dialog and a snackbar.**
```rust
let open = signal(false);
snackbar_host(column((
    button(|| "Delete".to_owned()).on_tap(move || open.set(true)),
    dialog(open, || "Delete note?".to_owned(), text(|| "It is gone for good.".to_owned()))
        .button(|| "Cancel".to_owned(), || {})
        .button(|| "Delete".to_owned(), || {
            // Runs after the dialog closed, so the snackbar is reachable.
            snackbar("Deleted").button("Undo", || show_snackbar("Restored")).show();
        }),
)).grow(1.0))
```

**Async work with pending and failure states** (a plugin call made in the build is cancelled if the view goes).
```rust
let state = signal(None::<Result<String, PluginError>>); // None: pending
let _call = framebind_plugin_demo::device_info(move |r| state.set(Some(r.map(|i| i.model))));
let line = text(move || state.with(|s| match s {
    None => "Asking…".to_owned(),
    Some(Ok(model)) => model.clone(),
    Some(Err(PluginError::Missing)) => "Not available".to_owned(),
    Some(Err(_)) => "Could not read".to_owned(),
}));
```

**A timer and an animation.**
```rust
let shown = signal(false);
let y = spring(move || if shown.get() { 0.0 } else { 80.0 }, SpringConfig::SNAPPY);
let child = button(|| "Show".to_owned())
    .on_tap(move || {
        shown.set(true);
        after(2_000, move || { shown.try_set(false); }); // the view may be gone by then
    })
    .build(cx);
cx.bind_transform(e, move || Transform::translate(0.0, y.get()));
```

**A custom canvas widget.**
```rust
let source = theme_source(cx);
let style = LayoutStyle { height: Dimension::Dp(8.0), ..LayoutStyle::default() };
let e = cx.canvas(style, move |p| {
    let c = source.get().colors; // resolve roles inside: a theme change repaints
    let (w, h) = p.size();
    p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [h / 2.0; 4], c.outline);
    p.fill_rect(PaintRect::new(0.0, 0.0, w * level.get().clamp(0.0, 1.0), h), [h / 2.0; 4], c.primary);
});
cx.bind_semantics(e, move || Semantics {
    role: Role::Image,
    label: Some("Storage used".to_owned()),
    value: Some(format!("{:.0}%", level.get() * 100.0)),
    ..Semantics::default()
});
```

**An app-local plugin call** (the Rust half; channel under your app's reverse-DNS name).
```rust
pub const CHANNEL: Channel = Channel::plain("com.example.notes.locale").max_message(128);

pub fn locale(on_reply: impl FnOnce(Result<Locale, PluginError>) + 'static) -> CallHandle {
    CHANNEL.call(1, Vec::new(), move |r| on_reply(r.and_then(|p| decode(&p))))
}

fn decode(payload: &Payload) -> Result<Locale, PluginError> {
    let mut r = Reader::new(payload);
    let tag = r.str().map_err(|_| PluginError::BadMessage)?;
    let uses_24_hour = r.bool().map_err(|_| PluginError::BadMessage)?;
    r.finish().map_err(|_| PluginError::BadMessage)?; // no trailing bytes
    if tag.is_empty() || tag.len() > 64 { return Err(PluginError::BadMessage); }
    Ok(Locale { tag: tag.to_owned(), uses_24_hour })
}
```

**Reading host state** (`Env`: dark mode, safe area, font scale, power saving, foreground, focus).
```rust
let env = cx.env();
let source = theme_source(cx);
// The root pads by the system bars and the keyboard with `.safe_area()`, once:
// column((screens,)).safe_area().background(ColorRole::Background)
cx.bind_visual(e, move || Visual::default().background(source.get().colors.background));
let big = memo(move || env.font_scale.get() >= 1.5);
let calm = memo(move || env.power_saving.get()); // step animations less often
```

## 4. When something is missing

1. **Look for an existing package first** (a crate or plugin someone already wrote on this framework).
2. **If there is none, build it in the app**, following [`extending.md`](extending.md):

| Need | Build it as |
| --- | --- |
| A control that does not exist (badge, stepper, date picker) | A composed widget from existing widgets |
| A drawn control (rating, chart, gauge) | A canvas widget |
| A variation of a widget (loading button, field with an error line) | A wrapper widget; override its `Semantics` if needed |
| A layout the containers cannot express | Your own elements with `LayoutStyle`; know the limits |
| Motion | `spring`, `tween`, `ticker`, a ticker that sleeps between steps |
| A platform feature or vendor SDK | An app-local plugin (Rust half + Kotlin half) |
| Logic or data | A plain Rust crate; slow work off the UI thread, its result back through `spawn` or a `ui_channel` ([extending.md §8.3](extending.md#83-slow-work-what-is-supported-today)) |
| A native Android view (map, WebView, video) | Not supported: launch a full-screen activity through a plugin |
| Images | Exists: `image(Image)`; Linux and Windows show PNG, JPEG, WebP and still GIF files (section 6) |

3. **Structure it as a separate crate from the start** (and a separate Gradle module for a plugin's Kotlin half), so it can be shared later.
4. **Three rules make it shareable**: public API only; no app names in it; tests that run without a device.

## 5. Verify before saying done

Run from the workspace root, with `CARGO_INCREMENTAL=0` on cargo commands. Report failures exactly as printed.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps
cargo deny check
# the SDK's folder is a Mac's; Linux: $HOME/Android/Sdk, Windows: %LOCALAPPDATA%\Android\Sdk
ANDROID_NDK_HOME="$HOME/Library/Android/sdk/ndk/30.0.16248370" \
  cargo ndk -t arm64-v8a clippy -p <your-android-crate> --all-targets -- -D warnings
framebind build                 # the Android APK; also: framebind build mac, ios, linux, windows
```

`cargo deny check` needs a `deny.toml` in the app's folder, or it refuses every licence. This one accepts what the framework brings:

```toml
[graph]
targets = [
  "aarch64-linux-android",
  "aarch64-apple-darwin",
  "aarch64-apple-ios",
  "x86_64-unknown-linux-gnu",
  "x86_64-pc-windows-msvc",
]

[licenses]
allow = ["MIT", "Apache-2.0", "ISC", "Zlib", "Unicode-3.0"]
confidence-threshold = 0.93

# The app's own crates carry no licence and are not published.
[licenses.private]
ignore = true

[[licenses.exceptions]]
crate = "framebind-test"
allow = ["OFL-1.1"]

[[licenses.exceptions]]
crate = "framebind-apple"
allow = ["BSD-3-Clause"]

[[licenses.exceptions]]
crate = "framebind-accesskit-android"
allow = ["BSD-3-Clause"]
```

With no device: every behaviour is tested through `TestApp` from `framebind-test` (frames, input, the accessibility tree, `TestNative` for plugins), a dev-dependency line in the crate's `Cargo.toml` (`framebind-test = "=0.1.0"` under `[dev-dependencies]`), and a plugin's Kotlin half in JVM unit tests with `:host`'s test fixtures, `PluginTesting` and `TestPluginHost` ([writing-a-plugin.md §8](writing-a-plugin.md#8-testing-the-rust-half-with-testnative)). Say plainly what was not checked on a device (the Kotlin half's work on the main looper and the platform, the look, frame times). Never use `adb` unless the developer says the phone is free. Delete temporary files; `git status` shows only intended changes.

## 6. What does not exist: do not invent it

- **HEIF and AVIF on Linux and Windows**: the hosts there decode PNG, JPEG, WebP and the first frame of a GIF ([building-an-app.md](building-an-app.md#images)); another format fails with `ImageError::Unsupported`. An app whose `framebind-desktop` has `default-features = false` decodes no file. No animated images on any system.
- **An app's assets in a desktop build**: `framebind build` puts no `assets` folder beside a Linux or Windows program. Copy it there yourself, or compile the picture in (`Image::from_static`).
- **Glass on Direct3D 11**: the Glass look draws solid surfaces on most Windows PCs, which draw with Direct3D 11.
- **Notifications**: `framebind-plugin-notifications` has a half for Android (Kotlin, `:plugin-notifications`), one for the iPhone and the Mac (`framebind-plugin-notifications-apple`) and one for Linux and Windows (`framebind-plugin-notifications-desktop`). On an iPhone and a Mac `LockScreen::Hidden` posts the title, which a locked screen can show. On Windows every post answers `Unavailable` for an app with no app id, or with one over 128 characters: the host gives Windows `desktop.id` of `framebind-desktop.properties`. An app's notification and a click on it worked in tests on Windows Server and a Windows 11 on Arm; a person has seen one on a Windows 10 PC, and none on Linux. How to add and use it: [Notifications](building-an-app.md#notifications).
- **A secure store that keeps other programs out on Linux and Windows**: `framebind-plugin-secure-store` has a half for each platform and keeps a token or a wrapped key. `SecureStore::app_only()` stores nothing on Linux and Windows (`TooWeak`), since any program of the user can read what is kept there; `any_strength()` accepts that. A Mac app without a provisioning profile gets `NotSigned`, and `framebind build mac` adds no profile. No biometrics. How to add and use it: [Secrets](building-an-app.md#secrets).
- **Embedded native views**: no map, WebView or video inside a screen (roadmap item 4).
- **Hot reload**: none; rebuild and reinstall (fast restart, then a hot-reload attempt, are planned: roadmap R-DX-4).
- **All five platforms finished**: all five have a host, but Linux and Windows have no screen reader support, ran with software graphics drivers only, and nothing outside Android is measured ([status](../status.md#platforms)). Web is not a target. A plugin needs a platform half for each system it runs on: Kotlin on Android, Rust on the others.
- **A published release**: until 0.1.0 is on crates.io, depend by path or git, pinned to a revision.
- **Arcs and paths on the canvas**: no ring or pie; rectangles, lines, polylines, shadows, text, icons and pictures only. The type `framebind_core::Path` exists, but `Painter` has no method that draws one.
- **Rotation**: `Transform` is a uniform scale and a translation, with no rotation. Input and accessibility follow a scale; a pan's `dx`, `dy`, `vx` and `vy` stay in screen dp, so divide them by `PanEvent::zoom` to move content by the finger.
- **Wrapping columns**; **bidirectional text and right-to-left layout** (planned: roadmap R-CORE-14, R-CORE-18).
- **An app's own font**: system fonts only today (an opt-in is planned, roadmap R-CORE-16).
- **Saving into a password manager**: a field with `.autofill(AutofillHint::..)` can be filled on Android and on the iPhone (built, not checked on a device; never hint a master password or a vault entry), but nothing is offered for saving, and on the Mac, Windows and Linux a hint does nothing; an app as an autofill provider is a planned package (roadmap R-OFF-23).
- **A helper text slot on `TextField`** (`TextField::error` is the one line under a field), and width/height options on `row`/`column`.
- **Date and time pickers** (planned as a package, roadmap R-OFF-6).
- **An async runtime** (`tokio`, `async-std`), by design. A value from another thread reaches the UI thread through `framebind_core::ui_channel` (a `UiSender` any thread may send through) or `framebind_core::spawn` (work on a pool thread, its result on the UI thread); both wake the host ([extending.md §8.3](extending.md#83-slow-work-what-is-supported-today), [reference](../reference/framebind-core.md#17-values-from-other-threads)).
- **A code generator for plugin halves.** A plugin's Kotlin half is unit-tested with `:host`'s test fixtures, `PluginTesting` and `TestPluginHost` ([writing-a-plugin.md §8](writing-a-plugin.md#8-testing-the-rust-half-with-testnative)).
- **Cross-building, signing and installers for Linux and Windows**: `framebind create`, `build` and `run` make and start an app for all five platforms, but a Linux app is built on Linux and a Windows app on Windows, and the result is an unsigned program in a folder and an archive ([building-an-app.md §1.9](building-an-app.md#19-an-app-for-linux-and-windows)). The Windows commands ran on GitHub's Windows Server only, not yet on a developer's own PC. X11 is not supported.
- **A template for a package or a plugin**: `framebind add` adds a Rust crate, or a plugin from a local folder, to an app that has an Android half; to start a package or a plugin of your own, copy `examples/widget-pack` or `plugins/demo`.

## 7. Mistakes agents typically make, and the correct form

| Wrong | Right |
| --- | --- |
| `let n = count.get(); text(move \|\| n.to_string())` | `text(move \|\| count.get().to_string())` |
| `signal(..)` inside an `on_tap` handler, read by a binding | Make it in `build`; write it from the handler |
| `LayoutStyle { width: .., height: .., padding: .., .. every field }` | `LayoutStyle { width: .., ..LayoutStyle::default() }` |
| `Visual::default().background(Rgba(30, 90, 200, 255))` | `Visual::default().background(source.get().colors.primary)`, with `let source = theme_source(cx);` in `build` |
| `format!` or `Vec::new()` inside a canvas paint callback | Precompute in `build`, or `&'static str` per state; `format!` is fine in `Semantics` |
| `Semantics { disabled: true, .. }` to block taps | Also skip the action in the handler |
| A dialog inside `scroll_view((..))` | The dialog in the screen's root column |
| `show_snackbar(..)` while a dialog is open | Show it from the dialog's action (runs after it closed) |
| A plugin call in the handler of a button built in `bind_children` | Make it in an `effect` or the build; the rebuilt button's scope cancels it |
| `plugin::on_event(..)` in a handler that runs on every tap | Listen once, in the build |
| A scroll view or `virtual_list` inside a scroll view with no length | `.fit()` or `.extent(dp)` |
| A step animation writing a signal every frame | Phase in a `Cell`, `Ticker::sleep` between steps |
| `s.set(..)` in an `after` callback | `s.try_set(..)`: the view may be gone |
| `TestNative::install(app)`, then answers set after it: the root's held calls are already sent | `TestApp::with_native(root, \|native\| native.answer(..))` for a call the root's build makes (the first frame answers a held call `Missing`, so the native side goes in before it), or `app.install_native(\|native\| native.answer(..))` for calls made after it; the answers are set first either way |
| A wrapping row with no width | Give it a width (`Dimension::Percent(100.0)`) |
| Inventing an API ("`Image::new`", "`button.enabled(..)`") | Look it up in the lists or in `cargo doc` (rule 8); if absent, see section 4 |

## 8. Where to read more

[building-an-app.md](building-an-app.md) (the full app guide), [extending.md](extending.md) (building and sharing what is missing), [writing-a-plugin.md](writing-a-plugin.md), [testing.md](testing.md), [component-contract.md](../component-contract.md), [reference/](../reference/), [public-api/](../public-api/).
