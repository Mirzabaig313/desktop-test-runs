//! The bundled icons: each one draws, and `icons/mod.rs` is what `scripts/gen-icons.ts` makes of
//! the sources.

use framebind_core::testing;
use std::path::Path;

use framebind_core::{IconData, Rgba, Scene, TextPainter};
use framebind_render::geometry::Rect;
use framebind_text::{AtlasUpload, Font};

use super::*;

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

/// This file's generated neighbour, as compiled.
const ICONS_RS: &str = include_str!("mod.rs");

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// `icon` drawn at `px` × `px`: its coverage, row by row, from the region it queued.
fn coverage(p: &mut TextPainter, icon: &IconData, px: u32) -> Vec<u8> {
    drop(p.atlas_mut().take_uploads());
    let mut scene = Scene::default();
    let side = px as f32;
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: side,
        h: side,
    };
    let problem = p.draw_icon(&mut scene, icon, rect, Rgba(0, 0, 0, 255));
    assert_eq!(problem, None, "{}", icon.name);
    let glyphs = testing::instances(&scene).glyphs;
    assert_eq!(glyphs.len(), 1, "{}: one mask quad", icon.name);
    assert_eq!(glyphs[0].bounds, [0.0, 0.0, side, side], "{}", icon.name);
    let regions: Vec<Vec<u8>> = p
        .atlas_mut()
        .take_uploads()
        .into_iter()
        .filter_map(|u| match u {
            AtlasUpload::Region { w, h, data, .. } if (w, h) == (px, px) => Some(data),
            _ => None,
        })
        .collect();
    assert_eq!(regions.len(), 1, "{}: one {px} px mask", icon.name);
    regions.into_iter().next().expect("one")
}

#[test]
fn every_bundled_icon_parses_and_has_coverage() {
    let mut p = painter();
    let mut names = Vec::new();
    for icon in ALL {
        assert_eq!(
            (icon.view_box, icon.stroke),
            (24.0, Some(2.0)),
            "{}",
            icon.name
        );
        let mask = coverage(&mut p, icon, 24);
        // Outlines 2 px wide: some of the square, never all of it.
        let covered = mask.iter().filter(|&&c| c > 0).count();
        assert!(
            (24 * 24 / 20..24 * 24 * 3 / 4).contains(&covered),
            "{}: {covered} of 576 px covered",
            icon.name
        );
        names.push(icon.name);
    }
    assert_eq!(ALL.len(), 53);
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "each once");
    assert_eq!(p.take_uploads().len(), 0, "every region taken");
}

/// The icons the gallery redesign's mock-ups use (plan task 3, M14), each reachable by its constant.
#[test]
fn redesign_icons_are_bundled_under_their_lucide_names() {
    let icons = [
        (&HOUSE, "house"),
        (&LAYOUT_GRID, "layout-grid"),
        (&TEXT_CURSOR_INPUT, "text-cursor-input"),
        (&FLASK_CONICAL, "flask-conical"),
        (&LIST, "list"),
        (&HAND, "hand"),
        (&AUDIO_WAVEFORM, "audio-waveform"),
        (&TYPE, "type"),
        (&PLUG, "plug"),
        (&SLIDERS_HORIZONTAL, "sliders-horizontal"),
        (&LAYERS, "layers"),
        (&PANEL_LEFT, "panel-left"),
    ];
    for (icon, name) in icons {
        assert_eq!(icon.name, name);
        assert!(ALL.iter().any(|i| i.name == name), "{name} is in ALL");
    }
}

