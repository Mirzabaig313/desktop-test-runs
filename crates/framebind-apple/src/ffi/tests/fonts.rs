//! The font chain through the exports: what `framebind_host_create` logs, and which slot draws a
//! kana and an emoji from this Mac's real system fonts. Each test that needs a system file prints
//! one fixed line and returns when the file is absent.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use framebind_core::testing;
use framebind_render::backend::{
    Backend, FramePacket, FrameStats, Purge, RenderBackend, RenderError, Warning,
};

use super::*;
use crate::codes::{FONT_PROBE_CHINESE_SIMPLIFIED, FONT_PROBE_EMOJI, FONT_PROBE_JAPANESE};
use crate::fonts::{
    ALLOWED_FONT_DIRS, Collected, Entry, collection_with, open_mapped_font, read_entries,
};
use crate::test_support::{TempDir, named_entry};

const HIRAGINO: &str = "/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc";
const HIRAGINO_NAME: &str = ".HiraKakuInterface-W4";
const EMOJI: &str = "/System/Library/Fonts/Apple Color Emoji.ttc";
const EMOJI_NAME: &str = ".AppleColorEmojiUI";
const PINGFANG: &str =
    "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/PingFangUI.ttc";
const PINGFANG_NAME: &str = ".PingFangUITextSC-Regular";
const PRIMARY_NAME: &str = ".SFNS-Regular";

fn files_present(paths: &[&str]) -> bool {
    let present = paths.iter().all(|path| std::path::Path::new(path).exists());
    if !present {
        eprintln!("skipped: a system font file is absent");
    }
    present
}

fn named(path: &str, name: &str, kind: i32) -> FontEntry {
    named_entry(path.as_bytes(), name.as_bytes(), kind)
}

fn primary() -> FontEntry {
    named(SYSTEM_FONT, PRIMARY_NAME, FONT_PRIMARY)
}

/// What the backend saw of the last frame it drew.
#[derive(Clone, Copy, Default)]
struct Seen {
    greys: usize,
    colors: usize,
}

/// A backend that counts the grey and the colour glyphs of each frame it draws and sends the
/// count, with the number of the frame, to the test.
struct CountBackend {
    scenes: Sender<(u64, Seen)>,
    drawn: u64,
}

impl Backend for CountBackend {
    fn resize(&mut self, _: Size) -> Result<(), RenderError> {
        Ok(())
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        let data = testing::instances(&frame.scene);
        self.drawn += 1;
        let seen = Seen {
            greys: data.glyphs.len(),
            colors: data.color_glyphs.len(),
        };
        let _ = self.scenes.send((self.drawn, seen));
        Ok(FrameStats::default())
    }

    fn purge(&mut self, _: Purge) -> Result<(), RenderError> {
        Ok(())
    }
}

impl RenderBackend for CountBackend {
    fn take_warnings(&mut self) -> Vec<Warning> {
        Vec::new()
    }

    fn stale(&self) -> bool {
        false
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        Ok(FrameStats::default())
    }

    fn presented_frames(&self) -> u64 {
        self.drawn
    }
}

/// The files the chain's loader opened, in order, with the name of the thread that opened each.
type Reads = Arc<Mutex<Vec<(String, Option<String>)>>>;

/// A host whose chain was built over the real system loader, which also records each file it
/// opens, and whose font worker signals each answer.
struct ChainHost {
    handle: i64,
    reads: Reads,
    answers: Receiver<()>,
}

/// The system's font folders, as the shell's process has them.
fn system_folders() -> Vec<String> {
    ALLOWED_FONT_DIRS.iter().map(|d| (*d).to_owned()).collect()
}

/// A host whose chain is `entries` (the first the primary), ordered for `locale`; its root shows
/// `line`.
fn chain_host(entries: &[FontEntry], locale: &str, line: &'static str) -> ChainHost {
    chain_host_in(entries, &system_folders(), locale, line)
}

