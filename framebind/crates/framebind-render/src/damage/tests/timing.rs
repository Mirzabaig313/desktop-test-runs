//! Times the damage tracker while a list scrolls, so that every instance changes. Prints numbers
//! and asserts only that the frames are what they should be. Run it with:
//!
//! `cargo test -p framebind-render --release whole_frame_timing -- --ignored --nocapture
//! --test-threads=1`

use std::hint::black_box;
use std::time::Instant;

use super::*;
use crate::draw_plan::GlassForm;
use crate::pack::{Ring, Tracking, pack_instances, pack_sequenced, pack_with};

const ROWS: usize = 250;
const GLYPHS_PER_ROW: usize = 5;
const PHONE: Size = Size { w: 1268, h: 2756 };
const TIMED_FRAMES: usize = 2_000;
const WARM_FRAMES: usize = 200;

/// A list scrolled by `dy`. Its rows fill the surface.
fn list_scene(dy: f32) -> Scene {
    let row_h = PHONE.h as f32 / ROWS as f32;
    let mut scene = Scene::default();
    for row in 0..ROWS {
        let y = row as f32 * row_h + dy;
        if row % 10 == 0 {
            scene.push_shadow(Shadow {
                bounds: rect(16.0, y, 1236.0, row_h),
                radius: 12.0,
                blur: 8.0,
                color: Rgba(0, 0, 0, 60),
            });
        }
        scene.push_quad(quad(0.0, y, PHONE.w as f32, row_h - 1.0, BLUE));
        for g in 0..GLYPHS_PER_ROW {
            scene.push_glyph(Glyph {
                bounds: rect(24.0 + g as f32 * 40.0, y + 4.0, 12.0, 14.0),
                uv: rect(0.0, 0.0, 8.0, 8.0),
                color: GREEN,
            });
        }
    }
    scene
}

fn phone_facts() -> FrameFacts {
    FrameFacts {
        surface: PHONE,
        clear: CLEAR,
        atlas_uploaded: false,
    }
}

struct Collect(Vec<(Kind, Vec<u8>)>);

impl InstanceSink for Collect {
    fn instance<T: Pod>(&mut self, kind: Kind, instance: &T, _clip: Rect, _reach: Option<Bounds>) {
        self.0.push((kind, bytes_of(instance).to_vec()));
    }

    fn placed_glass(&mut self, surface: &PlacedGlass, clip: Rect, reach: Option<Bounds>) {
        self.instance(Kind::Glass, &surface.instance, clip, reach);
    }

    fn picture(
        &mut self,
        instance: &PictureInstance,
        _slot: TextureSlot,
        clip: Rect,
        reach: Option<Bounds>,
    ) {
        self.instance(Kind::Picture, instance, clip, reach);
    }
}

/// The average over [`TIMED_FRAMES`], after [`WARM_FRAMES`].
fn per_frame_us(mut frame: impl FnMut(usize)) -> f64 {
    for i in 0..WARM_FRAMES {
        frame(i);
    }
    let start = Instant::now();
    for i in 0..TIMED_FRAMES {
        frame(i);
    }
    start.elapsed().as_secs_f64() * 1e6 / TIMED_FRAMES as f64
}

/// Kind by kind, or in draw order with paint-order numbers.
#[derive(Clone, Copy)]
enum Packing {
    Plain,
    Sequenced,
}

/// In microseconds per frame.
struct Timed {
    all: f64,
    hashed: f64,
    unhashed: f64,
    hashed_frames: usize,
}

