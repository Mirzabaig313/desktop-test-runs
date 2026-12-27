use std::sync::Arc;

use zeroize::Zeroizing;

use super::fake::{FakeDecoder, FakeReader};
use super::*;
use crate::plugin::CancelToken;
use crate::test_support::painter;
use crate::{App, BuildCx};

fn empty_app() -> App {
    App::new(painter(), || |cx: &mut BuildCx| cx.element())
}

fn pixels(len: usize) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(vec![7; len])
}

#[test]
fn a_decoded_image_refuses_a_wrong_length() {
    assert_eq!(
        DecodedImage::new(4, 2, true, pixels(31)).map(|_| ()),
        Err(ImageError::Malformed)
    );
    assert_eq!(
        DecodedImage::new(4, 2, true, pixels(33)).map(|_| ()),
        Err(ImageError::Malformed)
    );
    let image = DecodedImage::new(4, 2, true, pixels(32)).expect("4 x 2 x 4 bytes");
    assert_eq!((image.width_px(), image.height_px()), (4, 2));
    assert!(image.is_opaque());
    assert_eq!(image.pixels().len(), 32);
    assert_eq!(image.into_pixels().len(), 32);
}

#[test]
fn a_decoded_image_refuses_a_zero_side() {
    assert_eq!(
        DecodedImage::new(0, 2, false, pixels(0)).map(|_| ()),
        Err(ImageError::Malformed)
    );
    assert_eq!(
        DecodedImage::new(2, 0, false, pixels(0)).map(|_| ()),
        Err(ImageError::Malformed)
    );
}

#[test]
fn a_decoded_image_refuses_sides_past_the_cap() {
    let past = MAX_IMAGE_SIDE_PX + 1;
    assert_eq!(
        DecodedImage::new(past, 1, false, pixels(past as usize * 4)).map(|_| ()),
        Err(ImageError::TooManyPixels)
    );
    assert_eq!(
        DecodedImage::new(1, past, false, pixels(past as usize * 4)).map(|_| ()),
        Err(ImageError::TooManyPixels)
    );
    let at = MAX_IMAGE_SIDE_PX;
    assert!(DecodedImage::new(at, 1, false, pixels(at as usize * 4)).is_ok());
}

#[test]
fn a_decoded_image_refuses_bytes_past_the_cap() {
    // 2,048 x 2,048 x 4 is the 16 MiB cap exactly; one row more is past it.
    let side = 2_048_u32;
    let at = side as usize * side as usize * 4;
    assert_eq!(at, MAX_DECODED_IMAGE_BYTES);
    assert!(DecodedImage::new(side, side, true, pixels(at)).is_ok());
    let past = at + side as usize * 4;
    assert_eq!(
        DecodedImage::new(side, side + 1, true, pixels(past)).map(|_| ()),
        Err(ImageError::TooManyPixels)
    );
    // Sides within the side cap whose bytes alone are past the byte cap are refused.
    assert_eq!(
        DecodedImage::new(MAX_IMAGE_SIDE_PX, MAX_IMAGE_SIDE_PX, true, pixels(0)).map(|_| ()),
        Err(ImageError::TooManyPixels)
    );
}

#[test]
fn a_header_is_checked_against_the_source_caps() {
    assert_eq!(ImageHeader::new(0, 10), Err(ImageError::Malformed));
    assert_eq!(ImageHeader::new(10, 0), Err(ImageError::Malformed));
    let past = MAX_SOURCE_SIDE_PX + 1;
    assert_eq!(ImageHeader::new(past, 1), Err(ImageError::TooManyPixels));
    assert_eq!(ImageHeader::new(1, past), Err(ImageError::TooManyPixels));
    assert!(ImageHeader::new(MAX_SOURCE_SIDE_PX, 1).is_ok());
    // 10,800 x 10,000 is the pixel cap exactly; one row more is past it.
    let at = ImageHeader::new(10_800, 10_000).expect("at the pixel cap");
    assert_eq!(at.pixels(), MAX_SOURCE_PIXELS);
    assert_eq!(
        ImageHeader::new(10_800, 10_001),
        Err(ImageError::TooManyPixels)
    );
    assert_eq!(
        ImageHeader::new(MAX_SOURCE_SIDE_PX, MAX_SOURCE_SIDE_PX),
        Err(ImageError::TooManyPixels)
    );
}

