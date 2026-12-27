//! The calls against this Windows. The first tests change nothing of the user's. The others are
//! ignored: they post toasts and write the two keys of a test's app id, and take them away again.
//! The one named `by_hand` needs a person. Taps between processes are in `tests/tap_server/`.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::plugin::Writer;
use framebind_plugin_notifications::platform::testing::late_post;
use framebind_plugin_notifications::platform::{
    CLEAR, NoticeSurface, PostAnswer, PostedLockScreen, PostedNotification, SHOW,
};
use framebind_plugin_notifications::{Importance, MAX_NOTIFICATIONS, PermissionState};
use framebind_test::plugin::half::HalfDriver;
use windows::UI::Notifications::{NotificationMirroring, ToastNotificationManager};
use windows::Win32::Foundation::{CO_E_SERVER_STOPPING, E_FAIL, E_NOINTERFACE, HWND};
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegSetKeyValueW};
use windows::Win32::UI::Notifications::INotificationActivationCallback;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, IsIconic, MSG, PM_REMOVE, PeekMessageW,
    SW_MINIMIZE, ShowWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, IUnknown, Interface, PCWSTR, h, w};

use super::apartment::SingleThreaded;
use super::*;
use crate::half::NotificationsHalf;
use crate::registration::{ForgetRegistrationError, forget_registration};
use crate::toast_rules::content::{GROUP, toast};
use crate::toast_surface::tests::closed_sink;

const APP_ID: &str = "Example.FramebindNoticeTest";
const APP_KEY: &str = r"Software\Classes\AppUserModelId\Example.FramebindNoticeTest";

/// How long Windows may take to show a change. A hang guard only.
const MAX_CHANGE: Duration = Duration::from_secs(30);

/// The longest this program runs, in all. Past it something of Windows' does not answer, and nobody
/// else ends a test program that its caller left behind.
const MAX_LIFE: Duration = Duration::from_secs(600);

fn end_by_itself() {
    static WATCH: Once = Once::new();
    WATCH.call_once(|| {
        thread::spawn(|| {
            thread::sleep(MAX_LIFE);
            note("the tests took too long and ended themselves");
            std::process::exit(1);
        });
    });
}

/// Writes down what Windows did, for a person to read: in the file that `FRAMEBIND_TOAST_NOTES`
/// names, if any. Numbers and fixed words only.
fn note(line: &str) {
    let Some(path) = std::env::var_os("FRAMEBIND_TOAST_NOTES") else {
        return;
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    let mut file = file.expect("the notes");
    writeln!(file, "{line}").expect("a note");
}

/// This test's use of the app id, which is the process's. What it posts and writes goes as this
/// drops, and before it starts.
struct TestApp(
    #[expect(dead_code, reason = "held until the test is over")] MutexGuard<'static, ()>,
);

impl TestApp {
    fn start() -> TestApp {
        static ONE_APP: Mutex<()> = Mutex::new(());
        end_by_itself();
        let only = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the id ends in a NUL and lives past the call.
        unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID)) }
            .expect("the process's app id");
        TestApp::clean();
        TestApp(only)
    }

    fn clean() {
        let left = forget_registration(APP_ID);
        // Windows' own record of an app that posted.
        let settings = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
        let _ = registry::remove_key(&format!(r"{settings}\{APP_ID}"));
        // A second panic while a failed test unwinds would end the whole run.
        if !thread::panicking() {
            assert_eq!(left, Ok(()), "something of the test's is left");
        }
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        TestApp::clean();
    }
}

fn app() -> AppId {
    AppId::checked(APP_ID).expect("an app id")
}

fn id(number: u32) -> NotificationId {
    NotificationId::new(number)
}

fn every_id() -> Vec<NotificationId> {
    (0..MAX_NOTIFICATIONS).map(NotificationId::new).collect()
}

fn surface() -> WindowsSurface {
    ToastSurface::new(WindowsToasts, closed_sink())
}

fn posted(title: &str) -> PostedNotification<'_> {
    let mut posted = PostedNotification::new(title);
    posted.lock_screen = PostedLockScreen::Shown;
    // No banner over whatever the machine shows.
    posted.channel.importance = Importance::Silent;
    posted
}

fn show(surface: &WindowsSurface, number: u32, title: &str) {
    let answer = surface.show(id(number), &posted(title), late_post().0);
    assert_eq!(answer, Ok(PostAnswer::Taken));
}

