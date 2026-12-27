//! When the class is served, and what a call of it tells the app, over a Windows of the tests' own.

use std::sync::Arc;

use framebind_core::plugin::Writer;
use framebind_plugin_notifications::platform::{NoticeEngine, SHOW, TAPPED};
use framebind_test::plugin::half::{EventLog, HalfDriver, SentEvent};

use super::*;
use crate::toast_rules::identity::{Program, UserRegistry, forget, register};
use crate::toast_surface::ToastSurface;
use crate::toast_surface::tests::closed_sink;
use crate::toast_surface::tests::fake::{APP_ID, Call, FakeWindows, State};

/// A half over `windows`, with the driver that calls it as a host does.
struct App {
    windows: FakeWindows,
    driver: HalfDriver,
}

impl App {
    fn start(windows: &FakeWindows) -> App {
        let engine = NoticeEngine::new(|taps| ToastSurface::new(windows.clone(), taps));
        App {
            windows: windows.clone(),
            driver: HalfDriver::new(Arc::new(engine)),
        }
    }

    /// An app that posted in an earlier run, and is ready for a tap.
    fn start_served() -> App {
        let windows = FakeWindows::new();
        write_keys(&windows, 7);
        let app = App::start(&windows);
        app.door();
        app
    }

    /// Where Windows' calls go, once the class is served.
    fn door(&self) -> Arc<dyn TapDoor> {
        let windows = &self.windows;
        windows.wait_until("a class", |state| !state.served.is_empty());
        windows.with(|state| Arc::clone(&state.served[0].2))
    }

    fn listen(&self) -> EventLog {
        let log = self.driver.listen();
        self.driver.wait_for_hooks();
        log
    }

    fn close(&self) {
        self.driver.close();
        self.driver.wait_for_hooks();
    }

    /// Waits until the window was raised `count` times: each turn ends with it.
    fn wait_for_turns(&self, count: u32) {
        self.windows
            .wait_until("the turns", |state| state.raised >= count);
    }
}

fn write_keys(windows: &FakeWindows, class: u128) {
    let program = Program {
        title: None,
        path: r"C:\Programs\notes.exe".to_owned(),
    };
    register(windows, &app_id(), &program, || ClassId::new(class)).expect("registered");
}

fn app_id() -> AppId {
    AppId::checked(APP_ID).expect("an app id")
}

/// Calls the class as Windows does for a click.
fn click(door: &Arc<dyn TapDoor>, launch: &str) -> bool {
    let launch: Vec<u16> = launch.encode_utf16().collect();
    Arc::clone(door).knock(&launch)
}

/// A show of the id 0, as the app's half writes it.
fn show_message(title: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1).u32(0).str("default").none().u8(1);
    w.str(title).none().u32(0).u8(0);
    w.finish()
}

/// The event of a tap.
fn told(id: u32, place: u32) -> SentEvent {
    let mut payload = vec![1];
    payload.extend(id.to_le_bytes());
    payload.extend(place.to_le_bytes());
    SentEvent::new(TAPPED, payload)
}

#[test]
fn a_tap_reaches_an_app_that_listens() {
    let app = App::start_served();
    let log = app.listen();
    assert!(click(&app.door(), "1;3;7"));
    assert_eq!(log.wait_next(), told(3, 7));
    app.wait_for_turns(1);
}

/// As one that Windows started for the tap, and that is locked.
#[test]
fn a_tap_waits_for_the_first_listen() {
    let app = App::start_served();
    let door = app.door();
    assert!(click(&door, "1;3;7"));
    app.wait_for_turns(1);
    assert!(click(&door, "1;4;8"));
    app.wait_for_turns(2);
    let log = app.listen();
    assert_eq!(log.wait_next(), told(4, 8), "the newest");
    assert_eq!(log.take(), []);
}

#[test]
fn a_tap_reaches_an_app_after_its_first_post() {
    let windows = FakeWindows::new();
    let app = App::start(&windows);
    let log = app.listen();
    let shown = app.driver.call(SHOW, show_message("one"));
    app.door();
    assert!(click(&app.door(), "1;3;7"));
    assert_eq!(log.wait_next(), told(3, 7));
    assert_eq!(shown.answer(), Ok(vec![0]));
}

#[test]
fn an_app_that_listens_looks_for_the_keys_again() {
    let windows = FakeWindows::new();
    let app = App::start(&windows);
    app.listen();
    assert_eq!(windows.with(|state| state.serves), 0);
    write_keys(&windows, 7);
    let start = Instant::now();
    while windows.with(|state| state.serves) == 0 {
        assert!(start.elapsed() < Duration::from_secs(10), "no class");
        app.driver.unlisten();
        app.listen();
        // The thread of the listen before can still be there.
        thread::sleep(Duration::from_millis(1));
    }
}

