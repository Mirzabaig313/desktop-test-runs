use super::*;

#[test]
fn region_bytes_are_wiped_when_dropped() {
    let regions = [
        TextureUpload::region(Atlas::Grey, 0, 0, 2, 3, vec![200; 6]),
        TextureUpload::region(Atlas::Color, 0, 0, 2, 1, vec![200; 8]),
    ];
    assert_eq!(wiped_by(|| drop(regions)), 6 + 8);
    let steps = [
        TextureUpload::resize(Atlas::Grey, 64),
        TextureUpload::clear(Atlas::Color),
    ];
    assert_eq!(wiped_by(|| drop(steps)), 0, "no bytes to wipe");
}

#[test]
fn upload_debug_hides_place_and_pixels() {
    let grey = TextureUpload::region(
        Atlas::Grey,
        71,
        72,
        3,
        2,
        vec![201, 202, 203, 204, 205, 206],
    );
    let color = TextureUpload::region(Atlas::Color, 74, 75, 1, 1, vec![211, 212, 213, 214]);
    assert_eq!(
        format!("{grey:?}"),
        "Region { w: 3, h: 2, data_len: 6, .. }"
    );
    assert_eq!(
        format!("{color:?}"),
        "ColorRegion { w: 1, h: 1, data_len: 4, .. }"
    );
    let steps = vec![
        TextureUpload::resize(Atlas::Grey, 64),
        grey,
        TextureUpload::clear(Atlas::Color),
        color,
    ];
    let shown = format!("{steps:?} {steps:#?}");
    for byte in (201..=206).chain(211..=214) {
        assert!(!shown.contains(&byte.to_string()), "{byte} is a pixel");
    }
    for place in [71, 72, 74, 75] {
        assert!(!shown.contains(&place.to_string()), "{place} is a place");
    }
    assert!(shown.starts_with("[Resize(64), Region {"), "{shown}");
    assert!(shown.contains("ColorClear"));
}

fn picture_create(slot: u32, pixels: Vec<u8>) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width: 1,
        height: 2,
        opaque: true,
        pixels,
    })
}

#[test]
fn the_upload_debug_prints_no_bytes() {
    let create = picture_create(3, vec![221, 222, 223, 224, 225, 226, 227, 228]);
    let release = TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(4),
    });
    assert_eq!(
        format!("{create:?}"),
        "Picture(Create { slot: 3, width: 1, height: 2, opaque: true, pixels_len: 8 })"
    );
    assert_eq!(format!("{release:?}"), "Picture(Release { slot: 4 })");
    let shown = format!("{:#?}", [create, release]);
    for byte in 221..=228 {
        assert!(!shown.contains(&byte.to_string()), "{byte} is a pixel");
    }
}

#[test]
fn picture_pixels_are_wiped_when_dropped() {
    assert_eq!(wiped_by(|| drop(picture_create(0, vec![200; 8]))), 8);
    let release = TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(0),
    });
    assert_eq!(wiped_by(|| drop(release)), 0, "no bytes to wipe");
}

#[test]
fn a_dropped_create_wipes_its_spare_capacity() {
    // A decoder that packs padded rows in place and truncates leaves pixels past `len`.
    let mut pixels = vec![200; 16];
    pixels.truncate(8);
    assert_eq!(pixels.capacity(), 16);
    assert_eq!(wiped_by(|| drop(picture_create(0, pixels))), 16);
}

#[test]
fn a_dropped_region_wipes_its_spare_capacity() {
    // Glyph pixels past a region's length can still tell what text was shown.
    for atlas in [Atlas::Grey, Atlas::Color] {
        let mut data = vec![200; 16];
        data.truncate(8);
        assert_eq!(data.capacity(), 16);
        let region = TextureUpload::region(atlas, 0, 0, 2, 1, data);
        assert_eq!(wiped_by(|| drop(region)), 16, "{atlas:?}");
    }
}