fn schedule(surface: &WindowsSurface, number: u32, after_ms: u32, title: &str) {
    let answer = surface.schedule(id(number), after_ms, &posted(title), late_post().0);
    assert_eq!(answer, Ok(PostAnswer::Taken));
}

/// The id and the content of each toast in the notification center, in the order of the ids.
fn center() -> Vec<(u32, String)> {
    let history = ToastNotificationManager::History().expect("the history");
    let list = history.GetHistoryWithId(&HSTRING::from(APP_ID));
    let list = list.expect("the app's toasts");
    let mut toasts = Vec::new();
    for index in 0..list.Size().expect("a size") {
        let toast = list.GetAt(index).expect("a toast");
        assert_eq!(toast.Group().expect("a group").to_string_lossy(), GROUP);
        let tag = toast.Tag().expect("a tag").to_string_lossy();
        let text = toast.Content().expect("a document").InnerText();
        let text = text.expect("its text").to_string_lossy();
        toasts.push((tag.parse().expect("an id"), text));
    }
    toasts.sort();
    toasts
}

fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < MAX_CHANGE, "{what}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn wait_for_center(wanted: &[(u32, &str)]) {
    let wanted: Vec<_> = wanted
        .iter()
        .map(|(number, text)| (*number, (*text).to_owned()))
        .collect();
    wait_until("the notification center", || center() == wanted);
}

/// The ids in the schedule, sorted.
fn waiting() -> Vec<u32> {
    let notifier = post::notifier(&app()).expect("a notifier");
    let list = notifier.GetScheduledToastNotifications();
    let list = list.expect("the schedule");
    let tags = (0..list.Size().expect("a size")).map(|index| {
        let toast = list.GetAt(index).expect("a toast");
        let tag = toast.Tag().expect("a tag").to_string_lossy();
        tag.parse().expect("an id")
    });
    let mut ids: Vec<u32> = tags.collect();
    ids.sort_unstable();
    ids
}

/// Runs `test` on a thread of its own, which no other code gave a use of COM.
fn on_new_thread<R: Send + 'static>(test: impl FnOnce() -> R + Send + 'static) -> R {
    thread::spawn(test).join().expect("the test's thread")
}

#[test]
fn markup_in_a_title_stays_text() {
    for title in [
        "a</text><text>b",
        "<image src=\"http://example.com/a.png\"/>",
        "]]><!-- &amp; &#x41; --><![CDATA[",
        "\" launch=\"x",
        "同期 👩‍🚀 é",
    ] {
        let mut posted = PostedNotification::new(title);
        posted.text = Some(title);
        posted.lock_screen = PostedLockScreen::Shown;
        let document = post::document(&toast(id(1), &posted)).expect("a document");
        // Read again from its markup.
        let markup = document.GetXml().expect("the markup");
        let document = windows::Data::Xml::Dom::XmlDocument::new().expect("a document");
        document.LoadXml(&markup).expect("whole markup");
        let texts = document.GetElementsByTagName(h!("text")).expect("a list");
        assert_eq!(texts.Size().expect("a size"), 2, "{title}");
        for index in 0..2 {
            let text = texts.GetAt(index).expect("a text").InnerText();
            assert_eq!(text.expect("its text").to_string_lossy(), title);
        }
        let all = document.GetElementsByTagName(h!("*")).expect("a list");
        assert_eq!(all.Size().expect("a size"), 5, "no other element: {title}");
        let root = document.DocumentElement().expect("the toast");
        let attributes = root.Attributes().expect("a list");
        assert_eq!(attributes.Size().expect("a size"), 1);
        let launch = root.GetAttribute(h!("launch")).expect("a launch text");
        assert_eq!(launch.to_string_lossy(), "1;1;0");
    }
}

