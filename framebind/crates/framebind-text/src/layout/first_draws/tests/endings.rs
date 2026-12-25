//! The frames end, whatever cannot be drawn, and a wipe leaves nothing of the lines that wait.

use super::*;
use crate::atlas::wiped_by;
use crate::fallback::FontCollection;
use crate::test_support::emoji_xml;

/// A frame whose budget is spent before `layout` is drawn.
fn spent_frame(p: &mut TextPainter, layout: &TextLayout) -> Scene {
    let mut scene = Scene::default();
    p.begin_frame(FirstDraws::Frame);
    spend_all(p);
    p.draw_layout(&mut scene, layout, AT, INK);
    scene
}

#[test]
fn a_blank_glyph_does_not_hold_its_line() {
    let mut p = TextPainter::new(font());
    let layout = partly_cached(&mut p, "ab cd", 5);
    assert_eq!(drawn(&spent_frame(&mut p, &layout)), 4);
    assert!(!p.owes_glyphs());
    // A refused one is blank, kept, and paid for once.
    let text = kanji(1);
    let mut p = TextPainter::new(hostile_font(&text, 20_000));
    let layout = page(&mut p, &format!("{text}ab"), 32.0);
    let scenes = frames(&mut p, &layout, 5);
    assert_eq!(drawn(scenes.last().expect("a frame")), 2);
}

/// A glyph the atlas has no room for is left out of its line, which is there as soon as the atlas
/// was packed again for it.
#[test]
fn a_glyph_without_room_does_not_hold_its_line() {
    let mut p = TextPainter::with_atlas(font(), 32, 32);
    let layout = p.layout("ABCDEFGHIJKLMNOP", &TextStyle::new(14.0), None);
    let scenes = frames_to_rest(&mut p, &layout, 0);
    let first = drawn(scenes.last().expect("a frame"));
    assert!((1..16).contains(&first), "some do not fit: {first}");
    // The second frame packs the atlas again first, which makes room for some.
    assert_eq!(scenes.len(), 2);
    // Long after, with the budget spent, the line is there as it was, and all that fills the atlas
    // is in use.
    for _ in 0..200 {
        p.begin_frame(FirstDraws::Frame);
    }
    assert_eq!(drawn(&spent_frame(&mut p, &layout)), first);
    assert!(!p.owes_glyphs());
}

/// The letters of a line that waits count as used, those after the missing one too, so they are
/// there when it comes.
#[test]
fn a_waiting_line_keeps_its_letters() {
    let mut p = TextPainter::new(font());
    let known = p.layout("    abc", &TextStyle::new(32.0), None);
    frame(&mut p, &known, FirstDraws::All);
    // The same places, after a letter that is new.
    let layout = p.layout("X   abc", &TextStyle::new(32.0), None);
    let shift = layout.lines[0].glyphs[4].x - known.lines[0].glyphs[4].x;
    for _ in 0..4 {
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        spend_all(&mut p);
        p.draw_layout(&mut scene, &layout, (AT.0 - shift, AT.1), INK);
        assert_eq!(drawn(&scene), 0);
        assert!(p.owes_glyphs() && !p.atlas().may_make_room_later());
    }
}

/// The page that goes leaves its room two frames later. Until then the new one's lines wait, and
/// are drawn whole, not with holes; then they have it.
#[test]
fn a_page_takes_the_room_of_the_last() {
    let text = kanji(280);
    let (first, other) = text.split_at(text.len() / 2);
    // The same letters in another order, and others.
    let turned: String = first.chars().rev().collect();
    for next in [&turned, other] {
        let mut p = TextPainter::with_atlas(font(), 512, 512);
        let layout = page(&mut p, first, 40.0);
        frames_to_rest(&mut p, &layout, 0);
        let layout = page(&mut p, next, 40.0);
        let lines: Vec<usize> = layout.lines.iter().map(|l| l.glyphs.len()).collect();
        let scenes = frames_to_rest(&mut p, &layout, 0);
        let last = drawn(scenes.last().expect("a frame"));
        assert_eq!(last, next.chars().count());
        for scene in &scenes {
            let shown = drawn(scene);
            let is_whole = (0..1 << lines.len()).any(|set: u32| {
                let some = lines.iter().enumerate();
                let some = some.filter(|(i, _)| set & (1 << i) != 0);
                some.map(|(_, n)| n).sum::<usize>() == shown
            });
            assert!(is_whole, "{shown} glyphs of lines of {lines:?}");
        }
    }
}