/// [`chain_host`] with `folders` as the allowed folders.
fn chain_host_in(
    entries: &[FontEntry],
    folders: &[String],
    locale: &str,
    line: &'static str,
) -> ChainHost {
    let read: Vec<Entry> =
        // SAFETY: the array is live and its pointers are those of live buffers.
        unsafe { read_entries(entries.as_ptr(), entries.len()) }.expect("decodes");
    let reads = Reads::default();
    let log = Arc::clone(&reads);
    let own_folders = folders.to_vec();
    let open = move |file: &str| {
        let thread = std::thread::current().name().map(str::to_owned);
        log.lock()
            .expect("reads lock")
            .push((file.to_owned(), thread));
        open_mapped_font(file, &own_folders)
    };
    let (answered, answers) = channel();
    let notify = move || {
        let _ = answered.send(());
    };
    let collected =
        collection_with(&read, folders, locale, open, notify).expect("the chain builds");
    APP_MODE.set(AppMode::Line(line));
    let host = create_with(
        __framebind_apple_app(),
        collected,
        info_log(Some(record)),
        error_log(Some(record)),
    )
    .expect("the host is built");
    APP_MODE.set(AppMode::Declared);
    ChainHost {
        handle: hand_out(host),
        reads,
        answers,
    }
}

impl ChainHost {
    /// The files the chain opened, in order. The primary opens at create, on the calling thread;
    /// every later file opens on the font worker.
    fn files_read(&self) -> Vec<String> {
        let reads = self.reads.lock().expect("reads lock");
        assert_ne!(reads[0].1.as_deref(), Some("font-reader"), "the primary");
        for (file, thread) in reads.iter().skip(1) {
            assert_eq!(thread.as_deref(), Some("font-reader"), "{file}");
        }
        reads.iter().map(|(file, _)| file.clone()).collect()
    }

    fn fonts_pending(&self) -> bool {
        let mut host = host_of(self.handle).expect("a live host");
        host.core_mut().app_mut().text_painter_mut().fonts_pending()
    }

    /// Draws a frame, then one more after each answer of the font worker until no font is owed
    /// (each wait is bounded as a hang guard), and returns what the last frame held. Each
    /// submitted frame is waited for before the next, so the render thread never merges two.
    fn draw_until_fonts_arrive(&self) -> Seen {
        assert!(framebind_host_config(self.handle, SCALE, 1.0, 0, false));
        let (scenes, drawn) = channel();
        let backend = CountBackend { scenes, drawn: 0 };
        host_of(self.handle)
            .expect("a live host")
            .attach_backend(Size { w: 780, h: 1688 }, Box::new(backend));
        let mut seen = Seen::default();
        let mut tick = 0;
        loop {
            tick += 1;
            let before = framebind_host_submitted_frames(self.handle);
            framebind_host_frame(self.handle, tick * FRAME_NS);
            if framebind_host_submitted_frames(self.handle) != before {
                (_, seen) = drawn.recv_timeout(WAIT).expect("the frame is drawn");
            }
            if !self.fonts_pending() {
                return seen;
            }
            self.answers.recv_timeout(WAIT).expect("the worker answers");
        }
    }

    /// The slot and the glyph id the painter gives the first glyph of `text`.
    fn first_glyph(&self, text: &str) -> (u32, u16) {
        let mut host = host_of(self.handle).expect("a live host");
        let painter = host.core_mut().app_mut().text_painter_mut();
        let layout = painter.layout(text, &TextStyle::new(32.0), None);
        let glyph = layout.lines[0].glyphs[0];
        (glyph.font, glyph.id)
    }

    fn destroy(self) {
        framebind_host_destroy(self.handle);
    }
}

