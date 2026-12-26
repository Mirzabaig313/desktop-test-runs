use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::Scene;
use framebind_render::testing;
use zeno::PathData;

use super::*;
use crate::atlas::{AtlasUpload, wiped_by};
use crate::layout::TextPainter;
use crate::test_support::font;

const INK: Rgba = Rgba(20, 30, 40, 255);

/// A filled 16 × 16 square at (4, 4) in a 24 box.
const SQUARE: IconData = IconData {
    name: "square",
    view_box: 24.0,
    paths: &["M4 4h16v16H4z"],
    stroke: None,
};

/// A horizontal line across the middle of a 24 box, stroked 2 wide.
const BAR: IconData = IconData {
    name: "bar",
    view_box: 24.0,
    paths: &["M4 12H20"],
    stroke: Some(2.0),
};

/// A `side` px square at `(x, y)`.
fn at(x: f32, y: f32, side: f32) -> Rect {
    Rect {
        x,
        y,
        w: side,
        h: side,
    }
}

fn painter() -> TextPainter {
    TextPainter::new(font())
}

/// The coverage of `icon` at `px` (drawn by `rasterise` directly), as rows.
fn mask(icon: &IconData, px: u32) -> Vec<u8> {
    let bmp = rasterise(icon, px, &mut FillGrid::default(), &Work::unbounded()).expect("draws");
    assert_eq!((bmp.w, bmp.h), (px, px));
    bmp.data
}

/// The one region queued for the atlas since the last take, as (w, h, data).
fn region(p: &mut TextPainter) -> (u32, u32, Vec<u8>) {
    let regions: Vec<(u32, u32, Vec<u8>)> = p
        .atlas_mut()
        .take_uploads()
        .into_iter()
        .filter_map(|u| match u {
            AtlasUpload::Region { w, h, data, .. } => Some((w, h, data)),
            _ => None,
        })
        .collect();
    assert_eq!(regions.len(), 1, "one region");
    regions.into_iter().next().expect("one")
}

#[test]
fn an_icon_is_rasterised_once_per_size() {
    let mut p = painter();
    drop(p.atlas_mut().take_uploads());
    let mut scene = Scene::default();
    assert_eq!(
        p.draw_icon(&mut scene, &SQUARE, at(10.0, 20.0, 24.0), INK),
        None
    );
    assert_eq!(p.icon_rasters(), 1);
    let (w, h, data) = region(&mut p);
    assert_eq!((w, h), (24, 24), "one 24 px mask");
    assert!(data.iter().any(|&c| c > 0));
    // The second request hits the atlas: no raster, no upload, the same quad.
    let mut again = Scene::default();
    assert_eq!(
        p.draw_icon(&mut again, &SQUARE, at(10.0, 20.0, 24.0), INK),
        None
    );
    assert_eq!(p.icon_rasters(), 1, "from the atlas");
    assert!(
        p.atlas_mut().take_uploads().is_empty(),
        "nothing new to upload"
    );
    let (first, second) = (
        testing::instances(&scene).glyphs,
        testing::instances(&again).glyphs,
    );
    assert_eq!(first.len(), 1, "one mask quad");
    assert_eq!(first[0].bounds, second[0].bounds);
    assert_eq!(first[0].uv, second[0].uv);
    assert_eq!(first[0].bounds, [10.0, 20.0, 24.0, 24.0]);
    // Another size is another mask; the same size elsewhere is not.
    p.draw_icon(&mut again, &SQUARE, at(100.0, 0.0, 24.0), INK);
    assert_eq!(p.icon_rasters(), 1);
    p.draw_icon(&mut again, &SQUARE, at(0.0, 0.0, 32.0), INK);
    assert_eq!(p.icon_rasters(), 2, "a new size");
    assert_eq!(p.atlas().len(), 2);
}

