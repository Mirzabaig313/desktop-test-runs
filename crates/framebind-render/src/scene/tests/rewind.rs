//! [`Scene::rewind`]: the scene goes on as if what was pushed since the mark had never been.

use super::*;

/// The scene before the mark: a card, its text and a coloured glyph, in a clip.
fn started() -> Scene {
    let mut s = Scene::default();
    s.push_clip(rect(0.0, 0.0, 100.0, 100.0));
    s.push_quad(quad_at(rect(0.0, 0.0, 50.0, 50.0)));
    s.push_glyph(glyph_at(rect(2.0, 2.0, 5.0, 5.0)));
    s.push_color_glyph(color_glyph_at(rect(10.0, 2.0, 5.0, 5.0)));
    s
}

/// What is pushed after it: a quad and a glyph where a line that was taken back would be.
fn go_on(s: &mut Scene) {
    s.push_quad(quad_at(rect(60.0, 60.0, 9.0, 9.0)));
    s.push_glyph(glyph_at(rect(61.0, 61.0, 5.0, 5.0)));
}

/// The batches, how many of each kind, and each quad and glyph.
fn everything(s: &Scene) -> impl PartialEq + std::fmt::Debug + use<> {
    let all = testing::instances(s);
    let glyphs: Vec<_> = all.glyphs.iter().map(|g| (g.bounds, g.clip)).collect();
    let quads: Vec<_> = all.quads.iter().map(|q| (q.bounds, q.clip)).collect();
    (s.batches(), s.instance_counts(), glyphs, quads)
}

#[test]
fn rewind_gives_the_scene_of_the_mark() {
    let mut plain = started();
    go_on(&mut plain);
    let grey: fn(&mut Scene) = |s| s.push_glyph(glyph_at(rect(60.0, 60.0, 5.0, 5.0)));
    let color: fn(&mut Scene) = |s| s.push_color_glyph(color_glyph_at(rect(60.0, 60.0, 5.0, 5.0)));
    // Over the coloured glyph, so it starts a layer.
    let layer: fn(&mut Scene) = |s| s.push_glyph(glyph_at(rect(11.0, 3.0, 5.0, 5.0)));
    // Every kind, though a line of text has glyphs only.
    let all: fn(&mut Scene) = |s| {
        s.push_shadow(shadow_at(rect(60.0, 60.0, 5.0, 5.0), 1.0));
        s.push_glass(crate::test_support::glass_at(rect(60.0, 60.0, 9.0, 9.0)));
        s.push_quad(quad_at(rect(60.0, 60.0, 5.0, 5.0)));
        s.push_picture(picture_at(rect(60.0, 60.0, 5.0, 5.0)));
        s.push_line(line([60.0, 60.0], [70.0, 70.0], 2.0));
    };
    for (what, push) in [
        ("grey", grey),
        ("color", color),
        ("layer", layer),
        ("all", all),
    ] {
        let mut s = started();
        let before = everything(&s);
        let mark = s.mark();
        push(&mut s);
        assert_ne!(everything(&s), before, "{what}");
        s.rewind(mark);
        assert_eq!(everything(&s), before, "{what}");
        go_on(&mut s);
        assert_eq!(everything(&s), everything(&plain), "{what}");
    }
}

/// What is taken back counts as never painted, so a background over it is dropped as one over
/// nothing is.
#[test]
fn rewind_forgets_what_was_painted() {
    let page = Rgba(9, 9, 9, 255);
    let mut s = Scene::default();
    s.set_clear_color(page);
    let mark = s.mark();
    s.push_glyph(glyph_at(rect(0.0, 0.0, 5.0, 5.0)));
    s.rewind(mark);
    s.push_quad(Quad {
        fill: page,
        ..quad_at(rect(0.0, 0.0, 5.0, 5.0))
    });
    assert!(s.is_empty());
}

/// The room keeps the glyphs that were taken back until the wipe, as it does those of a cleared
/// scene.
#[test]
fn wipe_overwrites_a_rewound_line() {
    let mut s = Scene::default();
    let mark = s.mark();
    for _ in 0..4 {
        s.push_glyph(glyph_at(rect(1.0, 1.0, 5.0, 5.0)));
    }
    s.rewind(mark);
    let room = s.capacities();
    s.wipe();
    assert_eq!(s.capacities(), room);
    // SAFETY: the wipe wrote every slot of the room, the four taken back among them.
    let slots = unsafe { wipe::room(&mut s.glyphs) };
    assert!(slots.len() >= 4);
    assert!(
        slots
            .iter()
            .all(|g| g.item.bounds.w == 0.0 && g.clip.w == 0.0)
    );
}

/// A scene with three glyphs, and the marks that are not of what it holds: another scene's, one
/// from before a clear, and one made after a mark that was gone back to.
fn wrong_marks() -> Vec<(&'static str, Scene, SceneMark)> {
    let push = |s: &mut Scene, n: usize| {
        for _ in 0..n {
            s.push_glyph(glyph_at(rect(1.0, 1.0, 5.0, 5.0)));
        }
    };
    let mut other = Scene::default();
    push(&mut other, 1);
    let mut plain = Scene::default();
    push(&mut plain, 3);
    let mut cleared = Scene::default();
    push(&mut cleared, 1);
    let before = cleared.mark();
    cleared.clear();
    push(&mut cleared, 3);
    let mut twice = Scene::default();
    push(&mut twice, 3);
    let early = twice.mark();
    push(&mut twice, 2);
    let late = twice.mark();
    twice.rewind(early);
    vec![
        ("another scene", plain, other.mark()),
        ("before a clear", cleared, before),
        ("after a rewind", twice, late),
    ]
}

#[test]
#[cfg(debug_assertions)]
fn a_wrong_mark_panics_in_debug() {
    for (what, mut s, mark) in wrong_marks() {
        let rewind = std::panic::AssertUnwindSafe(|| s.rewind(mark));
        assert!(std::panic::catch_unwind(rewind).is_err(), "{what}");
        assert_eq!(testing::instances(&s).glyphs.len(), 3, "{what}");
    }
}

/// The scene goes on as it is: nothing is lost, and a background over the glyphs is kept.
#[test]
#[cfg(not(debug_assertions))]
fn a_wrong_mark_takes_nothing_back() {
    let page = Rgba(9, 9, 9, 255);
    for (what, mut s, mark) in wrong_marks() {
        s.set_clear_color(page);
        s.rewind(mark);
        s.push_quad(Quad {
            fill: page,
            ..quad_at(rect(0.0, 0.0, 9.0, 9.0))
        });
        let all = testing::instances(&s);
        assert_eq!((all.glyphs.len(), all.quads.len()), (3, 1), "{what}");
    }
}

/// A mark within another is gone back to first, and the outer one holds after it.
#[test]
fn marks_nest() {
    let mut s = started();
    let before = everything(&s);
    let outer = s.mark();
    go_on(&mut s);
    let inner = s.mark();
    go_on(&mut s);
    s.rewind(inner);
    s.rewind(outer);
    assert_eq!(everything(&s), before);
}
