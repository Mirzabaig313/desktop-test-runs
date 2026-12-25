//! `image_loader`: a network picture's fetch through `Https::send`, with `TestNative` as the
//! platform half: the reply's body as the encoded bytes, the status and error mapping, a
//! cancel, the URL kept out of every `Debug` and wiped, and one picture shown through the image
//! cache.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use framebind_core::image::{ImageDecoder, ImageError, MAX_IMAGE_KEY_BYTES, Zeroizing};
use framebind_core::plugin::{CancelToken, Outgoing, PluginError, TestNative, Writer};
use framebind_core::{BuildCx, Dimension, ImageFit, ImageState, LayoutStyle, Memo, Signal, signal};
use framebind_test::TestApp;
use framebind_test::free_spy::watch;
use framebind_test::images::FakeDecoder;

use super::{HANG_GUARD, allowing, announcing_client, client_with, make_in};
use crate::image::fetch;
use crate::platform::decode_request;
use crate::{CHANNEL, Https, HttpsConfig, MAX_HEADER_BYTES, image_loader};

/// The most waits for the image pool the shown-picture test makes before it gives up.
const MAX_WAITS: usize = 64;

/// The picture's URL: its path and query must never show in a `Debug`.
const URL: &str = "https://img.example.com/photos/hidden-picture.jpg?sig=hidden-signature";

/// The marker text of the wipe test, in the URL's path; a `'static` literal, so the test holds
/// no heap copy of it.
const MARKER: &str = "framebind-image-url-secret";

/// The encoded bytes every answering platform half here sends back.
const PICTURE: &[u8] = b"encoded picture bytes";

/// The app's `User-Agent` in the tests that pass one.
const USER_AGENT: &str = "ExampleApp/1.0";

/// The configuration of the clients made with `client_with`: `img.example.com` allowed, the
/// default limits.
fn pictures() -> HttpsConfig {
    allowing(&["img.example.com"])
}

/// A reply with `status`, no kept header and `body`.
fn reply(status: u32, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1).u32(status);
    w.list_len(0);
    w.bytes(body);
    w.finish()
}

/// A platform half that answers every call with `status` and `PICTURE`.
fn answering(status: u32) -> impl FnOnce(&TestNative) {
    move |native| {
        native.answer(CHANNEL.name(), move |_, _| Ok(reply(status, PICTURE)));
    }
}

/// `fetch` of `url` on a worker thread (a blocking call on the UI thread trips a debug
/// assertion); the result arrives on the receiver.
fn fetch_on_worker(
    https: &Https,
    url: &str,
    token: &CancelToken,
) -> Receiver<Result<Zeroizing<Vec<u8>>, ImageError>> {
    let (https, token) = (https.clone(), token.clone());
    let url = Zeroizing::new(url.to_owned());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        // The test may have failed and dropped the receiver: nothing is left to tell.
        let _ = tx.send(fetch(&https, &url, None, &token));
    });
    rx
}

/// `fetch_on_worker`, then its result with the bytes copied out.
fn fetch_and_wait(https: &Https, url: &str, token: &CancelToken) -> Result<Vec<u8>, ImageError> {
    fetch_on_worker(https, url, token)
        .recv_timeout(HANG_GUARD)
        .expect("the fetch ends within the hang guard")
        .map(|bytes| bytes.to_vec())
}

/// The status of a fetch answered with `status`.
fn fetched_with(status: u32) -> Result<Vec<u8>, ImageError> {
    let (_app, _native, https) = client_with(pictures(), answering(status));
    fetch_and_wait(&https, URL, &CancelToken::new())
}

#[test]
fn a_200_reply_becomes_the_encoded_bytes() {
    let (_app, native, https) = client_with(pictures(), answering(200));
    let fetched = fetch_and_wait(&https, URL, &CancelToken::new());
    assert_eq!(fetched, Ok(PICTURE.to_vec()));
    let sent = native.take();
    assert_eq!(sent.len(), 1, "one call: {sent:?}");
    assert!(
        matches!(
            sent[0],
            Outgoing::Call {
                sensitive: true,
                ..
            }
        ),
        "a sensitive call: {:?}",
        sent[0]
    );
}

#[test]
fn every_2xx_status_is_the_bytes() {
    for status in [201, 204, 299] {
        assert_eq!(fetched_with(status), Ok(PICTURE.to_vec()), "{status}");
    }
}

#[test]
fn a_404_is_a_load_error() {
    assert_eq!(fetched_with(404), Err(ImageError::Load));
}

#[test]
fn a_status_outside_2xx_is_a_load_error() {
    for status in [100, 199, 300, 304, 500, 599] {
        assert_eq!(fetched_with(status), Err(ImageError::Load), "{status}");
    }
}