#[test]
fn a_decode_ask_is_clamped_to_the_cap() {
    let ask = DecodeAsk::new(0, MAX_IMAGE_SIDE_PX + 1);
    assert_eq!(
        (ask.max_width_px(), ask.max_height_px()),
        (1, MAX_IMAGE_SIDE_PX)
    );
    let ask = DecodeAsk::new(320, 640);
    assert_eq!((ask.max_width_px(), ask.max_height_px()), (320, 640));
}

#[test]
fn asset_paths_refuse_climbing_and_absolute() {
    for bad in [
        "a/../b",
        "../b",
        "a/..",
        "a\\..\\b",
        "./a",
        "a/./b",
        "/a/b",
        "\\a\\b",
        "a//b",
        "a/",
        "",
        // A drive prefix replaces the asset folder on a Windows `join`, with or without a
        // root, and a name with a colon is an NTFS alternate data stream.
        "C:x",
        "C:\\x",
        "C:..\\x",
        "a.png:stream",
    ] {
        assert_eq!(
            AssetPath::new(bad).map(|_| ()),
            Err(ImageError::Malformed),
            "{} bytes",
            bad.len()
        );
    }
    for good in ["a.png", "images/a.png", "images/..a.png", "images/a..png"] {
        let path = AssetPath::new(good).expect("a relative path");
        assert_eq!(path.as_str(), good);
    }
}

#[test]
fn asset_paths_past_the_bound_are_refused() {
    let at = "a".repeat(MAX_ASSET_PATH_BYTES);
    assert!(AssetPath::new(&at).is_ok());
    let past = "a".repeat(MAX_ASSET_PATH_BYTES + 1);
    assert_eq!(AssetPath::new(&past).map(|_| ()), Err(ImageError::TooLarge));
    // The bound counts bytes, not characters: 512 two-byte characters are at it.
    let wide = "é".repeat(MAX_ASSET_PATH_BYTES / 2);
    assert!(AssetPath::new(&wide).is_ok());
    let wider = format!("{wide}a");
    assert_eq!(
        AssetPath::new(&wider).map(|_| ()),
        Err(ImageError::TooLarge)
    );
}

#[test]
fn asset_paths_refuse_control_characters() {
    for bad in [
        "a\0.png",
        "a\n.png",
        "a\t.png",
        "a\u{1f}.png",
        "a\u{7f}.png",
    ] {
        assert_eq!(
            AssetPath::new(bad).map(|_| ()),
            Err(ImageError::Malformed),
            "{} bytes",
            bad.len()
        );
    }
    assert!(
        AssetPath::new("a\u{a0}.png").is_ok(),
        "U+00A0 is not a control"
    );
}

#[test]
fn file_paths_refuse_relative_and_nul() {
    for bad in ["a/b.png", "./b.png", "", "~/b.png", "/data/a\0b.png"] {
        assert_eq!(
            FilePath::new(bad).map(|_| ()),
            Err(ImageError::Malformed),
            "{} bytes",
            bad.len()
        );
    }
    let path = FilePath::new("/data/user/0/app/files/b.png").expect("an absolute path");
    assert_eq!(path.as_str(), "/data/user/0/app/files/b.png");
}

#[test]
fn a_drive_path_is_a_file_path() {
    for good in [
        r"C:\pictures\b.png",
        "C:/pictures/b.png",
        r"z:\b.png",
        r"C:\",
    ] {
        let path = FilePath::new(good).expect("a drive path");
        assert_eq!(path.as_str(), good);
    }
    let nul = FilePath::new("C:\\a\0b.png").map(|_| ());
    assert_eq!(nul, Err(ImageError::Malformed));
}

