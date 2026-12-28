//! What stays in the freed blocks of a typed password, through the exports as a C caller calls
//! them.
//!
//! A test of its own, with its own `main`: the exports need the main thread, and `FreeSpy` is the
//! allocator. The `app!` line turns the zeroing allocator off, so only Rust's own wipes keep a
//! freed block clean. The app is one field, a revealed secret or, as the control, plain text. A
//! session types a marker, queries and copies it and destroys the host, while the spy counts the
//! blocks freed with the marker in them, as UTF-8 or UTF-16.

use std::process::ExitCode;

use framebind_test::free_spy::FreeSpy;

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

#[cfg(target_vendor = "apple")]
framebind_apple::app!(session::app_config, zero_on_free = off);

#[cfg(target_vendor = "apple")]
mod session {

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

    /// The session keeps it only as a literal and on the stack, so every heap copy is the tested
    /// code's.
    const MARKER: &str = "Fb8-secret-marker-pass-QzW!#7";

    const MARKER_UNITS: usize = 29;

    const _: () = assert!(MARKER.is_ascii() && MARKER.len() == MARKER_UNITS);

    /// The marker as UTF-16LE bytes, which are a valid `str` for an ASCII text.
    const MARKER_UTF16: &str = "F\x00b\x008\x00-\x00s\x00e\x00c\x00r\x00e\x00t\x00-\x00m\x00a\x00r\x00k\x00e\x00r\x00-\x00p\x00a\x00s\x00s\x00-\x00Q\x00z\x00W\x00!\x00#\x007\x00";

    const _: () = {
        let (text, wide) = (MARKER.as_bytes(), MARKER_UTF16.as_bytes());
        assert!(wide.len() == 2 * text.len());
        let mut i = 0;
        while i < text.len() {
            assert!(wide[2 * i] == text[i] && wide[2 * i + 1] == 0);
            i += 1;
        }
    };

    /// Whether the next app is the plain text field.
    static PLAIN: AtomicBool = AtomicBool::new(false);

    /// Whether the next app's copies of the secret are marked as not sensitive. They then take the
    /// path that a sensitive copy takes on an iPhone only.
    static HANDED: AtomicBool = AtomicBool::new(false);

    const INK: Rgba = Rgba(0, 0, 0, 255);

