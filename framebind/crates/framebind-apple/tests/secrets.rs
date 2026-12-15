//! The freed-block audit of a typed password, through the exports as a C caller calls them.
//!
//! An integration test builds the library as an app links it, without `cfg(test)`: the exports'
//! debug main-thread assert and the create shell's installs of the panic hook and the page lock
//! are live. A harness test thread is not the main thread, so this binary runs with
//! `harness = false`, and its own `main` runs on the main thread.
//!
//! Its `app!` line turns the zeroing allocator off and the binary installs `FreeSpy` in its place,
//! so only Rust's own wipes keep a freed block clean. The app is one field built from
//! `framebind-core`'s API, the path a widget's field takes: no export reads the accessibility
//! tree, so a C caller cannot find the gallery's Fields page. The field is a revealed secret over
//! a secret buffer, or, for the control, a plain text field.
//!
//! The session types the marker through `framebind_host_ime_edit`, queries it through
//! `framebind_host_ime_text`, copies it (`framebind_host_take_request` and
//! `framebind_host_request_text`; the secret's copy is sensitive, so off the iPhone the host
//! refuses it and wipes its text) and destroys the host, while `watch` counts the blocks freed on
//! the main thread with the marker in them, as UTF-8 and, in a second session, as UTF-16. The
//! secret frees none; the plain field frees some, so the spy sees what nobody wipes.

use std::process::ExitCode;

use framebind_test::free_spy::FreeSpy;

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

#[cfg(target_vendor = "apple")]
framebind_apple::app!(session::app_config, zero_on_free = off);

#[cfg(target_vendor = "apple")]
mod session {
    //! The app, the header's copies, the exports and the sessions.

    use std::mem::offset_of;
    use std::sync::atomic::{AtomicBool, Ordering};

    use framebind_apple::codes::{
        EDIT_COMMIT, EDIT_MENU, FONT_PRIMARY, MENU_COPY, MENU_SELECT_ALL, POINTER_MOUSE,
        REQUEST_COPY, TOUCH_BEGAN, TOUCH_ENDED,
    };
    use framebind_core::{
        BuildCx, Capitalize, Dimension, EditColors, ElementId, EnterAction, InputConfig, InputKind,
        LayoutStyle, MenuAction, Offsets, Position, Signal, TextInputConfig, clipboard_copy,
        signal,
    };
    use framebind_render::color::Rgba;
    use framebind_test::free_spy::watch;
    use framebind_text::{EditBuffer, TextStyle};

    /// The marker password. A `'static` literal, and the session keeps it as UTF-16 on the stack
    /// only, so every heap copy of its bytes is one the code under test made.
    const MARKER: &str = "Fb8-secret-marker-pass-QzW!#7";

    /// The marker's length in UTF-16 units: it is ASCII, so its length in bytes.
    const MARKER_UNITS: usize = 29;

    const _: () = assert!(MARKER.is_ascii() && MARKER.len() == MARKER_UNITS);

    /// The marker's bytes as UTF-16LE, the form a `[u16]` or `Vec<u16>` copy of it holds. An
    /// ASCII text is a valid `str` in that form too.
    const MARKER_UTF16: &str = "F\x00b\x008\x00-\x00s\x00e\x00c\x00r\x00e\x00t\x00-\x00m\x00a\x00r\x00k\x00e\x00r\x00-\x00p\x00a\x00s\x00s\x00-\x00Q\x00z\x00W\x00!\x00#\x007\x00";

    // Each UTF-16LE unit of an ASCII byte is the byte, then 0.
    const _: () = {
        let (text, wide) = (MARKER.as_bytes(), MARKER_UTF16.as_bytes());
        assert!(wide.len() == 2 * text.len());
        let mut i = 0;
        while i < text.len() {
            assert!(wide[2 * i] == text[i] && wide[2 * i + 1] == 0);
            i += 1;
        }
    };

    /// Whether the next app is the control, a plain text field, rather than the secret.
    static PLAIN: AtomicBool = AtomicBool::new(false);