#[test]
fn shapes_convert_to_the_outlines_they_draw() {
    let mut p = painter();
    let at = |m: &[u8], x: usize, y: usize| m[y * 24 + x];
    // `ellipsis`: three circles of radius 1, stroked 2 wide, are discs of radius 2 at
    // (5, 12), (12, 12) and (19, 12).
    let m = coverage(&mut p, &ELLIPSIS, 24);
    for x in [4, 11, 18] {
        assert_eq!(at(&m, x, 11), 255, "inside the dot at {}", x + 1);
    }
    assert_eq!(at(&m, 8, 11), 0, "between the dots");
    assert_eq!(at(&m, 11, 7), 0, "above them");
    // `lock`: a rect from (3, 11) to (21, 22) with corners rounded by 2. Its bottom edge
    // covers the pixel rows 21 and 22 fully; its outer corner pixel only a sliver, where a
    // square corner would cover it all.
    let m = coverage(&mut p, &LOCK, 24);
    assert_eq!((at(&m, 12, 21), at(&m, 12, 22)), (255, 255));
    assert_eq!(at(&m, 12, 23), 0);
    assert!(at(&m, 2, 22) < 64, "rounded: {}", at(&m, 2, 22));
    // `circle-exclamation-point`'s lines: the mark from (12, 8) to (12, 12), its dot at 16.
    let m = coverage(&mut p, &CIRCLE_EXCLAMATION_POINT, 24);
    assert_eq!((at(&m, 11, 9), at(&m, 12, 10)), (255, 255));
    assert_eq!(at(&m, 11, 13), 0, "a gap below the mark");
    assert!(at(&m, 11, 15) > 128 && at(&m, 12, 16) > 128, "the dot");
}

/// FNV-1a, 64 bits, over `chunks` in order: what `scripts/gen-icons.ts` records.
fn fnv1a64(chunks: &[&[u8]]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for chunk in chunks {
        for &byte in *chunk {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// The hash `icons/mod.rs` records on its line starting `label`.
fn recorded(label: &str) -> String {
    ICONS_RS
        .lines()
        .find_map(|l| l.strip_prefix(label))
        .unwrap_or_else(|| panic!("no {label:?} line"))
        .to_owned()
}

/// Checks the recorded hashes of `icons/mod.rs` against its sources, `scripts/gen-icons.ts` and
/// its own generated code, so a change to any of them without running the script fails here.
#[test]
fn icons_rs_is_up_to_date() {
    const RUN: &str = "run `bun scripts/gen-icons.ts` from framebind/";
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let assets = crate_dir.join("assets/lucide");
    let mut files: Vec<String> = std::fs::read_dir(&assets)
        .expect("assets/lucide")
        .map(|e| e.expect("entry").file_name().into_string().expect("UTF-8"))
        .filter(|f| f.ends_with(".svg"))
        .collect();
    files.sort();
    let sources: Vec<Vec<u8>> = files
        .iter()
        .map(|f| std::fs::read(assets.join(f)).expect("read"))
        .collect();
    let script = std::fs::read(crate_dir.join("../../scripts/gen-icons.ts")).expect("script");
    let mut inputs: Vec<&[u8]> = Vec::new();
    for (file, bytes) in files.iter().zip(&sources) {
        inputs.extend([file.as_bytes(), &[0], bytes, &[0]]);
    }
    inputs.push(&script);
    assert_eq!(
        recorded("// gen-icons inputs: fnv1a64 "),
        format!("{:016x}", fnv1a64(&inputs)),
        "the sources or the script changed since icons/mod.rs was made: {RUN}"
    );
    let label = "// gen-icons output: fnv1a64 ";
    let at = ICONS_RS.find(label).expect("the output line");
    let code = &ICONS_RS[at..].split_once('\n').expect("a line").1;
    assert_eq!(
        recorded(label),
        format!("{:016x}", fnv1a64(&[code.as_bytes()])),
        "icons/mod.rs was edited by hand: {RUN}"
    );
    // One constant per source, by its name.
    let stems: Vec<&str> = files.iter().map(|f| &f[..f.len() - 4]).collect();
    let names: Vec<&str> = ALL.iter().map(|i| i.name).collect();
    assert_eq!(names, stems);
}

/// The picture icon of the gallery's Images page, bundled under its Lucide name.
#[test]
fn the_image_icon_is_bundled() {
    assert_eq!(IMAGE.name, "image");
    assert!(ALL.iter().any(|i| i.name == "image"), "image is in ALL");
}