#[test]
fn a_toast_has_its_name_and_no_mirror() {
    for (importance, is_silent) in [(Importance::Silent, true), (Importance::Normal, false)] {
        let mut posted = PostedNotification::new("the title");
        posted.channel.importance = importance;
        let toast = toast(id(23), &posted);
        let shown = post::notification(&toast).expect("a toast");
        assert_eq!(shown.Tag().expect("a tag").to_string_lossy(), "23");
        assert_eq!(shown.Group().expect("a group").to_string_lossy(), GROUP);
        assert_eq!(shown.SuppressPopup(), Ok(is_silent));
        let mirroring = shown.NotificationMirroring();
        assert_eq!(mirroring, Ok(NotificationMirroring::Disabled));

        let later = post::scheduled_notification(&toast, 60_000).expect("a toast");
        assert_eq!(later.Tag().expect("a tag").to_string_lossy(), "23");
        assert_eq!(later.Group().expect("a group").to_string_lossy(), GROUP);
        assert_eq!(later.SuppressPopup(), Ok(is_silent));
        let mirroring = later.NotificationMirroring();
        assert_eq!(mirroring, Ok(NotificationMirroring::Disabled));
    }
}

#[test]
fn a_document_is_made_on_any_thread() {
    let is_made = || {
        apartment::keep_com().expect("a use of COM");
        post::document(&toast(id(1), &PostedNotification::new("one"))).is_ok()
    };
    assert!(on_new_thread(is_made), "a thread with no apartment");
    assert!(
        on_new_thread(move || {
            let _apartment = SingleThreaded::enter().expect("an apartment");
            is_made()
        }),
        "a thread in a single-threaded one"
    );
    // After the only thread in an apartment ended.
    assert!(on_new_thread(is_made));
}

#[test]
fn two_new_class_ids_differ() {
    let (first, second) = (identity::new_class(), identity::new_class());
    assert!(first.is_some() && second.is_some());
    assert_ne!(first, second);
}

#[test]
fn a_bad_app_id_is_not_forgotten() {
    for app_id in ["", r"a\b", "a b"] {
        let result = forget_registration(app_id);
        assert_eq!(result, Err(ForgetRegistrationError::BadAppId));
    }
}

#[test]
#[ignore = "writes to the user's registry: run with --include-ignored on a test machine"]
fn the_registry_keeps_texts_alone() {
    let _app = TestApp::start();
    for (value, text) in [
        (None, "a \"b\""),
        (Some("Name"), "é 同期"),
        (Some("Empty"), ""),
    ] {
        assert_eq!(registry::read(APP_KEY, value), None);
        registry::write(APP_KEY, value, text).expect("written");
        assert_eq!(registry::read(APP_KEY, value).as_deref(), Some(text));
    }
    let number = 7_u32;
    // SAFETY: the names end in a NUL and live past the call, as the four bytes of `number` do.
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(APP_KEY),
            w!("Name"),
            REG_DWORD.0,
            Some((&raw const number).cast()),
            4,
        )
    };
    assert!(result.is_ok());
    assert_eq!(registry::read(APP_KEY, Some("Name")), None, "no text");
    let below = format!(r"{APP_KEY}\Below");
    registry::write(&below, None, "x").expect("written");
    registry::remove_key(APP_KEY).expect("removed");
    assert_eq!(registry::read(&below, None), None);
    registry::remove_key(APP_KEY).expect("nothing is there");
    assert_eq!(registry::remove_key(""), Err(NoRegistry));
}

#[test]
#[ignore = "posts toasts: run with --include-ignored on a test machine"]
fn a_show_a_replacement_and_removals_hold() {
    let _app = TestApp::start();
    let surface = surface();
    assert_eq!(surface.access(), Ok(PermissionState::Granted));
    for (number, title) in [(1, "one"), (2, "two"), (3, "three")] {
        show(&surface, number, title);
    }
    wait_for_center(&[(1, "one"), (2, "two"), (3, "three")]);
    show(&surface, 1, "<b>one</b> & more");
    wait_for_center(&[(1, "<b>one</b> & more"), (2, "two"), (3, "three")]);
    surface.remove_shown(&[id(2)]).expect("removed");
    assert_eq!(center().len(), 2);
    // As a new run of the app, which knows of nothing.
    let surface = self::surface();
    surface.remove_shown(&every_id()).expect("removed");
    assert_eq!(center(), []);
    surface.remove_shown(&every_id()).expect("nothing is there");
    assert_eq!(surface.access(), Ok(PermissionState::Granted));
}