    /// Whether the next app's secret copies are handed over. A plain copy of the secret takes the
    /// path a sensitive copy takes on an iPhone once the refusal let it through (the request
    /// held, `framebind_host_request_text`, its wipe): a cfg(test) seam does not reach this
    /// binary, and off the iPhone a sensitive copy is refused before it is held.
    static HANDED: AtomicBool = AtomicBool::new(false);

    const INK: Rgba = Rgba(0, 0, 0, 255);

    /// The app: one field of 400 by 40 dp at the window's top left, focused by a tap. Its menu
    /// selects all and copies the selection, sensitive for the secret, as a widget's field does.
    fn field_root() -> impl FnOnce(&mut BuildCx) -> ElementId {
        move |cx: &mut BuildCx| {
            let secret = !PLAIN.load(Ordering::Relaxed);
            let buffer = signal(if secret {
                EditBuffer::new_secret()
            } else {
                EditBuffer::new("")
            });
            let text = cx.text(String::new, || (TextStyle::new(16.0), INK));
            cx.bind_layout(text, || LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    start: Some(0.0),
                    top: Some(0.0),
                    ..Offsets::default()
                },
                width: Dimension::Dp(400.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            let editable = cx.editable(
                text,
                buffer,
                || false,
                || true,
                || EditColors::new(INK, INK, INK),
            );
            let focus = cx.env().focus;
            cx.on_tap(text, move || focus.set(Some(text)));
            let kind = if secret {
                InputKind::Secret { revealed: true }
            } else {
                InputKind::Text
            };
            cx.text_input(
                text,
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(move || {
                        InputConfig::new(kind, EnterAction::Done, !secret, Capitalize::None)
                    }),
                    on_action: None,
                    on_menu: Some(Box::new(move |action| menu(buffer, secret, action))),
                },
            );
            text
        }
    }

    /// Select all and Copy, as a widget's field answers them.
    fn menu(buffer: Signal<EditBuffer>, secret: bool, action: MenuAction) {
        match action {
            MenuAction::SelectAll => buffer.update(EditBuffer::select_all),
            MenuAction::Copy => {
                let sensitive = secret && !HANDED.load(Ordering::Relaxed);
                buffer.with(|b| clipboard_copy(b.selected_text(), sensitive));
            }
            _ => {}
        }
    }

    /// The app this binary's `app!` line declares.
    pub fn app_config() -> framebind_apple::AppConfig {
        framebind_apple::AppConfig::new(field_root)
    }

    /// `FramebindFontEntry`, as `framebind_host.h` declares it.
    #[repr(C)]
    struct FontEntry {
        path: *const u8,
        path_len: usize,
        postscript_name: *const u8,
        postscript_name_len: usize,
        kind: i32,
    }

    /// `FramebindRequest`, as `framebind_host.h` declares it.
    #[repr(C)]
    struct Request {
        kind: i32,
        flags: u32,
        numbers: [i64; 4],
        text_units: usize,
    }

    /// `FramebindEditorInfo`, as `framebind_host.h` declares it.
    #[repr(C)]
    #[derive(Default)]
    struct EditorInfo {
        keyboard: i32,
        return_key: i32,
        capitalize: i32,
        flags: u32,
        selection_start: i64,
        selection_end: i64,
        composing_start: i64,
        composing_end: i64,
        len_utf16: i64,
    }

    // The header's sizes and offsets, as its `_Static_assert`s and `tests/header.rs` state them
    // for the crate's own copies; these copies are this file's, which that test does not read.
    const _: () = {
        assert!(size_of::<FontEntry>() == 40 && offset_of!(FontEntry, kind) == 32);
        assert!(size_of::<Request>() == 48);
        assert!(offset_of!(Request, flags) == 4 && offset_of!(Request, numbers) == 8);
        assert!(offset_of!(Request, text_units) == 40);
        assert!(size_of::<EditorInfo>() == 56 && offset_of!(EditorInfo, flags) == 12);
        assert!(offset_of!(EditorInfo, selection_start) == 16);
        assert!(offset_of!(EditorInfo, len_utf16) == 48);
    };