#[test]
fn stroked_and_filled_outlines_give_coverage_where_expected() {
    // The filled square: full inside, empty outside, at scale 1 and 2.
    let m = mask(&SQUARE, 24);
    let px = |m: &[u8], side: usize, x: usize, y: usize| m[y * side + x];
    assert_eq!(px(&m, 24, 12, 12), 255);
    assert_eq!(px(&m, 24, 4, 4), 255, "the corner pixel inside");
    assert_eq!(px(&m, 24, 1, 1), 0);
    assert_eq!(px(&m, 24, 3, 12), 0, "just left of it");
    assert_eq!(px(&m, 24, 20, 12), 0, "just right of it");
    let m = mask(&SQUARE, 48);
    assert_eq!((px(&m, 48, 24, 24), px(&m, 48, 7, 24)), (255, 0));
    // The stroked line, 2 wide at scale 1 (24 px for a 24 box): it covers exactly the two
    // pixel rows either side of y = 12, fully, and nothing above or below.
    let m = mask(&BAR, 24);
    let column: Vec<u8> = (0..24).map(|y| px(&m, 24, 12, y)).collect();
    let mut expected = vec![0u8; 24];
    expected[11] = 255;
    expected[12] = 255;
    assert_eq!(column, expected);
    // Round caps reach one unit past each end: a quarter disc in the pixel before it.
    assert!(px(&m, 24, 3, 11) > 128, "the cap at the start");
    assert_eq!(px(&m, 24, 2, 11), 0, "and no further");
    // Two filled paths lay over each other: the overlap is fully covered, not cancelled.
    const CROSS: IconData = IconData {
        name: "cross",
        view_box: 24.0,
        // Wound opposite ways: one non-zero fill of both would leave the overlap empty.
        paths: &["M10 2h4v20h-4z", "M2 10v4h20v-4z"],
        stroke: None,
    };
    let m = mask(&CROSS, 24);
    assert_eq!(px(&m, 24, 12, 12), 255, "the overlap");
    assert_eq!((px(&m, 24, 12, 3), px(&m, 24, 3, 12)), (255, 255));
    assert_eq!(px(&m, 24, 3, 3), 0);
}

#[test]
fn sizes_snap_to_2_px() {
    assert_eq!(icon_px(24.0), Some(24));
    assert_eq!(icon_px(23.0), Some(24), "odd sizes go up");
    assert_eq!(icon_px(23.4), Some(24), "rounded first");
    assert_eq!(icon_px(24.4), Some(24));
    assert_eq!(icon_px(24.6), Some(26));
    assert_eq!(icon_px(0.6), Some(2));
    for nothing in [0.4, 0.0, -3.0, f32::NAN, f32::INFINITY] {
        assert_eq!(icon_px(nothing), None, "{nothing}");
    }
    assert_eq!(icon_px(1e30), Some(65_536), "held far past any atlas");
    // An animated size from 20 to 30 px makes one entry per even size, and each quad is
    // the mask's own size, centred in the box asked for.
    let mut p = painter();
    let mut scene = Scene::default();
    for tenth in 200..=300 {
        let side = tenth as f32 / 10.0;
        p.draw_icon(&mut scene, &SQUARE, at(0.0, 0.0, side), INK);
    }
    assert_eq!(p.icon_rasters(), 6, "20, 22, 24, 26, 28, 30");
    assert_eq!(p.atlas().len(), 6);
    let mut scene = Scene::default();
    p.draw_icon(&mut scene, &SQUARE, at(10.0, 10.0, 23.0), INK);
    let glyphs = testing::instances(&scene).glyphs;
    assert_eq!(
        glyphs[0].bounds,
        [10.0, 10.0, 24.0, 24.0],
        "24 px, from 23 px"
    );
    // A box that is not square: the icon is as big as its short side, centred.
    let mut scene = Scene::default();
    let wide = Rect {
        x: 0.0,
        y: 0.0,
        w: 40.0,
        h: 20.0,
    };
    p.draw_icon(&mut scene, &SQUARE, wide, INK);
    assert_eq!(
        testing::instances(&scene).glyphs[0].bounds,
        [10.0, 0.0, 20.0, 20.0]
    );
}

