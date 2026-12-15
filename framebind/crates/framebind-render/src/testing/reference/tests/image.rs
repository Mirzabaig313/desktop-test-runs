//! The reference's public image and atlases: reading a pixel that is not there is refused, and
//! `Debug` prints sizes, never what was drawn (rule 7 of `AGENTS.md`).

use super::*;

#[test]
#[should_panic(expected = "outside the image")]
fn a_pixel_past_the_right_edge_is_refused() {
    // Without the check, x = width reads the first pixel of the next row.
    let image = Image::filled(Size { w: 3, h: 2 }, [1, 2, 3, 4]);
    image.pixel(3, 0);
}

#[test]
#[should_panic(expected = "outside the image")]
fn a_pixel_below_the_bottom_edge_is_refused() {
    Image::filled(Size { w: 3, h: 2 }, [1, 2, 3, 4]).pixel(0, 2);
}

#[test]
fn the_last_pixel_of_an_image_is_read() {
    let mut image = Image::filled(Size { w: 3, h: 2 }, [1, 2, 3, 4]);
    image.pixel_mut(2, 1).copy_from_slice(&[9, 8, 7, 6]);
    assert_eq!(image.pixel(2, 1), [9, 8, 7, 6]);
    assert_eq!(image.pixel(0, 0), [1, 2, 3, 4]);
}

#[test]
fn image_debug_prints_sizes_and_no_pixel_bytes() {
    let image = Image::filled(Size { w: 3, h: 2 }, [217, 217, 217, 217]);
    let shown = format!("{image:?}");
    assert!(
        shown.contains("width: 3") && shown.contains("pixels_len: 24"),
        "{shown}"
    );
    assert!(!shown.contains("217"), "{shown}");
}

#[test]
fn atlases_debug_prints_sides_and_no_texels() {
    let mut atlases = ReferenceAtlases::new();
    assert!(format!("{atlases:?}").contains("grey_side: None"));
    atlases.apply(&[
        TextureUpload::Resize(8),
        TextureUpload::region(Atlas::Grey, 0, 0, 2, 2, vec![211; 4]),
    ]);
    let shown = format!("{atlases:?}");
    assert!(shown.contains("grey_side: Some(8)"), "{shown}");
    assert!(!shown.contains("211"), "{shown}");
}
