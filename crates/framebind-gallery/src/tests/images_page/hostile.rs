//! The hostile card: every refused file is made in code from the page's fixture, none is stored,
//! and each is refused while the fixture itself is shown; a rebuild of the card starts no decode
//! again.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};

use framebind_core::image::{ImageDecoder, MAX_ASSET_PATH_BYTES};
use framebind_core::{BuildCx, ElementId, Signal, View, signal};
use framebind_test::images::FakeDecoder;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::show_when;

use super::{MAX_WAITS, WAIT};
use crate::images::hostile::{self, FIXTURE, PNG_SIDES_AT};

/// Where the fake decoder's format keeps its sides: after its 4-byte magic.
const FAKE_SIDES_AT: usize = 4;

/// Every line of `app`'s tree, label or value, that starts with `start`.
fn lines_starting(app: &mut TestApp, start: &str) -> Vec<String> {
    let tree = app.tree();
    tree.nodes
        .iter()
        .filter_map(|(_, n)| n.label().or(n.value()))
        .filter(|l| l.starts_with(start))
        .map(str::to_owned)
        .collect()
}

/// An app with the fake decoder whose root makes the card's rows on `picture` once and shows the
/// card while the returned signal reads true (true at first), with the decoder and a wake
/// channel.
fn card_app(picture: &'static [u8]) -> (TestApp, Signal<bool>, Arc<FakeDecoder>, Receiver<()>) {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let decoder = Arc::new(FakeDecoder::new());
    let mut app = TestApp::with_decoder(
        move || {
            move |cx: &mut BuildCx| -> ElementId {
                let shown = signal(true);
                out.set(Some(shown));
                let rows = hostile::rows(picture, FAKE_SIDES_AT);
                show_when(move || shown.get(), move || hostile::files_card(&rows)).build(cx)
            }
        },
        Arc::clone(&decoder) as Arc<dyn ImageDecoder>,
    );
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(())
            .ok();
    }));
    let shown = made.take().expect("the root's build ran");
    (app, shown, decoder, woke)
}

/// Settles until the fixture's row reads "shown" and every other row "refused".
fn settle_refused(app: &mut TestApp, woke: &Receiver<()>, picture: &'static [u8]) {
    let names: Vec<&str> = hostile::derived(picture, FAKE_SIDES_AT)
        .iter()
        .map(|f| f.name)
        .chain(hostile::PATH_NAMES)
        .collect();
    let settled = |app: &mut TestApp| {
        let shown = lines_starting(app, &format!("{}: shown", hostile::FIXTURE_NAME)).len() == 1;
        shown
            && names
                .iter()
                .all(|n| lines_starting(app, &format!("{n}: refused")).len() == 1)
    };
    for _ in 0..MAX_WAITS {
        app.settle();
        app.app_mut().take_picture_uploads();
        if settled(app) {
            return;
        }
        woke.recv_timeout(WAIT).expect("a decode wakes the app");
        app.app_mut().deliver_plugin();
    }
    panic!("the card never showed the fixture with every hostile file refused");
}

/// A picture the fake decoder reads, for the whole test binary.
fn fake_picture() -> &'static [u8] {
    FakeDecoder::encode(40, 30, [10, 120, 200, 255]).leak()
}

#[test]
fn every_hostile_file_is_derived_and_refused() {
    // The page's set: each made from the fixture, none equal to it.
    let set = hostile::derived(FIXTURE, PNG_SIDES_AT);
    assert_eq!(set.len(), 5);
    for file in &set {
        assert_ne!(
            file.bytes, FIXTURE,
            "{} differs from the fixture",
            file.name
        );
        assert!(
            file.bytes.len() <= FIXTURE.len(),
            "{} is no larger",
            file.name
        );
    }
    let [empty, cut, not_picture, zero, huge] = &set[..] else {
        panic!("five files");
    };
    assert!(empty.bytes.is_empty());
    assert_eq!(
        cut.bytes[..],
        FIXTURE[..FIXTURE.len() / 2],
        "the first half"
    );
    assert_eq!(
        not_picture.bytes[4..],
        FIXTURE[4..],
        "only the signature changes"
    );
    let sides = PNG_SIDES_AT..PNG_SIDES_AT + 8;
    assert_eq!(zero.bytes[sides.clone()], [0; 8]);
    assert_eq!(huge.bytes[sides.clone()], [0x7f; 8]);
    assert_eq!(zero.bytes[sides.end..], FIXTURE[sides.end..]);
    // The long path is exactly one byte past the cap.
    assert_eq!(hostile::refused_paths()[2].len(), MAX_ASSET_PATH_BYTES + 1);

    // The same derivations of a picture the fake decoder reads: the picture itself is shown and
    // every file made from it, and every hostile path, is refused.
    let picture = fake_picture();
    let (mut app, _shown, _decoder, woke) = card_app(picture);
    settle_refused(&mut app, &woke, picture);
    // The paths are refused by the image source's own checks, before any read: the app has no
    // asset reader, so a path that passed them would read "refused (unavailable)".
    for (name, why) in [
        ("Path that climbs", "malformed"),
        ("Absolute path", "malformed"),
        ("Path too long", "too large"),
    ] {
        let line = format!("{name}: refused ({why})");
        assert_eq!(
            lines_starting(&mut app, &line),
            std::slice::from_ref(&line),
            "{name}"
        );
    }
    app.assert_at_rest();
}