#[test]
fn an_oversized_icon_is_refused_with_a_warning() {
    // A 128 px atlas at its largest: icons up to 32 px (a quarter of it) are drawn.
    let mut p = TextPainter::with_atlas(font(), 64, 128);
    drop(p.atlas_mut().take_uploads());
    let mut scene = Scene::default();
    let big = at(0.0, 0.0, 34.0);
    assert_eq!(
        p.draw_icon(&mut scene, &SQUARE, big, INK),
        Some(IconProblem::TooBig)
    );
    assert_eq!(IconProblem::TooBig.kind(), "IconTooBig");
    assert_eq!(p.icon_rasters(), 0, "refused before any mask is made");
    // Reported once: the next frames draw nothing and say nothing.
    for _ in 0..3 {
        p.atlas_mut().begin_frame();
        assert_eq!(p.draw_icon(&mut scene, &SQUARE, big, INK), None);
    }
    assert_eq!(testing::instances(&scene).glyphs.len(), 0, "nothing drawn");
    assert!(p.atlas_mut().take_uploads().is_empty(), "nothing packed");
    assert_eq!(p.atlas().size(), 64, "nor grown for it");
    // A quarter of the atlas is fine.
    assert_eq!(
        p.draw_icon(&mut scene, &SQUARE, at(0.0, 0.0, 32.0), INK),
        None
    );
    assert_eq!(testing::instances(&scene).glyphs.len(), 1);
}

#[test]
fn a_malformed_path_draws_nothing_and_warns() {
    let bad = |paths: &'static [&'static str], view_box: f32, stroke: Option<f32>| IconData {
        name: "bad",
        view_box,
        paths,
        stroke,
    };
    let cases = [
        bad(&["M4 4 L"], 24.0, None),
        bad(&["M4 4 Q"], 24.0, Some(2.0)),
        bad(&["hello"], 24.0, None),
        bad(&["M4 4h16", "M4 4 X 5"], 24.0, Some(2.0)),
        bad(&["L4 4 20 20"], 24.0, Some(2.0)),
        bad(&["M4 4e5 5"], 24.0, None),
        bad(&["M99999999 4h1"], 24.0, Some(2.0)),
        bad(&["M4 4h-99999"], 24.0, Some(2.0)),
        bad(&["M4 4a1 1 0 1 1"], 24.0, Some(2.0)),
        bad(&["M4 4h16v16H4z"], f32::NAN, None),
        bad(&["M4 4h16v16H4z"], 0.0, None),
        bad(&["M4 4h16v16H4z"], -24.0, None),
        bad(&["M4 4h16"], 24.0, Some(-2.0)),
        bad(&["M4 4h16"], 24.0, Some(f32::INFINITY)),
        bad(&["M4 4h16"], 24.0, Some(30.0)),
    ];
    assert_eq!(IconProblem::Malformed.kind(), "IconMalformed");
    for icon in &cases {
        let mut p = painter();
        drop(p.atlas_mut().take_uploads());
        let mut scene = Scene::default();
        assert_eq!(
            p.draw_icon(&mut scene, icon, at(0.0, 0.0, 24.0), INK),
            Some(IconProblem::Malformed),
            "{:?}",
            icon.paths
        );
        // Once: then it is known malformed, and not parsed again.
        assert_eq!(p.draw_icon(&mut scene, icon, at(0.0, 0.0, 24.0), INK), None);
        assert_eq!(
            testing::instances(&scene).glyphs.len(),
            0,
            "{:?}",
            icon.paths
        );
        assert!(p.atlas_mut().take_uploads().is_empty());
    }
    // Empty path data is not malformed: it draws nothing, quietly.
    let mut p = painter();
    let mut scene = Scene::default();
    let empty = bad(&[""], 24.0, Some(2.0));
    assert_eq!(
        p.draw_icon(&mut scene, &empty, at(0.0, 0.0, 24.0), INK),
        None
    );
    assert_eq!(testing::instances(&scene).glyphs.len(), 0);
}

