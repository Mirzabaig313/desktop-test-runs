use super::*;
use crate::clip::PixelRect;
use crate::color::Rgba;
use crate::damage::{Damage, DamageTracker, FrameFacts, hash_calls};
use crate::geometry::{Rect, Size};
use crate::picture_plan::PictureStamps;
use crate::scene::{ColorGlyph, Glyph, Line, Quad, Shadow};
use crate::testing;
use crate::testing::reference::fnv1a_64;

#[test]
fn ring_slices_per_frame_do_not_overlap_and_respect_alignment() {
    let ring = Ring::new(4 << 20, 2);
    let a = ring.slice(0, 1000, 16).unwrap();
    let b = ring.slice(1, 1000, 16).unwrap();
    assert_eq!(a, 0..1000);
    assert_eq!(b, (2 << 20)..(2 << 20) + 1000);
    assert!(a.end <= b.start);

    // A frame size that is not a multiple of the alignment.
    let odd = Ring::new(1000, 3);
    let s: Vec<_> = (0..3).map(|f| odd.slice(f, 300, 16).unwrap()).collect();
    for (f, r) in s.iter().enumerate() {
        assert_eq!(r.start % 16, 0, "{r:?}");
        assert!(
            r.start >= f as u64 * 333 && r.end <= (f as u64 + 1) * 333,
            "{r:?}"
        );
    }
    assert!(s[0].end <= s[1].start && s[1].end <= s[2].start);
}

#[test]
fn ring_reports_overflow() {
    let ring = Ring::new(1024, 2);
    assert_eq!(ring.slice(0, 600, 16), None);
    assert_eq!(ring.slice(1, 512, 16), Some(512..1024));
    assert_eq!(ring.slice(2, 1, 16), None, "frame index out of range");
    // Alignment padding counts against the frame's budget.
    assert_eq!(Ring::new(1000, 3).slice(1, 333, 16), None);
}

#[test]
fn the_tail_is_the_region_past_the_head() {
    let ring = Ring::new(4096, 2);
    // Frame 0 wrote to byte 100: the tail starts on the next 16 and ends with the region.
    assert_eq!(ring.tail(0, 100), Some(112..2048));
    // Frame 1's region starts at 2048, whatever the head of frame 0 says.
    assert_eq!(ring.tail(1, 0), Some(2048..4096));
    assert_eq!(ring.tail(1, 2048), Some(2048..4096));
    assert_eq!(ring.tail(1, 3000), Some(3008..4096));
    // Nothing left, or no such frame.
    assert_eq!(ring.tail(0, 2048), None);
    assert_eq!(
        ring.tail(0, 2040),
        None,
        "the start rounds up to the region's end"
    );
    assert_eq!(ring.tail(0, u64::MAX), None);
    assert_eq!(ring.tail(2, 0), None);
}

#[test]
fn a_packing_ends_where_its_last_array_ends() {
    let ring = Ring::new(1 << 20, 2);
    let scene = scene(2, 3, 4);
    let (packed, _) = pack(&ring, 1, &scene);
    let start = ring.slice(1, 0, 16).unwrap().start;
    let bytes: u64 = (0..ARRAYS)
        .map(|k| u64::from(packed.arrays[k].1) * STRIDES[k])
        .sum();
    assert_eq!(packed_end(&packed.arrays), start + bytes);
    // A frame that packed nothing ends at 0: the tail then starts at its region's base.
    assert_eq!(packed_end(&[(0, 0); ARRAYS]), 0);
}

#[test]
fn fit_drops_what_does_not_fit_in_order() {
    assert_eq!(fit(1000, [(2, 48), (3, 80), (4, 48)]), [2, 3, 4]);
    // 96 + 240 = 336 leaves 64 bytes: one glyph.
    assert_eq!(fit(400, [(2, 48), (3, 80), (4, 48)]), [2, 3, 1]);
    assert_eq!(fit(100, [(5, 48), (3, 80), (4, 48)]), [2, 0, 0]);
    assert_eq!(fit(0, [(1, 48), (1, 80), (1, 48)]), [0, 0, 0]);
}