/// A glyph without room is tried again when some may have come, and only then.
#[test]
fn no_room_is_final_until_some_comes() {
    let mut p = TextPainter::with_atlas(font(), 32, 32);
    let layout = p.layout("ABCDEFGHIJKLMNOP", &TextStyle::new(14.0), None);
    let scenes = frames_to_rest(&mut p, &layout, 0);
    let first = drawn(scenes.last().expect("a frame"));
    assert!(first > 0);
    let tried = p.rasterised();
    for _ in 0..200 {
        assert_eq!(drawn(&frame(&mut p, &layout, FirstDraws::Frame)), first);
        assert!(!p.owes_glyphs());
    }
    assert_eq!(p.rasterised(), tried, "every glyph in the atlas is in use");
    // Half of the letters go, and the others get their room.
    let half = p.layout("IJKLMNOP", &TextStyle::new(14.0), None);
    let scenes = frames_to_rest(&mut p, &half, 0);
    let counts: Vec<usize> = scenes.iter().map(drawn).collect();
    // The frame after the change packs the atlas without the letters that went. Not all of the
    // others fit, so the next one packs it for as many as do, and their line comes after that.
    let last = counts[counts.len() - 1];
    assert!(
        last > 0 && counts.len() <= 5 && counts[3] == last,
        "{counts:?}"
    );
    assert!(p.unpackable.values().all(|u| !u.holds_line));
}

#[test]
fn a_full_atlas_comes_to_rest() {
    let text = kanji(300);
    let new = || TextPainter::with_atlas(font(), 256, 256);
    let mut all = new();
    let layout = page(&mut all, &text, PAGE_PX);
    // As often as it is packed again for a letter, once a frame.
    for _ in 0..8 {
        frame(&mut all, &layout, FirstDraws::All);
    }
    let mut p = new();
    let scenes = frames_to_rest(&mut p, &layout, 0);
    assert!(scenes.len() > 1);
    // Drawn once more, as an app does when entries moved. Which letters of a page that does not fit
    // have the room depends on when the atlas was packed; how many do not.
    let whole = frame(&mut all, &layout, FirstDraws::All);
    let last = frame(&mut p, &layout, FirstDraws::Frame);
    assert!((1..300).contains(&drawn(&whole)));
    let (shown, all) = (pictures(&p, &last), pictures(&all, &whole));
    assert_eq!(shown.len(), all.len());
    let same = shown
        .iter()
        .filter(|(at, _)| all.iter().any(|(a, _)| a == at));
    let same: Vec<_> = same.collect();
    assert!(!same.is_empty() && same.iter().all(|&s| all.contains(s)));
}

/// Where each grey glyph of `scene` is, and its pixels.
fn pictures(p: &TextPainter, scene: &Scene) -> Vec<([f32; 4], Vec<u8>)> {
    let side = p.atlas().size() as usize;
    let glyphs = testing::instances(scene).glyphs;
    let picture = |bounds, [x, y, w, h]: [f32; 4]| {
        let rows = y as usize..(y + h) as usize;
        let row = |r: usize| &p.atlas().pixels()[r * side + x as usize..][..w as usize];
        (bounds, rows.flat_map(|r| row(r).to_vec()).collect())
    };
    glyphs.iter().map(|g| picture(g.bounds, g.uv)).collect()
}

/// The frames until none is owed, some of whose glyphs find no room, each with `spent` units of
/// its budget gone before it draws.
fn frames_to_rest(p: &mut TextPainter, layout: &TextLayout, spent: u64) -> Vec<Scene> {
    let mut scenes = Vec::new();
    loop {
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        p.frame_work.spend(spent);
        p.draw_layout(&mut scene, layout, AT, INK);
        p.take_uploads();
        scenes.push(scene);
        assert!(p.frame_work.before_last[0] < FRAME_GLYPH_WORK);
        if !p.owes_glyphs() {
            return scenes;
        }
        assert!(scenes.len() < 2_000, "the frames end");
    }
}