#[test]
fn a_cancelled_token_cancels_the_fetch() {
    let (_app, native, https, announced) = announcing_client(pictures());
    let token = CancelToken::new();
    let result = fetch_on_worker(&https, URL, &token);
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the call is handed to the platform half");
    token.cancel();
    let result = result.recv_timeout(HANG_GUARD).expect("the fetch ends");
    assert_eq!(
        result.map(|bytes| bytes.to_vec()),
        Err(ImageError::Cancelled)
    );
    let sent = native.take();
    assert!(
        sent.iter()
            .any(|message| matches!(message, Outgoing::Cancel { .. })),
        "the platform half is told to stop the call: {sent:?}"
    );
}

#[test]
fn a_token_cancelled_first_sends_nothing() {
    let (_app, native, https) = client_with(pictures(), answering(200));
    let token = CancelToken::new();
    token.cancel();
    assert_eq!(
        fetch_and_wait(&https, URL, &token),
        Err(ImageError::Cancelled)
    );
    assert_eq!(native.take(), []);
}

#[test]
fn a_body_over_the_cap_stays_too_large() {
    let (_app, _native, https) = client_with(pictures(), |native| {
        native.answer(CHANNEL.name(), |_, _| Err(PluginError::TooLarge));
    });
    assert_eq!(
        fetch_and_wait(&https, URL, &CancelToken::new()),
        Err(ImageError::TooLarge)
    );
}

#[test]
fn other_plugin_errors_are_load_errors() {
    let errors = [
        PluginError::Busy,
        PluginError::TimedOut,
        PluginError::BadMessage,
        PluginError::Missing,
        PluginError::Plugin {
            code: 3,
            message: String::new(),
        },
    ];
    for error in errors {
        let shown = format!("{error:?}");
        let (_app, _native, https) = client_with(pictures(), move |native| {
            let error = Mutex::new(Some(error));
            native.answer(CHANNEL.name(), move |_, _| {
                let error = error.lock().unwrap_or_else(PoisonError::into_inner).take();
                Err(error.unwrap_or(PluginError::BadMessage))
            });
        });
        assert_eq!(
            fetch_and_wait(&https, URL, &CancelToken::new()),
            Err(ImageError::Load),
            "{shown}"
        );
    }
}

#[test]
fn a_malformed_reply_is_a_load_error() {
    let (_app, _native, https) = client_with(pictures(), |native| {
        native.answer(CHANNEL.name(), |_, _| Ok(b"not a reply".to_vec()));
    });
    assert_eq!(
        fetch_and_wait(&https, URL, &CancelToken::new()),
        Err(ImageError::Load)
    );
}

#[test]
fn a_refused_url_is_a_load_error_sending_nothing() {
    let (_app, native, https) = client_with(pictures(), answering(200));
    for url in [
        "https://other.example.com/a.jpg",
        "http://img.example.com/a.jpg",
        "https://img.example.com/../a.jpg",
    ] {
        assert_eq!(
            fetch_and_wait(&https, url, &CancelToken::new()),
            Err(ImageError::Load),
            "{url}"
        );
    }
    assert_eq!(native.take(), [], "a refused request sends nothing");
}

#[test]
fn a_url_over_the_key_cap_is_refused() {
    let (mut app, _native, https) = client_with(pictures(), answering(200));
    let long = format!(
        "https://img.example.com/{}",
        "a".repeat(MAX_IMAGE_KEY_BYTES)
    );
    let refused = app.update(|| image_loader(&https, Zeroizing::new(long), None).map(|_| ()));
    assert_eq!(refused, Err(ImageError::TooLarge));
    let at_cap = format!(
        "https://img.example.com/{}",
        "a".repeat(MAX_IMAGE_KEY_BYTES - 24)
    );
    assert_eq!(at_cap.len(), MAX_IMAGE_KEY_BYTES);
    let made = app.update(|| image_loader(&https, Zeroizing::new(at_cap), None).map(|_| ()));
    assert_eq!(made, Ok(()));
}

#[test]
fn the_loader_debug_shows_no_url() {
    let (mut app, _native, https) = client_with(pictures(), answering(200));
    let image = app.update(|| image_loader(&https, Zeroizing::new(URL.to_owned()), None));
    let shown = format!("{:?}", image.expect("a URL within the cap"));
    let loader = crate::image::NetworkLoader::new(&https, Zeroizing::new(URL.to_owned()), None);
    let shown_loader = format!("{loader:?}");
    for shown in [&shown, &shown_loader] {
        for secret in ["hidden", "photos", "sig=", "img.example.com", "https://"] {
            assert!(!shown.contains(secret), "{secret:?} in {shown}");
        }
    }
    assert!(shown_loader.contains("url_len"), "{shown_loader}");
}

