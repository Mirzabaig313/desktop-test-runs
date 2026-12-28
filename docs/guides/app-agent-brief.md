# Building on Framebind: brief for coding agents

> **For the developer:** copy this file whole into your app's repository as `AGENTS.md` or `CLAUDE.md`. It describes Framebind 0.1.0.

You are working on an app built with Framebind, a UI framework in Rust that draws its own UI on the GPU, on Android, the iPhone, the Mac, Linux and Windows. Read this whole file before writing code. The details are in the framework's [guides](https://github.com/Framebind/Framebind/tree/main/docs/guides).

## 1. The mental model

- An app is a views crate (screens, widgets, logic) and a small crate for each platform with one `app!` line (`framebind_android::app!`, `framebind_apple::app!`, `framebind_desktop::app!`).
- `framebind-core` has signals, elements, layout, input, animation, accessibility, the canvas and the plugin channel; `framebind-widgets` has the theme and widgets. `framebind-test` is the test harness, under `[dev-dependencies]` only.
- System features come through **plugins**: a Rust half for the app and a half for each platform (Kotlin on Android, Rust elsewhere), over a named channel.
- A view's `build` runs **once**. Nothing is rebuilt when state changes: what changes is a closure that reads a `Signal`, and only that closure runs again.
- A canvas paint callback only reads signals.
- The UI thread must stay free, and nothing asks for a frame at rest.
- Sizes are dp. Colours, type and spacing come from theme roles and tokens.

## 2. Rules you must never break

1. **No frames at rest, no heap operation per steady frame.** Check with `TestApp`'s `assert_at_rest()` and `assert_steady()`.
2. **Never log user text, payloads or secrets,** in Rust or Kotlin.
3. **Secrets:** `secret_field` over `EditBuffer::new_secret()`; read inside `with`, clear with `set_text("")`; never in a `String` you keep, a label, a snackbar or `Debug`. `InputKind::holds_secret` says what is secret.
4. **Every widget has an accessibility role and label** (`Semantics`); hide decoration and text the label already says.
5. **Touch targets are at least `Controls::min_target`** (48 dp for touch in the default look).
6. **Theme roles only:** `ColorRole`, `TypeRole`, `SPACE`, `RADIUS`; resolve colours in a binding through `theme_source(cx)`. No `Rgba(..)` in app code.
7. **Struct-update syntax** for `LayoutStyle`, `Semantics`, `Edges`, `Offsets`, `Modifiers`: `..LayoutStyle::default()`.
8. **Only public API.** Look each name up in `cargo doc` or the framework's `docs/public-api/` before you use it. Do not invent one.
9. **Tests first,** with `TestApp` on the development machine. Never weaken a test to make it pass.
10. **`Semantics::disabled` does not stop touch handlers.** Ignore the tap in the handler, or use `BuildCx::bind_enabled`.
11. **A dialog goes in the screen's root column,** never inside a scroll view.
12. **One `snackbar_host` for each screen that shows snackbars;** none shown while a dialog is open.
13. **A plugin's halves agree:** Kotlin `maxMessage` equals Rust `max_message`, and `sensitive` is `true` for `Channel::secret`. A differing flag fails with `PluginError::BadMessage`; nothing compares the limits at run time.
14. **Never call `BlockingChannel::call` on the UI thread.**
15. **Make signals, tickers and springs in `build`,** not in a handler or effect: a handler call's scope is disposed at the next call.
16. **No new dependency** (crates.io, Maven, Gradle) without the app owner's approval.

## 3. Recipes

Imports come from `framebind_core` and `framebind_widgets`.

**State.**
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

**A long list.** Give a screen's root `.grow(1.0)`, and the root of the app `.safe_area()` once. Pull to refresh is `.refresh(..)`, sticky headers `.sticky_rows(..)`, tiles `virtual_grid`.
```rust
virtual_list(
    move || items.with(Vec::len),
    56.0,
    move |i| text(move || items.with(|v| v.get(i).map(|n| n.1.clone()).unwrap_or_default())).max_lines(1),
)
.key(move |i| items.with(|v| v.get(i).map(|n| n.0))) // key by id when items move
```

**A form with a secret field.**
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

**Navigation and Back.** One navigator for the app.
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

**A plugin call with pending and failure states** (cancelled if the view goes).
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

**A canvas widget.**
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

## 4. When something is missing

