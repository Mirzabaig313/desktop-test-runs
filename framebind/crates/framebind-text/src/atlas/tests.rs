use super::*;

fn key(glyph: u16) -> GlyphKey {
    GlyphKey {
        font_id: 0,
        glyph,
        px_q: 128,
        subpx_x: 0,
        weight: crate::weight::REGULAR,
    }
}

fn fill(atlas: &mut GlyphAtlas, keys: impl Iterator<Item = u16>) {
    for k in keys {
        assert!(atlas.get_or_insert(key(k), || Some(bmp(20, 20))).is_some());
    }
}

fn bmp(w: u32, h: u32) -> Bitmap {
    Bitmap {
        w,
        h,
        left: 1,
        top: 2,
        data: vec![200; (w * h) as usize],
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn cached_glyph_is_not_rasterised_twice() {
    let mut atlas = GlyphAtlas::new(64, 128);
    let mut calls = 0;
    let a = atlas.get_or_insert(key(1), || {
        calls += 1;
        Some(bmp(8, 8))
    });
    let b = atlas.get_or_insert(key(1), || {
        calls += 1;
        Some(bmp(8, 8))
    });
    assert_eq!(calls, 1);
    assert_eq!(a.unwrap().uv, b.unwrap().uv);
}

#[test]
fn packed_entries_never_overlap() {
    let mut atlas = GlyphAtlas::new(1024, 2048);
    let mut seed: u32 = 12345;
    let mut next = move |n: u32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        4 + (seed >> 16) % n
    };
    let mut uvs = Vec::new();
    for i in 0..500u16 {
        let (w, h) = (next(37), next(37));
        let e = atlas
            .get_or_insert(key(i), || Some(bmp(w, h)))
            .expect("fits");
        uvs.push(e.uv);
    }
    for (i, a) in uvs.iter().enumerate() {
        let padded = Rect {
            x: a.x - 1.0,
            y: a.y - 1.0,
            w: a.w + 2.0,
            h: a.h + 2.0,
        };
        for b in &uvs[i + 1..] {
            assert!(!overlaps(padded, *b), "{a:?} vs {b:?}");
        }
    }
}

/// Fails unless every packed entry of `atlas` has an empty pixel on all four sides, inside the
/// atlas: a linear read at the edge of a drawn glyph then meets 0, never a neighbour's coverage.
/// Every bitmap the tests pack is non-zero, so any pixel of the ring that is not 0 is one.
fn assert_gutters(atlas: &GlyphAtlas) {
    let side = atlas.size as usize;
    let bpp = atlas.bpp as usize;
    let mut checked = 0;
    for s in atlas.entries.values().chain(atlas.icons.values()) {
        if s.w == 0 {
            continue;
        }
        let (x0, y0) = (s.x as usize, s.y as usize);
        let (x1, y1) = (x0 + s.w as usize, y0 + s.h as usize);
        assert!(
            x0 >= 1 && y0 >= 1,
            "entry at ({x0}, {y0}) has no left or top gutter"
        );
        assert!(
            x1 < side && y1 < side,
            "entry ending ({x1}, {y1}) has no right or bottom gutter"
        );
        for y in y0 - 1..=y1 {
            for x in x0 - 1..=x1 {
                let inside = (x0..x1).contains(&x) && (y0..y1).contains(&y);
                if inside {
                    continue;
                }
                let at = (y * side + x) * bpp;
                assert!(
                    atlas.pixels[at..at + bpp].iter().all(|&b| b == 0),
                    "pixel ({x}, {y}) around the entry at ({x0}, {y0}) is not empty"
                );
            }
        }
        checked += 1;
    }
    assert!(checked > 0, "no entry was checked");
}

#[test]
fn every_entry_has_a_gutter_on_four_sides() {
    let mut atlas = GlyphAtlas::new(64, 2048);
    let mut seed: u32 = 777;
    let mut next = move |n: u32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        1 + (seed >> 16) % n
    };
    for i in 0..300u16 {
        let (w, h) = (next(30), next(30));
        assert!(atlas.get_or_insert(key(i), || Some(bmp(w, h))).is_some());
    }
    assert_gutters(&atlas);
    let mut colour = GlyphAtlas::new_color(64, 512);
    for i in 0..40u16 {
        assert!(
            colour
                .get_or_insert(key(i), || Some(rgba(12, 9, 255)))
                .is_some()
        );
    }
    assert_gutters(&colour);
}

