//! The Images page over what both desktop hosts install: the Rust decoder and the reader of an assets
//! folder, here one folder with the shared photos and the desktop's own. Every photo of the desktop
//! decodes, HEIF is refused by name, the page shows its photos, and every hostile row is refused with
//! its word.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use framebind_core::image::{AssetReader, ImageDecoder, ImageError};
use framebind_core::{BuildCx, ElementId, Image, ImageState, Signal, View, signal};
use framebind_gallery::images_lab;
use framebind_host::assets::FolderAssets;
use framebind_image_decoder::RustDecoder;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{SOFT, column, image, show_when};

/// A hang guard only.
const WAIT: Duration = Duration::from_secs(60);

/// The shared photos and the desktop's own in one temporary folder, as a desktop build has them, which
/// goes with this value.
struct Assets(PathBuf);

impl Assets {
    fn new(test: &str) -> Assets {
        let name = format!("framebind-gallery-desktop-{}-{test}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(folder.join("images")).expect("a temporary folder");
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        for from in [
            "../../android/gallery/src/main/assets/images",
            "assets/images",
        ] {
            for entry in std::fs::read_dir(root.join(from)).expect("the photos") {
                let file = entry.expect("an entry");
                let to = folder.join("images").join(file.file_name());
                std::fs::copy(file.path(), to).expect("a copy");
            }
        }
        Assets(folder)
    }
}

impl Drop for Assets {
    fn drop(&mut self) {
        // What is left is in the system's temporary folder.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app on what `make` builds, over the decoder and the photos' folder, once `done` holds.
fn shown<V: View + 'static>(
    assets: &Assets,
    height_px: u32,
    make: impl Fn() -> V + 'static,
    done: impl Fn(&mut TestApp) -> bool,
) -> TestApp {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let config = TestAppConfig {
        height_px,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| -> ElementId {
            let shown = signal(false);
            out.set(Some(shown));
            show_when(move || shown.get(), make).build(cx)
        }
    });
    let shown: Signal<bool> = made.take().expect("the root's build ran");
    let reader = FolderAssets::in_folder(&assets.0);
    app.app_mut()
        .set_image_decoder(Some(Arc::new(RustDecoder::new()) as Arc<dyn ImageDecoder>));
    app.app_mut()
        .set_asset_reader(Some(Arc::new(reader) as Arc<dyn AssetReader>));
    let (tx, woken) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        // The test may have failed and dropped the receiver.
        let _ = tx.lock().unwrap_or_else(PoisonError::into_inner).send(());
    }));
    app.update(|| shown.set(true));
    loop {
        app.settle();
        app.app_mut().take_picture_uploads();
        if done(&mut app) {
            return app;
        }
        woken.recv_timeout(WAIT).expect("a decode wakes the app");
        app.app_mut().deliver_plugin();
    }
}

/// Every text of the app's tree.
fn lines(app: &mut TestApp) -> Vec<String> {
    let nodes = app.tree().nodes.iter();
    nodes
        .filter_map(|(_, n)| n.label().or(n.value()))
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_photo_decodes_but_heif() {
    let assets = Assets::new("every-photo");
    let mut files: Vec<String> = std::fs::read_dir(assets.0.join("images"))
        .expect("the photos' folder")
        .map(|entry| entry.expect("an entry").file_name())
        .map(|name| name.into_string().expect("a plain name"))
        .filter(|name| !name.ends_with(".txt") && !name.starts_with('.'))
        .collect();
    files.sort();
    assert_eq!(files.len(), 40, "36 photos, and four of them twice");
    for file in files {
        let last = Rc::new(Cell::new(ImageState::Loading));
        let (seen, name) = (Rc::clone(&last), format!("images/{file}"));
        let picture = move || {
            let seen = Rc::clone(&seen);
            let source = Image::from_asset(&name).expect("a path the rules allow");
            column((image(source)
                .aspect_ratio(1.0)
                .on_state(move |state| seen.set(state)),))
        };
        let now = Rc::clone(&last);
        shown(&assets, 2400, picture, move |_| {
            now.get() != ImageState::Loading
        });
        let expected = if file.ends_with(".heic") {
            ImageState::Failed(ImageError::Unsupported)
        } else {
            ImageState::Shown
        };
        assert_eq!(last.get(), expected, "{file}");
    }
}

#[test]
fn the_page_shows_its_photos_and_refuses_each_hostile_row() {
    let rows = [
        "The file itself: shown",
        "Empty file: refused (malformed)",
        "Cut in half: refused (malformed)",
        "Not a picture: refused (not a picture format)",
        "Zero sides: refused (malformed)",
        "Huge sides: refused (too many pixels)",
        "HEIF: refused (not a picture format)",
        "Path that climbs: refused (malformed)",
        "Absolute path: refused (malformed)",
        "Path too long: refused (too large)",
    ];
    let names: Vec<&str> = rows
        .iter()
        .map(|row| row.split(':').next().unwrap_or_default())
        .collect();
    let of_card = |app: &mut TestApp| -> Vec<String> {
        let is_row = |line: &String| {
            names
                .iter()
                .any(|name| line.starts_with(&format!("{name}: ")))
        };
        lines(app).into_iter().filter(is_row).collect()
    };
    let assets = Assets::new("page");
    let mut app = shown(
        &assets,
        12_000,
        || images_lab(SOFT, None),
        |app| {
            let found = of_card(app);
            // The hero, 36 thumbnails, the two in the program, two of the puppy, three avatars, three
            // on the canvas and the hostile card's own file.
            let pictures = app.scene().picture_instances().len();
            pictures == 48
                && found.len() == rows.len()
                && !found.iter().any(|line| line.ends_with(": loading"))
        },
    );
    assert_eq!(of_card(&mut app), rows);
    let is_notice = |line: &String| line.contains("without its photos");
    assert!(!lines(&mut app).iter().any(is_notice));
}
