//! A frame whose own damage passes [`MAX_DAMAGE_PERCENT`] mid-walk stops its region work and ends
//! as full damage, and still hashes every instance so the next frame has a baseline.

use super::*;

const ROWS: usize = 20;

/// 20 rows of 400 x 20 px over the 400 x 400 surface: the first `changed` in green, the rest red.
fn rows(changed: usize) -> Scene {
    let mut scene = Scene::default();
    for row in 0..ROWS {
        let fill = if row < changed { GREEN } else { RED };
        scene.push_quad(quad(0.0, 20.0 * row as f32, 400.0, 20.0, fill));
    }
    scene
}

#[test]
fn half_the_surface_stays_a_region() {
    let mut tracker = warmed(&rows(0));
    let Damage::Region(region) = frame(&mut tracker, &rows(10)) else {
        panic!("half the surface is not past the rule");
    };
    assert_eq!(region.bounds(), px(0, 0, 400, 200));
}

#[test]
fn past_half_the_surface_is_full_damage() {
    let mut tracker = warmed(&rows(0));
    assert_eq!(tracker.track(&rows(11), facts()), Damage::Full);
    assert_eq!(tracker.frame_damage(), Some(Damage::Full));
}

#[test]
fn whole_frames_hash_every_instance() {
    let mut tracker = warmed(&rows(0));
    let before = hash_calls();
    tracker.track(&rows(ROWS), facts());
    assert_eq!(hash_calls() - before, ROWS);
    let mut fresh = DamageTracker::new();
    fresh.track(&rows(ROWS), facts());
    assert_eq!(tracker.hashes(), fresh.hashes());
}

#[test]
fn the_next_frame_compares_with_a_whole_one() {
    let mut tracker = warmed(&rows(0));
    assert_eq!(frame(&mut tracker, &rows(ROWS)), Damage::Full);
    // One row back to red: only that row differs from the frame before.
    let mut back = Scene::default();
    for row in 0..ROWS {
        let fill = if row == 7 { RED } else { GREEN };
        back.push_quad(quad(0.0, 20.0 * row as f32, 400.0, 20.0, fill));
    }
    assert_eq!(rects(frame(&mut tracker, &back)), [px(0, 140, 400, 20)]);
}

#[test]
fn a_frame_past_half_the_surface_allocates_nothing() {
    let scenes = [rows(0), rows(ROWS)];
    let mut tracker = DamageTracker::new();
    let (mut saturated, mut hashed) = (0, 0);
    let ops = heap_ops(|| {
        for i in 0..6 {
            let before = hash_calls();
            let own = tracker.track(&scenes[i % 2], facts());
            tracker.region_for_image(Some(tracker.committed()));
            tracker.commit();
            // Ending the skip run keeps every frame hashed, so every one is walked and saturated.
            tracker.end_skip();
            saturated += usize::from(own == Damage::Full);
            hashed += hash_calls() - before;
        }
    });
    assert_eq!(ops, 0);
    assert_eq!((saturated, hashed), (6, 6 * ROWS));
}