#[test]
fn a_repacked_atlas_keeps_the_gutters() {
    // Six 21 px cells fill a row of 128 px: 36 entries fill the atlas, which cannot grow.
    let mut atlas = GlyphAtlas::new(128, 128);
    atlas.begin_frame();
    fill(&mut atlas, 0..36);
    let before = atlas.generation();
    for _ in 0..3 {
        atlas.begin_frame();
    }
    fill(&mut atlas, 0..6);
    fill(&mut atlas, 100..106);
    assert_ne!(
        atlas.generation(),
        before,
        "the full atlas was not repacked"
    );
    assert_gutters(&atlas);
}

#[test]
fn atlas_grows_to_max_then_emits_resize() {
    let mut atlas = GlyphAtlas::new(64, 128);
    for i in 0..30u16 {
        assert!(atlas.get_or_insert(key(i), || Some(bmp(20, 20))).is_some());
    }
    assert_eq!(atlas.size(), 128);
    assert!(
        atlas
            .take_uploads()
            .iter()
            .any(|u| matches!(u, AtlasUpload::Resize(128)))
    );
}

#[test]
fn upload_regions_carry_exact_coverage() {
    let mut atlas = GlyphAtlas::new(64, 64);
    atlas.take_uploads();
    let e = atlas.get_or_insert(key(1), || Some(bmp(5, 3))).unwrap();
    let ups = atlas.take_uploads();
    match &ups[..] {
        [AtlasUpload::Region { x, y, w, h, data }] => {
            assert_eq!((*x as f32, *y as f32), (e.uv.x, e.uv.y));
            assert_eq!((*w, *h), (5, 3));
            assert_eq!(data, &vec![200; 15]);
        }
        _ => panic!("expected one region"),
    }
    assert!(atlas.take_uploads().is_empty());
}

#[test]
fn atlas_evicts_lru_then_reports_full() {
    let mut atlas = GlyphAtlas::new(64, 64);
    atlas.begin_frame();
    let mut n = 0u16;
    while atlas.get_or_insert(key(n), || Some(bmp(20, 20))).is_some() {
        n += 1;
        assert!(n < 100);
    }
    assert!(n >= 4);
    for _ in 0..3 {
        atlas.begin_frame();
    }
    let fresh = key(1000);
    assert!(atlas.get_or_insert(fresh, || Some(bmp(20, 20))).is_some());
    // Same frame: nothing is stale any more, so it fills up and then says so.
    let mut got_none = false;
    for i in 2000..2100u16 {
        if atlas.get_or_insert(key(i), || Some(bmp(20, 20))).is_none() {
            got_none = true;
            break;
        }
    }
    assert!(got_none);
    assert_eq!(atlas.size(), 64);
}

#[test]
fn eviction_keeps_recently_touched_and_drops_the_rest() {
    let mut atlas = GlyphAtlas::new(64, 64);
    atlas.begin_frame();
    fill(&mut atlas, 0..9);
    atlas.begin_frame();
    atlas.begin_frame();
    for k in 0..3 {
        assert!(atlas.get_or_insert(key(k), || panic!("cached")).is_some());
    }
    fill(&mut atlas, 100..101);
    for k in 0..3 {
        assert!(atlas.get_or_insert(key(k), || panic!("kept")).is_some());
    }
    for k in 3..9 {
        let mut calls = 0;
        atlas.get_or_insert(key(k), || {
            calls += 1;
            Some(bmp(20, 20))
        });
        assert_eq!(calls, 1, "key {k} should have been evicted");
    }
}

#[test]
fn repack_bumps_generation_and_moves_entries() {
    let mut atlas = GlyphAtlas::new(64, 64);
    atlas.begin_frame();
    fill(&mut atlas, [1u16, 0].into_iter().chain(2..9));
    let before = atlas.get_or_insert(key(0), || panic!()).unwrap().uv;
    let gen_before = atlas.generation();
    for _ in 0..3 {
        atlas.begin_frame();
    }
    atlas.get_or_insert(key(0), || panic!());
    fill(&mut atlas, 100..101);
    assert_ne!(atlas.generation(), gen_before);
    let after = atlas.get_or_insert(key(0), || panic!()).unwrap().uv;
    assert_ne!(before, after);
}

