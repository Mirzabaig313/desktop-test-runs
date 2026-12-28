//! The Mixed heights screen. The expected places are read from the tree of the same run, so another
//! font does not move them.

use accesskit::{NodeId, Role, TreeUpdate};
use framebind_core::{BackEvent, Density, PointerPhase, Scene, testing};
use framebind_widgets::{SPACE, column, text};

use super::super::accessibility::{one, tree};
use super::super::lab_page::click;
use super::super::{FRAME_NS, H, Phone, SAFE, W, app_on, node_box, painter, phone, phone_with};
use crate::{Page, probe};

const LABEL: &str = "Mixed heights";

fn mixed_phone() -> Phone {
    let mut p = phone();
    open_mixed(&mut p);
    p
}

fn open_mixed(p: &mut Phone) {
    p.open(Page::Lists.index());
    tap_mixed_row(p);
}

fn tap_mixed_row(p: &mut Phone) {
    let row = node_box(p, Role::ListItem, LABEL);
    p.tap(row);
    p.settle();
}

/// In px, as `[x, y, w, h]`.
type PxBox = [f32; 4];

fn px(p: &Phone, r: accesskit::Rect) -> PxBox {
    let s = f64::from(p.scale);
    [
        (r.x0 * s) as f32,
        (r.y0 * s) as f32,
        ((r.x1 - r.x0) * s) as f32,
        ((r.y1 - r.y0) * s) as f32,
    ]
}

/// The first text that reads `words`, which are its node's value.
fn text_box(p: &mut Phone, words: &str) -> Option<PxBox> {
    let u = tree(&mut p.app);
    u.nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Label && n.value() == Some(words))
        .and_then(|(_, n)| n.bounds())
        .map(|r| px(p, r))
}

fn list_box(p: &mut Phone) -> PxBox {
    let u = tree(&mut p.app);
    let (_, node) = u
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::List && n.size_of_set() == Some(10_000))
        .expect("the list of notes");
    px(p, node.bounds().expect("a box"))
}

/// The built rows, each with its place in the list and its box.
fn rows(u: &TreeUpdate, p: &Phone) -> Vec<(usize, PxBox)> {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListItem)
        .filter_map(|(_, n)| Some((n.position_in_set()?, px(p, n.bounds()?))))
        .collect()
}

/// The row of note `note`, which must be on screen. Notes are numbered from 1.
fn row_box(p: &mut Phone, note: usize) -> PxBox {
    let u = tree(&mut p.app);
    let all = rows(&u, p);
    all.iter()
        .find(|(index, _)| *index == note - 1)
        .map(|(_, b)| *b)
        .unwrap_or_else(|| panic!("note {note} in {all:?}"))
}

fn button_id(u: &TreeUpdate, name: &str) -> NodeId {
    one(u, Role::Button, name)
}

/// The next frame draws nothing, and no timer or ticker has a deadline.
fn assert_at_rest(p: &mut Phone, when: &str) {
    p.now += FRAME_NS;
    assert!(p.app.frame(p.now).is_none(), "a frame is wanted {when}");
    assert_eq!(p.app.next_deadline_ns(), None, "a deadline is set {when}");
}

fn press(p: &mut Phone, name: &str) {
    let b = node_box(p, Role::Button, name);
    p.tap(b);
}

#[test]
fn mixed_screen_opens_from_the_lists_page() {
    let mut p = phone();
    p.open(Page::Lists.index());
    let u = tree(&mut p.app);
    one(&u, Role::ListItem, LABEL);
    tap_mixed_row(&mut p);
    assert_eq!(p.depth(), 3, "pushed over the Lists page");

    let u = tree(&mut p.app);
    one(&u, Role::Heading, LABEL);
    button_id(&u, "Jump to 5,000");
    button_id(&u, "Back to top");
    assert!(text_box(&mut p, "Note 1").is_some(), "the first note");
    list_box(&mut p);

    // Back pops one screen at a time, by its button and by the system's gesture.
    let back = node_box(&mut p, Role::Button, "Back");
    p.tap(back);
    p.settle();
    assert_eq!(p.depth(), 2, "the Lists page again");
    tap_mixed_row(&mut p);
    assert_eq!(p.depth(), 3);
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert_eq!(p.depth(), 2);
}