/// However many glyphs have no room, each is tried once, here one a frame, and the list of them
/// gives way to those of another page.
#[test]
fn many_glyphs_without_room_are_tried_once() {
    let mut p = TextPainter::with_atlas(font(), 64, 64);
    let count = room::UNPACKABLE_KEPT + 300;
    let layout = page(&mut p, &kanji(count), 51.0);
    let scenes = frames_to_rest(&mut p, &layout, FRAME_GLYPH_WORK - 1);
    // A frame more, as some were placed after the first that found no room.
    assert_eq!((scenes.len(), p.rasterised()), (count + 1, count));
    let kept = drawn(scenes.last().expect("a frame"));
    assert_eq!(p.unpackable.len(), count - kept);
    for px in [52.0, 53.0, 54.0] {
        let layout = page(&mut p, &kanji(count), px);
        frames_to_rest(&mut p, &layout, 0);
        assert!(p.unpackable.len() <= 2 * count, "{}", p.unpackable.len());
    }
}

/// Letters that were missing for lack of room, grey ones and colour ones, come when the text that
/// took it goes: the frames are asked for, though no line waits.
#[test]
fn letters_get_the_room_of_a_text_that_goes() {
    let (emoji, letters) = emoji_page();
    let grey: String = ('A'..='Z').collect();
    for (font, letters) in [(font(), grey), (emoji, letters)] {
        let mut p = TextPainter::with_atlas(font, 48, 48);
        p.color_atlas_sizes = (64, 64);
        let style = TextStyle::new(24.0);
        // Neither atlas holds nine letters of 24 px.
        let first = p.layout(&letters[..6], &style, None);
        let second = p.layout(&letters[6..9], &style, None);
        let both = |p: &mut TextPainter, texts: &[&TextLayout]| {
            let mut scene = Scene::default();
            p.begin_frame(FirstDraws::Frame);
            for text in texts {
                p.draw_layout(&mut scene, text, AT, INK);
            }
            p.take_uploads();
            drawn(&scene)
        };
        while both(&mut p, &[&first, &second]) == 0 || p.owes_glyphs() {}
        let shown = both(&mut p, &[&first, &second]);
        assert!((4..9).contains(&shown) && !p.owes_glyphs(), "{shown}");
        let alone = both(&mut p, &[&second]);
        assert!(alone < 3 && p.owes_glyphs(), "{alone}");
        assert!(!p.frame_work.owes(), "no line waits");
        while p.owes_glyphs() {
            both(&mut p, &[&second]);
        }
        assert_eq!(both(&mut p, &[&second]), 3);
    }
}

/// A glyph larger than the atlas is looked at once, and asks for no frame, whatever leaves the
/// atlas beside it.
#[test]
fn a_glyph_too_big_asks_for_nothing() {
    let mut p = TextPainter::with_atlas(font(), 64, 64);
    let small = p.layout("abc", &TextStyle::new(16.0), None);
    let big = p.layout("M", &TextStyle::new(200.0), None);
    frame(&mut p, &small, FirstDraws::Frame);
    let read = p.frame_work.spent();
    assert!(read > 0);
    for n in 0..5 {
        assert_eq!(drawn(&frame(&mut p, &big, FirstDraws::Frame)), 0);
        assert!(!p.owes_glyphs(), "frame {n}");
        assert_eq!(p.frame_work.spent() > 0, n == 0, "frame {n}");
    }
    assert!(!p.atlas().is_empty(), "nothing was evicted for it");
}

