use super::*;
use crate::TextPainter;
use crate::raster::png::tests::fonts::{font_of, tables};
use crate::test_support::{TEXT_PAGE, font};
use framebind_render::color::Rgba;
use framebind_render::scene::Scene;
use framebind_render::testing;

const PX: f32 = 20.0;

fn style(max_lines: Option<u32>) -> TextStyle {
    TextStyle {
        size: PX,
        max_lines,
        ..TextStyle::default()
    }
}

fn lay(text: &str, max_width: Option<f32>, max_lines: Option<u32>) -> TextLayout {
    TextPainter::new(font()).layout(text, &style(max_lines), max_width)
}

fn quiet(text: &str, b: usize) -> bool {
    is_quiet_cut(text, b, script_settled_from(text))
}

fn width(text: &str) -> f32 {
    lay(text, None, None).width
}

fn pieces<'a>(text: &'a str, l: &TextLayout) -> Vec<&'a str> {
    l.lines.iter().map(|x| &text[x.range.clone()]).collect()
}

#[test]
fn single_line_when_it_fits() {
    let text = "hello world";
    let l = lay(text, Some(1000.0), None);
    assert_eq!(pieces(text, &l), vec!["hello world"]);
    assert!(l.width > 0.0 && !l.truncated);
    assert!((l.height - PX * 1.3).abs() < 1e-3);
    let b = l.lines[0].baseline;
    assert!(b > 0.0 && b < l.height);
    assert!((l.width - width(text)).abs() < 1e-3);
}

#[test]
fn wraps_at_spaces() {
    let text = "hello world again";
    let max = width("hello world") + 1.0;
    let l = lay(text, Some(max), None);
    assert_eq!(pieces(text, &l), vec!["hello world ", "again"]);
    assert!(l.lines.iter().all(|x| x.width <= max));
    assert!((l.lines[1].baseline - l.lines[0].baseline - PX * 1.3).abs() < 1e-3);
    assert!((l.height - 2.0 * PX * 1.3).abs() < 1e-3);
}

#[test]
fn hard_break() {
    let l = lay("ab\ncd", None, None);
    assert_eq!(pieces("ab\ncd", &l), vec!["ab", "cd"]);
    let t = "ab\r\ncd\n\ne";
    let l = lay(t, None, None);
    assert_eq!(pieces(t, &l), vec!["ab", "cd", "", "e"]);
}

#[test]
fn long_word_breaks_between_graphemes() {
    let text = "Networknetworknetwork";
    let max = width("Memen") + 1.0;
    let l = lay(text, Some(max), None);
    assert!(l.lines.len() > 2);
    assert!(l.lines.iter().all(|x| x.width <= max));
    assert_eq!(pieces(text, &l).concat(), text);
}

#[test]
fn combining_marks_and_emoji_stay_whole() {
    let text = "e\u{301}e\u{301}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}x\u{1F44D}\u{1F3FD}\u{1F1E9}\u{1F1EA}";
    let bounds: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    for max in [0.0, 1.0, 15.0, 40.0] {
        let l = lay(text, Some(max), None);
        assert!(l.lines.len() > 1);
        for line in &l.lines {
            assert!(bounds.contains(&line.range.start), "start {:?}", line.range);
            assert!(bounds.contains(&line.range.end), "end {:?}", line.range);
            assert!(!line.range.is_empty());
        }
        assert_eq!(pieces(text, &l).concat(), text);
    }
}

#[test]
fn cjk_breaks_between_ideographs() {
    let text = "日本語のテキストです";
    let max = width("日本語") + 1.0;
    let l = lay(text, Some(max), None);
    assert!(l.lines.len() > 1);
    assert!(
        l.lines
            .iter()
            .any(|x| text[x.range.clone()].chars().count() > 1)
    );
    assert!(l.lines.iter().all(|x| x.width <= max));
    assert_eq!(pieces(text, &l).concat(), text);
}

#[test]
fn max_lines_adds_ellipsis_and_truncated() {
    let text = "one two three four five six seven";
    let max = width("one two thr") + 1.0;
    let l = lay(text, Some(max), Some(2));
    assert_eq!(l.lines.len(), 2);
    assert!(l.truncated);
    assert!(l.lines.iter().all(|x| x.width <= max));
    let want = crate::shape(&font(), "\u{2026}", PX)[0].id;
    assert_eq!(l.lines[1].glyphs.last().map(|g| g.id), Some(want));
    assert!(text[l.lines[1].range.clone()].len() < "three four five six seven".len());
    let full = lay(text, Some(max), Some(10));
    assert!(!full.truncated);
    let last = full.lines.last().and_then(|x| x.glyphs.last());
    assert_ne!(last.map(|g| g.id), Some(want));
    // A hard break that fits max_lines is not truncation.
    assert!(!lay("a\nb", None, Some(2)).truncated);
    assert!(lay("a\nb", None, Some(1)).truncated);
}

#[test]
fn break_positions_skip_boundaries_inside_a_cluster() {
    // One glyph covers the clusters at 1..3 (a ligature).
    assert_eq!(break_positions(&[0, 1, 2, 3], &[0, 1, 3]), vec![0, 1, 3]);
    assert_eq!(break_positions(&[0, 1, 2], &[]), vec![0, 1, 2]);
    assert_eq!(break_positions(&[], &[0]), Vec::<usize>::new());
}

#[test]
fn wrapped_glyphs_are_neither_lost_nor_duplicated() {
    let texts = [
        "e\u{301}e\u{301}e\u{301}x e\u{301}",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}x\u{1F44D}\u{1F3FD}\u{1F1E9}\u{1F1EA}",
        "Networknetworknetwork mem",
    ];
    for text in texts {
        let whole = lay(text, None, None);
        let total: usize = whole.lines.iter().map(|l| l.glyphs.len()).sum();
        for max in [0.0, 12.0, 30.0] {
            let l = lay(text, Some(max), None);
            let sum: usize = l.lines.iter().map(|x| x.glyphs.len()).sum();
            assert_eq!(sum, total, "{text:?} at {max}");
            // Rebuild the unwrapped glyph sequence from the lines.
            let ids: Vec<u16> = l
                .lines
                .iter()
                .flat_map(|x| x.glyphs.iter().map(|g| g.id))
                .collect();
            let want: Vec<u16> = whole.lines[0].glyphs.iter().map(|g| g.id).collect();
            assert_eq!(ids, want);
            // Shaping a line's range alone gives the same number of glyphs.
            for line in &l.lines {
                let own = lay(&text[line.range.clone()], None, None);
                assert_eq!(own.lines[0].glyphs.len(), line.glyphs.len());
            }
        }
    }
}

#[test]
fn ellipsis_alone_may_exceed_a_tiny_width() {
    let text = "one two three";
    let l = lay(text, Some(1.0), Some(1));
    assert_eq!(l.lines.len(), 1);
    assert!(l.truncated);
    let want = crate::shape(&font(), "\u{2026}", PX)[0].id;
    let ids: Vec<u16> = l.lines[0].glyphs.iter().map(|g| g.id).collect();
    assert_eq!(ids, vec![want]);
    assert!(l.lines[0].range.is_empty());
    assert!(l.lines[0].width > 1.0);
}

#[test]
fn empty_and_whitespace_only() {
    let l = lay("", Some(100.0), None);
    assert_eq!(l.lines.len(), 1);
    assert_eq!((l.width, l.lines[0].range.clone()), (0.0, 0..0));
    assert!(l.lines[0].glyphs.is_empty() && !l.truncated);
    assert!((l.height - PX * 1.3).abs() < 1e-3);
    let l = lay("     ", Some(5.0), None);
    assert!(!l.lines.is_empty() && l.width == 0.0);
    let l = lay("\n", None, None);
    assert_eq!(l.lines.len(), 1);
}

#[test]
fn trailing_spaces_not_counted() {
    assert!((width("ab   ") - width("ab")).abs() < 1e-3);
    let max = width("ab") + 0.5;
    let l = lay("ab   cd", Some(max), None);
    assert_eq!(pieces("ab   cd", &l), vec!["ab   ", "cd"]);
    assert!((l.lines[0].width - width("ab")).abs() < 1e-3);
}

#[test]
fn degenerate_input_is_finite_and_does_not_panic() {
    let texts = [
        "",
        " ",
        "word",
        "a b c\nd",
        "\u{1F600}\u{1F600}",
        "e\u{301}",
    ];
    let widths = [
        None,
        Some(0.0),
        Some(-5.0),
        Some(f32::NAN),
        Some(f32::INFINITY),
        Some(f32::MAX),
        Some(1e-9),
    ];
    let styles = [
        (20.0, 1.3),
        (0.0, 1.3),
        (f32::NAN, 1.0),
        (20.0, f32::NAN),
        (1e9, 1.0),
        (-3.0, 1.0),
    ];
    let mut p = TextPainter::new(font());
    for t in texts {
        for w in widths {
            for (px, line_height) in styles {
                for max_lines in [None, Some(0), Some(1)] {
                    let s = TextStyle {
                        size: px,
                        line_height,
                        max_lines,
                        editable: false,
                        sensitive: false,
                        weight: crate::weight::REGULAR,
                    };
                    let l = p.layout(t, &s, w);
                    assert!(l.width.is_finite() && l.height.is_finite());
                    assert!(
                        l.lines
                            .iter()
                            .all(|x| x.width.is_finite() && x.baseline.is_finite())
                    );
                    let mut scene = Scene::default();
                    let c = Rgba(0, 0, 0, 255);
                    p.draw_layout(&mut scene, &l, (f32::NAN, 0.0), c);
                    p.draw_layout(&mut scene, &l, (1.0, 2.0), c);
                }
            }
        }
    }
}

#[test]
fn wrap_across_runs_keeps_break_rules() {
    // The Latin font is a subset of the full one, so a two-font layout must wrap like the full font
    // alone.
    let (fonts, _) = crate::test_support::fixture_collection(None);
    let mut mixed = TextPainter::with_collection(fonts);
    let mut single = TextPainter::new(font());
    let text = "Network \u{30E1}\u{30E2}\u{5E33}, notes \u{65E5}\u{672C}\u{8A9E}\u{306E}\u{30C6}\u{30AD}\u{30B9}\u{30C8} e\u{301}nd Networknetwork\n\u{65E5}x";
    let bounds: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    let whole = mixed.layout(text, &style(None), None);
    let fonts: Vec<u32> = whole
        .lines
        .iter()
        .flat_map(|l| l.glyphs.iter().map(|g| g.font))
        .collect();
    assert!(
        fonts.contains(&0) && fonts.iter().any(|&f| f != 0),
        "{fonts:?}"
    );
    for max in [0.0, 15.0, 40.0, 75.0, 120.0, 200.0, 1000.0] {
        let a = mixed.layout(text, &style(None), Some(max));
        let b = single.layout(text, &style(None), Some(max));
        let ranges = |l: &TextLayout| l.lines.iter().map(|x| x.range.clone()).collect::<Vec<_>>();
        assert_eq!(ranges(&a), ranges(&b), "at {max}");
        for (x, y) in a.lines.iter().zip(&b.lines) {
            assert!(
                (x.width - y.width).abs() < 0.5,
                "at {max}: {} vs {}",
                x.width,
                y.width
            );
            assert_eq!(x.glyphs.len(), y.glyphs.len());
            assert!(bounds.contains(&x.range.start) && bounds.contains(&x.range.end));
        }
        let wrapped: Vec<u32> = a
            .lines
            .iter()
            .flat_map(|l| l.glyphs.iter().map(|g| g.font))
            .collect();
        assert_eq!(wrapped, fonts, "at {max}");
    }
    let cut = mixed.layout(text, &style(Some(1)), Some(80.0));
    assert!(cut.truncated);
    assert_eq!(cut.lines[0].glyphs.last().map(|g| g.font), Some(0));
    assert!(bounds.contains(&cut.lines[0].range.end));
}