#[test]
fn growing_keeps_generation() {
    let mut atlas = GlyphAtlas::new(64, 128);
    let g = atlas.generation();
    fill(&mut atlas, 0..12);
    assert_eq!(atlas.size(), 128);
    assert_eq!(atlas.generation(), g);
}

#[test]
fn reupload_all_replays_whole_atlas() {
    let mut atlas = GlyphAtlas::new(64, 64);
    assert!(matches!(
        atlas.take_uploads()[..],
        [AtlasUpload::Resize(64)]
    ));
    fill(&mut atlas, 0..3);
    atlas.take_uploads();
    atlas.reupload_all();
    let ups = atlas.take_uploads();
    match &ups[..] {
        [
            AtlasUpload::Resize(64),
            AtlasUpload::Region {
                x: 0,
                y: 0,
                w: 64,
                h: 64,
                data,
            },
        ] => assert_eq!(data, &atlas.pixels),
        _ => panic!("unexpected {ups:?}"),
    }
}

#[test]
fn oversized_bitmap_is_refused_without_side_effects() {
    let mut atlas = GlyphAtlas::new(64, 128);
    atlas.take_uploads();
    assert!(atlas.get_or_insert(key(1), || Some(bmp(128, 4))).is_none());
    assert!(atlas.get_or_insert(key(2), || Some(bmp(4, 200))).is_none());
    assert_eq!(atlas.size(), 64);
    assert!(atlas.take_uploads().is_empty());
}

#[test]
fn empty_bitmap_is_cached_without_packing() {
    let mut atlas = GlyphAtlas::new(64, 64);
    atlas.take_uploads();
    let e = atlas.get_or_insert(key(1), || Some(bmp(0, 0))).unwrap();
    assert_eq!((e.uv.w, e.uv.h), (0.0, 0.0));
    assert!(atlas.take_uploads().is_empty());
}

#[test]
fn failed_raster_returns_none() {
    let mut atlas = GlyphAtlas::new(64, 64);
    assert!(atlas.get_or_insert(key(1), || None).is_none());
}

fn rgba(w: u32, h: u32, v: u8) -> Bitmap {
    Bitmap {
        w,
        h,
        left: 0,
        top: 0,
        data: vec![v; (w * h * 4) as usize],
    }
}

#[test]
fn color_atlas_packs_four_bytes_per_pixel() {
    let mut atlas = GlyphAtlas::new_color(64, 128);
    assert_eq!(atlas.bytes_per_pixel(), 4);
    let ups = atlas.take_uploads();
    assert!(matches!(ups[..], [AtlasUpload::Resize(64)]));
    // A grey-sized bitmap is refused; an RGBA one is packed and uploaded as is.
    assert!(atlas.get_or_insert(key(1), || Some(bmp(5, 3))).is_none());
    let e = atlas.get_or_insert(key(2), || Some(rgba(5, 3, 7))).unwrap();
    match &atlas.take_uploads()[..] {
        [
            AtlasUpload::Region {
                x,
                y,
                w: 5,
                h: 3,
                data,
            },
        ] => {
            assert_eq!((*x as f32, *y as f32), (e.uv.x, e.uv.y));
            assert_eq!(data, &vec![7; 60]);
        }
        other => panic!("unexpected {other:?}"),
    }
    // Growing and repacking move whole texels.
    fill_rgba(&mut atlas, 10..40);
    assert_eq!(atlas.size(), 128);
    atlas.reupload_all();
    match &atlas.take_uploads()[..] {
        [
            AtlasUpload::Resize(128),
            AtlasUpload::Region {
                w: 128,
                h: 128,
                data,
                ..
            },
        ] => {
            assert_eq!(data.len(), 128 * 128 * 4);
            let at = |x: f32, y: f32| ((y as usize) * 128 + x as usize) * 4;
            assert_eq!(data[at(e.uv.x, e.uv.y)..at(e.uv.x, e.uv.y) + 4], [7; 4]);
        }
        other => panic!("unexpected {other:?}"),
    }
    for _ in 0..3 {
        atlas.begin_frame();
    }
    atlas.get_or_insert(key(2), || panic!("cached"));
    let gen_before = atlas.generation();
    fill_rgba(&mut atlas, 100..140);
    assert_ne!(atlas.generation(), gen_before, "repacked");
    let moved = atlas.get_or_insert(key(2), || panic!("kept")).unwrap();
    match atlas.take_uploads().iter().rev().find_map(|u| match u {
        AtlasUpload::Region { w: 128, data, .. } => Some(data.clone()),
        _ => None,
    }) {
        Some(full) => {
            let at = ((moved.uv.y as usize) * 128 + moved.uv.x as usize) * 4;
            assert_eq!(full[at..at + 4], [7; 4]);
        }
        None => panic!("a repack uploads the whole atlas"),
    }
}