#[test]
fn a_relative_drive_path_is_refused() {
    for bad in [
        "C:x",
        "C:",
        "C",
        r"C:..\x",
        r"CC:\x",
        r":\x",
        r"1:\x",
        "\u{e9}:/x",
        r" C:\x",
        r"\x",
        r"\\server\share\x",
        r"\\?\C:\x",
    ] {
        let refused = FilePath::new(bad).map(|_| ());
        assert_eq!(refused, Err(ImageError::Malformed), "{bad}");
    }
}

#[test]
fn file_paths_past_the_bound_are_refused() {
    let at = format!("/{}", "a".repeat(MAX_FILE_PATH_BYTES - 1));
    assert!(FilePath::new(&at).is_ok());
    let past = format!("/{}", "a".repeat(MAX_FILE_PATH_BYTES));
    assert_eq!(FilePath::new(&past).map(|_| ()), Err(ImageError::TooLarge));
}

#[test]
fn image_error_display_is_fixed_text() {
    let all = [
        ImageError::TooLarge,
        ImageError::TooManyPixels,
        ImageError::Malformed,
        ImageError::Unsupported,
        ImageError::Platform,
        ImageError::OutOfMemory,
        ImageError::Unavailable,
        ImageError::NotFound,
        ImageError::Io,
        ImageError::Load,
        ImageError::Cancelled,
        ImageError::CacheFull,
    ];
    let mut seen = Vec::new();
    for error in all {
        let text = error.to_string();
        assert!(
            text.starts_with("the ") || text.starts_with("no "),
            "{error:?}"
        );
        assert!(!text.contains('{') && !text.contains('/'), "{error:?}");
        assert!(!seen.contains(&text), "{error:?} shares its text");
        seen.push(text);
    }
}

#[test]
fn image_debug_prints_sizes_only() {
    let mut rows = Zeroizing::new(b"secret-pixel-row".to_vec());
    rows.extend_from_slice(b"secret-pixel-row");
    let image = DecodedImage::new(2, 4, false, rows).expect("2 x 4 x 4 bytes");
    let shown = format!("{image:?}");
    assert_eq!(
        shown,
        "DecodedImage { width_px: 2, height_px: 4, opaque: false, len: 32 }"
    );
    let asset = AssetPath::new("private/holiday.png").expect("a relative path");
    assert_eq!(format!("{asset:?}"), "AssetPath { len: 19 }");
    let file = FilePath::new("/private/holiday.png").expect("an absolute path");
    assert_eq!(format!("{file:?}"), "FilePath { len: 20 }");
}

#[test]
fn the_core_fakes_answer_through_the_ports() {
    let header = ImageHeader::new(300, 100).expect("within the caps");
    let decoder: Arc<dyn ImageDecoder> = Arc::new(FakeDecoder::new(header, true));
    let live = CancelToken::new();
    assert_eq!(decoder.header(b"x", &live), Ok(header));
    assert_eq!(decoder.header(b"", &live), Err(ImageError::Malformed));
    let image = decoder
        .decode(b"x", DecodeAsk::new(128, 128), &live)
        .expect("the fake decodes any bytes");
    assert_eq!((image.width_px(), image.height_px()), (128, 100));
    assert!(image.is_opaque());

    let reader = Arc::new(FakeReader::new(b"encoded"));
    let assets: Arc<dyn AssetReader> = reader.clone();
    let files: Arc<dyn FileReader> = reader;
    let asset = AssetPath::new("a.png").expect("a relative path");
    let file = FilePath::new("/a.png").expect("an absolute path");
    assert_eq!(assets.read(&asset, 7, &live).map(|b| b.len()), Ok(7));
    assert_eq!(
        assets.read(&asset, 6, &live).map(|b| b.len()),
        Err(ImageError::TooLarge)
    );
    assert_eq!(files.read(&file, 7, &live).map(|b| b.len()), Ok(7));
}

