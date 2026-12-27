//! The tree as a screen reader reads it: an AT-SPI client, over `zbus`, finds the app of this
//! process on the accessibility bus while the host runs a real window, and reads its controls.
//! Ignored: it needs a Wayland display, a session bus and `at-spi2-core`'s accessibility bus
//! (GitHub's Linux machine runs it under `dbus-run-session`). Run one at a time
//! (`--test-threads=1`): one window per process.
//!
//! The client turns the screen reader's switch on itself (`org.a11y.Status` `IsEnabled`), so the
//! host makes its adapter (D-DESKTOP-10). Every wait is bounded, the client prints what it found,
//! and the window always closes: the client asks this process's own loop for its close, as a
//! `SIGTERM` would, until `run` returned.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use framebind_core::InputKind;
use framebind_host::AppConfig;
use framebind_host::host::Log;
use framebind_host::testing::recording_log;
use zbus::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::tests::{SECRET, secret_app};

/// The longest the client looks for the app's controls.
const LOOK: Duration = Duration::from_secs(20);
/// How long the client waits between two looks, and between two asks for the close.
const PAUSE: Duration = Duration::from_millis(200);
/// The most nodes the client reads: a hang guard for a tree that loops.
const MAX_NODES: usize = 2_000;
/// AT-SPI's roles (`atspi-common`'s `Role`).
const ROLE_PASSWORD_TEXT: u32 = 40;
const ROLE_BUTTON: u32 = 43;
const ROLE_ENTRY: u32 = 79;

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// One node as the client read it.
#[derive(Debug)]
struct Seen {
    name: String,
    role: u32,
    /// The Text interface's whole text, where the node has one.
    text: Option<String>,
}

/// A method's answer as `$answer`, `None` for an error.
macro_rules! call {
    ($bus:expr, $to:expr, $path:expr, $iface:expr, $method:expr, $body:expr => $answer:ty) => {
        match $bus
            .call_method(Some($to), $path, Some($iface), $method, $body)
            .await
        {
            Ok(reply) => reply.body().deserialize::<$answer>().ok(),
            Err(_) => None,
        }
    };
}

/// The accessibility bus, with the screen reader's switch turned on.
async fn accessibility_bus() -> Option<Connection> {
    let session = Connection::session().await.ok()?;
    let on: Value<'_> = Value::from(true);
    let switch = ("org.a11y.Status", "IsEnabled", on);
    let set = session
        .call_method(
            Some("org.a11y.Bus"),
            "/org/a11y/bus",
            Some(PROPERTIES),
            "Set",
            &switch,
        )
        .await;
    println!("the screen reader's switch set: {}", set.is_ok());
    let bus = "/org/a11y/bus";
    let address = call!(session, "org.a11y.Bus", bus, "org.a11y.Bus", "GetAddress", &() => String)?;
    zbus::connection::Builder::address(address.as_str())
        .ok()?
        .build()
        .await
        .ok()
}

/// The applications on the bus whose connection is this process's.
async fn own_apps(bus: &Connection) -> Vec<(String, OwnedObjectPath)> {
    let root = "/org/a11y/atspi/accessible/root";
    let registry = "org.a11y.atspi.Registry";
    let apps = call!(bus, registry, root, ACCESSIBLE, "GetChildren", &() => Vec<(String, OwnedObjectPath)>)
        .unwrap_or_default();
    let mut own = Vec::new();
    for (name, path) in apps {
        let (dbus, dbus_path) = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
        let owner = (name.as_str(),);
        let pid = call!(bus, dbus, dbus_path, dbus, "GetConnectionUnixProcessID", &owner => u32);
        if pid == Some(std::process::id()) {
            own.push((name, path));
        }
    }
    own
}