fn lay_edit(text: &str, max_width: Option<f32>) -> TextLayout {
    let s = TextStyle {
        editable: true,
        ..style(None)
    };
    TextPainter::new(font()).layout(text, &s, max_width)
}

#[test]
fn carets_cover_every_grapheme_boundary() {
    let text = "a\u{1F44D}\u{1F3FD}b";
    let l = lay(text, None, None);
    let stops = &l.lines[0].carets;
    let bytes: Vec<usize> = stops.iter().map(|s| s.0).collect();
    assert_eq!(bytes, vec![0, 1, 9, 10]);
    assert!(stops.windows(2).all(|w| w[0].1 < w[1].1), "{stops:?}");
    assert_eq!(stops[0].1, 0.0);
}

#[test]
fn caret_at_soft_wrap_is_on_next_line() {
    let text = "hello world again";
    let l = lay(text, Some(width("hello world") + 1.0), None);
    let wrap = l.lines[0].range.end;
    assert_eq!(l.lines[1].range.start, wrap);
    let c = l.caret(wrap);
    assert_eq!((c.line, c.x), (1, 0.0));
    assert!((c.top - l.line_px).abs() < 1e-3 && (c.bottom - 2.0 * l.line_px).abs() < 1e-3);
    assert_eq!(l.caret(wrap - 1).line, 0);
    assert_eq!(l.caret(text.len()).line, 1);
    assert_eq!(l.caret(text.len() + 50), l.caret(text.len()));
}

#[test]
fn editable_trailing_newline_adds_a_line() {
    let l = lay_edit("abc\n", None);
    assert_eq!(l.lines.len(), 2);
    assert_eq!(l.lines[1].range, 4..4);
    assert_eq!(l.caret(4).line, 1);
    assert_eq!(l.caret(3).line, 0);
    assert!((l.height - 2.0 * l.line_px).abs() < 1e-3);
    assert_eq!(lay("abc\n", None, None).lines.len(), 1);
    assert_eq!(lay_edit("a\n\n", None).lines.len(), 3);
    assert_eq!(lay_edit("abc", None).lines.len(), 1);
}

#[test]
fn editable_ignores_max_lines() {
    let s = TextStyle {
        editable: true,
        max_lines: Some(1),
        ..style(None)
    };
    let l = TextPainter::new(font()).layout("a b c\nd", &s, Some(1.0));
    assert!(!l.truncated && l.lines.len() > 1);
    assert_eq!(l.lines.last().map(|x| x.range.end), Some(7));
}

#[test]
fn offset_at_clamps_outside_the_text() {
    let text = "ab\ncd";
    let l = lay(text, None, None);
    assert_eq!(l.offset_at(0.0, -50.0), 0);
    assert_eq!(l.offset_at(1e6, 1e6), text.len());
    assert_eq!(l.offset_at(1e6, 1.0), l.lines[0].range.end);
    assert_eq!(l.offset_at(f32::NAN, f32::NAN), 0);
    // Just past the middle of "a" rounds to after "a".
    let mid = l.lines[0].carets[1].1;
    assert_eq!(l.offset_at(mid + 0.1, 1.0), 1);
    assert_eq!(l.offset_at(mid - 0.1, 1.0), 1);
    assert_eq!(l.offset_at(0.1, l.line_px + 1.0), 3);
}

#[test]
fn selection_rects_span_lines() {
    let text = "ab\ncd";
    let l = lay(text, None, None);
    let r = l.selection_rects(1..4);
    assert_eq!(r.len(), 2);
    let lp = l.line_px;
    assert!((r[0][0] - l.lines[0].carets[1].1).abs() < 1e-3);
    assert!((r[0][2] - (l.lines[0].carets[2].1 - r[0][0] + PX * 0.25)).abs() < 1e-3);
    assert_eq!((r[0][1], r[0][3]), (0.0, lp));
    assert_eq!((r[1][0], r[1][1], r[1][3]), (0.0, lp, lp));
    assert!((r[1][2] - l.lines[1].carets[1].1).abs() < 1e-3);
    assert!(l.selection_rects(2..2).is_empty());
    let l = lay("a\n\nb", None, None);
    let r = l.selection_rects(0..4);
    assert_eq!(r.len(), 3);
    assert!((r[1][2] - PX * 0.25).abs() < 1e-3);
}

#[test]
fn empty_text_has_one_caret_stop() {
    let l = lay("", None, None);
    assert_eq!(l.lines[0].carets, vec![(0, 0.0)]);
    let c = l.caret(0);
    assert_eq!((c.line, c.x), (0, 0.0));
    assert_eq!(l.offset_at(10.0, 10.0), 0);
    assert!(l.selection_rects(0..0).is_empty());
    assert_eq!(l.line_range(0), 0..0);
}

#[test]
fn ligature_interior_has_no_stop() {
    // Find a pair the fixture font ligates and check that no stop falls inside its cluster.
    let pairs = ["fi", "fl", "ff", "ffi", "ffl"];
    let (text, l) = pairs
        .iter()
        .map(|t| (*t, lay(t, None, None)))
        .find(|(t, l)| l.lines[0].glyphs.len() < t.chars().count())
        .expect("the fixture font ligates none of the candidate pairs");
    let bytes: Vec<usize> = l.lines[0].carets.iter().map(|s| s.0).collect();
    assert_eq!(bytes, vec![0, text.len()], "{text:?}");
}

#[test]
fn tap_past_a_soft_wrapped_line_stays_on_it() {
    let text = "hello world again";
    let l = lay(text, Some(width("hello world") + 1.0), None);
    let at = l.offset_at(1e6, 1.0);
    assert_eq!(l.caret(at).line, 0);
    assert!(at < l.lines[0].range.end);
    assert_eq!(l.offset_at(1e6, l.line_px + 1.0), text.len());
    let h = lay("ab\ncd", None, None);
    assert_eq!(h.offset_at(1e6, 1.0), 2);
}

#[test]
fn offset_at_maps_infinite_x_to_the_line_ends() {
    let text = "ab\ncd";
    let l = lay(text, None, None);
    assert_eq!(l.offset_at(f32::INFINITY, 1.0), 2);
    assert_eq!(l.offset_at(f32::NEG_INFINITY, 1.0), 0);
    let second = l.line_px + 1.0;
    assert_eq!(l.offset_at(f32::INFINITY, second), text.len());
    assert_eq!(l.offset_at(f32::NEG_INFINITY, second), 3);
    assert_eq!(l.offset_at(f32::INFINITY, f32::INFINITY), text.len());
    // A soft-wrapped line ends before the stop it shares with the next line.
    let text = "hello world again";
    let l = lay(text, Some(width("hello world") + 1.0), None);
    assert_eq!(l.offset_at(f32::INFINITY, 1.0), l.offset_at(1e6, 1.0));
    assert_eq!(l.caret(l.offset_at(f32::INFINITY, 1.0)).line, 0);
}

#[test]
fn zero_line_height_still_separates_lines() {
    let s = TextStyle {
        line_height: 0.0,
        ..style(None)
    };
    let l = TextPainter::new(font()).layout("ab\ncd", &s, None);
    assert!(l.line_px > 0.0, "{}", l.line_px);
    assert!(l.lines[1].baseline > l.lines[0].baseline);
    let y = l.lines[1].baseline;
    assert_eq!(l.offset_at(0.0, y), 3);
    assert_eq!(l.caret(4).line, 1);
}

#[test]
fn offset_at_picks_the_nearest_baseline_without_a_line_height() {
    let mut l = lay("ab\ncd", None, None);
    for line_px in [0.0, f32::NAN, -3.0] {
        l.line_px = line_px;
        assert_eq!(l.offset_at(0.0, l.lines[1].baseline + 2.0), 3, "{line_px}");
        assert_eq!(l.offset_at(0.0, l.lines[0].baseline - 2.0), 0, "{line_px}");
    }
}

#[test]
fn caret_inside_a_grapheme_rounds_down() {
    // Every byte inside the thumbs-up cluster draws the caret where the cluster starts.
    let text = "a\u{1F44D}\u{1F3FD}b";
    let l = lay(text, None, None);
    let start = l.caret(1);
    for byte in 2..9 {
        assert_eq!(l.caret(byte), start, "byte {byte}");
    }
    assert!(l.caret(9).x > start.x);
    let pairs = ["fi", "fl", "ff", "ffi", "ffl"];
    let (t, l) = pairs
        .iter()
        .map(|t| (*t, lay(t, None, None)))
        .find(|(t, l)| l.lines[0].glyphs.len() < t.chars().count())
        .expect("the fixture font ligates one of the candidate pairs");
    for byte in 0..t.len() {
        assert_eq!(l.caret(byte).x, 0.0, "{t:?} at {byte}");
    }
}

#[test]
fn selection_rects_over_a_soft_wrap() {
    let text = "hello world again";
    let l = lay(text, Some(width("hello world") + 1.0), None);
    let wrap = l.lines[0].range.end;
    let r = l.selection_rects(2..wrap + 3);
    assert_eq!(r.len(), 2, "{r:?}");
    let lp = l.line_px;
    let x2 = l.lines[0].carets[2].1;
    // From "l" to the line's end stop, with no extra width, because a soft wrap is not a selected
    // line break.
    let end_x = l.lines[0].carets.last().map(|c| c.1).expect("stops");
    assert!((r[0][0] - x2).abs() < 1e-3);
    assert!((r[0][2] - (end_x - x2)).abs() < 1e-3, "{r:?}");
    assert_eq!((r[0][1], r[0][3]), (0.0, lp));
    // From its start to after "aga".
    assert_eq!((r[1][0], r[1][1], r[1][3]), (0.0, lp, lp));
    assert!((r[1][2] - l.lines[1].carets[3].1).abs() < 1e-3);
    assert_eq!(l.selection_rects(2..wrap).len(), 1);
    let r = l.selection_rects(wrap..wrap + 3);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0][1], lp);
}