/// Icons that find no room get that of the ones that went, two frames later, and their frames are
/// asked for.
#[test]
fn icons_take_the_room_of_the_last() {
    static PATHS: [[&str; 1]; 18] = [
        ["M2 1h4"],
        ["M2 2h4"],
        ["M2 3h4"],
        ["M2 4h4"],
        ["M2 5h4"],
        ["M2 6h4"],
        ["M2 7h4"],
        ["M2 8h4"],
        ["M2 9h4"],
        ["M2 10h4"],
        ["M2 11h4"],
        ["M2 12h4"],
        ["M2 13h4"],
        ["M2 14h4"],
        ["M3 1h4"],
        ["M3 2h4"],
        ["M3 3h4"],
        ["M3 4h4"],
    ];
    let mut p = TextPainter::with_atlas(font(), 64, 64);
    let mut show = |from: usize| {
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        for paths in &PATHS[from..from + 9] {
            let at = Rect {
                x: 0.0,
                y: 0.0,
                w: 16.0,
                h: 16.0,
            };
            let icon = IconData::new("line", 16.0, paths, Some(2.0));
            assert_eq!(p.draw_icon(&mut scene, &icon, at, INK), None);
        }
        p.take_uploads();
        (drawn(&scene), p.owes_glyphs())
    };
    // Nine fill the atlas.
    assert_eq!(show(0), (9, false));
    let shown: Vec<_> = (0..3).map(|_| show(9)).collect();
    assert_eq!(shown, [(0, true), (9, false), (9, false)]);
}

/// A primary font that retires leaves its glyphs undrawn, and nothing waits for them.
#[test]
fn a_retired_font_holds_no_line() {
    let mut p = TextPainter::new(font());
    let layout = page(&mut p, &kanji(300), PAGE_PX);
    let first = frame(&mut p, &layout, FirstDraws::Frame);
    assert!(p.owes_glyphs());
    p.fonts.primary().retire_by_panic();
    let second = spent_frame(&mut p, &layout);
    assert!(!p.owes_glyphs());
    assert!(drawn(&second) >= drawn(&first), "what was drawn stays");
}

/// The grey pixels at `uv`.
fn texels(p: &TextPainter, [x, y, w, h]: [f32; 4]) -> Vec<u8> {
    let (atlas, side) = (p.atlas().pixels(), p.atlas().size() as usize);
    let rows = y as usize..(y + h) as usize;
    rows.flat_map(|row| &atlas[row * side + x as usize..][..w as usize])
        .copied()
        .collect()
}

/// Where each glyph of a scene is, and its pixels.
type Shown = Vec<([f32; 4], Vec<u8>)>;

/// In a full atlas a line that moved is drawn from the positions its letters had, which are given
/// up for their own two frames later.
#[test]
fn a_stand_in_gives_its_room_away() {
    let show = |p: &mut TextPainter, x: f32| -> Shown {
        let layout = p.layout("ABCDEF", &TextStyle::new(14.0), None);
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        p.draw_layout(&mut scene, &layout, (x, 20.0), INK);
        p.take_uploads();
        let glyphs = testing::instances(&scene).glyphs;
        glyphs.iter().map(|g| (g.bounds, texels(p, g.uv))).collect()
    };
    let own = show(&mut TextPainter::new(font()), 4.5);
    // Room for the six letters and few more, and for these six alone.
    for (side, has_room) in [(38, true), (32, false)] {
        let mut p = TextPainter::with_atlas(font(), side, side);
        while show(&mut p, 4.0).len() < 6 || p.owes_glyphs() {}
        let mut frames = 0;
        let last = loop {
            let shown = show(&mut p, 4.5);
            frames += 1;
            assert_eq!(shown.len(), 6, "no letter is away");
            assert!(frames < 30, "the frames end");
            if !p.owes_glyphs() {
                break shown;
            }
        };
        assert_eq!(last == own, has_room, "each letter at its own position");
    }
}

/// A page that nearly fills the largest atlas moves by half a pixel: its letters come to their own
/// positions while the atlas is packed again, which takes a whole budget, and none is away for a
/// frame.
#[test]
fn a_moved_page_keeps_its_letters() {
    let mut p = TextPainter::with_atlas(font(), 2048, 2048);
    let count = 1_000;
    let layout = page(&mut p, &kanji(count), 64.0);
    frames_to_rest(&mut p, &layout, 0);
    let generation = p.atlas().generation();
    let moved = (AT.0 + 0.5, AT.1);
    for frame in 0.. {
        assert!(frame < 60, "the frames end");
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        p.draw_layout(&mut scene, &layout, moved, INK);
        p.take_uploads();
        assert_eq!(drawn(&scene), count, "frame {frame}");
        if !p.owes_glyphs() {
            break;
        }
    }
    assert!(p.atlas().generation() > generation + 1);
}