#[test]
fn the_path_parser_reads_svg_path_data() {
    let parse = |s: &str| {
        let mut out = Vec::new();
        parse_path(s, MAX_ICON_COMMANDS, &mut out).map(|()| out)
    };
    // Where zeno's own parser reads the whole string, the two agree.
    for s in [
        "",
        "  ",
        "M1 2",
        "m1,2 3,4z",
        "M12 8h.01",
        "M-1-2L+3.5.5",
        "M4 4h16v16H4zM6 6h2",
        "M1 1C2 2 3 3 4 4S5 5 6 6Q7 7 8 8T9 9",
        "m1 1c1 1 2 2 3 3s1 1 2 2q1 1 2 2t1 1",
    ] {
        assert!(zeno::validate_svg(s).is_ok(), "{s:?}");
        let zeno: Vec<Command> = s.commands().collect();
        assert_eq!(parse(s), Some(zeno), "{s:?}");
    }
    // Arcs: zeno's parser splits them into cubics with a slightly wrong pi (3.141579),
    // so it may use one segment more; both end where the arc does.
    for s in ["M2.062 12.348a1 1 0 0 1 0-.696", "M0 0a1 1 0 011 1"] {
        let ours = parse(s).expect("parses");
        let zeno: Vec<Command> = s.commands().collect();
        match (ours.last(), zeno.last()) {
            (Some(Command::CurveTo(_, _, a)), Some(Command::CurveTo(_, _, b))) => {
                assert!((*a - *b).length() < 1e-4, "{s:?}: {a:?} {b:?}");
            }
            other => panic!("{s:?}: {other:?}"),
        }
    }
    // Repeated arc groups, as Lucide writes them, which zeno's parser fails on: the same
    // as the arcs written one by one.
    assert_eq!(
        parse("M2 12a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0"),
        parse("M2 12a1 1 0 0 1 0-.696a10.75 10.75 0 0 1 19.876 0"),
    );
    assert!(zeno::validate_svg("M2 12a1 1 0 0 1 0-1 2 2 0 0 1 3 3").is_err());
    // Exponents, and a zero radius (a line).
    assert_eq!(parse("M1e1 2E-1"), parse("M10 .2"));
    assert_eq!(parse("M0 0a0 5 0 0 1 4 4"), parse("M0 0L4 4"));
    for bad in [
        "L1 2",
        "M1",
        "M1 2 L",
        "M1 2 C1 2 3",
        "M1 2 Z 3",
        "M0 0a1 1 0 2 1 1 1",
        "M1e 2",
        "M. 2",
        "M1 2 #",
        "M1 2 X 3",
        "hello",
    ] {
        assert_eq!(parse(bad), None, "{bad:?}");
    }
}

#[test]
fn an_arc_takes_its_size_and_sweep_from_its_flags() {
    let arc = |size, sweep| {
        let mut out = Vec::new();
        out.move_to(Vector::ZERO);
        let end = Vector::new(4.0, 4.0);
        out.arc_to(4.0, 4.0, Angle::from_degrees(0.0), size, sweep, end);
        out
    };
    let cases = [
        ("0 0", ArcSize::Small, ArcSweep::Negative),
        ("0 1", ArcSize::Small, ArcSweep::Positive),
        ("1 0", ArcSize::Large, ArcSweep::Negative),
        ("1 1", ArcSize::Large, ArcSweep::Positive),
    ];
    let mut seen: Vec<Vec<Command>> = Vec::new();
    for (flags, size, sweep) in cases {
        let mut out = Vec::new();
        let path = format!("M0 0A4 4 0 {flags} 4 4");
        parse_path(&path, MAX_ICON_COMMANDS, &mut out).expect("parses");
        assert_eq!(out, arc(size, sweep), "{flags}");
        // The four arcs differ, so a flag read the wrong way gives another curve.
        assert!(!seen.contains(&out), "{flags}");
        seen.push(out);
    }
}

#[test]
fn a_command_after_a_close_starts_at_the_subpath_start() {
    let mut out = Vec::new();
    parse_path("M2 2h4zl2 2", MAX_ICON_COMMANDS, &mut out).expect("parses");
    let p = |x, y| Vector::new(x, y);
    assert_eq!(
        out,
        [
            Command::MoveTo(p(2.0, 2.0)),
            Command::LineTo(p(6.0, 2.0)),
            Command::Close,
            Command::MoveTo(p(2.0, 2.0)),
            Command::LineTo(p(4.0, 4.0)),
        ]
    );
    // Drawn: the segment after the close goes down from (4, 4) to (4, 12).
    let after = IconData {
        name: "after",
        view_box: 24.0,
        paths: &["M4 4h8Zl0 8"],
        stroke: Some(2.0),
    };
    let m = mask(&after, 24);
    assert_eq!((m[8 * 24 + 3], m[8 * 24 + 4]), (255, 255), "the line down");
    assert_eq!(m[8 * 24 + 8], 0, "nothing beside it");
}