#[test]
fn builders_set_one_field_each() {
    let s = TextStyle::new(20.0)
        .with_line_height(1.5)
        .with_max_lines(Some(2))
        .with_editable(true)
        .with_sensitive(true)
        .with_weight(700);
    assert_eq!(
        s,
        TextStyle {
            size: 20.0,
            line_height: 1.5,
            max_lines: Some(2),
            editable: true,
            sensitive: true,
            weight: 700,
        }
    );
    assert_eq!(TextStyle::new(16.0), TextStyle::default());
    assert_eq!(s.with_size(8.0).size, 8.0);
}

#[test]
fn the_cache_spares_what_the_current_frame_used() {
    // The cache's clock is the painter's frame.
    let mut p = TextPainter::new(font());
    for _ in 0..3 {
        p.atlas_mut().begin_frame();
    }
    p.layout("a", &style(None), None);
    p.layout("b", &style(None), None);
    let c = p.paras_mut();
    assert_eq!(c.tick, 3);
    // So that the check below is not of an empty cache.
    assert_eq!(c.entries.values().flatten().count(), 2);
    assert!(c.entries.values().flatten().all(|e| e.used == 3));
}

#[test]
fn sensitive_text_is_not_kept() {
    let mut p = TextPainter::new(font());
    let secret = TextStyle {
        sensitive: true,
        ..style(None)
    };
    let long = "hunter2 correct horse ".repeat(400);
    for text in ["hunter2", "a\nb\nc", long.as_str()] {
        let kept = p.layout(text, &style(None), Some(200.0));
        let fresh = TextPainter::new(font()).layout(text, &style(None), Some(200.0));
        assert_eq!(kept, fresh);
        p.clear_text_caches();
        assert!(p.paras_mut().is_empty());
        let l = p.layout(text, &secret, Some(200.0));
        // Equality includes the sensitive flag.
        let mut want = fresh.clone();
        want.sensitive = true;
        assert_eq!(l, want, "{text:?}: laid out the same");
        assert!(p.paras_mut().is_empty(), "{text:?}: nothing kept");
    }
    p.layout("plain", &style(None), None);
    assert!(!p.paras_mut().is_empty());
    p.clear_text_caches();
    assert!(p.paras_mut().is_empty());
}

/// `n` characters of punctuated Japanese without a space, in a pseudo-random order, so that no two
/// chunks are alike.
fn japanese_line(n: usize) -> String {
    let chars: Vec<char> = "日本語のテキストですこれはメモの文章で毎書きます、。"
        .chars()
        .collect();
    let mut seed = 12_345u32;
    (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            chars[(seed >> 16) as usize % chars.len()]
        })
        .collect()
}

#[test]
fn editing_one_long_line_reshapes_one_chunk() {
    let (fonts, _) = crate::test_support::fixture_collection(None);
    let mut p = TextPainter::with_collection(fonts);
    let note = japanese_line(100_000);
    let first = p.layout(&note, &style(None), Some(300.0));
    let shaped = p.fonts().paragraphs_shaped;
    let allowed: Vec<usize> = linebreaks(&note)
        .filter(|&(_, op)| op == BreakOpportunity::Allowed)
        .map(|(i, _)| i)
        .collect();
    let ends = chunk_ends(&note, &allowed, CHUNK_BYTES);
    println!("100k one line: {} chunks, {shaped} shaped", ends.len());
    assert_eq!(shaped, ends.len());
    assert!(ends.len() > 50, "{} chunks", ends.len());
    // Every chunk but the last is half to all of the chunk size.
    let mut start = 0;
    for &end in &ends[..ends.len() - 1] {
        let len = end - start;
        assert!(
            (CHUNK_BYTES / 2..=CHUNK_BYTES).contains(&len),
            "{start}..{end}"
        );
        start = end;
    }
    let at = ends[ends.len() / 2] + 30;
    let mut edited = note.clone();
    edited.insert(at, 'あ');
    let second = p.layout(&edited, &style(None), Some(300.0));
    assert_eq!(p.fonts().paragraphs_shaped - shaped, 1, "one chunk");
    assert!(second.lines.len() >= first.lines.len());
    let (fonts, _) = crate::test_support::fixture_collection(None);
    let fresh = TextPainter::with_collection(fonts).layout(&edited, &style(None), Some(300.0));
    assert_eq!(second, fresh);
}

#[test]
fn chunked_shaping_matches_shaping_whole() {
    // Small chunks, so that there are many cuts and x stays small enough for f32 rounding not to
    // hide a shift.
    let latin = "The quick brown fox jumps over the lazy dog, then naps. ".repeat(20);
    let cjk = "日本語 のテキスト です。 これは メモの文章で、毎日 書きます。 ".repeat(12);
    // "★" is in an early fallback and in the CJK font. After Japanese the CJK font keeps it,
    // wherever a chunk starts.
    let mixed = "日本語 \u{2605} notes \u{1F600} ok, (メモ) \u{1F44D}  done x\u{2605}. ".repeat(12);
    let fixture = || crate::test_support::fixture_collection(None).0;
    let cases: [(String, &dyn Fn() -> FontCollection); 3] = [
        (latin, &fixture),
        (cjk, &fixture),
        (mixed, &mixed_collection),
    ];
    for (text, fonts) in cases {
        let mut chunked = TextPainter::with_collection(fonts());
        chunked.paras_mut().set_chunk_bytes(64);
        let mut whole = TextPainter::with_collection(fonts());
        whole.paras_mut().set_chunk_bytes(usize::MAX);
        for max in [None, Some(300.0)] {
            let a = chunked.layout(&text, &style(None), max);
            let b = whole.layout(&text, &style(None), max);
            assert_eq!(a.lines.len(), b.lines.len());
            for (x, y) in a.lines.iter().zip(&b.lines) {
                assert_eq!(x.range, y.range);
                let ids =
                    |l: &TextLine| l.glyphs.iter().map(|g| (g.font, g.id)).collect::<Vec<_>>();
                assert_eq!(ids(x), ids(y), "{:?}", &text[x.range.clone()]);
                for (g, h) in x.glyphs.iter().zip(&y.glyphs) {
                    let slack = 0.01;
                    assert!((g.x - h.x).abs() < slack, "{} vs {}", g.x, h.x);
                }
                for (c, d) in x.carets.iter().zip(&y.carets) {
                    assert_eq!(c.0, d.0);
                    assert!((c.1 - d.1).abs() < 0.01);
                }
            }
        }
        assert!(chunked.fonts().paragraphs_shaped > whole.fonts().paragraphs_shaped);
    }
    // The font of spaces after an emoji depends on the text after them.
    assert!(!quiet("x\u{1F600}  y", "x\u{1F600}  ".len()));
    assert!(quiet("x a  y", "x a  ".len()));
    // Nor after an emoji, neutral characters and then spaces. After text they are fine.
    assert!(!quiet("x\u{1F600}!  y", "x\u{1F600}!  ".len()));
    assert!(!quiet(
        "\u{1F600}, (\u{2014}) y",
        "\u{1F600}, (\u{2014}) ".len()
    ));
    assert!(quiet("x a!  y", "x a!  ".len()));
    // Neutral characters at the start take the font after them.
    assert!(!quiet("!? (y", "!? ".len()));
    assert!(quiet("\u{1F600} a, (-) y", "\u{1F600} a, (-) ".len()));
    // The primary font has the space and ASCII punctuation, but a dash may come from any font.
    assert!(!quiet(
        "\u{1F600} a, (\u{2014}) y",
        "\u{1F600} a, (\u{2014}) ".len()
    ));
    // An emoji font may draw the symbol.
    assert!(!quiet("a \u{2665} y", "a \u{2665} ".len()));
    // Before a pictograph that follows text, the emoji font's run begins.
    assert!(quiet("great\u{1F389} y", "great".len()));
    assert!(quiet("great! \u{1F389}", "great! ".len()));
    assert!(!quiet("\u{1F389}\u{1F389} y", "\u{1F389}".len()));
    // A text font may draw the first character of a keycap or of "©" plus VS16.
    assert!(!quiet("a1\u{FE0F}\u{20E3}", 1));
    assert!(!quiet("a\u{a9}\u{FE0F}", 1));
    // Inside a grapheme: a mark on a space, a modifier on a letter.
    assert!(!quiet("a \u{301}b", 2));
    assert!(!quiet("a\u{1F3FB}b", 1));
}

/// A Latin primary font, a family with only "★", the full font as Japanese, and a colour emoji
/// font.
fn mixed_collection() -> FontCollection {
    use crate::test_support::{
        chain_of, emoji_font_bytes, full_bytes, latin_bytes, latin_glyph, with_cmap12,
    };
    let fallbacks: [(&str, &[&str]); 3] = [
        ("star.ttf", &[]),
        ("cjk.ttf", &["ja"]),
        ("color.ttf", &["und-Zsye"]),
    ];
    chain_of(&fallbacks, |file| match file {
        "p.ttf" => Some(latin_bytes()),
        "star.ttf" => {
            let o = u32::from(latin_glyph('O'));
            Some(with_cmap12(&latin_bytes(), &[(0x2605, 0x2605, o)]))
        }
        "cjk.ttf" => Some(full_bytes()),
        "color.ttf" => Some(emoji_font_bytes(true)),
        _ => None,
    })
}

/// As [`Ctx::para`] finds them.
fn allowed_of(paragraph: &str) -> Vec<usize> {
    linebreaks(paragraph)
        .filter(|&(_, op)| op == BreakOpportunity::Allowed)
        .map(|(i, _)| i)
        .collect()
}

/// Lines, fonts, glyph ids and caret offsets must be equal, x positions up to the rounding of their
/// sums.
fn assert_same_layout(text: &str, a: &TextLayout, b: &TextLayout) {
    assert_eq!(a.lines.len(), b.lines.len(), "{text:?}");
    for (x, y) in a.lines.iter().zip(&b.lines) {
        assert_eq!(x.range, y.range, "{text:?}");
        let ids = |l: &TextLine| l.glyphs.iter().map(|g| (g.font, g.id)).collect::<Vec<_>>();
        assert_eq!(ids(x), ids(y), "{:?} of {text:?}", &text[x.range.clone()]);
        for (g, h) in x.glyphs.iter().zip(&y.glyphs) {
            assert!((g.x - h.x).abs() < 0.01, "{} vs {} in {text:?}", g.x, h.x);
        }
        assert_eq!(x.carets.len(), y.carets.len(), "{text:?}");
        for (c, d) in x.carets.iter().zip(&y.carets) {
            assert_eq!(c.0, d.0, "{text:?}");
            assert!((c.1 - d.1).abs() < 0.01, "{} vs {} in {text:?}", c.1, d.1);
        }
    }
}