/// The surface counts on Windows to carry out one program's calls in their order.
#[test]
#[ignore = "posts toasts: run with --include-ignored on a test machine"]
fn a_show_behind_a_removal_stays() {
    let _app = TestApp::start();
    let surface = surface();
    show(&surface, 1, "first");
    for _ in 0..20 {
        WindowsToasts.remove(&app(), id(1)).expect("asked");
        WindowsToasts.remove_every(&app()).expect("asked");
        show(&surface, 1, "newer");
    }
    // Longer than any removal seen on a test machine takes.
    thread::sleep(Duration::from_secs(2));
    assert_eq!(center(), [(1, "newer".to_owned())]);
}

#[test]
#[ignore = "schedules toasts: run with --include-ignored on a test machine"]
fn a_schedule_is_replaced_removed_and_comes() {
    let _app = TestApp::start();
    let surface = surface();
    for number in [1, 1, 2, 3] {
        schedule(&surface, number, 600_000, "later");
    }
    assert_eq!(waiting(), [1, 2, 3], "an id has one");
    let surface = self::surface();
    surface.remove_scheduled(&[id(1)]).expect("removed");
    assert_eq!(waiting(), [2, 3]);
    surface.remove_scheduled(&every_id()).expect("removed");
    assert_eq!(waiting(), []);
    show(&surface, 4, "shown");
    schedule(&surface, 4, 1, "soon");
    wait_for_center(&[(4, "soon")]);
    assert_eq!(waiting(), []);
}

/// How long after its time Windows brings a scheduled toast, and how long it is in neither list.
#[test]
#[ignore = "schedules toasts: run with --include-ignored on a test machine"]
fn a_scheduled_toast_arrives_within_a_second() {
    let _app = TestApp::start();
    let surface = surface();
    for number in 0..5 {
        let asked = Instant::now();
        schedule(&surface, number, 1_000, "due");
        let after_due = |now: Instant| {
            let late = (now - asked).as_millis();
            i64::try_from(late).expect("a short time") - 1_000
        };
        wait_until("it leaves the schedule", || waiting().is_empty());
        let left = after_due(Instant::now());
        wait_until("it is there", || {
            center().iter().any(|(id, _)| *id == number)
        });
        let there = after_due(Instant::now());
        note(&format!(
            "a scheduled toast left {left} ms after its time and was there at {there} ms"
        ));
        // What the half counts on (`toast_surface::arrivals`).
        assert!(left >= -100, "{left}");
        assert!(there <= 1_000, "{there}");
    }
}

/// Shows around the time of a scheduled one of the same id, as the engine makes them.
#[test]
#[ignore = "schedules toasts: run with --include-ignored on a test machine"]
fn a_newer_show_beats_one_that_comes_due() {
    const OFFSETS_MS: [i64; 13] = [
        -300, -150, -110, -90, -50, -20, 0, 10, 30, 60, 120, 300, 600,
    ];
    let _app = TestApp::start();
    let surface = surface();
    let watch = Watch::start("shows", Instant::now());
    for (number, offset) in (0..).zip(OFFSETS_MS) {
        let asked = Instant::now();
        schedule(&surface, number, 1_000, "old");
        let at = Duration::from_millis(u64::try_from(1_000 + offset).expect("ahead"));
        thread::sleep(at.saturating_sub(asked.elapsed()));
        let started = Instant::now();
        surface.remove_scheduled(&[id(number)]).expect("removed");
        show(&surface, number, "new");
        note(&format!(
            "a show {offset} ms after a schedule's time took {:?}",
            started.elapsed()
        ));
    }
    // Longer than any of them can be on its way.
    thread::sleep(Duration::from_secs(3));
    drop(watch);
    let wanted: Vec<_> = (0..)
        .map(|number| (number, "new".to_owned()))
        .take(OFFSETS_MS.len())
        .collect();
    assert_eq!(center(), wanted);
    assert_eq!(waiting(), []);
}

#[test]
#[ignore = "writes to the user's registry: run with --include-ignored on a test machine"]
fn the_first_notification_writes_the_keys() {
    let _app = TestApp::start();
    let surface = surface();
    let class = || registry::read(APP_KEY, Some("CustomActivator"));
    surface.access().expect("an answer");
    surface.remove_scheduled(&every_id()).expect("removed");
    surface.remove_shown(&every_id()).expect("removed");
    assert_eq!(class(), None);
    show(&surface, 1, "one");
    let class_key = format!(r"Software\Classes\CLSID\{}", class().expect("a class"));
    let server_key = format!(r"{class_key}\LocalServer32");
    let program = std::env::current_exe().expect("a program");
    let command = format!("\"{}\"", program.display());
    assert_eq!(registry::read(&server_key, None), Some(command));
    assert_eq!(registry::read(&class_key, None).as_deref(), Some(APP_ID));
    assert!(registry::read(APP_KEY, Some("DisplayName")).is_some());

    forget_registration(APP_ID).expect("forgotten");
    for key in [APP_KEY, &class_key, &server_key] {
        for value in [None, Some("CustomActivator"), Some("DisplayName")] {
            assert_eq!(registry::read(key, value), None, "{key}");
        }
    }
    wait_for_center(&[]);
}