#[test]
fn a_hostile_path_stays_linear_or_is_refused() {
    // A close then an arc, over and over: each arc starts at a written move, so finding
    // its start point never walks back over the closes before it.
    let chain = |n: usize| {
        let mut s = String::from("M0 0");
        for _ in 0..n {
            s.push_str("zA1 1 0 0 1 1 1");
        }
        s
    };
    let mut out = Vec::new();
    parse_path(&chain(500), MAX_ICON_COMMANDS, &mut out).expect("parses");
    for pair in out.windows(2) {
        if pair[0] == Command::Close {
            assert!(matches!(pair[1], Command::MoveTo(_)), "{pair:?}");
        }
    }
    // Past the command cap: malformed, before more is read.
    let mut out = Vec::new();
    assert_eq!(parse_path(&chain(5_000), MAX_ICON_COMMANDS, &mut out), None);
    assert!(
        out.len() <= MAX_ICON_COMMANDS + 8,
        "stopped at the cap: {}",
        out.len()
    );
    let long: &'static str = String::leak(chain(5_000));
    let many = IconData {
        name: "many",
        view_box: 24.0,
        paths: Vec::leak(vec![long]),
        stroke: Some(2.0),
    };
    assert!(matches!(
        rasterise(&many, 24, &mut FillGrid::default(), &Work::unbounded()),
        Err(IconProblem::Malformed)
    ));
    // Past the byte cap, across paths: malformed before anything is parsed.
    let half: &'static str = String::leak(format!("M0 0{}", " ".repeat(MAX_ICON_PATH_BYTES / 2)));
    let wide = IconData {
        name: "wide",
        view_box: 24.0,
        paths: Vec::leak(vec![half, half, half]),
        stroke: Some(2.0),
    };
    assert!(matches!(
        rasterise(&wide, 24, &mut FillGrid::default(), &Work::unbounded()),
        Err(IconProblem::Malformed)
    ));
    let two = IconData {
        paths: Vec::leak(vec![half]),
        ..wide
    };
    assert!(
        rasterise(&two, 24, &mut FillGrid::default(), &Work::unbounded()).is_ok(),
        "under the cap"
    );
}

#[test]
fn closes_count_towards_the_command_cap() {
    // Nothing but closes: few bytes, many commands. The cap holds for them too.
    let closes = format!("M0 0{}", "z".repeat(5_000));
    let mut out = Vec::new();
    assert_eq!(parse_path(&closes, MAX_ICON_COMMANDS, &mut out), None);
    assert!(
        out.len() <= MAX_ICON_COMMANDS + 8,
        "stopped at the cap: {}",
        out.len()
    );
    // Such a path followed by another one: malformed, never an arithmetic overflow.
    let first: &'static str = String::leak(closes);
    let after = IconData {
        name: "closes",
        view_box: 24.0,
        paths: Vec::leak(vec![first, "M2 2h4"]),
        stroke: Some(2.0),
    };
    assert!(matches!(
        rasterise(&after, 24, &mut FillGrid::default(), &Work::unbounded()),
        Err(IconProblem::Malformed)
    ));
    // Exactly at the cap is fine: a move, then closes up to it.
    let at_cap = format!("M0 0{}", "z".repeat(MAX_ICON_COMMANDS - 1));
    let mut out = Vec::new();
    assert!(parse_path(&at_cap, MAX_ICON_COMMANDS, &mut out).is_some());
    assert_eq!(out.len(), MAX_ICON_COMMANDS);
}

#[test]
fn one_problem_report_per_icon_at_any_size() {
    // A malformed icon whose size animates: parsed once, reported once, nothing kept.
    let bad = IconData {
        name: "bad",
        view_box: 24.0,
        paths: &["M4 4 L"],
        stroke: Some(2.0),
    };
    let mut p = painter();
    let mut scene = Scene::default();
    let mut reported = Vec::new();
    for tenth in 160..=320 {
        let side = tenth as f32 / 10.0;
        reported.extend(p.draw_icon(&mut scene, &bad, at(0.0, 0.0, side), INK));
    }
    assert_eq!(reported, [IconProblem::Malformed]);
    assert_eq!(p.icon_rasters(), 1, "parsed once");
    assert!(p.atlas().is_empty(), "no blank entries");
    // An oversized one: reported once over every size too big, and still drawn small.
    let mut p = TextPainter::with_atlas(font(), 64, 128);
    let mut reported = Vec::new();
    for side in 33..=80 {
        reported.extend(p.draw_icon(&mut scene, &SQUARE, at(0.0, 0.0, side as f32), INK));
    }
    assert_eq!(reported, [IconProblem::TooBig]);
    assert!(p.atlas().is_empty() && p.icon_rasters() == 0);
    let mut small = Scene::default();
    assert_eq!(
        p.draw_icon(&mut small, &SQUARE, at(0.0, 0.0, 24.0), INK),
        None
    );
    assert_eq!(testing::instances(&small).glyphs.len(), 1);
}