/// How the chunk ends of the texts checked so far were chosen.
#[derive(Debug, Default)]
struct Cuts {
    /// Exact cuts in the window (half to all of the chunk size).
    window: usize,
    /// Exact cuts before the window.
    short: usize,
    /// Exact cuts after the window.
    long: usize,
    /// Forced cuts.
    forced: usize,
}

/// Checks [`chunk_ends`] on every paragraph of `text` and returns how many cuts were forced.
///
/// Every end is a grapheme boundary past the one before, with text before it. Itemised chunk by
/// chunk, the paragraph gets the fonts and scripts it gets whole. A forced cut comes only when the
/// `2 * max` bytes from the chunk's start hold no exact one.
fn check_chunk_ends(text: &str, max: usize, fonts: &mut FontCollection, cuts: &mut Cuts) -> usize {
    let mut forced = 0;
    let mut from = 0;
    for next in paragraph_ends(text) {
        let whole = &text[from..next];
        let para = &whole[..whole.len() - terminator_len(whole)];
        from = next;
        let allowed = allowed_of(whole);
        let exact = |b: usize| allowed.binary_search(&b).is_ok() && quiet(para, b);
        let ends = chunk_ends(para, &allowed, max);
        assert_eq!(ends.last(), Some(&para.len()), "{para:?}");
        let bounds: Vec<usize> = para.grapheme_indices(true).map(|(i, _)| i).collect();
        let mut joined: Vec<(Range<usize>, u32, harfrust::Script)> = Vec::new();
        let mut carry = Carry::default();
        let mut start = 0;
        for (k, &end) in ends.iter().enumerate() {
            if k + 1 < ends.len() {
                assert!(end > start, "{start}..{end} of {para:?}");
                assert!(bounds.binary_search(&end).is_ok(), "{end} of {para:?}");
                assert!(text_before(para, end), "{end} of {para:?}");
                if exact(end) {
                    match end - start {
                        n if n < max / 2 => cuts.short += 1,
                        n if n <= max => cuts.window += 1,
                        _ => cuts.long += 1,
                    }
                } else {
                    forced += 1;
                    let far = start + 2 * max;
                    assert!(
                        para.len() > far,
                        "forced at {end}, near the end of {para:?}"
                    );
                    let missed = allowed.iter().find(|&&b| b > start && b <= far && exact(b));
                    assert_eq!(missed, None, "forced at {end} from {start} of {para:?}");
                }
            }
            let (runs, after) = fonts.itemise_after(&para[start..end], carry);
            for run in runs {
                let r = run.range.start + start..run.range.end + start;
                match joined.last_mut() {
                    Some((last, font, script)) if (*font, *script) == (run.font, run.script) => {
                        last.end = r.end;
                    }
                    _ => joined.push((r, run.font, run.script)),
                }
            }
            carry = after;
            start = end;
        }
        if !para.is_empty() {
            let (runs, _) = fonts.itemise_after(para, Carry::default());
            let whole: Vec<_> = runs
                .into_iter()
                .map(|r| (r.range, r.font, r.script))
                .collect();
            assert_eq!(joined, whole, "fonts and scripts of {para:?} at {max}");
        }
    }
    cuts.forced += forced;
    forced
}

/// A painter over [`mixed_collection`] that shapes in chunks of `bytes`.
fn mixed_painter(bytes: usize) -> TextPainter {
    let mut p = TextPainter::with_collection(mixed_collection());
    p.paras_mut().set_chunk_bytes(bytes);
    p
}

/// Checks the chunk ends of a text at 16, 32 and 64 bytes a chunk, and that its layout in chunks
/// equals its layout whole at every size without a forced cut. The layouts are wrapped narrow, so
/// break positions show in the line ranges.
///
/// The fixture's advances are multiples of 0.02 px at this size, so no line fits [`NARROW`] so
/// closely that rounding could move a break.
struct ChunkCheck {
    whole: TextPainter,
    chunked: [(usize, TextPainter); 3],
    fonts: FontCollection,
    cuts: Cuts,
    /// Chunked layouts compared with the whole one, and sizes skipped for a forced cut.
    compared: usize,
    skipped: usize,
}

const NARROW: f32 = 163.37;

impl ChunkCheck {
    fn new() -> ChunkCheck {
        ChunkCheck {
            whole: mixed_painter(usize::MAX),
            chunked: [16, 32, 64].map(|n| (n, mixed_painter(n))),
            fonts: mixed_collection(),
            cuts: Cuts::default(),
            compared: 0,
            skipped: 0,
        }
    }

    fn check(&mut self, text: &str) {
        self.check_sizes(text, 0, 3);
    }

    /// [`Self::check`] with at most `layouts` chunked layouts, from the `first` size on, because
    /// shaping takes the time. Chunk ends and fonts are still checked at all sizes.
    fn check_sizes(&mut self, text: &str, first: usize, layouts: usize) {
        let s = TextStyle {
            editable: true,
            ..style(None)
        };
        let whole = self.whole.layout(text, &s, Some(NARROW));
        let mut left = layouts;
        for n in 0..3 {
            let (max, painter) = &mut self.chunked[(first + n) % 3];
            if check_chunk_ends(text, *max, &mut self.fonts, &mut self.cuts) > 0 {
                self.skipped += 1;
            } else if left > 0 {
                let chunked = painter.layout(text, &s, Some(NARROW));
                assert_same_layout(text, &chunked, &whole);
                self.compared += 1;
                left -= 1;
            }
        }
    }
}

/// xorshift64, with a fixed seed.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as usize % n
    }
}

/// What the generated texts are made of: words with ligatures and kerning pairs, digits, the space,
/// ASCII punctuation, other neutral characters, emoji (two of which the emoji font lacks), symbols,
/// combining marks, Japanese, and a hard break.
const TOKENS: [&[&str]; 10] = [
    &[
        "fine", "office", "fluff", "file", "AVATAR", "Wave", "To", "Type", "LT", "Yo", "the", "a",
        "of", "x", "affix", "Tofu",
    ],
    &["7", "2024", "3.14"],
    &[" "],
    &[", ", ". ", "! ", "? ", "-", "(", ") ", ": ", "'", "/"],
    &[
        "\u{2014}",
        "\u{2026} ",
        "\u{3000}",
        "\u{a0}",
        "\t",
        "\u{201c}",
        "\u{3001}",
        "\u{3002}",
        "\u{200b}",
    ],
    &[
        "\u{1F600}",
        "\u{1F44D}",
        "\u{1F389}",
        "\u{1F44D}\u{1F3FB}",
        "\u{1F1E9}\u{1F1EA}",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "\u{a9}\u{FE0F}",
        "1\u{FE0F}\u{20E3}",
    ],
    &["\u{2605}", "\u{2665}", "\u{a9}", "\u{b1}"],
    &[
        "e\u{301}",
        "a\u{308}",
        "o\u{302}\u{301}",
        " \u{301}",
        "\u{301}",
    ],
    &[
        "日本語",
        "の",
        "テキスト",
        "です",
        "メモ",
        "文章",
        "書きます",
        "毎日",
    ],
    &["\n"],
];

/// How often each kind of [`TOKENS`] comes up, per kind of text: prose, emoji with spaces and
/// little text, words run together, words with nothing between them, Japanese, an even mix, words
/// and emoji by turns, and prose with much punctuation.
const MIXES: [[usize; 10]; 8] = [
    [40, 5, 45, 8, 2, 3, 1, 3, 0, 1],
    [2, 1, 40, 4, 2, 45, 3, 1, 2, 1],
    [50, 10, 1, 6, 2, 6, 3, 8, 8, 0],
    [60, 20, 0, 0, 0, 0, 0, 20, 0, 0],
    [5, 2, 8, 3, 10, 5, 2, 2, 60, 1],
    [10, 10, 10, 10, 10, 10, 10, 10, 10, 2],
    [35, 3, 15, 4, 1, 35, 2, 3, 2, 0],
    [25, 5, 25, 20, 10, 2, 10, 2, 0, 1],
];

fn generated(rng: &mut Rng, mix: &[usize; 10]) -> String {
    let total: usize = mix.iter().sum();
    let mut text = String::new();
    for _ in 0..20 + rng.below(45) {
        let mut roll = rng.below(total);
        let kind = mix
            .iter()
            .position(|&w| {
                let hit = roll < w;
                roll = roll.saturating_sub(w);
                hit
            })
            .expect("a roll below the total lands on a kind");
        text.push_str(TOKENS[kind][rng.below(TOKENS[kind].len())]);
    }
    text
}

#[test]
fn chunked_shaping_matches_whole_on_generated_text() {
    let mut check = ChunkCheck::new();
    let mut rng = Rng(0x2d3_5eed);
    for n in 0..48 {
        let text = generated(&mut rng, &MIXES[n % MIXES.len()]);
        // One chunked layout a text keeps the test fast.
        check.check_sizes(&text, n / MIXES.len(), 1);
    }
    println!(
        "{:?}, {} layouts compared, {} sizes with a forced cut",
        check.cuts, check.compared, check.skipped
    );
    // Every way a chunk can end came up often, and most texts were compared in full.
    let cuts = &check.cuts;
    assert!(cuts.window > 300 && cuts.short > 50 && cuts.long > 50 && cuts.forced > 50);
    assert!(check.compared >= 40, "{}", check.compared);
}

/// The script each byte of `text` is shaped with, in chunks of `chunk_bytes`, and the layout. The
/// font has Latin, Cyrillic and Japanese, so only the script splits its runs. Sensitive text is
/// never cached, so every byte is counted.
fn byte_scripts(text: &str, chunk_bytes: usize) -> (Vec<u32>, TextLayout) {
    use crate::test_support::full_bytes;
    let font = crate::Font::from_bytes(full_bytes(), 0).expect("M+ 1p parses");
    let mut painter = TextPainter::with_collection(FontCollection::single(font));
    painter.paras_mut().set_chunk_bytes(chunk_bytes);
    let uncached = TextStyle {
        sensitive: true,
        ..style(None)
    };
    crate::shape::take_byte_scripts();
    let layout = painter.layout(text, &uncached, Some(300.0));
    (crate::shape::take_byte_scripts(), layout)
}