#[test]
fn the_url_is_wiped_when_the_image_drops() {
    let (mut app, _native, https) = client_with(pictures(), answering(200));
    let ((), freed) = app.update(|| {
        watch(MARKER, || {
            let url = Zeroizing::new(format!("https://img.example.com/{MARKER}.jpg"));
            let image = image_loader(&https, url, None).expect("a URL within the cap");
            drop(image);
            // A refused URL is wiped too: the loader holding it drops in the refusal.
            // Made at its full size first: a `String` that grows frees its smaller buffer,
            // marker and all, which is the test's own copy and not the loader's.
            let mut long = Zeroizing::new(String::with_capacity(2 * MAX_IMAGE_KEY_BYTES));
            long.push_str("https://img.example.com/");
            long.push_str(MARKER);
            long.push('/');
            long.extend(std::iter::repeat_n('a', MAX_IMAGE_KEY_BYTES));
            let refused = image_loader(&https, long, None).map(|_| ());
            assert_eq!(refused, Err(ImageError::TooLarge));
        })
    });
    assert_eq!(freed, 0, "no block is freed holding the URL");
}

/// The `User-Agent` value of each call in `sent`, read back with the platform half's request
/// reader; `None` for a call that names none. Any other message fails the test.
fn user_agents(sent: &[Outgoing]) -> Vec<Option<Vec<u8>>> {
    sent.iter()
        .map(|message| {
            let Outgoing::Call { payload, .. } = message else {
                panic!("unexpected {message:?}");
            };
            let request = decode_request(payload).expect("a request the half reads");
            request
                .headers()
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("User-Agent"))
                .map(|(_, value)| value.to_vec())
        })
        .collect()
}

#[test]
fn a_user_agent_is_sent_and_none_is_not() {
    let (_app, native, https) = client_with(pictures(), answering(200));
    let (https_ua, token) = (https.clone(), CancelToken::new());
    let url = Zeroizing::new(URL.to_owned());
    let with = thread::spawn(move || fetch(&https_ua, &url, Some(USER_AGENT), &token).is_ok());
    assert!(with.join().expect("the fetch ends"));
    assert_eq!(
        fetch_and_wait(&https, URL, &CancelToken::new()),
        Ok(PICTURE.to_vec())
    );
    assert_eq!(
        user_agents(&native.take()),
        [Some(USER_AGENT.as_bytes().to_vec()), None]
    );
}

#[test]
fn a_bad_user_agent_is_refused() {
    let (mut app, native, https) = client_with(pictures(), answering(200));
    let over = "a".repeat(MAX_HEADER_BYTES - "User-Agent".len() + 1);
    let at_cap = "a".repeat(MAX_HEADER_BYTES - "User-Agent".len());
    for bad in [
        "App/1.0\r\nX-Other: 1",
        "App/1.0\n",
        "App\u{e9}/1.0",
        over.as_str(),
    ] {
        let refused = app
            .update(|| image_loader(&https, Zeroizing::new(URL.to_owned()), Some(bad)).map(|_| ()));
        assert_eq!(refused, Err(ImageError::Malformed), "{:?}", bad.len());
    }
    for good in ["App/1.0 (tab\there)", at_cap.as_str(), ""] {
        let made = app.update(|| {
            image_loader(&https, Zeroizing::new(URL.to_owned()), Some(good)).map(|_| ())
        });
        assert_eq!(made, Ok(()), "{:?}", good.len());
    }
    assert_eq!(native.take(), [], "making an image sends nothing");
}

#[test]
fn a_body_over_the_client_cap_is_a_load_error() {
    let mut app = TestApp::bare();
    // A half that sends a body over the request's cap: the reply decoder refuses it whole.
    let native = app.install_native(answering(200));
    let config = HttpsConfig {
        max_body_bytes: PICTURE.len() - 1,
        ..allowing(&["img.example.com"])
    };
    let https = make_in(&mut app, config).expect("accepted");
    assert_eq!(
        fetch_and_wait(&https, URL, &CancelToken::new()),
        Err(ImageError::Load)
    );
    assert_eq!(native.take().len(), 1);
}

#[test]
fn a_fetch_frees_no_block_holding_the_url() {
    let (_app, _native, https) = client_with(pictures(), answering(200));
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let url = Zeroizing::new(format!("https://img.example.com/{MARKER}.jpg"));
        let token = CancelToken::new();
        let (fetched, freed) = watch(MARKER, || {
            fetch(&https, &url, Some(USER_AGENT), &token).map(|bytes| bytes.len())
        });
        // The test may have failed and dropped the receiver: nothing is left to tell.
        let _ = tx.send((fetched, freed));
    });
    let (fetched, freed) = rx.recv_timeout(HANG_GUARD).expect("the fetch ends");
    assert_eq!(fetched, Ok(PICTURE.len()));
    assert_eq!(
        freed, 0,
        "no block of the fetch's thread is freed holding the URL"
    );
}

