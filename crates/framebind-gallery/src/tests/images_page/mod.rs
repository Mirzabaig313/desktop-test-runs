//! The Images page, with the test harness's fake decoder and assets.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use accesskit::{Role, TreeUpdate};
use framebind_core::image::{AssetReader, ImageDecoder};
use framebind_core::{BuildCx, ElementId, Signal, View, signal};
use framebind_test::images::{FakeAssets, FakeDecoder};
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{SOFT, icons, show_when};

use super::accessibility::{one, tree};
use super::{BAR_TOP_PX, FRAME_NS, Phone, SCALE, phone};
use crate::Page;
use crate::images::photos::{self, PHOTOS};
use crate::tests::support::wake_channel;

mod hostile;
mod look;
mod no_photos;
mod sources;

/// The longest wait for one decode.
const WAIT: Duration = Duration::from_secs(10);
const MAX_WAITS: usize = 256;

/// The photos in the gallery app's assets.
const ASSETS: &str = "../../android/gallery/src/main/assets/images";
/// The desktop gallery's own copies.
const DESKTOP_ASSETS: &str = "../framebind-gallery-desktop/assets/images";

/// A phone with the fake decoder and all photos, and the channel its pool wakes on.
fn phone_with_pictures() -> (Phone, Receiver<()>) {
    let mut p = phone();
    let assets = photo_assets();
    p.app
        .set_image_decoder(Some(Arc::new(FakeDecoder::new()) as Arc<dyn ImageDecoder>));
    p.app.set_asset_reader(Some(assets as Arc<dyn AssetReader>));
    let woke = wake_channel(&mut p.app);
    (p, woke)
}

/// One colour for each photo, so that no two share a picture.
fn photo_assets() -> Arc<FakeAssets> {
    let assets = Arc::new(FakeAssets::new());
    for (i, photo) in PHOTOS.iter().enumerate() {
        let colour = [i as u8 * 7, 90, 160, 255];
        assets.insert(
            &photos::path(&photos::file_on(photo.file, photos::READS_HEIF)),
            FakeDecoder::encode(640, 426, colour),
        );
    }
    assets
}

fn image_nodes(p: &mut Phone) -> Vec<String> {
    let u = tree(&mut p.app);
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Image)
        .map(|(_, n)| n.label().unwrap_or_default().to_owned())
        .collect()
}

/// The list builds rows past the screen's edge too, and those draw nothing.
fn photos_on_screen(p: &mut Phone) -> usize {
    photo_nodes_above(&tree(&mut p.app), f64::from(BAR_TOP_PX / SCALE))
}

/// The photo nodes of `u` between the top and `bottom`, in dp.
fn photo_nodes_above(u: &TreeUpdate, bottom: f64) -> usize {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Image)
        .filter(|(_, n)| PHOTOS.iter().any(|photo| n.label() == Some(photo.label)))
        .filter(|(_, n)| n.bounds().is_some_and(|b| b.y1 > 0.0 && b.y0 < bottom))
        .count()
}

/// Settles and waits for the pool until as many pictures are drawn as photos are on screen.
fn show_pictures(p: &mut Phone, woke: &Receiver<()>) {
    for _ in 0..MAX_WAITS {
        let scene = p.settle();
        p.app.take_picture_uploads();
        let on_screen = photos_on_screen(p);
        if on_screen > 0 && scene.picture_instances().len() >= on_screen {
            return;
        }
        woke.recv_timeout(WAIT).expect("a decode wakes the app");
        p.app.deliver_plugin();
    }
    panic!("the page's pictures were never all shown");
}

#[test]
fn the_images_page_opens_from_home() {
    assert_eq!(Page::ALL.len(), 12);
    assert_eq!(Page::ALL.last(), Some(&Page::Images), "the last page");
    assert_eq!(Page::Images.title(), "Images");
    assert_eq!(Page::Images.subtitle(), "Photos, avatars, illustrations");
    assert_eq!(Page::Images.icon().name, icons::IMAGE.name);
    assert_eq!(Page::Images.count(), None);

    let mut p = phone();
    p.open(Page::Images.index());
    assert_eq!(p.depth(), 2, "the Images row opens its page");
    let u = tree(&mut p.app);
    one(&u, Role::Heading, "Images");
    assert_eq!(
        image_nodes(&mut p).first().map(String::as_str),
        Some(photos::HERO_LABEL)
    );
}

