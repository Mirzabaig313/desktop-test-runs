use super::*;

fn create(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width: 1,
        height: 1,
        opaque: true,
        pixels: vec![0; 4],
    })
}

fn release(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(slot),
    })
}

/// Carries out `steps` as a backend does, with a texture for each create but the ones into `refused`.
fn carry_out(book: &mut StampBook, steps: &[TextureUpload], refused: &[u32]) {
    for step in steps {
        match step {
            TextureUpload::Picture(PictureUpload::Create { slot, .. }) => {
                if refused.contains(&slot.index()) {
                    book.refused(*slot);
                } else {
                    book.filled(*slot);
                }
            }
            TextureUpload::Picture(PictureUpload::Release { slot }) => book.emptied(*slot),
            _ => {}
        }
    }
}

#[test]
fn a_frames_numbers_are_known_before_its_steps() {
    let mut book = StampBook::default();
    let frames = [
        vec![create(3), create(0)],
        vec![TextureUpload::Resize(8)],
        // Freed and filled again in one frame, beside one freed.
        vec![release(3), create(3), release(0)],
        vec![release(3)],
    ];
    for steps in &frames {
        let told = book.after(steps);
        carry_out(&mut book, steps, &[]);
        assert_eq!(told, book.stamps);
    }
    assert_eq!(book.stamps, PictureStamps::NONE);
}

#[test]
fn no_picture_takes_the_number_of_another() {
    let slot = TextureSlot::new(5);
    let mut book = StampBook::default();
    let mut seen = Vec::new();
    for _ in 0..3 {
        for steps in [[create(5)], [release(5)]] {
            seen.extend(book.after(&steps).of(slot));
            carry_out(&mut book, &steps, &[]);
        }
    }
    // One the device refused: the number its frame was planned with is not the next picture's.
    let steps = [create(5), create(6)];
    let told = book.after(&steps);
    seen.extend(told.of(slot));
    carry_out(&mut book, &steps, &[5]);
    assert_eq!(book.stamps.of(slot), None);
    let sixth = TextureSlot::new(6);
    assert_eq!(book.stamps.of(sixth), told.of(sixth), "the one after it");
    seen.extend(book.after(&[create(5)]).of(slot));
    let count = seen.len();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!((count, seen.len()), (5, 5));
}

#[test]
fn a_slot_past_the_bound_has_no_number() {
    let past = TextureSlot::new(MAX_PICTURE_TEXTURES);
    let mut book = StampBook::default();
    book.filled(past);
    assert_eq!(book.stamps, PictureStamps::NONE);
    assert_eq!(PictureStamps::ALL.of(past), None);
}