#[test]
fn kana_draws_from_hiragino() {
    if !files_present(&[SYSTEM_FONT, HIRAGINO]) {
        return;
    }
    let entries = [
        primary(),
        named(HIRAGINO, HIRAGINO_NAME, FONT_PROBE_JAPANESE),
    ];
    let host = chain_host(&entries, "ja", "あ");
    let seen = host.draw_until_fonts_arrive();
    assert_eq!((seen.greys, seen.colors), (1, 0), "one kana, drawn grey");
    let (slot, glyph) = host.first_glyph("あ");
    assert_eq!(slot, 1, "the Hiragino slot, not the primary");
    assert_ne!(glyph, 0, "a real glyph, not the box");
    host.destroy();
}

/// PingFang lives in the framework folder, behind two links, and its faces are named by variation
/// instances: the folder check, the resolved check and the name lookup all have to pass.
#[test]
fn chinese_draws_from_pingfang() {
    if !files_present(&[SYSTEM_FONT, PINGFANG]) {
        return;
    }
    let entries = [
        primary(),
        named(PINGFANG, PINGFANG_NAME, FONT_PROBE_CHINESE_SIMPLIFIED),
    ];
    let host = chain_host(&entries, "zh-Hans", "个");
    host.draw_until_fonts_arrive();
    let (slot, glyph) = host.first_glyph("个");
    assert_eq!(
        (slot, glyph != 0),
        (1, true),
        "PingFang's glyph, not the box"
    );
    host.destroy();
}

#[test]
fn emoji_draws_in_colour_from_the_chain() {
    if !files_present(&[SYSTEM_FONT, HIRAGINO, EMOJI]) {
        return;
    }
    // The cascade lists Hiragino, then the emoji file; the probes repeat both under their codes.
    let entries = [
        primary(),
        named(HIRAGINO, HIRAGINO_NAME, FONT_FALLBACK),
        named(EMOJI, EMOJI_NAME, FONT_FALLBACK),
        named(HIRAGINO, HIRAGINO_NAME, FONT_PROBE_JAPANESE),
        named(EMOJI, EMOJI_NAME, FONT_PROBE_EMOJI),
    ];
    let host = chain_host(&entries, "ja", "😀");
    let seen = host.draw_until_fonts_arrive();
    assert_eq!((seen.greys, seen.colors), (0, 1), "one colour glyph");
    let (slot, _) = host.first_glyph("😀");
    assert_eq!(slot, 2, "the emoji file is one slot after Hiragino");
    // The tag sends the emoji straight to its file: Hiragino, before it, is never read.
    assert_eq!(host.files_read(), [SYSTEM_FONT, EMOJI]);
    host.destroy();
}

/// The file the chain reads first, after the primary, for the Han character 人, which both
/// Hiragino and PingFang have, when the user's language is `locale`.
fn first_han_file(locale: &str) -> String {
    let entries = [
        primary(),
        named(HIRAGINO, HIRAGINO_NAME, FONT_PROBE_JAPANESE),
        named(PINGFANG, PINGFANG_NAME, FONT_PROBE_CHINESE_SIMPLIFIED),
    ];
    let host = chain_host(&entries, locale, "人");
    host.draw_until_fonts_arrive();
    let files = host.files_read();
    host.destroy();
    assert_eq!(files[0], SYSTEM_FONT, "the primary is read first");
    files[1].clone()
}

#[test]
fn the_locale_orders_the_han_fonts() {
    if !files_present(&[SYSTEM_FONT, HIRAGINO, PINGFANG]) {
        return;
    }
    assert_eq!(first_han_file("ja"), HIRAGINO, "a Japanese user");
    assert_eq!(
        first_han_file("zh-Hans"),
        PINGFANG,
        "a Simplified Chinese user"
    );
    assert_eq!(first_han_file("en"), HIRAGINO, "no steer: the order sent");
}