#[test]
fn wipe_vec_zeroes_the_whole_capacity() {
    let mut pixels = vec![200_u8; 16];
    pixels.truncate(8);
    wipe_vec(&mut pixels);
    assert_eq!(pixels.capacity(), 16, "the block is kept");
    // SAFETY: `pixels` is alive and owns its block of `capacity()` bytes at `as_ptr()`; `vec!`
    // wrote every byte of it and the wipe wrote each again, so all are initialised, and nothing
    // writes the block while this slice lives.
    let block = unsafe { std::slice::from_raw_parts(pixels.as_ptr(), pixels.capacity()) };
    assert!(block.iter().all(|&b| b == 0), "a byte is not wiped");
}

#[test]
fn a_picture_step_belongs_to_no_atlas() {
    assert_eq!(picture_create(0, vec![0; 8]).atlas(), None);
    assert_eq!(TextureUpload::Resize(8).atlas(), Some(Atlas::Grey));
    assert_eq!(TextureUpload::ColorClear.atlas(), Some(Atlas::Color));
}

#[test]
fn a_slot_set_holds_each_slot_once() {
    let mut set = SlotSet::new();
    assert!(set.is_empty());
    let (low, high) = (
        TextureSlot::new(0),
        TextureSlot::new(MAX_PICTURE_TEXTURES - 1),
    );
    assert!(set.insert(high));
    assert!(set.insert(low));
    assert!(!set.insert(low), "already there");
    assert!(set.contains(low) && set.contains(high));
    assert_eq!(set.iter().collect::<Vec<_>>(), [low, high]);
    assert_eq!(format!("{set:?}"), "{0, 127}");
    assert!(set.remove(low));
    assert!(!set.remove(low), "already gone");
    assert!(!set.contains(low));
    let copy = set;
    assert_eq!(copy, set, "a copy, no heap");
}

#[test]
fn a_slot_set_ignores_slots_past_the_bound() {
    let mut set = SlotSet::new();
    for index in [MAX_PICTURE_TEXTURES, MAX_PICTURE_TEXTURES + 1, u32::MAX] {
        let slot = TextureSlot::new(index);
        assert!(!set.insert(slot));
        assert!(!set.contains(slot));
        assert!(!set.remove(slot));
    }
    assert!(set.is_empty());
}

/// A backend that counts its `draw` calls and keeps the clear colour of the last one.
#[derive(Default)]
struct CountingBackend {
    draws: u32,
    last_clear: Option<Rgba>,
}

impl Backend for CountingBackend {
    fn resize(&mut self, _: Size) -> Result<(), RenderError> {
        Ok(())
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        self.draws += 1;
        self.last_clear = Some(frame.clear);
        Ok(FrameStats::default())
    }

    fn purge(&mut self, _: Purge) -> Result<(), RenderError> {
        Ok(())
    }
}

fn packet(clear: Rgba) -> FramePacket {
    FramePacket {
        scene: Scene::default(),
        uploads: Vec::new(),
        clear,
    }
}

#[test]
fn draw_at_defaults_to_draw_whatever_the_time() {
    let mut backend = CountingBackend::default();
    let clear = Rgba(1, 2, 3, 255);
    backend.draw_at(packet(clear), None).expect("draws");
    backend
        .draw_at(packet(clear), Some(16_666_667))
        .expect("draws");
    assert_eq!(backend.draws, 2, "each draw_at is one draw");
    assert_eq!(backend.last_clear, Some(clear));
}

#[test]
fn a_deadline_cuts_later_waits() {
    use std::time::{Duration, Instant};
    let second = Duration::from_secs(1);
    let deadline = BackendDeadline::default();
    assert_eq!(deadline.time_left(second), second, "no deadline");
    deadline.end_by(Instant::now() + Duration::from_millis(500));
    let left = deadline.time_left(second);
    assert!(left <= Duration::from_millis(500), "{left:?}");
    // The first deadline counts: a later one does not give time back.
    deadline.end_by(Instant::now() + 60 * second);
    assert!(deadline.time_left(second) <= Duration::from_millis(500));
    let past = BackendDeadline::default();
    past.end_by(Instant::now());
    assert_eq!(past.time_left(second), Duration::ZERO);
}