#[test]
fn icon_pixels_are_wiped_on_eviction() {
    // Nine 16 px masks (17 px cells with their gap) fill a 64 px atlas; at its largest
    // already, so a tenth after they went stale evicts them and repacks: the old pixels
    // are wiped.
    const LINES: [&[&str]; 10] = [
        &["M2 2h4"],
        &["M2 3h4"],
        &["M2 4h4"],
        &["M2 5h4"],
        &["M2 6h4"],
        &["M2 7h4"],
        &["M2 8h4"],
        &["M2 9h4"],
        &["M2 10h4"],
        &["M2 11h4"],
    ];
    let icon = |i: usize| IconData {
        name: "line",
        view_box: 16.0,
        paths: LINES[i],
        stroke: Some(2.0),
    };
    let mut p = TextPainter::with_atlas(font(), 64, 64);
    p.atlas_mut().begin_frame();
    let mut scene = Scene::default();
    for i in 0..9 {
        assert_eq!(
            p.draw_icon(&mut scene, &icon(i), at(0.0, 0.0, 16.0), INK),
            None
        );
    }
    assert_eq!(testing::instances(&scene).glyphs.len(), 9, "all nine fit");
    drop(p.atlas_mut().take_uploads());
    for _ in 0..3 {
        p.atlas_mut().begin_frame();
    }
    let wiped = wiped_by(|| {
        p.draw_icon(&mut scene, &icon(9), at(0.0, 0.0, 16.0), INK);
    });
    assert_eq!(wiped, 0, "the new pixels are written over the old ones");
    assert_eq!(p.atlas().len(), 1, "the stale icons are gone");
    // Clearing the glyphs (memory pressure, lock) wipes icons too.
    drop(p.atlas_mut().take_uploads());
    // The masks, and the grid the icons are filled in: 64 tiles of 512 bytes, and no block for
    // masks this small.
    let grid = 64 * 512;
    assert_eq!(wiped_by(|| p.clear_glyphs()), 64 * 64 + grid);
    assert!(p.atlas().is_empty());
}

#[test]
fn icons_are_told_apart_by_content_not_name() {
    // Two crates' "check": the same name, different outlines.
    let ours = IconData {
        name: "check",
        ..SQUARE
    };
    let theirs = IconData {
        name: "check",
        ..BAR
    };
    // The same content under another address and name: one id, one atlas entry.
    let copy = IconData {
        name: "copy",
        paths: Vec::leak(SQUARE.paths.to_vec()),
        ..SQUARE
    };
    assert_ne!(copy.paths.as_ptr(), SQUARE.paths.as_ptr());
    let mut ids = IconIds::default();
    let a = ids.id(&ours).expect("id");
    assert_ne!(Some(a), ids.id(&theirs), "different outlines");
    assert_eq!(Some(a), ids.id(&copy), "the same outlines");
    assert_eq!(Some(a), ids.id(&SQUARE));
    // A different stroke or view box is a different icon.
    assert_ne!(
        Some(a),
        ids.id(&IconData {
            view_box: 12.0,
            ..SQUARE
        })
    );
    let stroked = IconData {
        stroke: Some(1.0),
        ..SQUARE
    };
    assert_ne!(Some(a), ids.id(&stroked));
    // Drawn: two masks for the two "check"s, none more for the copy.
    let mut p = painter();
    let mut scene = Scene::default();
    for icon in [&ours, &theirs, &copy] {
        p.draw_icon(&mut scene, icon, at(0.0, 0.0, 24.0), INK);
    }
    assert_eq!(p.icon_rasters(), 2);
    let glyphs = testing::instances(&scene).glyphs;
    assert_ne!(glyphs[0].uv, glyphs[1].uv);
    assert_eq!(glyphs[0].uv, glyphs[2].uv);
}