Look for an existing crate or plugin first. Otherwise build it in the app, as [extending](https://github.com/Framebind/Framebind/blob/main/docs/guides/extending.md) describes: compose widgets; draw on a canvas; place elements with your own `LayoutStyle`; animate with `spring`, `tween`, `ticker` or `framebind-motion`; write a plugin for a system feature. Slow work runs off the UI thread and comes back through `framebind_core::spawn` or `ui_channel`.

## 5. Verify before saying done

From the workspace root. Report failures exactly as printed.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
framebind build            # the Android APK; also: framebind build mac, ios, linux, windows
```

`framebind build` takes `linux` and `windows` only on that system, and Apple's only on a Mac. A plugin's Kotlin half has JVM unit tests with `:host`'s fixtures `PluginTesting` and `TestPluginHost`. Say plainly what was not checked on a device. Never use `adb` unless the developer says the phone is free.

## 6. What does not exist: do not invent it

- **Text:** right-to-left or bidirectional text, centred or justified paragraphs, fonts of your own, translation tools.
- **Views:** no map, web view, video player or any native view inside a screen (open a full-screen activity through a plugin). No date or time picker. No wrapping columns.
- **Drawing:** no arcs or paths on the canvas, so no ring or pie. No rotation: `Transform` scales uniformly and translates.
- **Pictures:** no animated images. No HEIF or AVIF on Linux and Windows. The Glass look draws solid surfaces on Windows PCs that draw with Direct3D 11.
- **Widget options:** no helper text on `TextField` (`error` is the one line under it); no width or height on `row` and `column`.
- **Plugins:** no camera plugin, no biometrics, no push messages, no code generator for the halves, no template for a new plugin (copy `plugins/demo`).
- **Notifications** (`framebind-plugin-notifications`, with halves for every platform): local only. On the iPhone, the Mac, Linux and Windows `LockScreen::Hidden` still posts the title, so put nothing private in it. Tried on few systems.
- **Secure store** (`framebind-plugin-secure-store`): it cannot keep other programs of the user out on Linux and Windows, so `app_only()` refuses there (`TooWeak`). A Mac app needs a provisioning profile, which `framebind build mac` does not add.
- **Autofill:** a hint fills a field on Android and the iPhone (not checked on a device) and does nothing on the Mac; a new password is not offered for saving. Never hint a master password or a vault entry.
- **App folders on the iPhone and the Mac:** `app_folders()` is `None`, so `Settings::open` of `framebind-settings` fails; use `open_in` with a folder of your own.
- **Accessibility:** no screen reader support on Linux.
- **Async runtimes** (`tokio`, `async-std`) are not used.
- **Development:** no hot reload, no web target.
- **Shipping:** no X11; no cross-building (a Linux app is built on Linux, a Windows app on Windows); no signing or installer for either.
- **Proof:** Linux and iPhone apps ran in limited test setups, and only Android has measured comparisons with native apps. See the [README](https://github.com/Framebind/Framebind/blob/main/README.md).

## 7. Mistakes agents typically make

| Wrong | Right |
| --- | --- |
| `let n = count.get(); text(move \|\| n.to_string())` | `text(move \|\| count.get().to_string())` |
| `format!` or `Vec::new()` in a canvas paint callback | Precompute, or a `&'static str` per state; `format!` is fine in `Semantics` |
| A plugin call in the handler of a button built in `bind_children` | Make it in an `effect` or the build: the rebuilt button's scope cancels it |
| A plugin's `on_*` listener in a handler that runs on every tap | Listen once, in the build |
| A scroll view or list inside a scroll view with no length | `.fit()` or `.extent(dp)` |
| A step animation writing a signal every frame | The phase in a `Cell`, `Ticker::sleep` between steps |
| `s.set(..)` in an `after` callback | `s.try_set(..)`: the view may be gone |
| `button(..).enabled(true)` | `enabled` takes a `Signal<bool>` or a `Memo<bool>` |
| Setting a `TestNative`'s answers after a root that calls in its build | `TestApp::with_native(root, \|native\| ..)`; `install_native` for calls made later |
| A wrapping row with no width | `Dimension::Percent(100.0)` |

## 8. Where to read more

The framework's [guides](https://github.com/Framebind/Framebind/tree/main/docs/guides), [reference](https://github.com/Framebind/Framebind/tree/main/docs/reference) and [component contract](https://github.com/Framebind/Framebind/blob/main/docs/component-contract.md).