fn scene(shadows: usize, quads: usize, glyphs: usize) -> Scene {
    use crate::color::Rgba;
    use crate::geometry::Rect;
    use crate::scene::{Glyph, Quad, Shadow};
    let r = |i: usize| Rect {
        x: i as f32 * 10.0,
        y: 0.0,
        w: 5.0,
        h: 5.0,
    };
    let c = Rgba(255, 255, 255, 255);
    let mut s = Scene::default();
    for i in 0..shadows {
        s.push_shadow(Shadow {
            bounds: r(i),
            radius: 1.0,
            blur: 0.0,
            color: c,
        });
    }
    for i in 0..quads {
        s.push_quad(Quad {
            bounds: r(i),
            radii: [0.0; 4],
            fill: c,
            border_width: 0.0,
            border: c,
        });
    }
    for i in 0..glyphs {
        s.push_glyph(Glyph {
            bounds: r(i),
            uv: r(i),
            color: c,
        });
    }
    s
}

/// Packs into a byte image of the whole ring.
fn pack(ring: &Ring, frame: u32, s: &Scene) -> (Packed, Vec<u8>) {
    let mut bytes = vec![0u8; ring.capacity as usize];
    let packed = pack_instances(ring, frame, s, GlassForm::Fallback, |at, data| {
        bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
    });
    (packed, bytes)
}

#[test]
fn instances_are_packed_back_to_back_in_slice() {
    let ring = Ring::new(4096, 2);
    let s = scene(1, 2, 3);
    let (packed, bytes) = pack(&ring, 1, &s);
    // Shadows 64 B, no glass, quads 96 B, glyphs 64 B each, from the second frame's slice on.
    assert_eq!(
        packed.arrays,
        [
            (2048, 1),
            (2048 + 64, 0),
            (2048 + 64, 2),
            (2048 + 64 + 192, 0),
            (2048 + 64 + 192, 0),
            (2048 + 64 + 192, 3),
            (2048 + 64 + 192 + 192, 0),
            (2048 + 64 + 192 + 192, 0),
            (2048 + 64 + 192 + 192, 0)
        ]
    );
    assert!(!packed.dropped);
    let i = testing::instances(&s);
    let at = |o: u64, n: usize| &bytes[o as usize..o as usize + n];
    assert_eq!(at(2048, 64), bytemuck::cast_slice(&i.shadows));
    assert_eq!(at(2048 + 64, 192), bytemuck::cast_slice(&i.quads));
    assert_eq!(at(2048 + 256, 192), bytemuck::cast_slice(&i.glyphs));
    assert!(
        bytes[..2048].iter().all(|&b| b == 0),
        "frame 0's slice untouched"
    );
}

#[test]
fn lines_are_packed_after_quads_with_their_stride() {
    use crate::color::Rgba;
    use crate::scene::Line;
    let ring = Ring::new(4096, 2);
    let mut s = scene(1, 2, 3);
    for i in 0..2 {
        s.push_line(Line {
            from: [i as f32 * 10.0, 20.0],
            to: [i as f32 * 10.0 + 5.0, 25.0],
            width: 2.0,
            color: Rgba(255, 255, 255, 255),
        });
    }
    let (packed, bytes) = pack(&ring, 0, &s);
    // Shadows 64 B, quads 96 B, lines 64 B, glyphs 64 B each.
    assert_eq!(size_of::<LineInstance>(), 64);
    assert_eq!(
        packed.arrays,
        [
            (0, 1),
            (64, 0),
            (64, 2),
            (64 + 192, 0),
            (64 + 192, 2),
            (64 + 192 + 128, 3),
            (64 + 192 + 128 + 192, 0),
            (64 + 192 + 128 + 192, 0),
            (64 + 192 + 128 + 192, 0)
        ]
    );
    assert!(!packed.dropped);
    let i = testing::instances(&s);
    assert_eq!(
        &bytes[256..256 + 128],
        bytemuck::cast_slice::<_, u8>(&i.lines)
    );
    assert_eq!(
        &bytes[384..384 + 192],
        bytemuck::cast_slice::<_, u8>(&i.glyphs)
    );
    // Lines take their share of the budget like the others: 400 bytes a frame keeps the
    // shadow (64), both quads (192), both lines (128) and none of the glyphs.
    let (tight, _) = pack(&Ring::new(800, 2), 0, &s);
    assert_eq!(
        tight.arrays,
        [
            (0, 1),
            (64, 0),
            (64, 2),
            (256, 0),
            (256, 2),
            (384, 0),
            (384, 0),
            (384, 0),
            (384, 0)
        ]
    );
    assert!(tight.dropped);
}