    type LogFn = extern "C" fn(level: i32, utf8: *const u8, len: usize);

    // SAFETY: each declaration is copied from `framebind_host.h`, with the Rust types the crate's
    // exports take (`framebind_host_t` is an `i64`, `size_t` a `usize`); the definitions are the
    // `#[unsafe(no_mangle)]` exports of `framebind-apple`, linked into this binary.
    // `tests/header.rs` checks the header against the exports, not against this block. The `safe`
    // ones take plain values only, and each runs in its export's guard, which refuses a handle
    // that names no host on this thread.
    unsafe extern "C" {
        fn framebind_host_create(
            fonts: *const FontEntry,
            n: usize,
            locale: *const u8,
            locale_len: usize,
            log: Option<LogFn>,
        ) -> i64;
        safe fn framebind_host_destroy(host: i64);
        fn framebind_host_attach_layer(
            host: i64,
            layer: *mut std::ffi::c_void,
            w: u32,
            h: u32,
        ) -> bool;
        safe fn framebind_host_config(
            host: i64,
            scale: f32,
            font_scale: f32,
            weight: i32,
            dark: bool,
        ) -> bool;
        safe fn framebind_host_frame(host: i64, now_ns: i64) -> bool;
        safe fn framebind_host_touch(
            host: i64,
            phase: i32,
            id: i32,
            kind: i32,
            x_px: f32,
            y_px: f32,
            time_ns: i64,
            first: bool,
        ) -> bool;
        safe fn framebind_host_text_view(host: i64, held: bool);
        fn framebind_host_take_request(host: i64, out: *mut Request) -> bool;
        fn framebind_host_request_text(host: i64, out: *mut u16, capacity: usize) -> i64;
        fn framebind_host_editor_info(host: i64, out: *mut EditorInfo) -> bool;
        fn framebind_host_ime_edit(
            host: i64,
            op: i32,
            units: *const u16,
            len: usize,
            a: i64,
            b: i64,
        ) -> bool;
        fn framebind_host_ime_text(
            host: i64,
            start: i64,
            end: i64,
            out: *mut u16,
            capacity: usize,
        ) -> i64;
    }

    /// The log callback: it drops every line (the lines are `ffi::tests::secrets`'s subject).
    extern "C" fn quiet(_level: i32, _utf8: *const u8, _len: usize) {}

    /// The system font, in a folder the host maps fonts from.
    pub const SYSTEM_FONT: &str = "/System/Library/Fonts/SFNS.ttf";

    /// Why a session did not start on a machine without a Metal device: the test is skipped then.
    pub const NO_METAL: &str = "no Metal layer";

    /// One 60 Hz frame, in ns.
    const FRAME_NS: i64 = 16_666_667;

    /// A host drawing into a fresh layer, at rest, with the field focused and the text input view
    /// holding the keyboard, as the shell has it after the drain.
    struct Session {
        host: i64,
        now_ns: i64,
        /// The layer the host draws into: kept until the host is destroyed.
        _layer: objc2::rc::Retained<objc2_quartz_core::CAMetalLayer>,
    }

