use std::sync::Arc;
use std::sync::mpsc::Receiver;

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
use crate::tests::support::{https_reply, wake_channel};

const CHANNEL: &str = "framebind.https";

/// Settles until `done` holds, waiting for the pool's wakes.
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

/// A text's words are its node's value.
fn shows_line(app: &mut TestApp, line: &str) -> bool {
    let tree = app.tree();
    tree.nodes
        .iter()
        .any(|(_, n)| n.label() == Some(line) || n.value() == Some(line))
}

/// The card for `host`, shown once the signal is set, so that a test can install its native side
/// first.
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
    let shown: Vec<Option<Image>> = (0..PHOTOS.len())
        .map(|i| Image::from_bytes(FakeDecoder::encode(64, 48, [i as u8, 50, 90, 255])).ok())
        .collect();
    let mut app = TestApp::with_decoder(
        move || sources::canvas_card(&shown),
        Arc::new(FakeDecoder::new()) as Arc<dyn ImageDecoder>,
    );
    let woke = wake_channel(app.app_mut());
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
    let woke = wake_channel(app.app_mut());
    app.update(|| shown.set(true));
    settle_until(&mut app, &woke, |app| shows_line(app, "Picture: shown"));
    assert_eq!(app.scene().picture_instances().len(), 1);
    assert_eq!(native.take().len(), 1, "one fetch");
    // `scripts/compare.sh` finds the hero by its label, so this one must differ.
    let named = Finder::label(NETWORK_LABEL).and_role(Role::Image);
    assert_eq!(app.nodes(&named).len(), 1);
    assert_ne!(NETWORK_LABEL, photos::HERO_LABEL);
    app.assert_at_rest();

    // A new card shows the same picture, without a request or a decode.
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
