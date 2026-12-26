//! A host bounds what a frame draws of new letters: the page comes over the next frames, not in
//! the background, and in full once there is a surface again.

use super::*;
use framebind_core::{Rgba, TextStyle};

const INK: Rgba = Rgba(0, 0, 0, 255);

/// 300 different characters, most of them kanji of the fixture font: more than a frame draws.
fn kanji() -> String {
    let all = (0x4E00..).step_by(7).filter_map(char::from_u32);
    all.take(300).collect()
}

/// A host that shows a text, "a" at first, and has drawn it.
fn shown(is_bounded: bool) -> (TestHost, Probe, Signal<String>) {
    let made: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let m = Rc::clone(&made);
    let config = AppConfig::new(move || {
        let m = Rc::clone(&m);
        move |cx: &mut BuildCx| -> ElementId {
            let text = signal("a".to_owned());
            m.set(Some(text));
            let root = cx.element();
            let page = cx.text(move || text.get(), || (TextStyle::new(36.0), INK));
            cx.set_children(root, &[page]);
            root
        }
    });
    let (mut host, probe, _) = attached_with(config);
    if !is_bounded {
        host.core.app.set_first_draws_bounded(false);
    }
    let (_, first) = draw(&mut host, &probe, 0);
    assert_eq!(first.glyphs, 1);
    let text = made.get().expect("built");
    host.core.app.update(|| text.set(kanji()));
    (host, probe, text)
}

/// The glyphs of the frames from number `n` on, until none is wanted.
fn glyphs(host: &mut TestHost, probe: &Probe, n: i64) -> Vec<usize> {
    let mut all = Vec::new();
    loop {
        let (wanted, drawn) = draw(host, probe, n + all.len() as i64);
        assert_eq!(drawn.missing_glyphs, 0, "every glyph drawn is on the GPU");
        all.push(drawn.glyphs);
        if !wanted {
            return all;
        }
        assert!(all.len() < 50, "the frames end");
    }
}

/// How many glyphs the whole page has.
fn whole_page() -> usize {
    let (mut host, probe, _) = shown(false);
    let all = glyphs(&mut host, &probe, 1);
    assert_eq!(all.len(), 1);
    all[0]
}

#[test]
fn a_host_bounds_first_draws() {
    let (mut host, probe, _) = shown(true);
    let all = glyphs(&mut host, &probe, 1);
    assert!(all.len() > 1, "{all:?}");
    assert_eq!(all.last(), Some(&whole_page()));
}

/// The background asks for no frame while lines wait, and the return shows them all.
#[test]
fn the_background_leaves_waiting_lines() {
    let (mut host, probe, _) = shown(true);
    let (wanted, first) = draw(&mut host, &probe, 1);
    assert!(wanted && first.glyphs < whole_page());
    host.foreground(false);
    while probe.drawn.try_recv().is_ok() {}
    assert!(!host.frame(3 * FRAME_NS));
    host.foreground(true);
    while probe.drawn.try_recv().is_ok() {}
    let all = glyphs(&mut host, &probe, 4);
    assert_eq!(all.last(), Some(&whole_page()));
}

/// The surface goes while lines wait: a new one gets the letters drawn so far and the rest.
#[test]
fn a_new_surface_completes_the_text() {
    let (mut host, probe, _) = shown(true);
    let (wanted, _) = draw(&mut host, &probe, 1);
    assert!(wanted);
    host.detach();
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    let all = glyphs(&mut host, &probe, 2);
    assert_eq!(all.last(), Some(&whole_page()));
}