#[test]
fn chunked_scripts_match_whole_on_mixed_text() {
    let texts = [
        "Notes and заметки, hello мир. Добрый день, good day. ".repeat(12),
        // More than a chunk of digits and spaces opens the paragraph, and takes the Cyrillic script
        // after it.
        "1234 5678 ".repeat(20) + "мир, добрый день",
        "日本語のテキスト and notes です。 メモ ok ".repeat(10),
        // The font has no Arabic, but the shaper still joins its `.notdef` runs across a cut.
        "Καλημέρα κόσμε, hello мир. Γεια σου, good day. ".repeat(10),
        "مرحبا بالعالم hello, السلام عليكم ok. ".repeat(10),
    ];
    for (n, text) in texts.iter().enumerate() {
        let (whole, whole_layout) = byte_scripts(text, usize::MAX);
        assert_eq!(whole.len(), text.len(), "every byte shaped once");
        for chunk in [16, 32, 64] {
            let (chunked, chunked_layout) = byte_scripts(text, chunk);
            assert_same_layout(text, &chunked_layout, &whole_layout);
            let first_differing = chunked.iter().zip(&whole).position(|(a, b)| a != b);
            assert_eq!(
                first_differing, None,
                "text {n} in chunks of {chunk}: the scripts differ from whole shaping"
            );
            assert_eq!(chunked.len(), whole.len(), "chunks of {chunk}");
        }
    }
}

#[test]
fn every_run_reads_the_paragraph_around_it() {
    use crate::test_support::full_bytes;
    let texts = [
        "Notes and заметки, hello мир. Добрый день, good day. ".repeat(6),
        "日本語のテキスト and notes です。 メモ ok ".repeat(5),
    ];
    for text in &texts {
        for chunk in [usize::MAX, 16, 32, 64] {
            let font = crate::Font::from_bytes(full_bytes(), 0).expect("M+ 1p parses");
            let mut painter = TextPainter::with_collection(FontCollection::single(font));
            painter.paras_mut().set_chunk_bytes(chunk);
            let uncached = TextStyle {
                sensitive: true,
                ..style(None)
            };
            crate::shape::take_run_contexts();
            painter.layout(text, &uncached, Some(300.0));
            let mut at = 0;
            for (before, len, after) in crate::shape::take_run_contexts() {
                let want: Vec<u32> = text[..at]
                    .chars()
                    .rev()
                    .take(MAX_CONTEXT_CHARS)
                    .map(u32::from)
                    .collect();
                assert_eq!(before, want, "before the run at {at}, chunks of {chunk}");
                let want: Vec<u32> = text[at + len..]
                    .chars()
                    .take(MAX_CONTEXT_CHARS)
                    .map(u32::from)
                    .collect();
                assert_eq!(after, want, "after the run at {at}, chunks of {chunk}");
                at += len;
            }
            assert_eq!(at, text.len(), "the runs cover the paragraph");
        }
    }
}

/// The shaper read the text around it as context. Forced cuts fall every 16 bytes here.
#[test]
fn a_chunk_beside_other_text_is_shaped_again() {
    let mut painter = TextPainter::new(font());
    painter.paras_mut().set_chunk_bytes(16);
    let first = "a".repeat(100);
    painter.layout(&first, &style(None), None);
    let shaped = painter.fonts().paragraphs_shaped;
    // The chunk 0..16 changes. The chunk 16..32 keeps its text but not the characters before it.
    // Every later chunk comes from the cache.
    let second = "a".repeat(14) + "b" + &"a".repeat(85);
    painter.layout(&second, &style(None), None);
    assert_eq!(painter.fonts().paragraphs_shaped - shaped, 2);
}

#[test]
fn chunk_cuts_that_once_went_wrong() {
    let mut check = ChunkCheck::new();
    let cases = [
        // A cut inside "f|ine" would lose the ligature.
        "\u{1F389} ".repeat(200) + "fine",
        // A cut before each emoji is exact, so none may fall inside "great".
        "great\u{1F389} ".repeat(40),
        "great\u{1F389} thanks\u{1F64F} ".repeat(30),
        // A cut between a space and the mark on it would be inside a grapheme.
        "ab \u{301}cd ef ".repeat(30),
    ];
    for text in &cases {
        check.check(text);
    }
    assert_eq!(check.cuts.forced, 0);
    assert_eq!(check.skipped, 0);
}

#[test]
fn the_cache_stays_bounded_within_one_frame() {
    // 50 different long texts in one frame are more than the cache keeps.
    let mut p = TextPainter::new(font());
    for k in 0..50 {
        let text = format!("{k} ") + &"lorem ipsum dolor ".repeat(560);
        p.layout(&text, &style(None), Some(300.0));
        let size = p.paras_mut().size;
        assert!(size <= 2 * MAX_CACHED_BOUNDS, "after {k}: {size}");
    }
    let text = "49 ".to_owned() + &"lorem ipsum dolor ".repeat(560);
    let shaped = p.fonts().paragraphs_shaped;
    p.layout(&text, &style(None), Some(300.0));
    assert_eq!(p.fonts().paragraphs_shaped, shaped);
}

#[test]
fn chunk_ends_without_breaks_fall_on_graphemes() {
    // 18 KB of one word with combining marks has no break, so the cuts are forced. What is left
    // within two chunk sizes of the end is one chunk.
    let text = "e\u{301}".repeat(6000);
    let ends = chunk_ends(&text, &[], CHUNK_BYTES);
    assert_eq!(ends, vec![4095, 8190, 12_285, text.len()]);
    assert_eq!(chunk_ends("short", &[], CHUNK_BYTES), vec![5]);
    assert_eq!(chunk_ends("", &[], CHUNK_BYTES), vec![0]);
    // The fonts are settled nowhere before the text, and no exact cut follows it, so the paragraph
    // is one chunk.
    let party = "\u{1F389} ".repeat(200) + "fine";
    assert_eq!(
        chunk_ends(&party, &allowed_of(&party), 64),
        vec![party.len()]
    );
    // With more text after it, the chunk ends at the first exact cut and not inside "fine".
    let party = "\u{1F389} ".repeat(200) + "fine words " + &"x".repeat(200);
    let ends = chunk_ends(&party, &allowed_of(&party), 64);
    assert_eq!(ends[0], 1000 + "fine ".len());
    // Every cut is exact, before an emoji or after the space that follows a word.
    let mixed = "word\u{1F389} more ".repeat(100);
    let allowed = allowed_of(&mixed);
    let ends = chunk_ends(&mixed, &allowed, 64);
    assert!(ends.len() > 10);
    for &e in &ends[..ends.len() - 1] {
        assert!(allowed.contains(&e) && quiet(&mixed, e), "{e}");
    }
    // A chunk size too small to hold a grapheme still moves on.
    for max in [0, 1, 2] {
        let ends = chunk_ends(&mixed, &allowed, max);
        assert!(ends.windows(2).all(|w| w[0] < w[1]), "{max}");
        assert_eq!(ends.last(), Some(&mixed.len()));
    }
}

/// The work [`chunk_ends`] does on `text`, per byte.
fn chunk_work(text: &str, max: usize) -> f64 {
    let allowed = allowed_of(text);
    WORK.with(|w| w.set(0));
    let ends = chunk_ends(text, &allowed, max);
    assert_eq!(ends.last(), Some(&text.len()));
    WORK.with(|w| w.get()) as f64 / text.len() as f64
}

#[test]
fn chunk_finding_is_linear() {
    // Texts that send every look back and every scan forward as far as it can go.
    let texts: [(&str, &dyn Fn(usize) -> String); 10] = [
        ("flags", &|n| "\u{1F1E9}\u{1F1EA}".repeat(n)),
        ("emoji and spaces", &|n| "\u{1F389} ".repeat(n)),
        ("words", &|n| "a ".repeat(n)),
        ("one word", &|n| "e\u{301}".repeat(n)),
        ("symbols and spaces", &|n| "\u{2665}     ".repeat(n)),
        ("text first", &|n| {
            "ab ".to_owned() + &"\u{1F389} ".repeat(n)
        }),
        ("text last", &|n| "\u{1F389} ".repeat(n) + "ab"),
        ("one cluster", &|n| {
            "e".to_owned() + &"\u{301}".repeat(n) + &" !".repeat(40)
        }),
        ("cuts by turns", &|n| {
            ("a ".to_owned() + &"\u{1F389}".repeat(12)).repeat(n)
        }),
        ("punctuation", &|n| {
            ("a".to_owned() + &"!".repeat(70) + " ").repeat(n)
        }),
    ];
    for (name, make) in texts {
        for max in [16, 256] {
            // The same work per byte at four times the length.
            let (small, large) = (chunk_work(&make(1_000), max), chunk_work(&make(4_000), max));
            assert!(
                large < 1.2 * small + 1.0,
                "{name} at {max}: {small} then {large}"
            );
            assert!(large < 80.0, "{name} at {max}: {large} per byte");
        }
    }
}

/// 100,000 characters of Japanese in 1,000 different numbered paragraphs.
fn japanese_note() -> String {
    let line = "日本語のテキストです。これはメモの文章で、毎日書きます。";
    let mut note = String::new();
    for k in 0..1000 {
        note.push_str(&format!("{k:03}"));
        note.extend(line.chars().cycle().skip(k % 7).take(96));
        note.push('\n');
    }
    note
}

#[test]
fn editing_a_long_note_reshapes_one_paragraph() {
    let (fonts, _) = crate::test_support::fixture_collection(None);
    let mut p = TextPainter::with_collection(fonts);
    let note = japanese_note();
    assert_eq!(note.chars().count(), 100_000);
    let started = std::time::Instant::now();
    let first = p.layout(&note, &style(None), Some(300.0));
    let first_time = started.elapsed();
    let (shaped, checks) = (p.fonts().paragraphs_shaped, p.fonts().slot_checks);
    println!(
        "100k Japanese: first layout {first_time:?}, {shaped} paragraphs, {checks} slot checks"
    );
    assert_eq!(shaped, 1000, "every paragraph once");
    // Each character reuses the font of the one before it, so the chain of 9 slots is looked at
    // once per paragraph.
    assert!(checks <= 9 * 1000, "{checks} slot checks");

    let at = note
        .char_indices()
        .nth(50_050)
        .map(|(i, _)| i)
        .expect("in the note");
    let mut edited = note.clone();
    edited.insert(at, 'あ');
    let started = std::time::Instant::now();
    let second = p.layout(&edited, &style(None), Some(300.0));
    println!("one-character edit: {:?}", started.elapsed());
    assert_eq!(p.fonts().paragraphs_shaped - shaped, 1);
    assert!(p.fonts().slot_checks - checks < 10);
    let (fonts, _) = crate::test_support::fixture_collection(None);
    let started = std::time::Instant::now();
    let fresh = TextPainter::with_collection(fonts).layout(&edited, &style(None), Some(300.0));
    println!("the same without the cache: {:?}", started.elapsed());
    assert_eq!(second, fresh);
    assert!(second.lines.len() >= first.lines.len());
    // At another width nothing is shaped again.
    let before = p.fonts().paragraphs_shaped;
    let narrow = p.layout(&edited, &style(None), Some(150.0));
    assert_eq!(p.fonts().paragraphs_shaped, before);
    assert!(narrow.lines.len() > second.lines.len());
}