    impl Session {
        /// A started session, or a fixed reason: [`NO_METAL`] when the layer is refused.
        fn start() -> Result<Session, &'static str> {
            let font = FontEntry {
                path: SYSTEM_FONT.as_ptr(),
                path_len: SYSTEM_FONT.len(),
                postscript_name: std::ptr::null(),
                postscript_name_len: 0,
                kind: FONT_PRIMARY,
            };
            let locale = "en";
            // SAFETY: `font` and its path, and `locale`, are live for the call; `quiet` may be
            // called from any thread for the rest of the process; this is the main thread.
            let host = unsafe {
                framebind_host_create(&font, 1, locale.as_ptr(), locale.len(), Some(quiet))
            };
            if host == 0 {
                return Err("the host did not start");
            }
            let layer = objc2_quartz_core::CAMetalLayer::new();
            let pointer = objc2::rc::Retained::as_ptr(&layer).cast_mut().cast();
            let mut session = Session {
                host,
                now_ns: 0,
                _layer: layer,
            };
            if !framebind_host_config(host, 2.0, 1.0, 0, false) {
                session.end();
                return Err("the host refused its config");
            }
            // SAFETY: the layer is a live `CAMetalLayer` the session keeps past the host's
            // destroy; the call is on the main thread.
            if !unsafe { framebind_host_attach_layer(host, pointer, 800, 600) } {
                session.end();
                return Err(NO_METAL);
            }
            session.settle();
            // A click in the field focuses it.
            for (phase, first) in [(TOUCH_BEGAN, true), (TOUCH_ENDED, false)] {
                let now = session.next_frame();
                framebind_host_touch(host, phase, 0, POINTER_MOUSE, 100.0, 40.0, now, first);
            }
            session.settle();
            session.drain();
            framebind_host_text_view(host, true);
            let mut info = EditorInfo::default();
            // SAFETY: `info` is a live, aligned `FramebindEditorInfo` for the call.
            if !unsafe { framebind_host_editor_info(host, &mut info) } {
                session.end();
                return Err("the field did not take the focus");
            }
            Ok(session)
        }

        fn next_frame(&mut self) -> i64 {
            self.now_ns += FRAME_NS;
            self.now_ns
        }

        /// Draws frames until the app wants no more (at most 600).
        fn settle(&mut self) {
            for _ in 0..600 {
                let now = self.next_frame();
                if !framebind_host_frame(self.host, now) {
                    return;
                }
            }
        }

        /// Takes every request, as the shell's drain does; a copy's text is fetched into a
        /// stack buffer, so the host's copy goes through `framebind_host_request_text`. The
        /// number of units fetched.
        fn drain(&mut self) -> i64 {
            let mut fetched = 0;
            let mut request = Request {
                kind: -1,
                flags: 0,
                numbers: [0; 4],
                text_units: 0,
            };
            // SAFETY: `request` is a live, aligned `FramebindRequest` for each call.
            while unsafe { framebind_host_take_request(self.host, &mut request) } {
                if request.kind == REQUEST_COPY {
                    let mut units = [0_u16; 64];
                    // SAFETY: `units` holds 64 writable units for the call.
                    let written =
                        unsafe { framebind_host_request_text(self.host, units.as_mut_ptr(), 64) };
                    fetched += written.max(0);
                    units.fill(0);
                }
            }
            fetched
        }

        /// One edit; `units` empty for none.
        fn edit(&mut self, op: i32, units: &[u16], a: i64) -> bool {
            // SAFETY: `units` is live for the call, with its length.
            unsafe { framebind_host_ime_edit(self.host, op, units.as_ptr(), units.len(), a, 0) }
        }