#[test]
fn mixed_screen_at_rest_wants_no_frame() {
    let mut p = mixed_phone();
    assert_at_rest(&mut p, "on the screen at rest");

    let list = list_box(&mut p);
    let x = list[0] + list[2] / 2.0;
    p.drag(
        (x, list[1] + list[3] * 0.8),
        (x, list[1] + list[3] * 0.2),
        8,
        8,
    );
    p.settle();
    assert_at_rest(&mut p, "after a fling");

    for name in ["Jump to 5,000", "Back to top"] {
        press(&mut p, name);
        p.settle();
        assert_at_rest(&mut p, &format!("after {name}"));
    }
}

const ONE: &str = "A short line to start with.";
const TWO: &str = "A short line to start with. A second sentence adds a little more to read.";
const THREE: &str = "A short line to start with. A second sentence adds a little more to read. \
The third one is longer, so on a narrow phone the text wraps onto a second line.";

#[test]
fn mixed_rows_wrap_their_sentences() {
    let mut p = mixed_phone();
    // Notes 1 to 4 have 1, 2, 3 and 0 sentences.
    let heights: Vec<f32> = (1..=4).map(|n| row_box(&mut p, n)[3]).collect();
    let [one, two, three, none] = heights[..] else {
        unreachable!()
    };
    assert!(none < one && one < two && two < three, "{heights:?}");

    // A note without a sentence is its title, 16 dp of padding above and below, and a separator of
    // 1 dp.
    let title = text_box(&mut p, "Note 4").expect("the title of note 4");
    let s = p.scale;
    assert!(
        (none - (title[3] + 2.0 * SPACE.l * s + s)).abs() < 1.0,
        "{none} for {title:?}"
    );
    assert!((title[0] - SPACE.l * s).abs() < 1.0, "{title:?}");

    // Two or three sentences wrap, so the paragraph has more lines than sentences.
    let line = text_box(&mut p, ONE).expect("the first sentence")[3];
    let lines = |p: &mut Phone, words: &str| text_box(p, words).expect(words)[3] / line;
    assert_eq!(lines(&mut p, TWO), 2.0, "two sentences, two lines");
    assert!(
        lines(&mut p, THREE) >= 3.0,
        "three sentences wrap to 3 lines or more"
    );
    // Two rows differ in height by the lines they differ in.
    assert!((three - two - (lines(&mut p, THREE) - 2.0) * line).abs() < 1.0);

    // On a window four times as wide, the same sentences need fewer lines.
    let mut wide = phone_with(painter(), W * 4, H, SAFE);
    open_mixed(&mut wide);
    let wide_line = text_box(&mut wide, ONE).expect("the first sentence")[3];
    let wide_three = text_box(&mut wide, THREE).expect("the third note")[3] / wide_line;
    assert!(
        wide_three < lines(&mut p, THREE),
        "{wide_three} lines on a wide window"
    );
}

#[test]
fn mixed_jump_lands_on_the_note() {
    let mut p = mixed_phone();
    press(&mut p, "Jump to 5,000");
    p.settle();
    let list = list_box(&mut p);
    let row = row_box(&mut p, 5_000);
    assert!(
        (row[1] - list[1]).abs() < 1.0,
        "the note's row starts at the list's top: {row:?} in {list:?}"
    );
    assert!(text_box(&mut p, "Note 5000").is_some(), "its title shows");
    assert!(text_box(&mut p, "Note 1").is_none(), "the top is far away");
    // The rows above are measured as they come in, and nothing on screen may move.
    for _ in 0..30 {
        p.frame();
    }
    p.settle();
    assert_eq!(row_box(&mut p, 5_000), row);
    assert!(
        text_box(&mut p, "Note 5001").is_some(),
        "the next notes follow"
    );
}

#[test]
fn mixed_back_to_top_reaches_note_1() {
    let mut p = mixed_phone();
    let first = text_box(&mut p, "Note 1").expect("note 1");
    press(&mut p, "Jump to 5,000");
    p.settle();
    assert!(text_box(&mut p, "Note 1").is_none());
    press(&mut p, "Back to top");
    p.settle();
    assert_eq!(text_box(&mut p, "Note 1"), Some(first), "where it began");
    assert!(text_box(&mut p, "Note 5000").is_none());
}