/// A colour atlas made in a frame with a budget moves nothing in it either.
#[test]
fn a_new_color_atlas_packs_first() {
    let (emoji, letters) = emoji_page();
    let mut p = TextPainter::with_atlas(emoji, 48, 48);
    p.color_atlas_sizes = (64, 64);
    let layout = p.layout(&letters, &TextStyle::new(24.0), None);
    let mut has_waited = false;
    for _ in 0..3 {
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        let before = p.color_atlas().map_or(0, GlyphAtlas::generation);
        p.draw_layout(&mut scene, &layout, AT, INK);
        let atlas = p.color_atlas().expect("made in the first frame");
        assert_eq!(atlas.generation(), before);
        has_waited |= atlas.may_make_room_later();
    }
    assert!(has_waited);
}

/// The page of 300 kanji whose font retires after its first frame and which is laid out in the
/// next font, as a host does: the frames it then takes, and where the last one puts which pixels.
fn after_a_retirement(text: &str, draws: FirstDraws) -> (usize, Shown) {
    let xml = emoji_xml(&["a.ttf", "b.ttf"]);
    let fonts = FontCollection::from_fonts_xml(&xml, None, |file| match file {
        "p.ttf" => Some(latin_bytes()),
        _ => Some(full_bytes()),
    });
    let mut p = TextPainter::with_collection(fonts.expect("a collection"));
    let layout = page(&mut p, text, 51.0);
    let used = layout.lines[0].glyphs[0].font;
    frame(&mut p, &layout, draws);
    let font = p.fonts.font(used).expect("it is loaded");
    font.retire_by_panic();
    p.fonts.note_retired();
    assert!(p.poll_fonts(), "a retirement asks for a new layout");
    let layout = page(&mut p, text, 51.0);
    assert_ne!(layout.lines[0].glyphs[0].font, used);
    for count in 1..100 {
        let scene = frame(&mut p, &layout, draws);
        if !p.owes_glyphs() {
            let glyphs = testing::instances(&scene).glyphs;
            let shown = glyphs.iter().map(|g| (g.bounds, texels(&p, g.uv)));
            return (count, shown.collect());
        }
    }
    panic!("the frames end");
}

#[test]
fn a_font_that_retires_half_way_is_replaced() {
    let text = kanji(300);
    let (once, whole) = after_a_retirement(&text, FirstDraws::All);
    let (count, last) = after_a_retirement(&text, FirstDraws::Frame);
    assert_eq!((once, whole.len()), (1, 300));
    assert!(count > 1);
    assert!(last == whole, "the same glyphs at the same places");
}

/// A wipe while lines wait leaves what a wipe leaves otherwise, and nothing owed.
#[test]
fn a_wipe_with_lines_waiting_leaves_nothing() {
    for sensitive in [false, true] {
        let mut p = TextPainter::new(font());
        let style = TextStyle {
            sensitive,
            ..TextStyle::new(PAGE_PX)
        };
        let layout = p.layout(&kanji(300), &style, Some(PAGE_PX * 22.0));
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        p.draw_layout(&mut scene, &layout, AT, INK);
        assert!(p.owes_glyphs());
        let held = p.atlas().pixels().len() + p.raster.outlines.held_bytes();
        let wiped = wiped_by(|| p.wipe());
        assert!(wiped >= held, "{wiped} of {held}");
        assert!(p.atlas().is_empty() && !p.owes_glyphs());
        assert!(p.atlas().pixels().iter().all(|v| *v == 0));
        assert_eq!(p.atlas().table_capacities(), (0, 0));
        assert_eq!((p.unpackable.capacity(), p.cached_paragraphs()), (0, 0));
        assert_eq!(p.unpackable_bound, room::UNPACKABLE_KEPT);
        assert_eq!(p.raster.outlines.held_bytes(), 0);
        // The text comes again from the start.
        frames(&mut p, &layout, 100);
    }
}