#[test]
fn the_chain_line_is_logged() {
    if !files_present(&[SYSTEM_FONT, HIRAGINO, EMOJI]) {
        return;
    }
    take_lines();
    let entries = [
        primary(),
        named(HIRAGINO, HIRAGINO_NAME, FONT_FALLBACK),
        named(EMOJI, EMOJI_NAME, FONT_FALLBACK),
        named(HIRAGINO, HIRAGINO_NAME, FONT_PROBE_JAPANESE),
        named(EMOJI, EMOJI_NAME, FONT_PROBE_EMOJI),
    ];
    let locale = b"ja-JP";
    // SAFETY: the entries and the locale are live buffers of the stated lengths.
    let host = unsafe {
        framebind_host_create(
            entries.as_ptr(),
            entries.len(),
            locale.as_ptr(),
            locale.len(),
            recorder(),
        )
    };
    assert_ne!(host, 0);
    let info = lines_of(LOG_INFO);
    let font_lines: Vec<&str> = info
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("fonts"))
        .collect();
    assert_eq!(font_lines, ["fonts=1", "fonts_chain=2"]);
    framebind_host_destroy(host);
}

#[test]
fn create_refuses_an_unknown_font_kind() {
    take_lines();
    let mut bad = named(HIRAGINO, HIRAGINO_NAME, FONT_FALLBACK);
    bad.kind = 10;
    let entries = [primary(), bad];
    assert_eq!(create_with_entries(entries.as_ptr(), entries.len()), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["font_error=BadEntry"]);
}

#[test]
fn create_refuses_a_primary_name_with_no_face() {
    if !files_present(&[SYSTEM_FONT]) {
        return;
    }
    take_lines();
    let entries = [named(SYSTEM_FONT, ".NoSuchFace-Regular", FONT_PRIMARY)];
    assert_eq!(create_with_entries(entries.as_ptr(), 1), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["font_error=Unreadable"]);
}

#[test]
fn a_failed_worker_logs_a_warning() {
    take_lines();
    let collected = Collected {
        worker: false,
        ..fixture_collected()
    };
    let host = create_with(
        __framebind_apple_app(),
        collected,
        info_log(Some(record)),
        error_log(Some(record)),
    );
    assert!(host.is_some(), "the primary alone is enough");
    assert_eq!(
        lines_of(LOG_INFO),
        ["fonts=1", "fonts_chain=0", "warning=FontWorkerUnavailable"]
    );
}

#[test]
fn an_unknown_face_name_is_a_missing_slot() {
    if !files_present(&[SYSTEM_FONT, HIRAGINO]) {
        return;
    }
    let entries = [
        primary(),
        named(HIRAGINO, ".NoSuchFace-Regular", FONT_PROBE_JAPANESE),
    ];
    let host = chain_host(&entries, "ja", "あ");
    // The file is opened, so the slot was tried; no face of it has the name.
    assert_eq!(host.draw_until_fonts_arrive().greys, 1);
    assert_eq!(host.files_read(), [SYSTEM_FONT, HIRAGINO]);
    assert_eq!(host.first_glyph("あ"), (0, 0), "the primary's box");
    host.destroy();
}

#[test]
fn a_junk_file_is_a_missing_slot() {
    if !files_present(&[SYSTEM_FONT]) {
        return;
    }
    // The system folders are read-only, so the test gives the chain a folder of its own.
    let dir = TempDir::new();
    let junk = dir.0.join("junk.ttf");
    std::fs::write(&junk, b"not a font, only bytes".repeat(64)).expect("file");
    let junk = junk.to_str().expect("utf-8 temp path");
    let resolved = std::fs::canonicalize(&dir.0).expect("the folder exists");
    let mut folders = system_folders();
    folders.push(dir.0.to_str().expect("utf-8").to_owned());
    folders.push(resolved.to_str().expect("utf-8").to_owned());
    // No name, so the file's first face is meant and its parse is what fails.
    let entries = [primary(), entry(junk.as_bytes(), FONT_PROBE_JAPANESE)];
    let host = chain_host_in(&entries, &folders, "ja", "あ");
    assert_eq!(host.draw_until_fonts_arrive().greys, 1);
    assert_eq!(host.files_read(), [SYSTEM_FONT, junk]);
    assert_eq!(host.first_glyph("あ"), (0, 0), "the primary's box");
    host.destroy();
}