#[test]
fn mixed_screen_works_at_compact_density() {
    let mut p = phone();
    p.app.set_density(Density::Compact);
    p.settle();
    // A home row selects the sidebar's row, in a navigator of its own.
    click(&mut p, "Lists");
    p.g = probe().expect("the shell is built");
    tap_mixed_row(&mut p);
    let first = text_box(&mut p, "Note 1").expect("note 1");
    press(&mut p, "Jump to 5,000");
    p.settle();
    let list = list_box(&mut p);
    let row = row_box(&mut p, 5_000);
    assert!((row[1] - list[1]).abs() < 1.0, "{row:?} in {list:?}");
    press(&mut p, "Back to top");
    p.settle();
    assert_eq!(text_box(&mut p, "Note 1"), Some(first));
    assert_at_rest(&mut p, "at the compact density");
}

/// The top in px of the note's title, if it shows whole.
fn title_top(p: &mut Phone, note: u32) -> Option<f32> {
    text_box(p, &format!("Note {note}")).map(|b| b[1])
}

/// The rows above come in unmeasured during the drag. The note must still follow the finger,
/// without a gap at the list's end.
#[test]
fn mixed_drag_after_a_jump_follows_the_finger() {
    let mut p = mixed_phone();
    press(&mut p, "Jump to 5,000");
    p.settle();
    let list = list_box(&mut p);
    let x = list[0] + list[2] / 2.0;
    let (step_px, mut y) = (20.0, list[1] + 100.0);
    p.touch(PointerPhase::Down, x, y, 1);
    let mut before = title_top(&mut p, 5_000).expect("note 5000");
    let mut followed = 0;
    for _ in 0..40 {
        y += step_px;
        p.touch(PointerPhase::Move, x, y, 8);
        p.frame();
        let u = tree(&mut p.app);
        let last = rows(&u, &p).last().map(|(_, b)| b[1] + b[3]);
        assert_eq!(last, Some(list[1] + list[3]), "rows reach the list's end");
        let Some(now) = title_top(&mut p, 5_000) else {
            break;
        };
        // The first moves are within the touch slop.
        if now != before {
            assert!(
                (now - before - step_px).abs() < 0.5,
                "moved {} for a finger move of {step_px}",
                now - before
            );
            followed += 1;
        }
        before = now;
    }
    assert!(
        followed >= 10,
        "the note followed the finger {followed} times"
    );
    p.touch(PointerPhase::Up, x, y, 8);
    p.settle();
}

/// The raster sizes of the glyphs in `b`, sorted. Two texts of the same size and weight have the
/// same list.
fn glyph_sizes(scene: &Scene, b: PxBox) -> Vec<[u32; 2]> {
    let mut sizes: Vec<[u32; 2]> = testing::instances(scene)
        .glyphs
        .iter()
        .filter(|g| {
            let (x, y) = (
                g.bounds[0] + g.bounds[2] / 2.0,
                g.bounds[1] + g.bounds[3] / 2.0,
            );
            x >= b[0] && x <= b[0] + b[2] && y >= b[1] && y <= b[1] + b[3]
        })
        .map(|g| [g.uv[2] as u32, g.uv[3] as u32])
        .collect();
    sizes.sort_unstable();
    sizes
}

/// The glyphs of a text alone on a screen, with the user's bold text at `adjustment`.
fn reference_sizes(
    adjustment: i32,
    make: impl FnOnce() -> framebind_widgets::Text + 'static,
) -> Vec<[u32; 2]> {
    let mut app = app_on(move || column((make(),)), painter(), W, H, SAFE);
    app.set_font_weight_adjustment(adjustment);
    let scene = app.frame(FRAME_NS).expect("a frame").scene;
    glyph_sizes(&scene, [0.0, 0.0, W as f32, H as f32])
}

/// The test fonts draw 500 as regular and everything from 600 as bold, so the weight shows only
/// with a bold-text setting of +100. A title at 600 would pass too.
#[test]
fn a_note_title_is_medium_weight() {
    const BOLD_TEXT: i32 = 100;
    let mut p = mixed_phone();
    p.app.set_font_weight_adjustment(BOLD_TEXT);
    let scene = p.settle();
    let b = text_box(&mut p, "Note 1").expect("the first note's title");
    let shown = glyph_sizes(&scene, b);
    assert!(!shown.is_empty(), "the title draws glyphs");
    assert_eq!(
        shown,
        reference_sizes(BOLD_TEXT, || text("Note 1").weight(500)),
        "weight 500"
    );
    assert_ne!(
        shown,
        reference_sizes(BOLD_TEXT, || text("Note 1")),
        "not the regular weight"
    );
}