#[test]
fn every_thumbnail_is_labelled_or_hidden() {
    for photo in &PHOTOS {
        assert!(!photo.label.trim().is_empty(), "{} has a label", photo.file);
    }
    let mut p = phone();
    p.open(Page::Images.index());
    // A screen at a time, until every photo's thumbnail was in the tree.
    let mut seen: Vec<String> = Vec::new();
    for _ in 0..60 {
        for label in image_nodes(&mut p) {
            assert!(!label.trim().is_empty(), "an image node with no label");
            if !seen.contains(&label) {
                seen.push(label);
            }
        }
        // Slowly, so that no fling carries a row past between two looks.
        let (x, y) = (500.0, 1800.0);
        p.drag((x, y), (x, y - 300.0), 30, 40);
        p.settle();
    }
    for photo in &PHOTOS {
        assert!(
            seen.iter().any(|l| l == photo.label),
            "{} was met",
            photo.label
        );
    }
}

#[test]
fn the_network_path_names_a_photo_in_the_assets() {
    // The lab server serves the assets folder, so a path without a file would be a 404.
    for (reads_heif, folder) in [(true, ASSETS), (false, DESKTOP_ASSETS)] {
        let path = crate::images::sources::network_path(reads_heif);
        let file = path.strip_prefix("/images/").expect("served from /images/");
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
        assert!(folder.join(file).is_file(), "{file} is in the assets");
    }
}

#[test]
fn no_desktop_photo_is_heif() {
    for photo in &PHOTOS {
        let file = photos::file_on(photo.file, false);
        assert!(!file.ends_with(".heic"), "{file}");
        assert_eq!(photos::file_on(photo.file, true), photo.file);
    }
}

/// The desktop folder holds the four copies, a source line for each, and nothing else.
#[test]
fn every_photo_has_a_file_on_each_system() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (shared, desktop) = (root.join(ASSETS), root.join(DESKTOP_ASSETS));
    let mut copies = Vec::new();
    for photo in &PHOTOS {
        assert!(shared.join(photo.file).is_file(), "{}", photo.file);
        let file = photos::file_on(photo.file, false);
        if file == photo.file {
            assert!(!desktop.join(photo.file).exists(), "{file} is there twice");
        } else {
            assert!(!shared.join(&*file).exists(), "{file} would ship to phones");
            assert!(desktop.join(&*file).is_file(), "{file}");
            copies.push(file.into_owned());
        }
    }
    copies.sort();
    let mut found: Vec<String> = std::fs::read_dir(&desktop)
        .expect("the desktop's photos")
        .map(|entry| entry.expect("an entry").file_name())
        .map(|name| name.into_string().expect("a plain name"))
        .filter(|name| name != "SOURCES.txt")
        .collect();
    found.sort();
    assert_eq!(found, copies);
    let sources = std::fs::read_to_string(desktop.join("SOURCES.txt")).expect("SOURCES.txt");
    let shared_sources = std::fs::read_to_string(shared.join("SOURCES.txt")).expect("SOURCES.txt");
    let rights = |sources: &str, file: &str| {
        let line = sources
            .lines()
            .find(|l| l.split(" | ").next() == Some(file));
        let fields = line.map(|l| l.split(" | ").map(str::to_owned).collect::<Vec<_>>());
        fields.unwrap_or_else(|| panic!("{file} has a source line"))[1..3].to_vec()
    };
    for file in copies {
        let heif = file.replace(".jpg", ".heic");
        assert_eq!(
            rights(&sources, &file),
            rights(&shared_sources, &heif),
            "{file}"
        );
    }
}