#[test]
fn a_rebuilt_hostile_card_decodes_nothing_again() {
    let picture = fake_picture();
    let (mut app, shown, decoder, woke) = card_app(picture);
    settle_refused(&mut app, &woke, picture);
    let (headers, decodes) = (decoder.headers(), decoder.decodes());
    // The card goes and comes back: a new card over the same rows.
    app.update(|| shown.set(false));
    app.settle();
    app.update(|| shown.set(true));
    settle_refused(&mut app, &woke, picture);
    assert_eq!(
        (decoder.headers(), decoder.decodes()),
        (headers, decodes),
        "no header read or decode again"
    );
    app.assert_at_rest();
}

/// A rectangle in dp: x, y, w, h.
type Rect = [f32; 4];

/// The bounds of the one line of `app`'s tree that starts with `start`, in dp.
fn line_rect(app: &mut TestApp, start: &str) -> Rect {
    let tree = app.tree();
    let mut found = tree.nodes.iter().filter(|(_, n)| {
        n.label()
            .or(n.value())
            .is_some_and(|l| l.starts_with(start))
    });
    let (_, n) = found.next().unwrap_or_else(|| panic!("a line {start}"));
    let b = n.bounds().unwrap_or_else(|| panic!("{start} has bounds"));
    [b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0].map(|v| v as f32)
}

/// The picture box of each line in `lines` (dp), found by its place in the row, not by its
/// colour: a picture drawn or a quad that lies wholly left of the line's start and spans the
/// line's middle. The card's own quad holds the line, so it is never one. Panics unless each
/// line has exactly one.
fn picture_boxes(app: &TestApp, lines: &[Rect], when: &str) -> Vec<Rect> {
    let scale = TestAppConfig::default().scale;
    let scene = app.scene();
    let drawn: Vec<Rect> = scene
        .picture_instances()
        .map(|p| p.bounds)
        .chain(scene.quad_instances().map(|q| q.bounds))
        .map(|b| b.map(|v| v / scale))
        .collect();
    lines
        .iter()
        .map(|l| {
            let middle = l[1] + l[3] / 2.0;
            let found: Vec<Rect> = drawn
                .iter()
                .filter(|b| b[0] + b[2] <= l[0] + 0.01 && b[1] <= middle && middle <= b[1] + b[3])
                .copied()
                .collect();
            assert_eq!(
                found.len(),
                1,
                "{when}: one box beside the line {l:?}: {found:?}"
            );
            found[0]
        })
        .collect()
}

/// Asserts that every row of the card has a box of one size, the rows stack without overlap,
/// each line is centred on its box and every line starts at one x, right of the boxes.
fn assert_rows_line_up(app: &mut TestApp, picture: &'static [u8], when: &str) {
    let names: Vec<&str> = std::iter::once(hostile::FIXTURE_NAME)
        .chain(
            hostile::derived(picture, FAKE_SIDES_AT)
                .iter()
                .map(|f| f.name),
        )
        .chain(hostile::PATH_NAMES)
        .collect();
    let lines: Vec<Rect> = names
        .iter()
        .map(|n| line_rect(app, &format!("{n}: ")))
        .collect();
    let boxes = picture_boxes(app, &lines, when);
    let near = |a: f32, b: f32| (a - b).abs() < 0.5;
    for (i, (b, l)) in boxes.iter().zip(&lines).enumerate() {
        let name = names[i];
        assert!(
            near(b[2], boxes[0][2]) && near(b[3], boxes[0][3]) && near(b[2], b[3]),
            "{when}: {name}'s box {b:?} against the first {:?}",
            boxes[0]
        );
        assert!(near(b[0], boxes[0][0]), "{when}: {name}'s box at one x");
        assert!(
            near(l[0], lines[0][0]),
            "{when}: {name}'s line {l:?} at one x"
        );
        assert!(
            l[0] >= b[0] + b[2],
            "{when}: {name}'s line right of its box"
        );
        assert!(
            near(l[1] + l[3] / 2.0, b[1] + b[3] / 2.0),
            "{when}: {name}'s line {l:?} centred on its box {b:?}"
        );
        if let Some(next) = boxes.get(i + 1) {
            assert!(
                b[1] + b[3] <= next[1] + 0.01,
                "{when}: {name}'s box {b:?} over {next:?}"
            );
            let row_bottom = (b[1] + b[3]).max(l[1] + l[3]);
            let next_top = next[1].min(lines[i + 1][1]);
            assert!(
                row_bottom <= next_top + 0.01,
                "{when}: {name}'s row over the next"
            );
        }
    }
}

#[test]
fn every_hostile_row_has_one_box_size() {
    let picture = fake_picture();
    let (mut app, _shown, _decoder, woke) = card_app(picture);
    settle_refused(&mut app, &woke, picture);
    assert_rows_line_up(&mut app, picture, "at font scale 1");
    // Larger text: the long lines wrap, and no box is squeezed.
    app.app_mut().set_font_scale(2.0);
    app.settle();
    assert_rows_line_up(&mut app, picture, "at font scale 2");
}