/// Packs the two scenes in turn, so that every frame changes. `tracker` is `None` for no damage
/// tracking.
fn pack_alternating(
    scenes: &[Scene; 2],
    packing: Packing,
    mut tracker: Option<&mut DamageTracker>,
) -> Timed {
    let ring = Ring::new(8 << 20, 2);
    let mut bytes = vec![0_u8; 8 << 20];
    let mut sums = [0.0_f64; 2];
    let mut counts = [0_usize; 2];
    let mut frame = |i: usize, timed: bool| {
        let scene = &scenes[i % 2];
        let write = |at: u64, data: &[u8]| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        };
        let hashes_before = hash_calls();
        let start = Instant::now();
        match (tracker.as_deref_mut(), packing) {
            (None, Packing::Plain) => {
                black_box(pack_instances(&ring, 0, scene, GlassForm::Fallback, write));
            }
            (None, Packing::Sequenced) => {
                black_box(pack_sequenced(
                    &ring,
                    0,
                    (scene, GlassForm::Fallback),
                    None,
                    write,
                ));
            }
            (Some(tracker), packing) => {
                let tracking: Tracking<'_> = (&mut *tracker, phone_facts());
                black_box(match packing {
                    Packing::Plain => pack_with(
                        &ring,
                        0,
                        (scene, GlassForm::Fallback),
                        Some(tracking),
                        write,
                    ),
                    Packing::Sequenced => pack_sequenced(
                        &ring,
                        0,
                        (scene, GlassForm::Fallback),
                        Some(tracking),
                        write,
                    ),
                });
                black_box(tracker.region_for_image(Some(tracker.committed())));
                tracker.commit();
            }
        }
        let elapsed = start.elapsed().as_secs_f64() * 1e6;
        if timed {
            let class = usize::from(hash_calls() > hashes_before);
            sums[class] += elapsed;
            counts[class] += 1;
        }
    };
    for i in 0..WARM_FRAMES {
        frame(i, false);
    }
    for i in 0..TIMED_FRAMES {
        frame(i, true);
    }
    let mean = |class: usize| sums[class] / counts[class].max(1) as f64;
    Timed {
        all: (sums[0] + sums[1]) / TIMED_FRAMES as f64,
        hashed: mean(1),
        unhashed: mean(0),
        hashed_frames: counts[1],
    }
}

fn print_case(name: &str, timed: &Timed) {
    println!(
        "  {name:<34} {:8.1} us/frame   hashed {:8.1} ({} frames)   unhashed {:8.1}",
        timed.all, timed.hashed, timed.hashed_frames, timed.unhashed
    );
}

#[test]
#[ignore = "a timing measurement: run it in release with --ignored --nocapture"]
fn whole_frame_timing() {
    let scenes = [list_scene(0.0), list_scene(1.0)];
    let instances: usize = scenes[0].instance_counts().iter().sum();

    let mut collected = Collect(Vec::new());
    walk_scene(&mut collected, &scenes[0], GlassForm::Fallback);
    assert_eq!(collected.0.len(), instances);

    let mut probe = DamageTracker::new();
    frame(&mut probe, &scenes[0]);
    let first = probe.track(&scenes[1], phone_facts());
    let whole = match first {
        Damage::Full => true,
        Damage::Region(_) => probe.region_for_image(Some(probe.committed())) == Damage::Full,
    };
    assert!(whole, "the two scenes must differ over most of the surface");

    println!("whole-frame timing, host, release: {instances} instances, {ROWS} rows");
    for (name, packing) in [("plain", Packing::Plain), ("sequenced", Packing::Sequenced)] {
        let off = pack_alternating(&scenes, packing, None);
        let on = pack_alternating(&scenes, packing, Some(&mut DamageTracker::new()));
        set_stub_hash(true);
        let stubbed = pack_alternating(&scenes, packing, Some(&mut DamageTracker::new()));
        set_stub_hash(false);
        print_case(&format!("{name}: stage off"), &off);
        print_case(&format!("{name}: stage on"), &on);
        print_case(&format!("{name}: stage on, stand-in hash"), &stubbed);
    }

    let hash_alone = per_frame_us(|_| {
        for (kind, bytes) in &collected.0 {
            black_box(hash_instance(*kind, bytes));
        }
    });

    let mut tracker = DamageTracker::new();
    frame(&mut tracker, &scenes[0]);
    tracker.track(&scenes[1], phone_facts());
    let committed = tracker.committed();
    let region_step = per_frame_us(|_| {
        black_box(tracker.region_for_image(Some(committed)));
    });

    println!("  hash alone (hash_instance x all)   {hash_alone:8.1} us/frame");
    println!("  region step (region_for_image)     {region_step:8.3} us/call");
}