        fn end(&mut self) {
            framebind_host_destroy(self.host);
        }
    }

    /// The marker as UTF-16, on the stack.
    fn marker_units() -> [u16; MARKER_UNITS] {
        let mut units = [0_u16; MARKER_UNITS];
        for (slot, unit) in units.iter_mut().zip(MARKER.encode_utf16()) {
            *slot = unit;
        }
        units
    }

    /// What a session on the secret (or the plain control) did: how many blocks were freed
    /// holding the watched form of the marker, how many units the query answered and how many
    /// the copy handed over.
    pub struct Counts {
        pub freed: u32,
        pub queried: i64,
        pub copied: i64,
    }

    /// Types the marker, queries it, copies it and destroys the host, while `watch` counts the
    /// blocks freed holding `watched` (the marker's UTF-8 or UTF-16LE bytes).
    fn session(plain: bool, handed: bool, watched: &'static str) -> Result<Counts, &'static str> {
        PLAIN.store(plain, Ordering::Relaxed);
        HANDED.store(handed, Ordering::Relaxed);
        let mut session = Session::start()?;
        let marker = marker_units();
        let (answers, freed) = watch(watched, move || {
            let typed = session.edit(EDIT_COMMIT, &marker, 1);
            session.settle();
            let mut out = [0_u16; 64];
            // SAFETY: `out` holds 64 writable units for the call.
            let queried = unsafe {
                framebind_host_ime_text(session.host, 0, MARKER_UNITS as i64, out.as_mut_ptr(), 64)
            };
            out.fill(0);
            session.edit(EDIT_MENU, &[], i64::from(MENU_SELECT_ALL));
            session.edit(EDIT_MENU, &[], i64::from(MENU_COPY));
            session.settle();
            let copied = session.drain();
            session.end();
            (typed, queried, copied)
        });
        let (typed, queried, copied) = answers;
        if !typed {
            return Err("the field refused the marker");
        }
        Ok(Counts {
            freed,
            queried,
            copied,
        })
    }

    /// The secret's session watched for the marker's UTF-8 bytes.
    pub fn secret_utf8() -> Result<Counts, &'static str> {
        session(false, false, MARKER)
    }

    /// The secret's session watched for the marker's UTF-16LE bytes.
    pub fn secret_utf16() -> Result<Counts, &'static str> {
        session(false, false, MARKER_UTF16)
    }

    /// The plain control's session watched for the marker's UTF-8 bytes.
    pub fn plain_utf8() -> Result<Counts, &'static str> {
        session(true, false, MARKER)
    }

    /// The secret's session with its copy handed over, watched for the marker's UTF-8 bytes.
    pub fn handed_utf8() -> Result<Counts, &'static str> {
        session(false, true, MARKER)
    }

    /// The marker's length, as the exports count units.
    pub const UNITS: i64 = MARKER_UNITS as i64;
}

#[cfg(target_vendor = "apple")]
fn no_freed_block_holds_the_password() -> Result<(), String> {
    use session::{
        NO_METAL, SYSTEM_FONT, UNITS, handed_utf8, plain_utf8, secret_utf8, secret_utf16,
    };

    if !std::path::Path::new(SYSTEM_FONT).exists() {
        println!("skipped: the system font file is absent");
        return Ok(());
    }
    let secret = match secret_utf8() {
        Err(NO_METAL) => {
            // As the crate's own layer tests do on a machine without a Metal device.
            println!("skipped: no Metal device");
            return Ok(());
        }
        other => other?,
    };
    let wide = secret_utf16()?;
    let plain = plain_utf8()?;
    let handed = handed_utf8()?;
    // The secret's copy is sensitive: it reaches the shell on an iPhone only, and elsewhere it is
    // refused and its text wiped, so its sessions hand nothing over (D-SEC-21).
    let secret_copy = if cfg!(all(target_os = "ios", target_env = "", target_abi = "")) {
        UNITS
    } else {
        0
    };
    let reached = [&secret, &wide]
        .iter()
        .all(|c| c.queried == UNITS && c.copied == secret_copy)
        && [&plain, &handed]
            .iter()
            .all(|c| c.queried == UNITS && c.copied == UNITS);
    if !reached {
        return Err(format!(
            "the session did not reach the text: copied {}, {}, {} and {}",
            secret.copied, wide.copied, plain.copied, handed.copied
        ));
    }
    if plain.freed == 0 {
        return Err("the control freed no block holding the marker: the spy sees nothing".into());
    }
    if secret.freed != 0 || wide.freed != 0 || handed.freed != 0 {
        return Err(format!(
            "blocks freed holding the password: {} as UTF-8, {} as UTF-16, {} handed over \
             (the control: {})",
            secret.freed, wide.freed, handed.freed, plain.freed
        ));
    }
    println!(
        "the control freed {} blocks holding the marker",
        plain.freed
    );
    Ok(())
}

#[cfg(target_vendor = "apple")]
fn main() -> ExitCode {
    let name = "no_freed_block_holds_the_password";
    match no_freed_block_holds_the_password() {
        Ok(()) => {
            println!("test {name} ... ok");
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!("test {name} ... FAILED: {why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_vendor = "apple"))]
fn main() -> ExitCode {
    println!("skipped: the exports are built on Apple targets only");
    ExitCode::SUCCESS
}
