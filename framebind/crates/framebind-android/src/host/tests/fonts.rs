//! Font tests: background font answers, the wait for them, and secrets kept from the font
//! worker.

use super::*;

const LATIN: &[u8] = include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");
const CJK: &[u8] = include_bytes!("../../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");
const FONTS_XML: &str = include_str!("../../../../framebind-text/tests/fixtures/fonts.xml");

/// The fixture chain: a Latin-only primary font and a Japanese fallback, read on a worker
/// that waits for `gate` (when given) before it can read the Japanese file, and signals
/// `notified` after each answer. Inline (no worker) without `notified`.
fn fixture_fonts(
    gate: Option<std::sync::mpsc::Receiver<()>>,
    notified: Option<std::sync::mpsc::Sender<()>>,
) -> FontCollection {
    fixture_fonts_with(gate, None, notified)
}

/// [`fixture_fonts`], with the Hebrew file (which this device lacks: it reads as missing)
/// waiting for `hebrew_gate` too, when given.
fn fixture_fonts_with(
    gate: Option<std::sync::mpsc::Receiver<()>>,
    hebrew_gate: Option<std::sync::mpsc::Receiver<()>>,
    notified: Option<std::sync::mpsc::Sender<()>>,
) -> FontCollection {
    let load = move |file: &str| match file {
        "Roboto-Regular.ttf" => Some(LATIN.to_vec()),
        "NotoSansCJK-Regular.ttc" => {
            if let Some(gate) = &gate {
                gate.recv_timeout(WAIT).ok()?;
            }
            Some(CJK.to_vec())
        }
        "NotoSansHebrew-Regular.ttf" => {
            if let Some(gate) = &hebrew_gate {
                gate.recv_timeout(WAIT).ok()?;
            }
            None
        }
        _ => None,
    };
    let mut fonts = FontCollection::from_fonts_xml(FONTS_XML, None, load).expect("fixture");
    if let Some(tx) = notified {
        fonts
            .read_in_background(move || {
                let _ = tx.send(());
            })
            .expect("the worker starts");
    }
    fonts
}

/// How many font answers the worker gives before Japanese typed into a field over a plain
/// buffer shows in its font: a `secret_field` (revealed) or a `text_field`.
fn rounds_until_japanese_shows(secret: bool) -> usize {
    let (notify, notified) = std::sync::mpsc::channel();
    let fonts = fixture_fonts(None, Some(notify));
    let made = Rc::new(Cell::new(None));
    let m = Rc::clone(&made);
    let mut app = App::new(TextPainter::with_collection(fonts), move || {
        let buffer = signal(EditBuffer::new(""));
        m.set(Some(buffer));
        let field = if secret {
            secret_field(buffer)
        } else {
            text_field(buffer)
        };
        column((field,))
    });
    app.set_viewport(800, 1600, 2.0);
    let mut t = 0;
    // Frames until no font is owed, the worker's answers taken in between; the answers.
    let mut settle = |app: &mut App| {
        let mut rounds = 0;
        loop {
            t += 1;
            app.repaint_all();
            app.frame(t * FRAME_NS);
            if !app.text_painter_mut().fonts_pending() {
                return rounds;
            }
            // One notification per answer; a poll takes every answer in so far.
            loop {
                notified.recv_timeout(WAIT).expect("the worker answers");
                if app.text_painter_mut().poll_fonts() {
                    break;
                }
            }
            app.fonts_changed();
            rounds += 1;
        }
    };
    settle(&mut app);
    if secret {
        // A tap on the field focuses it, then one on its eye (at the trailing edge of the
        // 400 dp wide field) reveals it.
        for (x, at_ms) in [(100.0, 0), (400.0 - 24.0, 1_000)] {
            let (x, y, down) = (2.0 * x, 2.0 * 24.0, at_ms * 1_000_000);
            app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, down));
            let up = down + 40 * 1_000_000;
            app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, up));
        }
        settle(&mut app);
        assert_eq!(
            app.input_config().map(|c| c.kind),
            Some(InputKind::Secret { revealed: true }),
            "revealed"
        );
    }
    let buffer = made.get().expect("built");
    app.update(move || buffer.update(|b| b.insert("日本")));
    settle(&mut app)
}

/// I2 end to end, as `framebind-text`'s `sensitive_text_never_reaches_the_font_worker` checks the
/// painter: a revealed password in a secret field over a plain buffer is laid out
/// sensitive, so the worker is told no characters. It is asked to probe the fallback
/// file's faces, then to load the one that covers, where plain text gets the font it
/// needs in one answer.
#[test]
fn a_revealed_password_never_reaches_the_font_worker() {
    assert_eq!(
        rounds_until_japanese_shows(false),
        1,
        "plain text says what it needs"
    );
    assert_eq!(
        rounds_until_japanese_shows(true),
        2,
        "the password is not told: a probe, then a load"
    );
}

/// An attached host whose app shows a line of Japanese above the gallery, with `fonts`.
fn japanese_host(fonts: FontCollection) -> (Host, Probe) {
    line_host(fonts, "日本語の文字")
}

/// An attached host whose app shows `line` above the gallery, with `fonts`.
fn line_host(fonts: FontCollection, line: &'static str) -> (Host, Probe) {
    let (mut host, probe, _) = attached();
    host.core.app = App::new(TextPainter::with_collection(fonts), || {
        column((
            framebind_widgets::text(move || line.to_owned()),
            framebind_gallery::gallery(),
        ))
    });
    host.core.apply_viewport();
    host.core.apply_insets();
    host.core.app.repaint_all();
    (host, probe)
}