#[test]
fn a_cancelled_token_stops_each_core_fake() {
    let header = ImageHeader::new(8, 8).expect("within the caps");
    let decoder = FakeDecoder::new(header, true);
    let reader = FakeReader::new(b"encoded");
    let asset = AssetPath::new("a.png").expect("a relative path");
    let file = FilePath::new("/a.png").expect("an absolute path");
    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert_eq!(decoder.header(b"x", &cancelled), Err(ImageError::Cancelled));
    assert_eq!(
        decoder
            .decode(b"x", DecodeAsk::new(8, 8), &cancelled)
            .map(|_| ()),
        Err(ImageError::Cancelled)
    );
    assert_eq!(
        AssetReader::read(&reader, &asset, 64, &cancelled).map(|_| ()),
        Err(ImageError::Cancelled)
    );
    assert_eq!(
        FileReader::read(&reader, &file, 64, &cancelled).map(|_| ()),
        Err(ImageError::Cancelled)
    );
}

#[test]
fn the_app_holds_each_port_until_replaced() {
    let header = ImageHeader::new(8, 8).expect("within the caps");
    let decoder = Arc::new(FakeDecoder::new(header, false));
    let assets = Arc::new(FakeReader::new(b"a"));
    let files = Arc::new(FakeReader::new(b"f"));
    let mut app = empty_app();
    app.set_image_decoder(Some(decoder.clone()));
    app.set_asset_reader(Some(assets.clone()));
    app.set_file_reader(Some(files.clone()));
    assert_eq!(Arc::strong_count(&decoder), 2, "the app holds the decoder");
    assert_eq!(
        Arc::strong_count(&assets),
        2,
        "the app holds the asset reader"
    );
    assert_eq!(
        Arc::strong_count(&files),
        2,
        "the app holds the file reader"
    );

    app.set_image_decoder(Some(Arc::new(FakeDecoder::new(header, true))));
    app.set_asset_reader(Some(Arc::new(FakeReader::new(b"b"))));
    app.set_file_reader(Some(Arc::new(FakeReader::new(b"g"))));
    assert_eq!(
        Arc::strong_count(&decoder),
        1,
        "a replaced decoder is dropped"
    );
    assert_eq!(
        Arc::strong_count(&assets),
        1,
        "a replaced asset reader is dropped"
    );
    assert_eq!(
        Arc::strong_count(&files),
        1,
        "a replaced file reader is dropped"
    );
}

#[test]
fn the_app_drops_its_ports_with_itself() {
    let header = ImageHeader::new(8, 8).expect("within the caps");
    let decoder = Arc::new(FakeDecoder::new(header, false));
    let reader = Arc::new(FakeReader::new(b"a"));
    let mut app = empty_app();
    app.set_image_decoder(Some(decoder.clone()));
    app.set_asset_reader(Some(reader.clone()));
    app.set_file_reader(Some(reader.clone()));
    assert_eq!(Arc::strong_count(&reader), 3);
    drop(app);
    assert_eq!(Arc::strong_count(&decoder), 1);
    assert_eq!(Arc::strong_count(&reader), 1);
}

#[test]
fn a_none_setter_drops_the_apps_clone() {
    let header = ImageHeader::new(8, 8).expect("within the caps");
    let decoder = Arc::new(FakeDecoder::new(header, false));
    let assets = Arc::new(FakeReader::new(b"a"));
    let files = Arc::new(FakeReader::new(b"f"));
    let mut app = empty_app();
    app.set_image_decoder(Some(decoder.clone()));
    app.set_asset_reader(Some(assets.clone()));
    app.set_file_reader(Some(files.clone()));
    let counts = || {
        [
            Arc::strong_count(&decoder),
            Arc::strong_count(&assets),
            Arc::strong_count(&files),
        ]
    };
    assert_eq!(counts(), [2, 2, 2], "the app holds a clone of each port");

    app.set_image_decoder(None);
    app.set_asset_reader(None);
    app.set_file_reader(None);
    assert_eq!(counts(), [1, 1, 1], "`None` drops the app's clone of each");
}