fn fill_rgba(atlas: &mut GlyphAtlas, keys: std::ops::Range<u16>) {
    for k in keys {
        atlas.get_or_insert(key(k), || Some(rgba(20, 20, 1)));
    }
}

#[test]
fn untaken_uploads_stay_bounded() {
    // Nobody takes the uploads (no surface, or a host that does not know this atlas):
    // the queue collapses to one copy of the atlas instead of growing without end.
    let mut atlas = GlyphAtlas::new_color(64, 64);
    let limit = 64 * 64 * 4;
    for frame in 0..50u16 {
        atlas.begin_frame();
        atlas.begin_frame();
        atlas.begin_frame();
        fill_rgba(&mut atlas, frame * 10..frame * 10 + 9);
        let queued: usize = atlas
            .uploads
            .iter()
            .map(|u| match u {
                AtlasUpload::Region { data, .. } => data.len(),
                AtlasUpload::Resize(_) | AtlasUpload::Clear => 0,
            })
            .sum();
        assert!(queued <= 3 * limit, "{queued} bytes queued");
    }
    // What is left still rebuilds the atlas exactly.
    let ups = atlas.take_uploads();
    assert!(matches!(ups[0], AtlasUpload::Resize(64)), "{:?}", ups.len());
    let mut texture = vec![0u8; limit];
    for u in &ups {
        if let AtlasUpload::Region { x, y, w, h, data } = u {
            for row in 0..*h as usize {
                let dst = ((*y as usize + row) * 64 + *x as usize) * 4;
                let src = row * *w as usize * 4;
                texture[dst..dst + *w as usize * 4]
                    .copy_from_slice(&data[src..src + *w as usize * 4]);
            }
        }
    }
    assert_eq!(texture, atlas.pixels);
}
#[test]
fn clear_forgets_every_glyph_and_wipes_the_pixels() {
    let mut atlas = GlyphAtlas::new(64, 128);
    fill(&mut atlas, 0..4);
    let generation = atlas.generation();
    assert_eq!(atlas.len(), 4);
    let wiped = wiped_by(|| atlas.clear());
    assert!(atlas.is_empty());
    assert!(!atlas.contains(key(0)));
    assert_ne!(atlas.generation(), generation, "uvs from before are stale");
    assert_eq!(atlas.size(), 64);
    assert!(atlas.pixels.iter().all(|&b| b == 0));
    // The pixels and the four glyph regions queued are wiped.
    assert_eq!(wiped, 64 * 64 + 4 * 20 * 20);
    // The queued glyph regions are gone; a clear blanks the texture. The new atlas's
    // resize, not taken yet, stays ahead of it: only the upload stream tells the backend
    // the texture's size.
    let uploads = atlas.take_uploads();
    assert_eq!(kinds(&uploads), "RC");
    assert!(matches!(uploads[0], AtlasUpload::Resize(64)));
    // It fills again from the first cell, one pixel in from the corner, as a new atlas does.
    let e = atlas
        .get_or_insert(key(9), || Some(bmp(20, 20)))
        .expect("fits");
    assert_eq!((e.uv.x, e.uv.y), (1.0, 1.0));
    // With no resize waiting and the size unchanged, the clear alone.
    drop(atlas.take_uploads());
    atlas.clear();
    assert_eq!(kinds(&atlas.take_uploads()), "C");
}