    /// One field of 400 by 40 dp at the top left. Its menu selects all and copies.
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
                TextInputConfig::new(editable, buffer, move || {
                    InputConfig::new(kind, EnterAction::Done, !secret, Capitalize::None)
                })
                .with_on_menu(move |action| menu(buffer, secret, action)),
            );
            text
        }
    }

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

    pub fn app_config() -> framebind_apple::AppConfig {
        framebind_apple::AppConfig::new(field_root)
    }

    /// `FramebindFontEntry` in `framebind_host.h`.
    #[repr(C)]
    struct FontEntry {
        path: *const u8,
        path_len: usize,
        postscript_name: *const u8,
        postscript_name_len: usize,
        kind: i32,
    }

    /// `FramebindRequest` in `framebind_host.h`.
    #[repr(C)]
    struct Request {
        kind: i32,
        flags: u32,
        numbers: [i64; 4],
        text_units: usize,
    }

    /// `FramebindEditorInfo` in `framebind_host.h`.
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

    // The sizes and offsets of the header. `tests/header.rs` checks the crate's structs, not these.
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

    // SAFETY: each declaration is the header's, with the Rust types of the exports it links to. The
    // `safe` ones take plain values, and their exports refuse a handle that names no host.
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

    extern "C" fn quiet(_level: i32, _utf8: *const u8, _len: usize) {}

    pub const SYSTEM_FONT: &str = "/System/Library/Fonts/SFNS.ttf";

    /// The test is skipped then.
    pub const NO_METAL: &str = "no Metal layer";

    const FRAME_NS: i64 = 16_666_667;

    /// A host at rest, with a layer, the field focused and the keyboard on the text input view.
    struct Session {
        host: i64,
        now_ns: i64,
        _layer: objc2::rc::Retained<objc2_quartz_core::CAMetalLayer>,
    }

    impl Session {
        fn start() -> Result<Session, &'static str> {
            let font = FontEntry {
                path: SYSTEM_FONT.as_ptr(),
                path_len: SYSTEM_FONT.len(),
                postscript_name: std::ptr::null(),
                postscript_name_len: 0,
                kind: FONT_PRIMARY,
            };
            let locale = "en";
            // SAFETY: `font`, its path and `locale` are live for the call. Any thread may call
            // `quiet`. This is the main thread.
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
            // SAFETY: a live layer, which the session keeps past the host's end, on the main
            // thread.
            if !unsafe { framebind_host_attach_layer(host, pointer, 800, 600) } {
                session.end();
                return Err(NO_METAL);
            }
            session.settle();
            for (phase, first) in [(TOUCH_BEGAN, true), (TOUCH_ENDED, false)] {
                let now = session.next_frame();
                framebind_host_touch(host, phase, 0, POINTER_MOUSE, 100.0, 40.0, now, first);
            }
            session.settle();
            session.drain();
            framebind_host_text_view(host, true);
            let mut info = EditorInfo::default();
            // SAFETY: a live, aligned `FramebindEditorInfo`.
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

        fn settle(&mut self) {
            for _ in 0..600 {
                let now = self.next_frame();
                if !framebind_host_frame(self.host, now) {
                    return;
                }
            }
        }

        /// Takes every request and fetches a copy's text into a stack buffer. Returns the units
        /// fetched.
        fn drain(&mut self) -> i64 {
            let mut fetched = 0;
            let mut request = Request {
                kind: -1,
                flags: 0,
                numbers: [0; 4],
                text_units: 0,
            };
            // SAFETY: a live, aligned `FramebindRequest` for each call.
            while unsafe { framebind_host_take_request(self.host, &mut request) } {
                if request.kind == REQUEST_COPY {
                    let mut units = [0_u16; 64];
                    // SAFETY: `units` has room for 64 units.
                    let written =
                        unsafe { framebind_host_request_text(self.host, units.as_mut_ptr(), 64) };
                    fetched += written.max(0);
                    units.fill(0);
                }
            }
            fetched
        }

        fn edit(&mut self, op: i32, units: &[u16], a: i64) -> bool {
            // SAFETY: `units` is live for the call, with its length.
            unsafe { framebind_host_ime_edit(self.host, op, units.as_ptr(), units.len(), a, 0) }
        }

        fn end(&mut self) {
            framebind_host_destroy(self.host);
        }
    }

    fn marker_units() -> [u16; MARKER_UNITS] {
        let mut units = [0_u16; MARKER_UNITS];
        for (slot, unit) in units.iter_mut().zip(MARKER.encode_utf16()) {
            *slot = unit;
        }
        units
    }

    /// The blocks freed with the marker in them, the units the query answered and the units of the
    /// copy.
    pub struct Counts {
        pub freed: u32,
        pub queried: i64,
        pub copied: i64,
    }

    /// Runs one session while the spy looks for `watched`, one of the marker's two forms.
    fn session(plain: bool, handed: bool, watched: &'static str) -> Result<Counts, &'static str> {
        PLAIN.store(plain, Ordering::Relaxed);
        HANDED.store(handed, Ordering::Relaxed);
        let mut session = Session::start()?;
        let marker = marker_units();
        let (answers, freed) = watch(watched, move || {
            let typed = session.edit(EDIT_COMMIT, &marker, 1);
            session.settle();
            let mut out = [0_u16; 64];
            // SAFETY: `out` has room for 64 units.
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

    pub fn secret_utf8() -> Result<Counts, &'static str> {
        session(false, false, MARKER)
    }

    pub fn secret_utf16() -> Result<Counts, &'static str> {
        session(false, false, MARKER_UTF16)
    }

    pub fn plain_utf8() -> Result<Counts, &'static str> {
        session(true, false, MARKER)
    }

    pub fn handed_utf8() -> Result<Counts, &'static str> {
        session(false, true, MARKER)
    }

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
            println!("skipped: no Metal device");
            return Ok(());
        }
        other => other?,
    };
    let wide = secret_utf16()?;
    let plain = plain_utf8()?;
    let handed = handed_utf8()?;
    // Off the iPhone the copy is refused, so nothing is handed over.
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