#[test]
#[ignore = "posts toasts: run with --include-ignored on a test machine"]
fn two_threads_make_one_class() {
    let _app = TestApp::start();
    let surface = Arc::new(surface());
    let threads = [1, 2].map(|number| {
        let surface = Arc::clone(&surface);
        thread::spawn(move || {
            show(&surface, number, "one");
            registry::read(APP_KEY, Some("CustomActivator"))
        })
    });
    let [first, second] = threads.map(|thread| thread.join().expect("the show's thread"));
    assert!(first.is_some());
    assert_eq!(first, second);
    wait_for_center(&[(1, "one"), (2, "one")]);
}

/// The message of a show of a hidden, silent notification, as the app's half writes it.
fn show_message(number: u32, title: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1);
    w.u32(number);
    w.str("default");
    w.none();
    w.u8(0);
    w.str(title);
    w.none();
    w.u32(0);
    w.u8(0);
    w.finish()
}

#[test]
#[ignore = "posts toasts: run with --include-ignored on a test machine"]
fn a_clear_in_the_queue_holds_at_the_close() {
    let _app = TestApp::start();
    let driver = HalfDriver::new(Arc::new(NotificationsHalf::new()));
    let shown = driver.call(SHOW, show_message(1, "one")).answer();
    assert_eq!(shown, Ok(vec![0]));
    wait_for_center(&[(1, "one")]);
    let _clear = driver.call(CLEAR, Vec::new());
    let start = Instant::now();
    driver.close();
    driver.wait_for_hooks();
    let took = start.elapsed();
    // The engine's 250 ms, and what the machine takes to switch threads.
    assert!(took < Duration::from_millis(500), "{took:?}");
    wait_for_center(&[]);
    // The closed half asks once more a second later, for every id, while the program lives. It would
    // take the next test's toasts away.
    thread::sleep(AFTER_THE_LAST_REMOVAL);
}

/// What that last removal does to a toast that another half of the same program shows meanwhile. An
/// app has one half, so this is written down and not judged.
#[test]
#[ignore = "posts toasts: run with --include-ignored on a test machine"]
fn a_closed_half_removes_once_more() {
    let _app = TestApp::start();
    let driver = HalfDriver::new(Arc::new(NotificationsHalf::new()));
    let shown = driver.call(SHOW, show_message(1, "one")).answer();
    assert_eq!(shown, Ok(vec![0]));
    let _clear = driver.call(CLEAR, Vec::new());
    driver.close();
    driver.wait_for_hooks();
    let closed = Instant::now();
    thread::sleep(Duration::from_millis(400));
    show(&surface(), 5, "of another half");
    let watch = Watch::start("after a close", closed);
    thread::sleep(AFTER_THE_LAST_REMOVAL);
    drop(watch);
}

/// Every id at once. Whether Windows drops one of so many is written down and not judged: which of
/// them the center has, in Windows' order.
#[test]
#[ignore = "posts toasts: run with --include-ignored on a test machine"]
fn every_id_is_shown_and_cleared_at_once() {
    let _app = TestApp::start();
    let surface = surface();
    for number in 0..MAX_NOTIFICATIONS {
        show(&surface, number, "all");
    }
    let posted = Instant::now();
    for after_ms in [1_000, 3_000] {
        thread::sleep(Duration::from_millis(after_ms).saturating_sub(posted.elapsed()));
        note_all(&format!("{after_ms} ms after 24 shows"));
    }
    clear(&surface);

    // The same moment for all, far enough ahead for the calls.
    let due = Instant::now() + Duration::from_secs(4);
    for number in 0..MAX_NOTIFICATIONS {
        let ahead = due.saturating_duration_since(Instant::now()).as_millis();
        schedule(&surface, number, u32::try_from(ahead).expect("soon"), "all");
    }
    note(&format!(
        "all: {} of 24 wait for one moment",
        waiting().len()
    ));
    thread::sleep(due.saturating_duration_since(Instant::now()) + Duration::from_secs(2));
    note_all("2000 ms after the moment of 24 schedules");
    clear(&surface);
}