const BREAK_CORPUS: [&str; 10] = [
    "ab\ncd\r\nef\rgh\u{b}ij\u{c}kl\u{85}mn\u{2028}op\u{2029}qr",
    "a \n b\n\n\r\n\r\r\n",
    "\n\u{301}x (y) \"z\" 1,000.5 http://a.b/c\n\u{1F1E9}\u{1F1EA}\u{1F1EB}",
    "日本語。\n「メモ」、テスト\u{3000}です\r\n\u{200D}\u{1F469}",
    "e\u{301}\u{301} \u{a0}x\u{2060}y\u{200B}z\n\u{a0}\n-5 $3 (\u{a9})",
    "",
    "\r\n",
    "no break at all",
    "  \n  \n",
    "a\u{2028}\u{2029}b\u{85}",
];

#[test]
fn paragraphs_split_where_uax14_breaks() {
    for text in BREAK_CORPUS {
        if text.is_empty() {
            // UAX #14 has no break in an empty text. Layout makes it one empty paragraph.
            assert_eq!(paragraph_ends(text), vec![0]);
            continue;
        }
        let mandatory: Vec<usize> = linebreaks(text)
            .filter(|&(_, op)| op == BreakOpportunity::Mandatory)
            .map(|(i, _)| i)
            .collect();
        let ends = paragraph_ends(text);
        assert_eq!(ends, mandatory, "{text:?}");
        // Break opportunities found paragraph by paragraph are the whole text's.
        let whole: Vec<usize> = linebreaks(text)
            .filter(|&(_, op)| op == BreakOpportunity::Allowed)
            .map(|(i, _)| i)
            .collect();
        let mut each = Vec::new();
        let mut start = 0;
        for next in ends {
            each.extend(
                linebreaks(&text[start..next])
                    .filter(|&(_, op)| op == BreakOpportunity::Allowed)
                    .map(|(i, _)| start + i),
            );
            start = next;
        }
        assert_eq!(each, whole, "{text:?}");
    }
}

#[test]
fn the_weight_is_part_of_the_cache_key() {
    use crate::test_support::variable_latin_bytes;
    use crate::weight::{BOLD, MAX, MIN, REGULAR};
    // A variable face, whose advances widen with the weight, would show a shape reused at another
    // weight.
    let painter = |chunk: usize| {
        let font = Font::from_bytes(variable_latin_bytes(), 0).expect("font");
        let mut p = TextPainter::new(font);
        p.paras_mut().set_chunk_bytes(chunk);
        p
    };
    let at = |weight: u16| TextStyle {
        weight,
        ..style(None)
    };
    let long = "Network notes ".repeat(40);
    for (text, chunk) in [("Network notes", CHUNK_BYTES), (long.as_str(), 64)] {
        let mut p = painter(chunk);
        let regular = p.layout(text, &at(REGULAR), None);
        let shaped = p.fonts().paragraphs_shaped;
        let bold = p.layout(text, &at(BOLD), None);
        assert_eq!(
            p.fonts().paragraphs_shaped,
            2 * shaped,
            "shaped again at 700, every chunk"
        );
        assert_eq!(bold, painter(chunk).layout(text, &at(BOLD), None));
        assert!(bold.width > regular.width + 1.0);
        assert_eq!((regular.weight(), bold.weight()), (REGULAR, BOLD));
        assert_eq!(p.layout(text, &at(REGULAR), None), regular);
        assert_eq!(p.layout(text, &at(BOLD), None), bold);
        assert_eq!(p.fonts().paragraphs_shaped, 2 * shaped);
        // Weights are held to 1..=1000, in the key too.
        let max = p.layout(text, &at(MAX), None);
        assert_eq!(max.weight(), MAX);
        assert_eq!(p.layout(text, &at(u16::MAX), None), max);
        assert_eq!(p.layout(text, &at(0), None).weight(), MIN);
        assert_eq!(p.fonts().paragraphs_shaped, 4 * shaped);
    }
}

#[test]
fn sensitive_text_is_not_kept_at_any_weight() {
    let mut p = TextPainter::new(font());
    p.paras_mut().set_chunk_bytes(64);
    let long = "hunter2 correct horse ".repeat(40);
    for weight in [0, 1, 400, 700, 1000, u16::MAX] {
        let secret = TextStyle {
            sensitive: true,
            weight,
            ..style(None)
        };
        for text in ["hunter2", long.as_str()] {
            p.layout(text, &secret, Some(200.0));
            assert!(p.paras_mut().is_empty(), "{weight}: nothing kept");
        }
    }
}

#[test]
fn cached_paragraphs_lay_out_as_fresh_ones() {
    // One painter with its cache against a new painter every time.
    let mut cached = TextPainter::new(font());
    for text in BREAK_CORPUS {
        for max in [None, Some(0.0), Some(25.0), Some(80.0)] {
            for editable in [false, true] {
                let s = TextStyle {
                    editable,
                    max_lines: Some(3),
                    ..style(None)
                };
                let fresh = TextPainter::new(font()).layout(text, &s, max);
                assert_eq!(cached.layout(text, &s, max), fresh, "{text:?} at {max:?}");
            }
        }
    }
    let shaped = cached.fonts().paragraphs_shaped;
    let big = TextStyle {
        size: PX * 2.0,
        ..style(None)
    };
    cached.layout("no break at all", &big, None);
    assert_eq!(cached.fonts().paragraphs_shaped, shaped + 1);
}

/// A paragraph of `n` boundaries.
fn para_of(n: usize) -> Arc<Para> {
    Arc::new(Para {
        run: Run {
            glyphs: Vec::new(),
            advance: 0.0,
        },
        bounds: vec![0; n],
        xs: vec![0.0; n],
        trimmed: vec![0; n],
        can_break: vec![false; n],
        sensitive: false,
    })
}

#[test]
fn paragraph_cache_drops_the_least_recently_used() {
    let mut c = ParaCache::default();
    let k = |px: f32| ShapeKey {
        px: px.to_bits(),
        weight: crate::weight::REGULAR,
    };
    let put = |c: &mut ParaCache, text: &str, n: usize| {
        c.insert(text, k(20.0), Kind::Paragraph, Shaped::Para(para_of(n)));
    };
    let big = MAX_CACHED_BOUNDS / 2;
    c.tick = 1;
    put(&mut c, "a", big);
    c.trim();
    c.tick = 2;
    put(&mut c, "b", big);
    c.trim();
    assert_eq!(c.size, 2 * big, "at the budget, not over it");
    // "a" is used again in the next layout and "b" is not, so "b" goes first.
    c.tick = 3;
    assert!(c.para("a", k(20.0)).is_some());
    put(&mut c, "c", big);
    c.trim();
    assert!(c.para("b", k(20.0)).is_none());
    assert!(c.para("a", k(20.0)).is_some() && c.para("c", k(20.0)).is_some());
    assert_eq!(c.size, 2 * big);
    // A layout bigger than the budget keeps all of its own paragraphs.
    c.tick = 4;
    put(&mut c, "d", MAX_CACHED_BOUNDS * 2);
    c.trim();
    assert!(c.para("d", k(20.0)).is_some());
    assert!(c.para("a", k(20.0)).is_none() && c.para("c", k(20.0)).is_none());
    assert_eq!(c.size, MAX_CACHED_BOUNDS * 2);
    assert!(c.para("d", k(21.0)).is_none() && c.para("d\n", k(20.0)).is_none());
    let bold = ShapeKey {
        weight: crate::weight::BOLD,
        ..k(20.0)
    };
    assert!(c.para("d", bold).is_none());
    c.clear();
    assert_eq!((c.size, c.para("d", k(20.0)).is_none()), (0, true));
}

#[test]
fn draw_layout_pushes_glyphs_at_baselines() {
    let mut p = TextPainter::new(font());
    let l = p.layout("Mm\nMm", &style(None), None);
    let mut scene = Scene::default();
    p.draw_layout(&mut scene, &l, (10.0, 100.0), Rgba(255, 255, 255, 255));
    let g = testing::instances(&scene).glyphs;
    assert_eq!(g.len(), 4);
    // The second line sits one line height lower.
    let dy = g[2].bounds[1] - g[0].bounds[1];
    assert!((dy - PX * 1.3).abs() <= 1.0, "dy {dy}");
    assert_eq!(g[2].bounds[0], g[0].bounds[0]);
    // The glyph bottom of "M" sits on the baseline.
    let bottom = g[0].bounds[1] + g[0].bounds[3];
    let want = 100.0 + l.lines[0].baseline;
    assert!((bottom - want).abs() <= 1.0, "bottom {bottom}");
}

fn secret(max_lines: Option<u32>) -> TextStyle {
    style(max_lines).with_sensitive(true)
}

/// The wipes on this thread since `before`, in [`Wiped`] order: layouts, paragraphs, runs, lists.
fn since(before: [usize; WIPED_KINDS]) -> [usize; WIPED_KINDS] {
    let now = wipes();
    std::array::from_fn(|i| now[i] - before[i])
}

/// What a sensitive paragraph of one run wipes: itself, its run, and nine lists (four working
/// lists, its run's glyphs, its bounds, xs, trimmed ends and breaks).
const PARA_WIPES: [usize; WIPED_KINDS] = [0, 1, 1, 9];

#[test]
fn a_sensitive_layout_wipes_once_at_its_last_drop() {
    let mut p = TextPainter::new(font());
    let shared = std::rc::Rc::new(p.layout("hunter2", &secret(None), None));
    let before = wipes();
    let held = std::rc::Rc::clone(&shared);
    drop(shared);
    assert_eq!(
        since(before),
        [0; WIPED_KINDS],
        "a clone of the Rc still holds it"
    );
    drop(held);
    // The layout, and its one line's glyphs and caret stops.
    assert_eq!(since(before), [1, 0, 0, 2]);
    let l = p.layout("hunter2", &secret(None), None);
    let copy = l.clone();
    let before = wipes();
    drop(l);
    assert_eq!(since(before), [1, 0, 0, 2]);
    drop(copy);
    assert_eq!(since(before), [2, 0, 0, 4]);
}

#[test]
fn a_plain_layout_never_wipes() {
    let mut p = TextPainter::new(font());
    p.paras_mut().set_chunk_bytes(64);
    let long = "hunter2 correct horse ".repeat(40);
    let before = wipes();
    for text in ["hunter2", "ab cd\nef", long.as_str()] {
        let l = p.layout(text, &style(Some(2)), Some(80.0));
        drop(l);
    }
    assert_eq!(since(before), [0; WIPED_KINDS]);
    p.clear_text_caches();
    drop(p);
    let after = since(before);
    assert_eq!(after[0], 0);
    assert!(after[1] > 0 && after[2] > 0, "the cache's own wipe");
}

#[test]
fn the_cache_wipes_a_paragraph_it_lets_go_of() {
    let mut p = TextPainter::new(font());
    p.layout("hunter2", &style(None), None);
    let before = wipes();
    p.clear_text_caches();
    // The paragraph, its run, the run's glyph list and its four lists of boundaries.
    assert_eq!(since(before), [0, 1, 1, 5]);
}