/// The layout of the picture: a 64 dp square when `shown`, else no size, so the cache starts no
/// job for it.
fn square(shown: bool) -> LayoutStyle {
    let side = if shown { 64.0 } else { 0.0 };
    LayoutStyle {
        width: Dimension::Dp(side),
        height: Dimension::Dp(side),
        ..LayoutStyle::default()
    }
}

/// A screen of one network picture of `URL`, made again each time `attempt` changes: the
/// picture's state (of the latest picture), the signal that shows it, and the signal that makes
/// the picture again.
struct PictureScreen {
    app: TestApp,
    state: Rc<Cell<Option<Memo<ImageState>>>>,
    shown: Signal<bool>,
    attempt: Signal<u32>,
    woke: Receiver<()>,
}

/// An app showing one network picture of `URL` at no size, with the fake decoder, its client
/// made in the root's build, and a wake hook reporting on a channel.
fn picture_screen(user_agent: Option<&'static str>) -> PictureScreen {
    let state = Rc::new(Cell::new(None));
    let signals = Rc::new(Cell::new(None));
    let (state_out, signals_out) = (Rc::clone(&state), Rc::clone(&signals));
    let decoder = Arc::new(FakeDecoder::new());
    let mut app = TestApp::with_decoder(
        move || {
            move |cx: &mut BuildCx| {
                let https = Https::new(allowing(&["img.example.com"])).expect("accepted");
                let (shown, attempt) = (signal(false), signal(0_u32));
                signals_out.set(Some((shown, attempt)));
                let root = cx.element();
                cx.bind_children(root, move |cx| {
                    attempt.get();
                    let image = image_loader(&https, Zeroizing::new(URL.to_owned()), user_agent)
                        .expect("a URL within the cap");
                    let picture = cx.image(image, ImageFit::Cover);
                    cx.bind_layout(picture, move || square(shown.get()));
                    state_out.set(Some(cx.image_state(picture)));
                    vec![picture]
                });
                root
            }
        },
        decoder as Arc<dyn ImageDecoder>,
    );
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        // The test may have ended and dropped the receiver: nothing is left to tell.
        let _ = tx.lock().unwrap_or_else(PoisonError::into_inner).send(());
    }));
    let (shown, attempt) = signals.get().expect("the root's build ran");
    PictureScreen {
        app,
        state,
        shown,
        attempt,
        woke,
    }
}

impl PictureScreen {
    /// Draws frames and takes the image pool's results until the picture is no longer loading.
    fn settle(&mut self) -> ImageState {
        for _ in 0..MAX_WAITS {
            self.app.settle();
            self.app.app_mut().take_picture_uploads();
            let state = self.state.get().expect("the picture was built");
            let seen = self.app.update(|| state.get_untracked());
            if seen != ImageState::Loading {
                return seen;
            }
            self.woke
                .recv_timeout(HANG_GUARD)
                .expect("the fetch wakes the host");
            self.app.app_mut().deliver_plugin();
        }
        panic!("the picture never left loading");
    }
}

/// A platform half that answers its calls with `statuses` in order, each with a test-format
/// picture.
fn answering_in_turn(statuses: Vec<u32>) -> impl FnOnce(&TestNative) {
    move |native| {
        let encoded = FakeDecoder::encode(32, 32, [10, 20, 30, 255]);
        let statuses = Mutex::new(statuses.into_iter());
        native.answer(CHANNEL.name(), move |_, _| {
            let next = statuses
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .next();
            Ok(reply(next.unwrap_or(500), &encoded))
        });
    }
}

#[test]
fn a_fetched_picture_is_shown() {
    let mut screen = picture_screen(Some(USER_AGENT));
    let native = screen.app.install_native(answering_in_turn(vec![200]));
    screen.app.update(|| screen.shown.set(true));
    assert_eq!(screen.settle(), ImageState::Shown);
    assert_eq!(screen.app.scene().picture_instances().len(), 1);
    let sent = native.take();
    assert_eq!(
        user_agents(&sent),
        [Some(USER_AGENT.as_bytes().to_vec())],
        "one fetch, with the app's User-Agent"
    );
}

#[test]
fn a_new_image_retries_a_failed_fetch() {
    let mut screen = picture_screen(None);
    let native = screen.app.install_native(answering_in_turn(vec![503, 200]));
    screen.app.update(|| screen.shown.set(true));
    assert_eq!(screen.settle(), ImageState::Failed(ImageError::Load));
    // A failed picture is not fetched again while its image lives.
    screen.app.frames(3);
    assert_eq!(
        user_agents(&native.take()),
        [None],
        "one fetch, no User-Agent"
    );
    // The old image drops with its element; the new one of the same URL fetches again.
    screen.app.update(|| screen.attempt.set(1));
    assert_eq!(screen.settle(), ImageState::Shown);
    assert_eq!(
        user_agents(&native.take()),
        [None],
        "the new image fetched again"
    );
}