#[test]
fn pixels_and_regions_let_go_of_are_wiped() {
    let area = 64 * 64;
    // Nine 20 px glyphs fill a 64 px atlas; the tenth grows it: the old pixels go.
    let mut atlas = GlyphAtlas::new(64, 128);
    fill(&mut atlas, 0..9);
    drop(atlas.take_uploads());
    assert_eq!(wiped_by(|| fill(&mut atlas, 9..10)), area, "grow");
    assert_eq!(atlas.size(), 128);
    // A repack after eviction: the old pixels go.
    let mut atlas = GlyphAtlas::new(64, 64);
    fill(&mut atlas, 0..9);
    drop(atlas.take_uploads());
    for _ in 0..3 {
        atlas.begin_frame();
    }
    assert_eq!(wiped_by(|| fill(&mut atlas, 9..10)), area, "repack");
    // Regions nobody took collapse into one copy: the ones dropped go.
    let mut atlas = GlyphAtlas::new(64, 64);
    drop(atlas.take_uploads());
    let full = || AtlasUpload::Region {
        x: 0,
        y: 0,
        w: 64,
        h: 64,
        data: vec![200; 64 * 64],
    };
    let wiped = wiped_by(|| {
        for _ in 0..3 {
            atlas.push_region(full());
        }
    });
    assert_eq!(wiped, 3 * area, "collapse");
    assert_eq!(kinds(&atlas.uploads), "G");
    // Queuing everything again for a new texture: the regions queued before go.
    let mut atlas = GlyphAtlas::new(64, 64);
    drop(atlas.take_uploads());
    fill(&mut atlas, 0..2);
    assert_eq!(wiped_by(|| atlas.reupload_all()), 2 * 20 * 20, "reupload");
}

#[test]
fn dropping_the_atlas_wipes_its_pixels_and_queue() {
    // The pixels, plus every region queued and not taken: two 20 x 20 glyphs.
    let mut atlas = GlyphAtlas::new(64, 128);
    fill(&mut atlas, 0..2);
    assert_eq!(wiped_by(|| drop(atlas)), 64 * 64 + 2 * 20 * 20);
    // Nothing queued: the pixels alone.
    let mut atlas = GlyphAtlas::new(64, 128);
    drop(atlas.take_uploads());
    assert_eq!(wiped_by(|| drop(atlas)), 64 * 64);
}

#[test]
fn refused_bitmaps_are_wiped() {
    let mut atlas = GlyphAtlas::new(64, 128);
    // Its data does not match its size.
    let bad = Bitmap {
        data: vec![200; 7],
        ..bmp(2, 2)
    };
    assert_eq!(wiped_by(|| assert!(atlas.insert(key(1), bad).is_none())), 7);
    // Too big for the atlas at its largest.
    let wiped = wiped_by(|| assert!(atlas.insert(key(2), bmp(128, 4)).is_none()));
    assert_eq!(wiped, 128 * 4, "too big");
    // No room even at the largest size, with every glyph in use this frame.
    let mut atlas = GlyphAtlas::new(64, 64);
    fill(&mut atlas, 0..9);
    let wiped = wiped_by(|| assert!(atlas.insert(key(9), bmp(20, 20)).is_none()));
    assert_eq!(wiped, 20 * 20, "full");
    // A packed glyph's bytes are not wiped: they go to the texture.
    let mut atlas = GlyphAtlas::new(64, 64);
    assert_eq!(wiped_by(|| fill(&mut atlas, 0..1)), 0);
}

#[test]
fn glyphs_and_icons_share_the_atlas_but_never_an_entry() {
    let mut atlas = GlyphAtlas::new(64, 64);
    atlas.begin_frame();
    let icon = IconKey { icon: 0, px: 128 };
    atlas
        .get_or_insert(key(0), || Some(bmp(20, 20)))
        .expect("fits");
    assert!(!atlas.contains(icon));
    let i = atlas
        .get_or_insert(icon, || Some(bmp(20, 20)))
        .expect("fits");
    assert_eq!(atlas.len(), 2);
    assert!(atlas.get_or_insert(icon, || panic!("cached")).is_some());
    // Eviction and repacking treat both alike: a stale icon goes, a used one moves.
    fill(&mut atlas, 1..8);
    for _ in 0..3 {
        atlas.begin_frame();
    }
    assert!(atlas.get(icon).is_some());
    fill(&mut atlas, 100..101);
    assert!(!atlas.contains(key(0)), "the stale glyph went");
    let moved = atlas.get(icon).expect("the used icon stays");
    assert_ne!(moved.uv, i.uv, "repacked into the first cell");
    assert_eq!((moved.uv.x, moved.uv.y), (1.0, 1.0));
    // Clearing forgets icons too.
    atlas.clear();
    assert!(atlas.is_empty() && !atlas.contains(icon));
}