#[test]
fn what_does_not_fit_is_dropped_and_flagged() {
    // 400 bytes a frame: the shadow (64) and both quads (192) fit, then two glyphs (128).
    let ring = Ring::new(800, 2);
    let (packed, _) = pack(&ring, 0, &scene(1, 2, 5));
    assert_eq!(
        packed.arrays,
        [
            (0, 1),
            (64, 0),
            (64, 2),
            (256, 0),
            (256, 0),
            (256, 2),
            (384, 0),
            (384, 0),
            (384, 0)
        ]
    );
    assert!(packed.dropped);
    let (fits, _) = pack(&ring, 0, &scene(1, 2, 2));
    assert!(!fits.dropped);
    // A frame index past the ring: nothing written.
    let (none, bytes) = pack(&ring, 2, &scene(1, 0, 0));
    assert_eq!(none.arrays, [(0, 0); ARRAYS]);
    assert!(none.dropped);
    assert!(bytes.iter().all(|&b| b == 0));
}

#[test]
fn the_kept_line_count_is_the_packed_count() {
    // 400 bytes a frame: both quads (192) and then three of the six lines (64 each).
    let s = mixed(2, 6, 0);
    let ring = Ring::new(800, 2);
    let (packed, _) = pack(&ring, 0, &s);
    assert_eq!(packed.arrays[kind_index(Kind::Line)].1, 3);
    assert_eq!(kept_line_count(&ring, &s), 3);
    assert_eq!(kept_line_count(&Ring::new(4096, 2), &s), 6);
}

const SURFACE: Size = Size { w: 400, h: 400 };