/// The host can set the id after the app made its halves.
#[test]
fn a_late_app_id_is_waited_for() {
    let windows = FakeWindows::new();
    write_keys(&windows, 7);
    let id = windows.with(|state| state.app_id.take());
    let app = App::start(&windows);
    windows.wait_until("three looks", |state| state.app_id_reads >= 3);
    assert_eq!(windows.with(|state| state.serves), 0);
    windows.with(|state| state.app_id = id);
    app.door();
}

/// The keys are there under the bad id itself, so a half that takes it finds them.
#[test]
fn a_bad_app_id_serves_nothing() {
    let windows = FakeWindows::new();
    write_keys(&windows, 7);
    let app_key = r"Software\Classes\AppUserModelId\a b";
    let class = ClassId::new(7).expect("a class id");
    windows
        .write(app_key, Some("CustomActivator"), &class.to_string())
        .expect("written");
    windows.write(&class.key(), None, "a b").expect("written");
    windows.with(|state| state.app_id = Some("a b".to_owned()));
    let taps = Taps::new(Arc::new(windows.clone()), closed_sink());
    wait_for_class_thread(&taps);
    assert_eq!(
        windows.with(|state| (state.app_id_reads, state.serves)),
        (1, 0)
    );
}

/// Waits until the class thread is over.
fn wait_for_class_thread(taps: &Taps<FakeWindows>) {
    let start = Instant::now();
    while taps.shared.lock().has_class_thread {
        assert!(start.elapsed() < Duration::from_secs(5), "a thread stays");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_close_ends_the_wait_for_an_app_id() {
    let windows = FakeWindows::new();
    windows.with(|state| state.app_id = None);
    let taps = Taps::new(Arc::new(windows.clone()), closed_sink());
    windows.wait_until("a look", |state| state.app_id_reads >= 1);
    taps.close();
    let reads = || windows.with(|state| state.app_id_reads);
    let before = reads();
    wait_for_class_thread(&taps);
    // One look can be under way as it closes.
    assert!(reads() <= before + 1, "{before} looks, then {}", reads());
}

#[test]
fn nothing_is_served_after_the_close() {
    let windows = FakeWindows::new();
    let taps = Taps::new(Arc::new(windows.clone()), closed_sink());
    wait_for_class_thread(&taps);
    taps.close();
    write_keys(&windows, 7);
    assert!(!taps.serve(&app_id()));
    assert_eq!(windows.with(|state| state.serves), 0);
}

/// Windows answers only after the half closed.
#[test]
fn a_class_that_comes_after_the_close_is_taken_back() {
    let windows = FakeWindows::new();
    write_keys(&windows, 7);
    windows.with(|state| state.hangs = Some(Call::Serve));
    let taps = Taps::new(Arc::new(windows.clone()), closed_sink());
    windows.wait_until("the class thread", |state| {
        calls_of(state, Call::Serve) == 1
    });
    taps.close();
    windows.with(|state| state.hangs = None);
    wait_for_class_thread(&taps);
    let served = windows.with(|state| (state.serves, state.served.len()));
    assert_eq!(served, (1, 0));
}

/// A call waits a second for it, and then goes on without.
#[test]
fn a_class_that_hangs_is_not_asked_for_twice() {
    let windows = FakeWindows::new();
    write_keys(&windows, 7);
    windows.with(|state| state.hangs = Some(Call::Serve));
    let taps = Taps::new(Arc::new(windows.clone()), closed_sink());
    windows.wait_until("the class thread", |state| {
        calls_of(state, Call::Serve) == 1
    });
    assert!(!taps.serve(&app_id()));
    let asked = windows.with(|state| calls_of(state, Call::Serve));
    assert_eq!(asked, 1);
    windows.with(|state| state.hangs = None);
}

/// It stays served, so that a click on an app that runs starts no second copy.
#[test]
fn an_app_that_stops_listening_keeps_its_class() {
    let app = App::start_served();
    let log = app.listen();
    app.driver.unlisten();
    app.driver.wait_for_hooks();
    assert!(click(&app.door(), "1;3;7"));
    app.wait_for_turns(1);
    assert_eq!(log.take(), []);
    assert_eq!(app.listen().wait_next(), told(3, 7));
    assert_eq!(app.windows.with(|state| state.serves), 1);
}

#[test]
fn a_bad_launch_text_raises_the_window_alone() {
    let app = App::start_served();
    let log = app.listen();
    for (turn, launch) in ["", "1;24;7", "1;3;7;9"].into_iter().enumerate() {
        assert!(click(&app.door(), launch));
        app.wait_for_turns(u32::try_from(turn).expect("few") + 1);
    }
    assert_eq!(log.take(), []);
}

/// Of a flood the first is told, and then the newest.
#[test]
fn a_flood_tells_the_first_and_the_newest() {
    let app = App::start_served();
    let log = app.listen();
    let door = app.door();
    click(&door, "1;0;1");
    assert_eq!(log.wait_next(), told(0, 1));
    for place in 2..=200 {
        click(&door, &format!("1;0;{place}"));
    }
    let mut events = vec![log.wait_next()];
    while events.last() != Some(&told(0, 200)) {
        events.push(log.wait_next());
    }
    // A turn takes a quarter of a second, and the calls next to nothing.
    assert!(events.len() < 20, "{}", events.len());
}

#[test]
fn activate_after_the_close_tells_nothing() {
    let app = App::start_served();
    let log = app.listen();
    let door = app.door();
    app.close();
    assert!(!door.is_open());
    assert!(!click(&door, "1;3;7"));
    assert_eq!(app.windows.with(|state| state.served.len()), 0);
    assert_eq!(app.windows.with(|state| state.raised), 0);
    assert_eq!(log.take(), []);
}

/// The one that waits for its quarter of a second is over with the app.
#[test]
fn a_tap_that_waits_ends_with_the_close() {
    let app = App::start_served();
    let log = app.listen();
    let door = app.door();
    click(&door, "1;3;7");
    app.wait_for_turns(1);
    click(&door, "1;4;8");
    app.close();
    assert_eq!(log.take(), [told(3, 7)]);
    // The thread lets go of the half. The two shares that stay are this door and the half's own.
    let start = Instant::now();
    while Arc::strong_count(&door) > 2 {
        assert!(start.elapsed() < Duration::from_secs(10), "a thread stays");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.windows.with(|state| state.raised), 1);
}

#[test]
fn a_panic_in_a_turn_stops_no_later_tap() {
    let app = App::start_served();
    let log = app.listen();
    app.windows.with(|state| state.raise_panics = 1);
    let door = app.door();
    click(&door, "1;3;7");
    assert_eq!(log.wait_next(), told(3, 7));
    app.wait_for_turns(1);
    // The thread that panicked can still be on its way out, and takes no tap then.
    let start = Instant::now();
    while app.windows.with(|state| state.raised) < 2 {
        assert!(start.elapsed() < Duration::from_secs(10), "no turn");
        click(&door, "1;4;8");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(log.wait_next(), told(4, 8));
}

/// A class id that somebody took out of the registry.
#[test]
fn a_new_class_takes_the_place_of_the_old() {
    let windows = FakeWindows::new();
    let classes = || {
        windows.with(|state| {
            state
                .served
                .iter()
                .map(|served| served.0)
                .collect::<Vec<_>>()
        })
    };
    let class = |number| ClassId::new(number).expect("a class id");
    write_keys(&windows, 7);
    let taps = Taps::new(Arc::new(windows.clone()), closed_sink());
    assert!(taps.serve(&app_id()));
    assert_eq!(classes(), [class(7)]);
    forget(&windows, &app_id()).expect("forgotten");
    assert!(!taps.serve(&app_id()), "no keys");
    write_keys(&windows, 8);
    assert!(taps.serve(&app_id()));
    assert_eq!(classes(), [class(8)]);
    drop(taps);
    assert_eq!(classes(), Vec::<ClassId>::new());
}

/// The class thread and a first post at once.
#[test]
fn a_class_is_served_by_one_thread_at_a_time() {
    let windows = FakeWindows::new();
    write_keys(&windows, 7);
    windows.with(|state| state.hangs = Some(Call::Serve));
    let taps = Taps::new(Arc::new(windows.clone()), closed_sink());
    let serving = || windows.with(|state| calls_of(state, Call::Serve));
    windows.wait_until("the class thread", |state| {
        calls_of(state, Call::Serve) == 1
    });
    thread::scope(|scope| {
        let second = scope.spawn(|| taps.serve(&app_id()));
        // Time for a second one to come, which none does.
        let start = Instant::now();
        while serving() < 2 && start.elapsed() < Duration::from_millis(100) {
            thread::sleep(Duration::from_millis(1));
        }
        windows.with(|state| state.hangs = None);
        assert!(second.join().expect("no panic"));
    });
    assert_eq!(serving(), 1);
}

fn calls_of(state: &State, call: Call) -> usize {
    state.calls.iter().filter(|made| **made == call).count()
}