/// How much faster the atlas's hasher looks glyphs up than std's SipHash, for one screen of
/// text looked up 60 times, and what keying the map by [`AtlasKey`] (glyphs and icons) costs.
/// A measurement to run by hand (`cargo test -p framebind-text --release -- --ignored --nocapture
/// hash_lookup`), not a check: timings vary by machine and load,
/// so it asserts nothing about them.
#[test]
#[ignore = "a measurement, run by hand"]
fn hash_lookup_speed() {
    use std::collections::HashMap;
    use std::hint::black_box;
    use std::time::Instant;

    let keys: Vec<GlyphKey> = (0..2_000u16)
        .map(|g| GlyphKey {
            glyph: g % 400,
            subpx_x: (g % 4) as u8,
            ..key(0)
        })
        .collect();
    let sip: HashMap<GlyphKey, u32> = keys.iter().map(|k| (*k, 0)).collect();
    let fx: FxHashMap<GlyphKey, u32> = keys.iter().map(|k| (*k, 0)).collect();
    let shared: FxHashMap<AtlasKey, u32> = keys.iter().map(|k| ((*k).into(), 0)).collect();
    let time = |get: &dyn Fn(&GlyphKey) -> Option<u32>| {
        let start = Instant::now();
        for _ in 0..60 {
            for k in &keys {
                black_box(get(black_box(k)));
            }
        }
        start.elapsed()
    };
    let sip_time = time(&|k| sip.get(k).copied());
    let fx_time = time(&|k| fx.get(k).copied());
    let shared_time = time(&|k| shared.get(&AtlasKey::from(*k)).copied());
    println!(
        "SipHash {sip_time:?}, FxHash {fx_time:?}, FxHash with icon keys in the map \
         {shared_time:?} for 60 x {} lookups",
        keys.len()
    );
    // As the atlas looks up: the slot it keeps per key, marked used.
    let slot = || Slot {
        entry: AtlasEntry {
            uv: Rect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            left: 0,
            top: 0,
        },
        x: 0,
        y: 0,
        w: 1,
        h: 1,
        last_used: 0,
    };
    let mut glyph_slots: FxHashMap<GlyphKey, Slot> = keys.iter().map(|k| (*k, slot())).collect();
    let mut atlas_slots: FxHashMap<AtlasKey, Slot> =
        keys.iter().map(|k| ((*k).into(), slot())).collect();
    let get_time = |mut get: Box<dyn FnMut(GlyphKey, u64) -> Option<AtlasEntry> + '_>| {
        let start = Instant::now();
        for frame in 0..60 {
            for k in &keys {
                black_box(get(*black_box(k), frame));
            }
        }
        start.elapsed()
    };
    let glyph_time = get_time(Box::new(|k, frame| {
        let s = glyph_slots.get_mut(&k)?;
        s.last_used = frame;
        Some(s.entry)
    }));
    let atlas_time = get_time(Box::new(|k, frame| {
        let s = atlas_slots.get_mut(&AtlasKey::from(k))?;
        s.last_used = frame;
        Some(s.entry)
    }));
    // The atlas's `get` as it was before icons came, beside today's, called the same way.
    struct Before {
        entries: FxHashMap<GlyphKey, Slot>,
        frame: u64,
    }
    impl Before {
        fn get(&mut self, key: GlyphKey) -> Option<AtlasEntry> {
            let slot = self.entries.get_mut(&key)?;
            slot.last_used = self.frame;
            Some(slot.entry)
        }
    }
    let mut before = Before {
        entries: keys.iter().map(|k| (*k, slot())).collect(),
        frame: 0,
    };
    let before_time = get_time(Box::new(|k, frame| {
        before.frame = frame;
        before.get(k)
    }));
    let mut atlas = GlyphAtlas::new(1024, 1024);
    for k in &keys {
        atlas.get_or_insert(*k, || Some(bmp(4, 4)));
    }
    let real_time = get_time(Box::new(|k, frame| {
        atlas.frame = frame;
        atlas.get(k)
    }));
    println!(
        "atlas get: a map by GlyphKey {glyph_time:?}, one by AtlasKey {atlas_time:?}; \
         get as before icons {before_time:?}, GlyphAtlas::get {real_time:?}"
    );
}