#[test]
fn a_sensitive_layout_evicts_the_plain_entries_of_its_text() {
    let mut p = TextPainter::new(font());
    p.paras_mut().set_chunk_bytes(64);
    let long = "hunter2 correct horse ".repeat(40);
    let text = format!("hunter2 battery\n{long}");
    p.layout(&text, &style(None), Some(200.0));
    p.layout(&text, &style(None).with_size(PX * 2.0), Some(200.0));
    p.layout("a plain note", &style(None), None);
    assert!(p.cached_paragraphs() > 3);
    let before = wipes();
    drop(p.layout(&text, &secret(None), Some(200.0)));
    // Only the other text's entry stays.
    assert_eq!(p.cached_paragraphs(), 1);
    assert!(since(before)[2] > 0, "the evicted runs were wiped");
    let key = ShapeKey::of(&style(None)).expect("a usable size");
    assert!(p.paras_mut().para("a plain note", key).is_some());
}

#[test]
fn a_sensitive_paragraph_wipes_at_the_end_of_its_layout() {
    let mut p = TextPainter::new(font());
    let before = wipes();
    let l = p.layout("ab cd\nef", &secret(None), None);
    assert_eq!(l.lines.len(), 2);
    // Two paragraphs, wiped while the layout is still held.
    let two = PARA_WIPES.map(|n| 2 * n);
    assert_eq!(since(before), two);
    drop(l);
    // The layout, and each line's glyphs and caret stops.
    assert_eq!(since(before), [1, two[1], two[2], two[3] + 4]);
}

#[test]
fn a_sensitive_long_paragraph_wipes_each_chunk_run() {
    let mut p = TextPainter::new(font());
    p.paras_mut().set_chunk_bytes(64);
    let text = "hunter2 correct horse ".repeat(40);
    let allowed: Vec<usize> = linebreaks(&text)
        .filter(|&(_, op)| op == BreakOpportunity::Allowed)
        .map(|(i, _)| i)
        .collect();
    let chunks = chunk_ends(&text, &allowed, 64).len();
    assert!(chunks > 1, "shaped in chunks");
    let before = wipes();
    let l = p.layout(&text, &secret(None), Some(200.0));
    // The paragraph, plus each chunk's run and its glyph list.
    let [_, para, run, list] = PARA_WIPES;
    assert_eq!(since(before), [0, para, run + chunks, list + chunks]);
    let lines = l.lines.len();
    drop(l);
    assert_eq!(
        since(before),
        [1, para, run + chunks, list + chunks + 2 * lines]
    );
}

#[test]
fn a_cached_paragraph_is_not_wiped_while_in_use() {
    let mut p = TextPainter::new(font());
    p.layout("hunter2", &style(None), None);
    let key = ShapeKey::of(&style(None)).expect("a usable size");
    let held = p
        .paras_mut()
        .para("hunter2", key)
        .expect("kept in the cache");
    let before = wipes();
    p.clear_text_caches();
    // Not wiped, because a layout still reads it.
    assert_eq!(since(before), [0; WIPED_KINDS]);
    assert!(held.run.glyphs.iter().any(|g| g.glyph.id != 0));
    drop(held);
    assert_eq!(
        since(before),
        [0; WIPED_KINDS],
        "a plain paragraph never wipes at its drop"
    );
}

#[test]
fn a_sensitive_layout_differs_from_a_plain_one() {
    let mut p = TextPainter::new(font());
    let plain = p.layout("hunter2", &style(None), None);
    let hidden = p.layout("hunter2", &secret(None), None);
    assert_ne!(plain, hidden);
    assert_eq!(plain.lines, hidden.lines, "the same lines");
    assert_eq!(hidden, p.layout("hunter2", &secret(None), None));
}

#[test]
fn wiping_a_list_overwrites_it_up_to_its_capacity() {
    let mut v: Vec<u32> = Vec::with_capacity(8);
    v.extend([7, 8, 9]);
    let (at, room) = (v.as_ptr(), v.capacity());
    wipe_vec(&mut v, 0);
    assert_eq!(v.as_ptr(), at, "the same block: nothing allocated");
    assert_eq!(
        v,
        vec![0; room],
        "every slot of its room, past its length too"
    );
}

#[test]
fn the_layout_wipe_overwrites_every_line() {
    let mut p = TextPainter::new(font());
    let mut l = p.layout("hunter2 horse\nab", &secret(Some(1)), Some(80.0));
    assert!(l.truncated && !l.lines.is_empty() && l.width > 0.0);
    assert!(l.lines.iter().flat_map(|x| &x.glyphs).any(|g| g.id != 0));
    let rooms: Vec<(usize, usize)> = l
        .lines
        .iter()
        .map(|x| (x.glyphs.capacity(), x.carets.capacity()))
        .collect();
    l.wipe();
    for (line, (glyphs, carets)) in l.lines.iter().zip(rooms) {
        assert_eq!(
            (line.range.clone(), line.width, line.baseline),
            (0..0, 0.0, 0.0)
        );
        assert_eq!(line.glyphs, vec![ZERO_GLYPH; glyphs]);
        assert_eq!(line.carets, vec![(0, 0.0); carets]);
    }
    assert_eq!((l.width, l.height, l.truncated), (0.0, 0.0, false));
}

#[test]
fn an_ellipsised_lines_glyphs_fill_their_block_exactly() {
    // The ellipsis has room from the start. Growing would free the line's glyphs unwiped.
    let mut p = TextPainter::new(font());
    let l = p.layout(
        "hunter2 correct horse battery",
        &secret(Some(1)),
        Some(120.0),
    );
    assert!(l.truncated);
    let line = &l.lines[0];
    assert!(line.glyphs.len() > 2, "more glyphs than the ellipsis");
    assert_eq!(line.glyphs.capacity(), line.glyphs.len());
}

#[test]
fn the_run_wipe_overwrites_every_field() {
    let mut glyphs = Vec::with_capacity(4);
    glyphs.push(RunGlyph {
        glyph: ShapedGlyph {
            id: 5,
            x: 1.0,
            y: 2.0,
            font: 1,
        },
        cluster: 3,
        pen_x: 4.0,
    });
    let room = glyphs.capacity();
    let mut run = Run {
        glyphs,
        advance: 9.0,
    };
    run.wipe();
    assert_eq!(run.glyphs.len(), room, "up to its capacity");
    for g in &run.glyphs {
        assert_eq!((g.glyph, g.cluster, g.pen_x), (ZERO_GLYPH, 0, 0.0));
    }
    assert_eq!(run.advance, 0.0);
}

#[test]
fn the_paragraph_wipe_overwrites_its_glyphs_and_positions() {
    let glyph = ShapedGlyph {
        id: 5,
        x: 1.0,
        y: 2.0,
        font: 1,
    };
    let mut para = Para {
        run: Run {
            glyphs: vec![RunGlyph {
                glyph,
                cluster: 3,
                pen_x: 4.0,
            }],
            advance: 9.0,
        },
        bounds: vec![0, 3],
        xs: vec![0.0, 4.0],
        trimmed: vec![0, 1],
        can_break: vec![false, true],
        sensitive: true,
    };
    para.wipe();
    let g = para.run.glyphs[0];
    assert_eq!((g.glyph, g.cluster, g.pen_x), (ZERO_GLYPH, 0, 0.0));
    assert_eq!(para.run.advance, 0.0);
    assert!(para.bounds.iter().chain(&para.trimmed).all(|&b| b == 0));
    assert!(para.xs.iter().all(|&x| x == 0.0));
    assert!(para.can_break.iter().all(|&b| !b));
}

/// What no `Debug` output of a layout may hold.
const DEBUG_LEAKS: [&str; 6] = ["id:", "range", ", x:", "carets: [", "glyphs: [", ".."];

#[test]
fn a_sensitive_layouts_debug_shows_no_glyph_range_or_position() {
    let mut p = TextPainter::new(font());
    let l = p.layout("hunter2 horse\nab", &secret(None), Some(80.0));
    assert!(l.lines.len() > 1 && l.width > 0.0);
    let out = format!("{l:?}");
    assert_eq!(
        out,
        format!(
            "TextLayout {{ sensitive: true, line_px: {:?}, px: {:?}, weight: {}, .. }}",
            l.line_px, l.px, l.weight
        )
    );
    let pretty = format!("{l:#?}");
    for leak in &DEBUG_LEAKS[..5] {
        assert!(!out.contains(leak) && !pretty.contains(leak), "{leak}");
    }
    assert!(!out.contains("width"), "no width");
}

#[test]
fn a_plain_layouts_debug_shows_its_counts_only() {
    let mut p = TextPainter::new(font());
    let text = "hello world\nab";
    let l = p.layout(text, &style(None), Some(80.0));
    let glyphs: usize = l.lines.iter().map(|x| x.glyphs.len()).sum();
    let carets: usize = l.lines.iter().map(|x| x.carets.len()).sum();
    assert!(glyphs > 0 && carets > 0);
    let out = format!("{l:?}");
    assert_eq!(
        out,
        format!(
            "TextLayout {{ lines: {}, glyphs: {glyphs}, carets: {carets}, width: {:?}, \
             height: {:?}, truncated: false, line_px: {:?}, px: {:?}, weight: {}, \
             sensitive: false }}",
            l.lines.len(),
            l.width,
            l.height,
            l.line_px,
            l.px,
            l.weight
        )
    );
    for leak in DEBUG_LEAKS {
        assert!(!out.contains(leak), "{leak}");
    }
}

#[test]
fn lines_glyphs_and_carets_debug_show_no_field() {
    let mut p = TextPainter::new(font());
    let l = p.layout("hunter2", &style(None), None);
    let line = &l.lines[0];
    assert_eq!(format!("{line:?}"), "TextLine { .. }");
    assert_eq!(format!("{:?}", line.glyphs[0]), "ShapedGlyph { .. }");
    assert_eq!(format!("{:?}", l.caret(3)), "CaretBox { .. }");
    let run_glyph = RunGlyph {
        glyph: line.glyphs[0],
        cluster: 3,
        pen_x: 4.0,
    };
    assert_eq!(format!("{run_glyph:?}"), "RunGlyph { .. }");
}

const MIXED_SCRIPT_PARAGRAPHS: [&str; 7] = [
    "The quick brown fox jumps over the lazy dog, office and fluffy.",
    "Съешь же ещё этих мягких французских булок, да выпей чаю.",
    "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία.",
    "نص حكيم له سر قاطع وذو شأن عظيم مكتوب على ثوب أخضر.",
    "ऋषियों को सताने वाले दुष्ट राक्षसों के राजा रावण का सर्वनाश करने वाले भगवान श्रीराम।",
    "Party \u{1F389} with \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} and \u{1F44D}\u{1F3FD} \
     at 1\u{FE0F}\u{20E3} \u{1F680}",
    "Hello Привет Γειά σου مرحبا नमस्ते \u{1F600}",
];

