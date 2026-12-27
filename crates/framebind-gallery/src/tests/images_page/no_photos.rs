//! A build without the photos: one notice stands in the place of the photos and of the cards that
//! need them, and the rest of the page stays.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use framebind_core::image::{AssetReader, ImageDecoder};
use framebind_core::{BuildCx, ElementId, Signal, View, signal};
use framebind_test::images::{FakeAssets, FakeDecoder};
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{SOFT, show_when};

use super::{MAX_WAITS, WAIT, photo_assets, photo_nodes_above};
use crate::images::NO_PHOTOS;
use crate::images::photos::HERO_LABEL;
use crate::tests::accessibility::holding;

/// The page as a screen of its own over `assets`, on a screen that shows all of it, once `done`
/// holds.
fn page_over(assets: Arc<FakeAssets>, done: impl Fn(&mut TestApp) -> bool) -> TestApp {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let config = TestAppConfig {
        height_px: 12_000,
        ..TestAppConfig::default()
    };
    // The page is shown once the reader is there, as a host installs it before the first frame.
    let mut app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| -> ElementId {
            let shown = signal(false);
            out.set(Some(shown));
            show_when(move || shown.get(), || crate::images_lab(SOFT, None)).build(cx)
        }
    });
    let shown: Signal<bool> = made.take().expect("the root's build ran");
    let decoder = Arc::new(FakeDecoder::new()) as Arc<dyn ImageDecoder>;
    app.app_mut().set_image_decoder(Some(decoder));
    app.app_mut()
        .set_asset_reader(Some(assets as Arc<dyn AssetReader>));
    let (tx, woken) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        // The test may have failed and dropped the receiver.
        let _ = tx.lock().unwrap_or_else(PoisonError::into_inner).send(());
    }));
    app.update(|| shown.set(true));
    for _ in 0..MAX_WAITS {
        app.settle();
        app.app_mut().take_picture_uploads();
        if done(&mut app) {
            return app;
        }
        woken.recv_timeout(WAIT).expect("a read wakes the app");
        app.app_mut().deliver_plugin();
    }
    panic!("the page never reached the state the test waits for");
}

fn says_no_photos(app: &mut TestApp) -> bool {
    !holding(app.tree(), NO_PHOTOS).is_empty()
}

#[test]
fn a_build_without_photos_says_so_once() {
    let mut app = page_over(Arc::new(FakeAssets::new()), says_no_photos);
    app.settle();
    assert_eq!(holding(app.tree(), NO_PHOTOS).len(), 1);
    // The two pictures in the program and the three avatars carry a photo's label each; no hero and
    // no thumbnail stays.
    assert_eq!(photo_nodes_above(app.tree(), f64::INFINITY), 5);
    assert!(holding(app.tree(), HERO_LABEL).is_empty());
    for heading in [
        "In the library",
        "Avatars",
        "Illustrations",
        "Network",
        "Hostile files",
    ] {
        assert!(!holding(app.tree(), heading).is_empty(), "{heading} stays");
    }
    for heading in ["Transparent edges", "Canvas"] {
        assert!(holding(app.tree(), heading).is_empty(), "{heading} goes");
    }
}

#[test]
fn a_build_with_its_photos_has_no_notice() {
    let mut app = page_over(photo_assets(), |app| {
        // The hero and the 36 thumbnails.
        app.scene().picture_instances().len() >= 37
    });
    assert!(!says_no_photos(&mut app));
}
