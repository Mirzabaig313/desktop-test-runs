//! The canvas card and the network card: the canvas paints its photos through `Painter::image`,
//! the network card fetches its picture from its host through the HTTPS plugin, and with no host
//! it sends nothing.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};

use accesskit::Role;
use framebind_core::image::ImageDecoder;
use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, ElementId, Image, Signal, View, signal};
use framebind_test::images::FakeDecoder;
use framebind_test::{Finder, TestApp};
use framebind_widgets::show_when;

use super::{MAX_WAITS, WAIT};
use crate::images::photos::{self, PHOTOS};
use crate::images::sources::{self, NETWORK_LABEL, NO_HOST, NetworkPicture};
use crate::tests::support::https_reply;

const CHANNEL: &str = "framebind.https";

/// A wake hook on `app` that reports on the returned channel.
fn wakes(app: &mut TestApp) -> Receiver<()> {
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(())
            .ok();
    }));
    woke
}

/// Settles and takes the picture steps until `done` holds, waiting for the pool's wakes.
fn settle_until(app: &mut TestApp, woke: &Receiver<()>, done: impl Fn(&mut TestApp) -> bool) {
    for _ in 0..MAX_WAITS {
        app.settle();
        app.app_mut().take_picture_uploads();
        if done(app) {
            return;
        }
        woke.recv_timeout(WAIT).expect("a job wakes the app");
        app.app_mut().deliver_plugin();
    }
    panic!("the card never reached the state the test waits for");
}

/// Whether a node of `app`'s tree reads exactly `line`, as its label or its value (a text is a
/// label node with its text as the value).
fn shows_line(app: &mut TestApp, line: &str) -> bool {
    let tree = app.tree();
    tree.nodes
        .iter()
        .any(|(_, n)| n.label() == Some(line) || n.value() == Some(line))
}

/// An app with the fake decoder whose root makes the network picture for `host` once and shows
/// its card once the returned signal is set, so a test installs its native side first.
fn network_app(host: Option<&'static str>) -> (TestApp, Signal<bool>, Arc<FakeDecoder>) {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let decoder = Arc::new(FakeDecoder::new());
    let app = TestApp::with_decoder(
        move || {
            move |cx: &mut BuildCx| -> ElementId {
                let shown = signal(false);
                out.set(Some(shown));
                let network = NetworkPicture::new(host);
                show_when(move || shown.get(), move || sources::network_card(&network)).build(cx)
            }
        },
        Arc::clone(&decoder) as Arc<dyn ImageDecoder>,
    );
    let shown = made.take().expect("the root's build ran");
    (app, shown, decoder)
}

#[test]
fn the_canvas_card_paints_its_photos() {
    // The page's images, with a picture the fake decoder reads for every photo.
    let shown: Vec<Option<Image>> = (0..PHOTOS.len())
        .map(|i| Image::from_bytes(FakeDecoder::encode(64, 48, [i as u8, 50, 90, 255])).ok())
        .collect();
    let mut app = TestApp::with_decoder(
        move || sources::canvas_card(&shown),
        Arc::new(FakeDecoder::new()) as Arc<dyn ImageDecoder>,
    );
    let woke = wakes(&mut app);
    settle_until(&mut app, &woke, |app| {
        app.scene().picture_instances().len() == sources::CANVAS_PHOTOS.len()
    });
    for label in sources::CANVAS_PHOTOS {
        assert!(photos::index_of(label).is_some(), "{label} is a photo");
    }
    assert_eq!(
        app.nodes(&Finder::role(Role::Image)).len(),
        1,
        "the canvas is one image"
    );
    app.assert_at_rest();
}

#[test]
fn the_network_card_shows_its_fetched_picture() {
    let encoded = FakeDecoder::encode(64, 36, [20, 40, 60, 255]);
    let (mut app, shown, decoder) = network_app(Some("localhost:8443"));
    let native = app.install_native(move |native| {
        native.answer(CHANNEL, move |_, _| Ok(https_reply(200, &encoded)));
    });
    let woke = wakes(&mut app);
    app.update(|| shown.set(true));
    settle_until(&mut app, &woke, |app| shows_line(app, "Picture: shown"));
    assert_eq!(app.scene().picture_instances().len(), 1);
    assert_eq!(native.take().len(), 1, "one fetch");
    // Its own label: the hero's stays the one `compare.sh` finds.
    let named = Finder::label(NETWORK_LABEL).and_role(Role::Image);
    assert_eq!(app.nodes(&named).len(), 1);
    assert_ne!(NETWORK_LABEL, photos::HERO_LABEL);
    app.assert_at_rest();

    // The card goes and comes back: the same picture, no request and no decode again.
    let decodes = decoder.decodes();
    app.update(|| shown.set(false));
    app.settle();
    app.update(|| shown.set(true));
    app.settle();
    app.app_mut().take_picture_uploads();
    assert!(shows_line(&mut app, "Picture: shown"), "shown again");
    assert_eq!(native.take().len(), 0, "no request again");
    assert_eq!(decoder.decodes(), decodes, "no decode again");
    app.assert_at_rest();
}

#[test]
fn the_network_card_without_a_host_sends_nothing() {
    let (mut app, shown, _decoder) = network_app(None);
    let native = app.install_native(|_| ());
    app.update(|| shown.set(true));
    app.settle();
    assert!(shows_line(&mut app, NO_HOST), "the card says so");
    assert!(native.take().is_empty(), "no request");
    assert_eq!(app.scene().picture_instances().len(), 0);
    app.assert_at_rest();
}