/// Shapes every paragraph `rounds` times as line layout does and returns the mean time per
/// paragraph in µs.
fn shaping_us_per_paragraph(paragraphs: &[&str], rounds: u32) -> f64 {
    let (fonts, _) = crate::test_support::fixture_collection(None);
    shaping_us_with(fonts, paragraphs, rounds)
}

fn shaping_us_with(mut fonts: FontCollection, paragraphs: &[&str], rounds: u32) -> f64 {
    // The test seams record each run, which a timing should not count.
    crate::shape::record_runs(false);
    let mut shaper = crate::shape::Shaper::new();
    let config = crate::shape::ShapeConfig::paragraph(17.0, crate::weight::REGULAR, true);
    // One unmeasured pass loads the fallback fonts.
    for p in paragraphs {
        crate::shape::shape_text(&mut fonts, &mut shaper, p, config);
    }
    let started = std::time::Instant::now();
    let mut glyphs = 0;
    for _ in 0..rounds {
        for p in paragraphs {
            let run = crate::shape::shape_text(&mut fonts, &mut shaper, p, config);
            glyphs += run.glyphs.len();
        }
    }
    assert!(glyphs > 0);
    let us = started.elapsed().as_secs_f64() * 1e6 / (f64::from(rounds) * paragraphs.len() as f64);
    crate::shape::record_runs(true);
    us
}

/// Prints the shaping time per paragraph of the Text page, a long Japanese note and mixed scripts.
#[test]
#[ignore = "a benchmark: run in release with --nocapture"]
fn shaping_time_per_paragraph() {
    let page: Vec<&str> = TEXT_PAGE.iter().copied().cycle().take(18).collect();
    let note = japanese_note();
    let lines: Vec<&str> = note.lines().collect();
    let rounds = if cfg!(debug_assertions) { 1 } else { 200 };
    let page_us = shaping_us_per_paragraph(&page, rounds);
    let note_us = shaping_us_per_paragraph(&lines, rounds / 20 + 1);
    let mixed_us = shaping_us_per_paragraph(&MIXED_SCRIPT_PARAGRAPHS, rounds);
    let m_plus = || {
        let font = Font::from_bytes(crate::test_support::full_bytes(), 0).expect("M+ 1p parses");
        FontCollection::single(font)
    };
    let note_one_us = shaping_us_with(m_plus(), &lines, rounds / 20 + 1);
    let mixed_one_us = shaping_us_with(m_plus(), &MIXED_SCRIPT_PARAGRAPHS, rounds);
    println!(
        "text page ({} paragraphs): {page_us:.2} us per paragraph",
        page.len()
    );
    println!(
        "japanese note ({} paragraphs): {note_us:.2} us per paragraph",
        lines.len()
    );
    println!(
        "mixed scripts ({} paragraphs): {mixed_us:.2} us per paragraph (not representative of \
         complex shaping: the fixture collection has no Arabic or Devanagari font, so those \
         shape to .notdef)",
        MIXED_SCRIPT_PARAGRAPHS.len()
    );
    println!("japanese note, M+ 1p alone: {note_one_us:.2} us per paragraph");
    println!("mixed scripts, M+ 1p alone: {mixed_one_us:.2} us per paragraph");
}

/// At 17 px in line boxes of 20 and 30 px, by exact bits. The baseline is line / 2 + (ascent -
/// descent) / 2.
#[test]
fn fixture_baselines_match_their_pins() {
    use crate::test_support::{full_bytes, latin_bytes, noto_colrv1_bytes, variable_latin_bytes};
    // 16.4175 and 21.4175 for M PLUS 1p and the fixtures made from it, 15.810547 and 20.810547 for
    // the Noto subset.
    let m_plus = [0x4183_570a, 0x41ab_570a];
    let pins: [(&str, Vec<u8>, [u32; 2]); 4] = [
        ("latin", latin_bytes(), m_plus),
        ("noto", noto_colrv1_bytes(), [0x417c_f800, 0x41a6_7c00]),
        ("mplus", full_bytes(), m_plus),
        ("variable", variable_latin_bytes(), m_plus),
    ];
    let mut differ = Vec::new();
    for (name, bytes, bits) in pins {
        let font = Font::from_bytes(bytes, 0).expect("font");
        let found = [20.0, 30.0].map(|line_px| {
            let m = Metrics::new(&font, 17.0, line_px);
            assert_eq!(m.line_px.to_bits(), f32::to_bits(line_px), "{name}");
            m.baseline
        });
        if found.map(f32::to_bits) != bits {
            differ.push(format!("{name}: {found:?} {:#x?}", found.map(f32::to_bits)));
        }
    }
    assert!(differ.is_empty(), "baselines changed: {differ:#?}");
}

/// `bytes` with the big-endian `u16` at `offset` in table `tag` set to `value`.
fn with_u16(bytes: &[u8], tag: &[u8; 4], offset: usize, value: u16) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let tables = usize::from(u16::from_be_bytes([out[4], out[5]]));
    let rec = (0..tables)
        .map(|t| 12 + 16 * t)
        .find(|&rec| &out[rec..rec + 4] == tag)
        .expect("the table");
    let at = u32::from_be_bytes([out[rec + 8], out[rec + 9], out[rec + 10], out[rec + 11]]);
    let at = at as usize + offset;
    out[at..at + 2].copy_from_slice(&value.to_be_bytes());
    out
}

fn with_table_replaced(bytes: &[u8], tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut kept = tables(bytes);
    kept.retain(|(name, _)| name != tag);
    kept.push((*tag, data.to_vec()));
    font_of(kept)
}

fn table_of(bytes: &[u8], tag: &[u8; 4]) -> Vec<u8> {
    let found = tables(bytes).into_iter().find(|(name, _)| name == tag);
    found.expect("the table").1
}

/// Each expected value is (ascender, descender, units per em).
#[test]
fn vertical_metrics_follow_the_hhea_then_os2_rule() {
    use crate::test_support::latin_bytes;
    // OS/2: version 0, fsSelection 62, sTypoAscender 68, sTypoDescender 70, usWinAscent 74,
    // usWinDescent 76. hhea: ascender 4, descender 6. The fixture's OS/2 is version 1, 86 bytes.
    // Versions 2 to 4 have 96.
    let base = latin_bytes();
    let typo = |b: &[u8], ascender: i16, descender: i16| {
        let b = with_u16(b, b"OS/2", 68, ascender as u16);
        with_u16(&b, b"OS/2", 70, descender as u16)
    };
    let os2_of_version = |version: u16, flags: u16| {
        let mut os2 = table_of(&base, b"OS/2");
        os2.resize(96, 0);
        os2[0..2].copy_from_slice(&version.to_be_bytes());
        os2[62..64].copy_from_slice(&flags.to_be_bytes());
        typo(&with_table_replaced(&base, b"OS/2", &os2), 900, -300)
    };
    let no_hhea = |b: &[u8]| with_u16(&with_u16(b, b"hhea", 4, 0), b"hhea", 6, 0);
    let win = |b: &[u8], descent: u16| {
        let b = with_u16(&typo(b, 0, 0), b"OS/2", 74, 1100);
        with_u16(&b, b"OS/2", 76, descent)
    };
    let cases = [
        ("as shipped", base.clone(), (1075, -320)),
        (
            "typographic, version 4",
            os2_of_version(4, 0x0080),
            (900, -300),
        ),
        (
            "typographic flag, version 3",
            os2_of_version(3, 0x0080),
            (1075, -320),
        ),
        (
            "version 6, unknown",
            os2_of_version(6, 0x0080),
            (1075, -320),
        ),
        (
            "version 4 in 86 bytes",
            with_u16(
                &typo(&with_u16(&base, b"OS/2", 62, 0x0080), 900, -300),
                b"OS/2",
                0,
                4,
            ),
            (1075, -320),
        ),
        ("hhea zero", no_hhea(&typo(&base, 800, -200)), (800, -200)),
        (
            "hhea and typographic zero",
            win(&no_hhea(&base), 250),
            (1100, -250),
        ),
    ];
    let mut seen = std::collections::HashSet::new();
    for (what, bytes, (ascender, descender)) in cases {
        let font = Font::from_bytes(bytes, 0).expect("font");
        let want = Some((ascender, descender, 1000));
        assert_eq!(font.call(vertical_metrics).flatten(), want, "{what}");
        seen.insert(want);
    }
    assert_eq!(seen.len(), 4, "the cases reach four rules: {seen:?}");
    // A Windows descent of 0x8000 is -32,768 as an `i16`, whose negation wraps.
    let font = Font::from_bytes(win(&no_hhea(&base), 0x8000), 0).expect("font");
    assert_eq!(
        font.call(vertical_metrics).flatten(),
        Some((1100, i16::MIN, 1000))
    );
}

/// The slots that `retain` leaves keep bitwise copies of the entries.
#[test]
fn retain_wiping_zeroes_the_room_it_leaves() {
    let mut v: Vec<[u8; 32]> = Vec::with_capacity(8);
    v.extend((0..8u8).map(|i| [i + 1; 32]));
    let (lists, bytes) = list_wipes();
    retain_wiping(&mut v, |e| e[0] % 2 == 0);
    assert_eq!(v.len(), 4);
    let (after, wiped) = list_wipes();
    assert_eq!((after - lists, wiped - bytes), (1, 4 * 32));
    retain_wiping(&mut v, |_| true);
    assert_eq!(list_wipes().0, after, "nothing removed, nothing wiped");
}

#[test]
fn growing_entries_wipes_the_block_they_leave() {
    let mut v: Vec<[u8; 32]> = Vec::with_capacity(4);
    v.extend((0..4u8).map(|i| [i + 1; 32]));
    let (lists, bytes) = list_wipes();
    reserve_entries(&mut v, 1);
    let (after, wiped) = list_wipes();
    assert_eq!((after - lists, wiped - bytes), (1, 4 * 32));
    assert!(v.capacity() >= 8);
    assert!(v.iter().enumerate().all(|(i, e)| *e == [i as u8 + 1; 32]));
}

/// The fifth size outgrows the bucket's first block of four.
#[test]
fn a_fifth_size_of_a_text_wipes_the_bucket_it_leaves() {
    let mut painter = TextPainter::new(font());
    let mut wipes = Vec::new();
    for px in [10.0, 11.0, 12.0, 13.0, 14.0] {
        let before = list_wipes().0;
        painter.layout("one text at many sizes", &TextStyle::new(px), None);
        wipes.push(list_wipes().0 - before);
    }
    assert_eq!(wipes, [0, 0, 0, 0, 1]);
}