/// The texture `uploads` build, replayed from `side` × `side` blank pixels of `bpp` bytes.
fn replay(uploads: &[AtlasUpload], mut side: u32, bpp: usize) -> Vec<u8> {
    let mut texture = vec![0u8; area(side, bpp as u32)];
    for u in uploads {
        match u {
            AtlasUpload::Resize(s) => {
                side = *s;
                texture = vec![0xEE; area(side, bpp as u32)];
            }
            AtlasUpload::Clear => texture.fill(0),
            AtlasUpload::Region { x, y, w, h, data } => {
                let row = *w as usize * bpp;
                for r in 0..*h as usize {
                    let dst = ((*y as usize + r) * side as usize + *x as usize) * bpp;
                    texture[dst..dst + row].copy_from_slice(&data[r * row..(r + 1) * row]);
                }
            }
        }
    }
    texture
}

#[test]
fn clear_shrinks_the_atlas_and_queues_a_blank_without_a_copy() {
    let mut atlas = GlyphAtlas::new(64, 256);
    fill(&mut atlas, 0..30);
    assert!(atlas.size() > 64);
    drop(atlas.take_uploads());
    atlas.clear();
    // Under memory pressure the grown buffer goes, and nothing as large is queued.
    assert_eq!(atlas.size(), 64);
    assert_eq!(atlas.pixels.capacity(), 64 * 64);
    let uploads = atlas.take_uploads();
    assert_eq!(kinds(&uploads), "RC");
    assert!(matches!(uploads[0], AtlasUpload::Resize(64)));
    assert_eq!(
        replay(&uploads, 128, 1),
        atlas.pixels,
        "a blank texture of the new size"
    );
    // It grows again as text needs it, and the stream still builds what it holds.
    fill(&mut atlas, 30..40);
    let more = atlas.take_uploads();
    let all: Vec<AtlasUpload> = uploads.into_iter().chain(more).collect();
    assert_eq!(replay(&all, 128, 1), atlas.pixels);
    // The color atlas too.
    let mut color = GlyphAtlas::new_color(64, 256);
    fill_rgba(&mut color, 0..30);
    drop(color.take_uploads());
    color.clear();
    assert_eq!((color.size(), color.pixels.capacity()), (64, 64 * 64 * 4));
    assert_eq!(kinds(&color.take_uploads()), "RC");
}

/// Each upload as `R` (a resize), `G` (a region) or `C` (a clear), for messages: the data
/// is long.
fn kinds(uploads: &[AtlasUpload]) -> String {
    uploads
        .iter()
        .map(|u| match u {
            AtlasUpload::Resize(_) => 'R',
            AtlasUpload::Region { .. } => 'G',
            AtlasUpload::Clear => 'C',
        })
        .collect()
}

#[test]
fn atlas_debug_shows_sizes_only() {
    // No glyph id, atlas position, bearing or pixel: sizes and lengths only.
    assert_eq!(
        format!("{:?}", key(77)),
        "GlyphKey { px_q: 128, weight: 400, .. }"
    );
    assert_eq!(
        format!("{:?}", AtlasKey::from(key(77))),
        "Glyph(GlyphKey { px_q: 128, weight: 400, .. })"
    );
    let entry = AtlasEntry {
        uv: Rect {
            x: 31.0,
            y: 47.0,
            w: 9.0,
            h: 12.0,
        },
        left: -3,
        top: 11,
    };
    assert_eq!(format!("{entry:?}"), "AtlasEntry { w: 9.0, h: 12.0, .. }");
    let region = AtlasUpload::Region {
        x: 31,
        y: 47,
        w: 2,
        h: 3,
        data: vec![0xAB; 6],
    };
    assert_eq!(format!("{region:?}"), "Region { w: 2, h: 3, len: 6, .. }");
    assert_eq!(format!("{:?}", AtlasUpload::Resize(512)), "Resize(512)");
    assert_eq!(format!("{:?}", AtlasUpload::Clear), "Clear");
}