/// Which ids the notification center has, as Windows lists them, and which it does not.
fn note_all(when: &str) {
    let there = WindowsToasts.shown(&app()).expect("the history");
    let ids: Vec<u32> = there.iter().map(|id| id.number()).collect();
    let missing: Vec<u32> = (0..MAX_NOTIFICATIONS)
        .filter(|number| !ids.contains(number))
        .collect();
    let count = ids.len();
    note(&format!(
        "all: {when} the center has {count}: {ids:?}, missing {missing:?}"
    ));
}

/// A clear, as the engine makes it, after which nothing is left.
fn clear(surface: &WindowsSurface) {
    surface.remove_scheduled(&every_id()).expect("removed");
    surface.remove_shown(&every_id()).expect("removed");
    assert_eq!(waiting(), []);
    assert_eq!(center(), []);
}

/// Longer than the engine takes for the second removal, which comes a second after the first.
const AFTER_THE_LAST_REMOVAL: Duration = Duration::from_millis(1_500);

/// Writes down each change of what the notification center has, from its start to its drop.
struct Watch {
    is_over: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Watch {
    fn start(name: &'static str, since: Instant) -> Watch {
        let is_over = Arc::new(AtomicBool::new(false));
        let over = Arc::clone(&is_over);
        let thread = thread::spawn(move || {
            let mut last = None;
            while !over.load(Ordering::SeqCst) {
                let now = center();
                if last.as_ref() != Some(&now) {
                    let old = now.iter().filter(|(_, text)| text == "old").count();
                    let ids: Vec<u32> = now.iter().map(|(id, _)| *id).collect();
                    let at = since.elapsed().as_millis();
                    note(&format!(
                        "{name}: at {at} ms the center has {ids:?}, {old} of them old"
                    ));
                    last = Some(now);
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        Watch {
            is_over,
            thread: Some(thread),
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        let ended = self.thread.take().map(thread::JoinHandle::join);
        if !thread::panicking() {
            assert!(ended.is_some_and(|ended| ended.is_ok()), "the watch");
        }
    }
}

/// A window of this thread's, destroyed as this drops.
struct TestWindow(HWND);

impl TestWindow {
    fn show() -> TestWindow {
        // SAFETY: the class is Windows' own and the texts are literals with a NUL; no pointer is
        // handed over.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Framebind notice test"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100,
                100,
                480,
                240,
                None,
                None,
                None,
                None,
            )
        };
        TestWindow(window.expect("a window"))
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: the window is this thread's own.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

#[test]
#[ignore = "shows a window: run with --include-ignored on a test machine"]
fn the_apps_window_gives_its_title() {
    let _app = TestApp::start();
    assert_eq!(window::app_title(), None, "no window yet");
    let window = TestWindow::show();
    // On this thread, which is the window's own.
    let title = window::app_title();
    drop(window);
    assert_eq!(title.as_deref(), Some("Framebind notice test"));
}

#[test]
#[ignore = "shows a window: run with --include-ignored on a test machine"]
fn a_minimised_window_is_restored() {
    let _app = TestApp::start();
    WindowsToasts.raise_window();
    let window = TestWindow::show();
    // SAFETY: the window is this thread's own, here and below.
    let is_minimised = || unsafe { IsIconic(window.0) }.as_bool();
    // SAFETY: as above.
    let _ = unsafe { ShowWindow(window.0, SW_MINIMIZE) };
    assert!(is_minimised());
    let raising = thread::spawn(|| WindowsToasts.raise_window());
    // Until the raise is over too: it can wait for this thread.
    wait_until("the window", || {
        let mut message = MSG::default();
        // SAFETY: `message` is this frame's, and is dispatched on the thread it came to.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&raw const message);
            }
        }
        raising.is_finished() && !is_minimised()
    });
    raising.join().expect("the thread that raises");
}

/// A door that writes down each launch text.
#[derive(Default)]
struct FakeDoor {
    heard: Mutex<Vec<String>>,
    is_closed: AtomicBool,
    panics: AtomicBool,
}

impl TapDoor for FakeDoor {
    fn knock(self: Arc<Self>, launch: &[u16]) -> bool {
        assert!(!self.panics.load(Ordering::SeqCst), "a door that panics");
        let launch = String::from_utf16_lossy(launch);
        self.heard.lock().expect("free").push(launch);
        self.is_open()
    }

    fn is_open(&self) -> bool {
        !self.is_closed.load(Ordering::SeqCst)
    }
}

fn factory(door: &Arc<FakeDoor>) -> IClassFactory {
    activator::new_factory(Arc::clone(door) as _)
}

fn activator_of(factory: &IClassFactory) -> windows::core::Result<INotificationActivationCallback> {
    // SAFETY: the object is held, and no outer one is given.
    unsafe { factory.CreateInstance(None::<&IUnknown>) }
}

fn call(activator: &INotificationActivationCallback, launch: PCWSTR) -> windows::core::Result<()> {
    // SAFETY: `launch` is null or a text that ends in a NUL and lives past the call.
    unsafe { activator.Activate(w!("another app"), launch, &[]) }
}

#[test]
fn a_call_hands_its_launch_text_to_the_door() {
    let door = Arc::new(FakeDoor::default());
    let activator = activator_of(&factory(&door)).expect("an object");
    call(&activator, w!("1;3;7")).expect("taken");
    call(&activator, PCWSTR::null()).expect("taken");
    let long = HSTRING::from("1".repeat(5_000));
    call(&activator, PCWSTR(long.as_ptr())).expect("taken");
    let heard = door.heard.lock().expect("free").clone();
    assert_eq!(heard, ["1;3;7", "", &"1".repeat(33)]);
}

#[test]
fn a_closed_door_is_a_failed_call() {
    let door = Arc::new(FakeDoor::default());
    let factory = factory(&door);
    let activator = activator_of(&factory).expect("an object");
    door.is_closed.store(true, Ordering::SeqCst);
    let code = |result: windows::core::Result<()>| result.expect_err("a closed door").code();
    assert_eq!(code(call(&activator, w!("1;3;7"))), CO_E_SERVER_STOPPING);
    let made = activator_of(&factory).map(drop);
    assert_eq!(code(made), CO_E_SERVER_STOPPING);
}

#[test]
fn a_panic_does_not_leave_the_callback() {
    let door = Arc::new(FakeDoor::default());
    let activator = activator_of(&factory(&door)).expect("an object");
    door.panics.store(true, Ordering::SeqCst);
    let failed = call(&activator, w!("1;3;7")).expect_err("a panic");
    assert_eq!(failed.code(), E_FAIL);
    door.panics.store(false, Ordering::SeqCst);
    call(&activator, w!("1;3;7")).expect("the next call");
}

#[test]
fn every_object_of_the_class_is_freed() {
    let door = Arc::new(FakeDoor::default());
    let factory = factory(&door);
    let activator = activator_of(&factory).expect("an object");
    let other = activator.cast::<IClassFactory>().expect_err("another one");
    assert_eq!(other.code(), E_NOINTERFACE);
    let again = activator.cast::<IUnknown>().expect("the same object");
    assert_eq!(Arc::strong_count(&door), 3);
    drop((factory, activator));
    assert_eq!(Arc::strong_count(&door), 2);
    drop(again);
    assert_eq!(Arc::strong_count(&door), 1);
}

/// With a class id that no key names, so no program finds it.
#[test]
fn a_revoked_class_lets_go_of_its_door() {
    let door = Arc::new(FakeDoor::default());
    let class = identity::new_class().expect("a class id");
    let for_class = Arc::clone(&door) as _;
    let served = on_new_thread(move || activator::serve(class, for_class));
    let served = served.expect("served");
    assert!(Arc::strong_count(&door) > 1);
    // The host's control thread waits for it at the close, with every other half behind it.
    let took = on_new_thread(move || {
        let start = Instant::now();
        activator::revoke(served);
        start.elapsed()
    });
    note(&format!("a class was revoked in {took:?}"));
    assert!(took < Duration::from_millis(100), "{took:?}");
    assert_eq!(Arc::strong_count(&door), 1);
}

#[test]
#[ignore = "opens the settings: a person looks at it"]
fn the_settings_open_by_hand() {
    assert_eq!(on_new_thread(|| surface().open_settings()), Ok(true));
}
