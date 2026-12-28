//! The half over a fake notification center, run by the driver as a host runs a half: what is
//! posted, what is left after a removal, the taps, and the random orders of every half.

use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_core::plugin::{PluginError, Writer};
use framebind_notice_center::Notices;
use framebind_notice_center::testing::{self, FakeCenter, FakeNotice};
use framebind_plugin_notifications::platform::testing::{
    engine_with_held_clock, pass_time, run_until_idle,
};
use framebind_plugin_notifications::platform::{CLEAR, NoticeEngine, SCHEDULE, SHOW, TapSink};
use framebind_test::plugin::half::{CallTicket, HalfDriver};

use crate::notice::{NAMES, NotificationsOwner};
use crate::surface::AppleSurface;

mod access;
mod close;
mod due;
mod half;
mod logging;
mod notice;
mod orders;
mod posts;
mod removals;
mod taps;

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(10);

/// The answer of a call that did what it was asked.
const DONE: Result<Vec<u8>, PluginError> = Ok(Vec::new());

/// A post that the system took, and one that the user's settings refuse.
const TAKEN: Result<&[u8], &PluginError> = Ok(&[0]);
const OFF: Result<&[u8], &PluginError> = Ok(&[1]);

const EVERY_ID: std::ops::Range<usize> = 0..24;

fn is_failure<T>(answer: &Result<T, PluginError>) -> bool {
    matches!(answer, Err(PluginError::Plugin { .. }))
}

/// The surface of a half in the run of the app that is on, which waits for `center` no longer than
/// `wait`.
fn surface(center: &Arc<FakeCenter>, wait: Duration, taps: TapSink) -> AppleSurface {
    let owner = Arc::new(NotificationsOwner::default());
    let notices = testing::notices(center, NAMES, Arc::clone(&owner) as _, wait);
    AppleSurface::new(notices.expect("there is room"), &owner, taps)
}

/// The notifications of another plugin of the app, on the same center.
fn other_plugin(center: &Arc<FakeCenter>) -> Notices {
    use framebind_notice_center::{Arrival, Names, NoticeOwner, Presentation, Tap};

    struct Other;

    impl NoticeOwner for Other {
        fn present(&self, _arrival: Arrival) -> Presentation {
            Presentation::ListAndBanner
        }

        fn tapped(&self, _tap: Tap) {}
    }

    const LIVE_UPDATES: Names = Names::new("dev.framebind.live_update.", 4);
    testing::notices(center, LIVE_UPDATES, Arc::new(Other), LONG).expect("there is room")
}

/// A run of the app over a center, whose time the test moves.
struct App {
    center: Arc<FakeCenter>,
    engine: Arc<NoticeEngine<AppleSurface>>,
    driver: HalfDriver,
}

impl App {
    fn on(center: &Arc<FakeCenter>) -> App {
        App::within(center, LONG)
    }

    /// One whose calls wait for the center no longer than `wait`.
    fn within(center: &Arc<FakeCenter>, wait: Duration) -> App {
        let engine = Arc::new(engine_with_held_clock(|taps| surface(center, wait, taps)));
        App {
            center: Arc::clone(center),
            driver: HalfDriver::new(Arc::clone(&engine) as _),
            engine,
        }
    }

    /// The app is killed, and starts again.
    fn restart(self) -> App {
        // A killed app closes no half. This one owes nothing, so its close does nothing.
        let center = Arc::clone(&self.center);
        self.settle();
        drop(self);
        center.restart();
        App::on(&center)
    }

    fn call(&self, method: u32, payload: Vec<u8>) -> CallTicket {
        self.driver.call(method, payload)
    }

    fn answer(&self, method: u32, payload: Vec<u8>) -> Result<Vec<u8>, PluginError> {
        self.call(method, payload).answer()
    }

    /// Posts `content`, and leaves its answer waiting for the interval.
    fn show(&self, content: &Content<'_>) -> CallTicket {
        let show = self.call(SHOW, content.show());
        self.driver.wait_for_calls();
        show
    }

    /// Posts `content` where the show waits for a second first, and has the time pass.
    fn show_later(&self, content: &Content<'_>) -> Result<Vec<u8>, PluginError> {
        let show = self.call(SHOW, content.show());
        let started = Instant::now();
        loop {
            if let Some(answer) = show.try_answer() {
                return answer;
            }
            assert!(started.elapsed() < LONG, "the show is answered");
            self.pass(50);
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// The answer of a schedule in a minute.
    fn schedule(&self, content: &Content<'_>) -> Result<Vec<u8>, PluginError> {
        self.answer(SCHEDULE, content.schedule(60_000))
    }

    fn clear(&self) -> Result<Vec<u8>, PluginError> {
        self.answer(CLEAR, Vec::new())
    }

    fn pass(&self, millis: u32) {
        self.center.pass_time(millis);
        pass_time(&self.engine, millis);
    }

    /// Has time pass until the engine has nothing left to do.
    fn settle(&self) {
        run_until_idle(&self.engine, 250, || self.center.pass_time(250));
    }

    /// The titles on screen, of this plugin and of others.
    fn on_screen(&self) -> Vec<String> {
        self.center.read(|state| titles(&state.list))
    }

    fn scheduled(&self) -> Vec<String> {
        self.center.read(|state| titles(&state.scheduled))
    }
}

fn titles(notices: &[FakeNotice]) -> Vec<String> {
    let titles = notices.iter().map(|notice| notice.title().to_owned());
    titles.collect()
}

const HIDDEN: &[u8] = &[0];
/// `ShownUnlessUserHidesContent` with the public title "P".
const UNLESS_HIDDEN: &[u8] = &[1, 1, 1, 0, 0, 0, b'P'];
const SHOWN: &[u8] = &[2];

const SILENT: u8 = 0;
const NORMAL: u8 = 1;
const URGENT: u8 = 2;

/// A notification as a request holds it.
#[derive(Clone, Copy)]
struct Content<'a> {
    id: u32,
    title: &'a str,
    text: Option<&'a str>,
    /// Another one than the default is named "Name".
    channel: &'a str,
    importance: u8,
    place: u32,
    lock_screen: &'a [u8],
}

impl<'a> Content<'a> {
    const fn new(id: u32, title: &'a str) -> Content<'a> {
        Content {
            id,
            title,
            text: None,
            channel: "default",
            importance: NORMAL,
            place: 0,
            lock_screen: HIDDEN,
        }
    }

    fn show(&self) -> Vec<u8> {
        self.request(None)
    }

    fn schedule(&self, after_ms: u32) -> Vec<u8> {
        self.request(Some(after_ms))
    }

    fn request(&self, after_ms: Option<u32>) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(1).u32(self.id);
        if let Some(after_ms) = after_ms {
            w.u32(after_ms);
        }
        w.str(self.channel);
        if self.channel == "default" {
            w.none();
        } else {
            w.some().str("Name");
        }
        w.u8(self.importance).str(self.title);
        match self.text {
            Some(text) => w.some().str(text),
            None => w.none(),
        };
        w.u32(self.place);
        let mut request = w.finish();
        request.extend_from_slice(self.lock_screen);
        request
    }
}

/// The request to remove `id`.
fn one(id: u32) -> Vec<u8> {
    id.to_le_bytes().to_vec()
}