#[test]
fn icon_ids_stay_bounded_and_are_never_reused() {
    let mut ids = IconIds::default();
    let mut seen = std::collections::HashSet::new();
    for i in 0..(MAX_ICONS + 10) {
        let icon = IconData {
            view_box: 1.0 + i as f32,
            ..SQUARE
        };
        assert!(seen.insert(ids.id(&icon).expect("id")), "a fresh id");
        assert!(ids.by_content.len() <= MAX_ICONS && ids.by_address.len() <= MAX_ICONS);
    }
    ids.next = u32::MAX;
    assert_eq!(
        ids.id(&IconData {
            view_box: 0.5,
            ..SQUARE
        }),
        None,
        "out of ids"
    );
}

#[test]
fn scale_one_is_draw_icon_exactly() {
    let mut p = painter();
    let (mut plain, mut scaled) = (Scene::default(), Scene::default());
    p.draw_icon(&mut plain, &SQUARE, at(10.3, 20.6, 24.0), INK);
    p.draw_icon_scaled(&mut scaled, &SQUARE, at(10.3, 20.6, 24.0), 1.0, INK);
    let (a, b) = (
        testing::instances(&plain).glyphs,
        testing::instances(&scaled).glyphs,
    );
    assert_eq!(a.len(), 1);
    assert_eq!((a[0].bounds, a[0].uv), (b[0].bounds, b[0].uv));
    // Today's literal values: placed on whole pixels, the mask's own size, the atlas's first
    // entry (one pixel in from the corner, behind the empty gutter).
    assert_eq!(a[0].bounds, [10.0, 21.0, 24.0, 24.0]);
    assert_eq!(a[0].uv, [1.0, 1.0, 24.0, 24.0]);
}

#[test]
fn a_scaled_icon_scales_its_quad_only() {
    let mut p = painter();
    let mut whole = Scene::default();
    p.draw_icon(&mut whole, &SQUARE, at(0.0, 0.0, 24.0), INK);
    let rasters = p.icon_rasters();
    // The 24 px icon drawn at 0.5 about its own centre sits in a 12 px box.
    let mut half = Scene::default();
    let drawn = at(30.0, 40.0, 12.0);
    assert_eq!(
        p.draw_icon_scaled(&mut half, &SQUARE, drawn, 0.5, INK),
        None
    );
    assert_eq!(p.icon_rasters(), rasters, "the same mask");
    let (w, h) = (
        testing::instances(&whole).glyphs[0],
        testing::instances(&half).glyphs[0],
    );
    assert_eq!(h.uv, w.uv, "the mask is sampled whole");
    assert_eq!(h.bounds, [30.0, 40.0, 12.0, 12.0]);
}

#[test]
fn an_animated_icon_scale_makes_one_mask() {
    let mut p = painter();
    let mut scene = Scene::default();
    for step in 0..=10 {
        let scale = 0.9 + 0.01 * step as f32;
        let side = 24.0 * scale;
        p.draw_icon_scaled(&mut scene, &SQUARE, at(5.0, 5.0, side), scale, INK);
    }
    assert_eq!(p.icon_rasters(), 1);
}

#[test]
fn an_icon_is_not_drawn_at_a_bad_scale() {
    let mut p = painter();
    for scale in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
        let mut scene = Scene::default();
        let drawn = p.draw_icon_scaled(&mut scene, &SQUARE, at(0.0, 0.0, 24.0), scale, INK);
        assert_eq!(drawn, None);
        assert!(testing::instances(&scene).glyphs.is_empty(), "{scale}");
    }
}

#[test]
fn a_mask_holds_across_a_boundary_side() {
    // 20 dp at 2.625 px/dp is 52.5 px, and 22 dp at 2.75 is 60.5: halfway between two even mask
    // sides, where a side that is off by one ulp after the division by the scale would pick
    // the other mask.
    for (dp, density) in [(20.0_f32, 2.625_f32), (22.0, 2.75)] {
        let mut p = painter();
        let mut scene = Scene::default();
        for step in 0..100 {
            let scale = 0.9 + 0.001 * step as f32;
            let side = dp * (density * scale);
            p.draw_icon_scaled(&mut scene, &SQUARE, at(0.0, 0.0, side), scale, INK);
        }
        assert_eq!(p.icon_rasters(), 1, "{dp} dp at {density} px/dp");
    }
}