/// Every node under `app`, read breadth first, at most [`MAX_NODES`].
async fn nodes(bus: &Connection, app: (String, OwnedObjectPath)) -> Vec<Seen> {
    let mut queue = vec![app];
    let mut seen = Vec::new();
    while let Some((name, path)) = queue.pop() {
        if seen.len() >= MAX_NODES {
            break;
        }
        let path = path.as_str();
        let to = name.as_str();
        let role = call!(bus, to, path, ACCESSIBLE, "GetRole", &() => u32).unwrap_or(0);
        let label = call!(bus, to, path, PROPERTIES, "Get", &(ACCESSIBLE, "Name") => OwnedValue)
            .and_then(|value| String::try_from(value).ok())
            .unwrap_or_default();
        let whole = (0i32, -1i32);
        let text = call!(bus, to, path, "org.a11y.atspi.Text", "GetText", &whole => String);
        seen.push(Seen {
            name: label,
            role,
            text,
        });
        let children =
            call!(bus, to, path, ACCESSIBLE, "GetChildren", &() => Vec<(String, OwnedObjectPath)>)
                .unwrap_or_default();
        queue.extend(children);
    }
    seen
}

/// Looks for this process's app until it has more than one node, or [`LOOK`] passed.
fn look() -> Vec<Seen> {
    zbus::block_on(async {
        let start = Instant::now();
        let Some(bus) = accessibility_bus().await else {
            println!("no accessibility bus: is at-spi2-core installed, under a session bus?");
            return Vec::new();
        };
        while start.elapsed() < LOOK {
            for app in own_apps(&bus).await {
                let seen = nodes(&bus, app).await;
                if seen.len() > 1 {
                    return seen;
                }
            }
            // The connections' own threads serve them meanwhile.
            std::thread::sleep(PAUSE);
        }
        println!("no app of this process on the accessibility bus within {LOOK:?}");
        Vec::new()
    })
}

/// Runs `config`'s app in a real window while a client thread reads it, then closes it.
fn run_and_read(config: AppConfig) -> Vec<Seen> {
    let (_, log) = recording_log();
    let errors: Log = Arc::new(log);
    let ended = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&ended);
    let client = std::thread::spawn(move || {
        let seen = look();
        // Only this process's loop is asked, until `run` returned.
        let start = Instant::now();
        while !done.load(Ordering::Acquire) && start.elapsed() < LOOK {
            crate::end_signals::ask_close();
            std::thread::sleep(PAUSE);
        }
        seen
    });
    let code = crate::wayland::run(config, &errors);
    ended.store(true, Ordering::Release);
    let seen = client.join().expect("the client's thread ends");
    println!("ended {code}, read {seen:#?}");
    seen
}

#[test]
#[ignore = "needs a Wayland display and at-spi2-core under a session bus"]
fn a_client_finds_the_gallerys_controls_by_name_and_role() {
    let seen = run_and_read(AppConfig::new(framebind_gallery::gallery));
    assert!(seen.len() > 5, "the gallery's nodes are read");
    let buttons = seen
        .iter()
        .filter(|s| s.role == ROLE_BUTTON && !s.name.is_empty());
    assert!(buttons.count() > 0, "named buttons are found by role");
}

/// The password field of `kind`'s app reads as bullets only, one per character.
fn assert_bullets_only(kind: InputKind) {
    let made = std::rc::Rc::default();
    let seen = run_and_read(secret_app(kind, &made));
    let fields: Vec<&Seen> = seen
        .iter()
        .filter(|s| matches!(s.role, ROLE_PASSWORD_TEXT | ROLE_ENTRY))
        .collect();
    assert_eq!(fields.len(), 1, "one field: {fields:?}");
    assert_eq!(fields[0].role, ROLE_PASSWORD_TEXT, "a password");
    assert_eq!(
        fields[0].text.as_deref(),
        Some("•".repeat(SECRET.len()).as_str())
    );
    let anywhere = seen
        .iter()
        .any(|s| s.name.contains(SECRET) || s.text.as_deref().is_some_and(|t| t.contains(SECRET)));
    assert!(!anywhere, "no node gives the secret");
}

#[test]
#[ignore = "needs a Wayland display and at-spi2-core under a session bus"]
fn a_masked_password_reads_as_bullets() {
    assert_bullets_only(InputKind::Secret { revealed: false });
}

#[test]
#[ignore = "needs a Wayland display and at-spi2-core under a session bus"]
fn a_revealed_password_reads_as_bullets_too() {
    assert_bullets_only(InputKind::Secret { revealed: true });
}