fn facts() -> FrameFacts {
    FrameFacts {
        surface: SURFACE,
        clear: Rgba(10, 20, 30, 255),
        atlas_uploaded: false,
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// A scene whose draw order is not its per-kind order: the second quad covers the first
/// glyph, so it starts a new layer, and the kinds then repeat (shadow, quad, glyph | quad,
/// line, glyph, colour glyph). `second_fill` is the second quad's colour.
fn layered(second_fill: Rgba) -> Scene {
    let ink = Rgba(255, 255, 255, 255);
    let quad = |bounds, fill| Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: ink,
    };
    let mut s = Scene::default();
    s.push_shadow(Shadow {
        bounds: rect(8.0, 8.0, 100.0, 40.0),
        radius: 4.0,
        blur: 3.0,
        color: ink,
    });
    s.push_quad(quad(rect(10.0, 10.0, 100.0, 40.0), ink));
    s.push_glyph(Glyph {
        bounds: rect(20.0, 20.0, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        color: ink,
    });
    s.push_quad(quad(rect(20.0, 20.0, 40.0, 12.0), second_fill));
    s.push_line(Line {
        from: [10.0, 100.0],
        to: [300.0, 140.0],
        width: 2.0,
        color: ink,
    });
    s.push_glyph(Glyph {
        bounds: rect(200.0, 200.0, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        color: ink,
    });
    s.push_color_glyph(ColorGlyph {
        bounds: rect(250.0, 250.0, 14.0, 14.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 200,
    });
    s
}

/// Packs with a tracker into a byte image of the whole ring.
fn pack_tracked(
    ring: &Ring,
    frame: u32,
    s: &Scene,
    tracker: &mut DamageTracker,
) -> (Packed, Vec<u8>) {
    let mut bytes = vec![0u8; ring.capacity as usize];
    let packed = pack_with(
        ring,
        frame,
        (s, GlassForm::Fallback),
        Some((tracker, facts())),
        |at, data| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        },
    );
    (packed, bytes)
}

/// The hash of every instance in draw order, built from the scene's batches and the bytes of
/// the plain per-kind packing: the kind's tag, then the instance as the GPU reads it.
fn draw_order_hashes(s: &Scene, plain: &Packed, bytes: &[u8]) -> Vec<u64> {
    let strides = STRIDES.map(|stride| stride as usize);
    let mut hashes = Vec::new();
    for batch in s.batches() {
        let k = batch.kind as usize;
        for i in batch.range.clone() {
            let at = plain.arrays[k].0 as usize + i as usize * strides[k];
            let mut input = vec![batch.kind as u8];
            input.extend_from_slice(&bytes[at..at + strides[k]]);
            hashes.push(fnv1a_64(&input));
        }
    }
    hashes
}

#[test]
fn packing_fills_the_hash_array() {
    let (ring, s) = (Ring::new(1 << 16, 2), layered(Rgba(255, 0, 0, 255)));
    let kinds: Vec<_> = s.batches().iter().map(|b| b.kind as u8).collect();
    assert!(
        !kinds.is_sorted(),
        "the draw order must differ from the per-kind order: {kinds:?}"
    );
    let mut tracker = DamageTracker::new();
    let (packed, bytes) = pack_tracked(&ring, 0, &s, &mut tracker);
    // The same bytes in the same places as the stage-off packing.
    let (plain, plain_bytes) = pack(&ring, 0, &s);
    assert_eq!(packed.arrays, plain.arrays);
    assert_eq!(bytes, plain_bytes);
    assert_eq!(packed.damage, Some(Damage::Full), "the first frame");
    // One hash per instance, in draw order, as an independent walk of the batches gives them
    // and as the tracker's own walk of the scene gives them.
    let expected = draw_order_hashes(&s, &plain, &plain_bytes);
    assert_eq!(expected.len(), 7);
    assert_eq!(tracker.hashes(), expected);
    let mut direct = DamageTracker::new();
    direct.track(&s, facts());
    assert_eq!(direct.hashes(), tracker.hashes());
}

#[test]
fn packed_frames_give_the_damage_of_the_change() {
    let ring = Ring::new(1 << 16, 2);
    let mut tracker = DamageTracker::new();
    let (first, _) = pack_tracked(&ring, 0, &layered(Rgba(255, 0, 0, 255)), &mut tracker);
    assert_eq!(first.damage, Some(Damage::Full));
    tracker.commit();
    let (same, _) = pack_tracked(&ring, 1, &layered(Rgba(255, 0, 0, 255)), &mut tracker);
    assert!(matches!(same.damage, Some(Damage::Region(r)) if r.rects().is_empty()));
    tracker.commit();
    // Only the second quad (index 3 in draw order) changes colour: its extent is the damage.
    let (changed, _) = pack_tracked(&ring, 0, &layered(Rgba(0, 0, 255, 255)), &mut tracker);
    let Some(Damage::Region(region)) = changed.damage else {
        panic!("expected a region, got {:?}", changed.damage);
    };
    let quad = PixelRect {
        x: 20,
        y: 20,
        w: 40,
        h: 12,
    };
    assert_eq!(region.rects(), [quad]);
}

#[test]
fn no_hash_when_the_stage_is_off() {
    let (ring, s) = (Ring::new(1 << 16, 2), layered(Rgba(255, 0, 0, 255)));
    let before = hash_calls();
    pack(&ring, 0, &s);
    let mut bytes = vec![0u8; ring.capacity as usize];
    let packed = pack_with(&ring, 0, (&s, GlassForm::Fallback), None, |at, data| {
        bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
    });
    assert_eq!(hash_calls(), before, "the stage is off: nothing is hashed");
    assert_eq!(packed.damage, None);
    // The seam sees hashing when it happens: one call for each of the 7 instances.
    let mut tracker = DamageTracker::new();
    pack_tracked(&ring, 0, &s, &mut tracker);
    assert_eq!(hash_calls(), before + 7);
}

/// `quads` quads, `lines` lines and `glyphs` glyphs, spread out so none covers another.
fn mixed(quads: usize, lines: usize, glyphs: usize) -> Scene {
    let ink = Rgba(255, 255, 255, 255);
    let mut s = Scene::default();
    for i in 0..quads {
        s.push_quad(Quad {
            bounds: rect(i as f32 * 30.0, 0.0, 20.0, 20.0),
            radii: [0.0; 4],
            fill: ink,
            border_width: 0.0,
            border: ink,
        });
    }
    for i in 0..lines {
        s.push_line(Line {
            from: [i as f32 * 30.0, 50.0],
            to: [i as f32 * 30.0 + 20.0, 70.0],
            width: 2.0,
            color: ink,
        });
    }
    for i in 0..glyphs {
        s.push_glyph(Glyph {
            bounds: rect(i as f32 * 30.0, 100.0, 8.0, 12.0),
            uv: rect(0.0, 0.0, 8.0, 12.0),
            color: ink,
        });
    }
    s
}

/// `fit` fills the arrays in order, so which glyph drops depends on the quads and lines before
/// it: here 1,216 bytes a frame keep every instance of `mixed(8, 2, 5)` but not the fifth
/// glyph of `mixed(10, 0, 5)`. A frame with drops and the frame after it are full damage, in
/// either order of the two.
#[test]
fn a_frame_with_drops_is_full_damage() {
    let ring = Ring::new(2432, 2);
    let (drops, fits) = (|| mixed(10, 0, 5), || mixed(8, 2, 5));
    assert!(pack(&ring, 0, &drops()).0.dropped);
    assert!(!pack(&ring, 0, &fits()).0.dropped);
    let damages = |frames: [Scene; 3]| {
        let mut tracker = DamageTracker::new();
        frames.map(|s| {
            let (packed, _) = pack_tracked(&ring, 0, &s, &mut tracker);
            tracker.commit();
            packed.damage.expect("a tracker was given")
        })
    };
    let is_region = |d: &Damage| matches!(d, Damage::Region(_));
    // Drops, then a frame that fits (full: nothing to compare), then one that compares.
    let [first, second, third] = damages([drops(), fits(), fits()]);
    assert_eq!([first, second], [Damage::Full; 2]);
    assert!(is_region(&third));
    // A frame that fits, one that compares, then drops: full, and the frame after is full too.
    let [first, second, third] = damages([fits(), fits(), drops()]);
    assert_eq!(first, Damage::Full);
    assert!(is_region(&second));
    assert_eq!(third, Damage::Full);
}

#[test]
fn a_missing_slice_is_full_damage() {
    let ring = Ring::new(800, 2);
    let mut tracker = DamageTracker::new();
    let (warm, _) = pack_tracked(&ring, 0, &scene(1, 0, 0), &mut tracker);
    tracker.commit();
    assert_eq!(warm.damage, Some(Damage::Full));
    // A frame index past the ring writes nothing; the frame cannot be compared afterwards.
    let (none, bytes) = pack_tracked(&ring, 2, &scene(1, 0, 0), &mut tracker);
    assert!(none.dropped);
    assert!(bytes.iter().all(|&b| b == 0));
    assert_eq!(none.damage, Some(Damage::Full));
    tracker.commit();
    let (after, _) = pack_tracked(&ring, 0, &scene(1, 0, 0), &mut tracker);
    assert_eq!(after.damage, Some(Damage::Full));
}

/// A full-surface pane in `fill` over a glyph: changing the fill changes the whole surface.
fn pane(fill: Rgba) -> Scene {
    let mut s = Scene::default();
    s.push_quad(Quad {
        bounds: rect(0.0, 0.0, 400.0, 400.0),
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    });
    s.push_glyph(Glyph {
        bounds: rect(20.0, 20.0, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        color: fill,
    });
    s
}

const PANE_A: Rgba = Rgba(200, 0, 0, 255);
const PANE_B: Rgba = Rgba(0, 200, 0, 255);

/// A tracker that has packed a first frame and two whole frames in a row, with the ring those
/// frames used: its next frame is not hashed.
fn tracker_in_a_skip_run(ring: &Ring) -> DamageTracker {
    let mut tracker = DamageTracker::new();
    for fill in [PANE_A, PANE_B, PANE_A] {
        pack_tracked(ring, 0, &pane(fill), &mut tracker);
        tracker.commit();
    }
    tracker
}

#[test]
fn a_skipped_plain_frame_is_packed_unhashed() {
    let ring = Ring::new(1 << 16, 2);
    let mut tracker = tracker_in_a_skip_run(&ring);
    let next = pane(PANE_B);
    let (plain, plain_bytes) = pack(&ring, 0, &next);
    let before = hash_calls();
    let (skipped, bytes) = pack_tracked(&ring, 0, &next, &mut tracker);
    assert_eq!(hash_calls(), before, "a skip run hashes nothing");
    assert_eq!(skipped.damage, Some(Damage::Full));
    assert_eq!(skipped.arrays, plain.arrays);
    assert_eq!(bytes, plain_bytes, "the bytes are the stage-off bytes");
    assert_eq!(
        tracker.commit(),
        Some(4),
        "the frame is pending and commits"
    );
}

#[test]
fn a_skipped_sequenced_frame_is_packed_unhashed() {
    let ring = Ring::new(1 << 16, 2);
    let mut tracker = tracker_in_a_skip_run(&ring);
    let next = pane(PANE_B);
    let mut off = vec![0u8; ring.capacity as usize];
    let numbered = pack_sequenced(&ring, 0, (&next, GlassForm::Fallback), None, |at, data| {
        off[at as usize..at as usize + data.len()].copy_from_slice(data);
    });
    let mut bytes = vec![0u8; ring.capacity as usize];
    let before = hash_calls();
    let skipped = pack_sequenced(
        &ring,
        0,
        (&next, GlassForm::Fallback),
        Some((&mut tracker, facts())),
        |at, data| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        },
    );
    assert_eq!(hash_calls(), before, "a skip run hashes nothing");
    assert!(skipped.sequenced);
    assert_eq!(skipped.damage, Some(Damage::Full));
    assert_eq!(skipped.arrays, numbered.arrays);
    assert_eq!(
        bytes, off,
        "the bytes are the stage-off bytes, numbers included"
    );
    assert_eq!(tracker.commit(), Some(4));
}

#[test]
fn a_skipped_split_frame_is_packed_unhashed() {
    use self::opaque::FrameOrdering;
    let ring = Ring::new(1 << 16, 2);
    let mut tracker = tracker_in_a_skip_run(&ring);
    let next = pane(PANE_B);
    let split = SplitFrame {
        scene: &next,
        glass: GlassForm::Fallback,
        surface: SURFACE,
        ordering: FrameOrdering::Runs,
    };
    let mut off = vec![0u8; ring.capacity as usize];
    let mut runs = Vec::new();
    pack_split(
        &ring,
        0,
        split,
        None,
        |at, data| {
            off[at as usize..at as usize + data.len()].copy_from_slice(data);
        },
        &mut runs,
    );
    let mut bytes = vec![0u8; ring.capacity as usize];
    let before = hash_calls();
    let skipped = pack_split(
        &ring,
        0,
        split,
        Some((&mut tracker, facts())),
        |at, data| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        },
        &mut runs,
    );
    assert_eq!(hash_calls(), before, "a skip run hashes nothing");
    assert!(skipped.split);
    assert_eq!(skipped.damage, Some(Damage::Full));
    assert_eq!(bytes, off);
    assert_eq!(tracker.commit(), Some(4));
}

#[test]
fn a_dropped_frame_in_a_run_is_full() {
    // A frame that does not fit its slice ends through the unhashed path too, whatever the
    // state: the skip run counts it, and it is full damage and pending.
    let ring = Ring::new(1 << 16, 2);
    let mut tracker = tracker_in_a_skip_run(&ring);
    let tiny = Ring::new(64, 2);
    let (dropped, _) = pack_tracked(&tiny, 0, &pane(PANE_B), &mut tracker);
    assert!(dropped.dropped);
    assert_eq!(dropped.damage, Some(Damage::Full));
    assert_eq!(tracker.commit(), Some(4));
}

#[test]
fn glass_packs_its_fallback_quad() {
    use crate::instances::quad_instance_of;
    use crate::test_support::glass_page;
    // The twin holds each surface's fallback quad among its quads, in push order: the page, the
    // bar, the card, the clipped two, the fallback-only one, the scrim.
    let (scene, twin) = (glass_page(true), glass_page(false));
    let quads: Vec<QuadInstance> = [1, 3, 4, 5]
        .map(|i: usize| quad_instance_of(&twin.quads[i]))
        .to_vec();
    let expected: &[u8] = bytemuck::cast_slice(&quads);
    let glass = kind_index(Kind::Glass);
    assert_eq!(scene.instance_counts()[glass], 4);
    assert_eq!(STRIDES[glass], 96);
    let ring = Ring::new(1 << 14, 1);
    let mut tracker = DamageTracker::new();
    let packed_bytes = |tracking: Option<Tracking<'_>>| {
        let mut bytes = vec![0u8; 1 << 14];
        let packed = pack_with(
            &ring,
            0,
            (&scene, GlassForm::Fallback),
            tracking,
            |at, data| {
                bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
            },
        );
        assert!(!packed.dropped);
        let (start, count) = packed.arrays[glass];
        assert_eq!(count, 4);
        let start = start as usize;
        assert_eq!(&bytes[start..start + expected.len()], expected);
        bytes
    };
    // Kind by kind, and in draw order with the damage walk: the same bytes.
    let plain = packed_bytes(None);
    assert_eq!(packed_bytes(Some((&mut tracker, facts()))), plain);
}

/// `scene`'s glass plan on a surface of [`SURFACE`].
fn glass_plan_of(scene: &Scene) -> crate::draw_plan::GlassPlan {
    use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
    let mut plan = GlassPlan::new();
    plan.make(
        (scene, &PictureStamps::ALL),
        facts(),
        &mut BackdropKeys::new(),
    );
    plan
}

#[test]
fn a_frame_with_glass_packs_both_forms() {
    use crate::instances::PLACED_GLASS_SEQUENCE;
    let scene = crate::test_support::glass_page(true);
    let plan = glass_plan_of(&scene);
    let glass = GlassForm::Pass(&plan);
    let fallbacks: Vec<QuadInstance> = scene.glass.iter().map(glass_fallback_of).collect();
    let placed: Vec<GlassInstance> = plan.placed_instances(&scene).collect();
    // The last of the four draws its fallback only, so it has no slot; the others have their places.
    assert_eq!((fallbacks.len(), placed.len()), (4, 3));
    assert!(placed.iter().all(|g| g.backdrop[2] > 0.0));
    let ring = Ring::new(1 << 14, 1);
    let pack = |tracking: Option<Tracking<'_>>, numbered: bool| {
        let mut bytes = vec![0u8; 1 << 14];
        let mut write = |at: u64, data: &[u8]| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        };
        let packed = if numbered {
            pack_sequenced(&ring, 0, (&scene, glass), tracking, &mut write)
        } else {
            pack_with(&ring, 0, (&scene, glass), tracking, &mut write)
        };
        assert!(!packed.dropped);
        (packed, bytes)
    };
    let array = |packed: &Packed, bytes: &[u8], k: usize| {
        let (start, count) = packed.arrays[k];
        let start = start as usize;
        bytes[start..start + count as usize * STRIDES[k] as usize].to_vec()
    };
    let (packed, plain) = pack(None, false);
    let quads = array(&packed, &plain, kind_index(Kind::Glass));
    assert!(quads == bytemuck::cast_slice::<_, u8>(&fallbacks));
    let glasses = array(&packed, &plain, PLACED_GLASS_ARRAY);
    assert!(glasses == bytemuck::cast_slice::<_, u8>(&placed));
    // In draw order with the damage walk: the same bytes.
    let mut tracker = DamageTracker::new();
    assert!(pack(Some((&mut tracker, facts())), false).1 == plain);
    // Numbered: both forms of a surface carry its one number.
    let (packed, numbered) = pack(None, true);
    let quads = array(&packed, &numbered, kind_index(Kind::Glass));
    let glasses = array(&packed, &numbered, PLACED_GLASS_ARRAY);
    let number = |bytes: &[u8], i: usize, stride: usize, at: usize| {
        let at = i * stride + at;
        u32::from_ne_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    };
    let at = sequence_offset(Kind::Glass).expect("a quad's place");
    for i in 0..3 {
        let quad = number(&quads, i, 96, at);
        assert!(quad > 0);
        assert_eq!(number(&glasses, i, 208, PLACED_GLASS_SEQUENCE), quad, "{i}");
    }
    // Without the pass the array is empty, and every other array is where it was.
    let fallback = (&scene, GlassForm::Fallback);
    let mut none = pack_with(&ring, 0, fallback, None, |_, _| {});
    let (with, _) = pack(None, false);
    assert_eq!(none.arrays[PLACED_GLASS_ARRAY].1, 0);
    none.arrays[PLACED_GLASS_ARRAY] = with.arrays[PLACED_GLASS_ARRAY];
    assert_eq!(none.arrays, with.arrays);
}

#[test]
fn a_full_ring_drops_the_glass_first() {
    let scene = crate::test_support::glass_page(true);
    let plan = glass_plan_of(&scene);
    let glass = (&scene, GlassForm::Pass(&plan));
    let whole = pack_with(&Ring::new(1 << 14, 1), 0, glass, None, |_, _| {});
    let (start, count) = whole.arrays[PLACED_GLASS_ARRAY];
    assert_eq!(count, 3);
    // Room for one placed surface and not two: every fallback quad is still there.
    let cut = pack_with(&Ring::new(start + 240, 1), 0, glass, None, |_, _| {});
    assert!(cut.dropped);
    assert_eq!(cut.arrays[PLACED_GLASS_ARRAY].1, 1);
    assert_eq!(cut.arrays[kind_index(Kind::Glass)].1, 4);
}