/// Of a JPEG's application and comment segments, only the first, `JFIF`, may be there.
#[test]
fn the_desktop_photos_hold_no_metadata() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(DESKTOP_ASSETS);
    for photo in PHOTOS.iter().filter(|p| p.file.ends_with(".heic")) {
        let file = photos::file_on(photo.file, false);
        let bytes = std::fs::read(folder.join(&*file)).expect("the copy");
        assert_eq!(bytes[..4], [0xff, 0xd8, 0xff, 0xe0], "{file}: a JFIF file");
        let mut at = 2;
        while bytes[at + 1] != 0xda {
            let marker = bytes[at + 1];
            assert!(
                at == 2 || !matches!(marker, 0xe0..=0xef | 0xfe),
                "{file}: {marker:x}"
            );
            at += 2 + usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        }
    }
}

#[test]
fn every_photo_has_a_source_line() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(ASSETS);
    let sources = std::fs::read_to_string(folder.join("SOURCES.txt")).expect("SOURCES.txt");
    let lines: Vec<&str> = sources
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .collect();
    assert_eq!(PHOTOS.len(), 36);
    assert_eq!(
        lines.len(),
        PHOTOS.len(),
        "one line for each photo, no more"
    );
    let mut total = 0_u64;
    for photo in &PHOTOS {
        let line = lines
            .iter()
            .find(|l| l.split(" | ").next() == Some(photo.file))
            .unwrap_or_else(|| panic!("{} has a source line", photo.file));
        let fields: Vec<&str> = line.split(" | ").collect();
        assert_eq!(fields.len(), 4, "{line}");
        assert!(
            ["CC0 1.0", "Public domain"].contains(&fields[1]),
            "{}: licence {}",
            photo.file,
            fields[1]
        );
        assert!(
            fields[2].starts_with("https://commons.wikimedia.org/wiki/File:"),
            "{}: a Commons file page",
            photo.file
        );
        let bytes = std::fs::metadata(folder.join(photo.file))
            .unwrap_or_else(|_| panic!("{} is in the assets", photo.file))
            .len();
        total += bytes;
    }
    assert!((2_000_000..4_000_000).contains(&total), "{total} bytes");
    for ext in [".jpg", ".png", ".heic", ".webp"] {
        assert!(
            PHOTOS.iter().any(|p| p.file.ends_with(ext)),
            "a {ext} photo"
        );
    }
}

#[test]
fn the_images_page_at_rest_wants_no_frame() {
    let (mut p, woke) = phone_with_pictures();
    p.open(Page::Images.index());
    show_pictures(&mut p, &woke);
    // Wakes for results already delivered may still be queued.
    while woke.try_recv().is_ok() {}
    assert!(!p.app.deliver_plugin(), "nothing left to deliver");
    assert!(
        p.app.take_picture_uploads().is_empty(),
        "nothing left to upload"
    );
    p.now += FRAME_NS;
    assert!(p.app.frame(p.now).is_none(), "a frame at rest");
    assert_eq!(p.app.next_deadline_ns(), None, "no timer at rest");
}

#[test]
fn a_steady_frame_with_photos_allocates_nothing() {
    // Shown once the asset reader is installed.
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let mut app = TestApp::with_decoder(
        move || {
            move |cx: &mut BuildCx| -> ElementId {
                let shown = signal(false);
                out.set(Some(shown));
                show_when(move || shown.get(), || crate::images_lab(SOFT, None)).build(cx)
            }
        },
        Arc::new(FakeDecoder::new()) as Arc<dyn ImageDecoder>,
    );
    let shown: Signal<bool> = made.take().expect("the root's build ran");
    app.app_mut()
        .set_asset_reader(Some(photo_assets() as Arc<dyn AssetReader>));
    let woke = wake_channel(app.app_mut());
    app.update(|| shown.set(true));
    let bottom = f64::from(TestAppConfig::default().height_px) / f64::from(SCALE);
    for _ in 0..MAX_WAITS {
        app.settle();
        app.app_mut().take_picture_uploads();
        let on_screen = photo_nodes_above(app.tree(), bottom);
        if on_screen > 0 && app.scene().picture_instances().len() >= on_screen {
            break;
        }
        woke.recv_timeout(WAIT).expect("a decode wakes the app");
        app.app_mut().deliver_plugin();
    }
    assert!(
        app.scene().picture_instances().len() >= 9,
        "the hero and the first rows of thumbnails are shown"
    );
    app.assert_steady();
}