fn distinct_glyphs(d: &Drawn) -> usize {
    let mut uvs: Vec<[u32; 4]> = d.glyph_uvs.iter().map(|uv| uv.map(f32::to_bits)).collect();
    uvs.sort_unstable();
    uvs.dedup();
    uvs.len()
}

/// A font answer that never comes: frames keep coming to look for it for 5 s of frame
/// time, then stop, with one warning; a later frame still picks up a late answer.
#[test]
fn frames_stop_looking_for_a_font_that_never_comes() {
    const SECOND: i64 = 1_000_000_000;
    let (gate, gate_rx) = std::sync::mpsc::channel();
    let (notify, notified) = std::sync::mpsc::channel();
    let (mut host, probe) = japanese_host(fixture_fonts(Some(gate_rx), Some(notify)));
    let log_lines = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log_lines);
    host.core.log = Arc::new(move |line: &str| sink.lock().expect("log").push(line.to_owned()));
    let owed = |log: &Arc<Mutex<Vec<String>>>| {
        lines(log)
            .iter()
            .filter(|l| l.as_str() == "warning=FontsOwed")
            .count()
    };
    let (wanted, _) = draw(&mut host, &probe, 0);
    assert!(wanted, "owed");
    for t in 1..5 {
        assert!(host.frame(t * SECOND), "still looking at {t} s");
    }
    assert!(!host.frame(5 * SECOND), "given up after 5 s");
    assert!(!host.frame(6 * SECOND));
    assert_eq!(owed(&log_lines), 1, "said once");
    // The answer comes late: the next frame (wanted for anything) still takes it.
    gate.send(()).expect("gate");
    notified.recv_timeout(WAIT).expect("the worker answers");
    host.frame(7 * SECOND);
    let d = probe
        .drawn
        .recv_timeout(WAIT)
        .expect("laid out again and drawn");
    assert!(d.glyphs > 0);
    assert_eq!(owed(&log_lines), 1);
}

/// A chain of slow reads that is still making progress: an answer at 4 s starts the
/// 5 s wait again, so frames keep coming past 5 s while the next read is owed.
#[test]
fn an_answer_restarts_the_wait_for_the_next_font() {
    const SECOND: i64 = 1_000_000_000;
    let (cjk, cjk_rx) = std::sync::mpsc::channel();
    let (hebrew, hebrew_rx) = std::sync::mpsc::channel();
    let (notify, notified) = std::sync::mpsc::channel();
    let fonts = fixture_fonts_with(Some(cjk_rx), Some(hebrew_rx), Some(notify));
    let (mut host, probe) = line_host(fonts, "日本 שלום");
    let (wanted, _) = draw(&mut host, &probe, 0);
    assert!(wanted, "owed");
    for t in 1..4 {
        assert!(host.frame(t * SECOND));
    }
    // One of the two reads answers at 4 s; the other is still owed.
    cjk.send(()).expect("gate");
    notified.recv_timeout(WAIT).expect("the worker answers");
    host.frame(4 * SECOND);
    assert!(
        host.core.app.text_painter_mut().fonts_pending(),
        "the Hebrew read is still owed"
    );
    for t in 5..9 {
        assert!(host.frame(t * SECOND), "still looking at {t} s");
    }
    assert!(!host.frame(9 * SECOND), "5 s after the last answer");
    hebrew.send(()).expect("gate");
}

/// O-M29: fallback fonts read off the UI thread. Text that waited on its font is laid out
/// again once the font comes, with nothing of the primary font's `.notdef` left: the frame
/// draws as many distinct glyphs as one whose fonts were all there from the start.
#[test]
fn text_waiting_on_a_background_font_shows_in_it_once_it_comes() {
    let (mut reference, probe) = japanese_host(fixture_fonts(None, None));
    let (_, full) = draw(&mut reference, &probe, 0);
    let want = distinct_glyphs(&full);

    let (gate, gate_rx) = std::sync::mpsc::channel();
    let (notify, notified) = std::sync::mpsc::channel();
    let (mut host, probe) = japanese_host(fixture_fonts(Some(gate_rx), Some(notify)));
    let (wanted, waiting) = draw(&mut host, &probe, 0);
    assert!(
        distinct_glyphs(&waiting) < want,
        "the Japanese waits on its font"
    );
    assert!(wanted, "frames keep coming while a font is owed");
    assert!(host.frame(FRAME_NS), "still owed");
    gate.send(()).expect("gate");
    notified.recv_timeout(WAIT).expect("the worker answers");
    // Frames as the host's loop draws them: each one wanted by the one before.
    let brief = std::time::Duration::from_millis(100);
    let (mut n, mut shown, mut wants) = (2, false, true);
    while wants && !shown && n < 60 {
        wants = host.frame(n * FRAME_NS);
        n += 1;
        while let Ok(d) = probe.drawn.recv_timeout(brief) {
            shown |= distinct_glyphs(&d) == want;
        }
    }
    // The frame that shows the font may be the last one wanted, drawn after the brief
    // wait by a slow render thread: its draws are waited for in full before giving up.
    while !shown && let Ok(d) = probe.drawn.recv_timeout(WAIT) {
        shown |= distinct_glyphs(&d) == want;
    }
    assert!(shown, "the text shows in its font, no .notdef left");
    // Nothing owed any more: the frames stop.
    while wants && n < 60 {
        wants = host.frame(n * FRAME_NS);
        n += 1;
        while probe.drawn.recv_timeout(brief).is_ok() {}
    }
    assert!(!wants, "no more frames once no font is owed");
}
