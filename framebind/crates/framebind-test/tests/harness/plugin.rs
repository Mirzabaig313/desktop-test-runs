//! The plugin checks: the manifest contract, the channel limit, the sent calls, a delivered
//! reply, the announcing native side, the bounded delivery and the no-logging scan.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{Channel, Outgoing};
use framebind_core::{UiSender, ui_channel};
use framebind_test::TestApp;
use framebind_test::plugin::{
    assert_blocking_limit, assert_channel_contract, assert_channel_limit, assert_no_logging,
    delivered, sent_calls,
};

use crate::support::panic_message;

const PLAIN: Channel = Channel::new("app.harness_plugin").max_message(64);
const SECRET: Channel = Channel::new("app.harness_secret")
    .sensitive()
    .max_message(128);

/// How long a test waits for the announcing side before it fails instead of hanging.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// A manifest whose table declares `PLAIN`, with a comment and a following table.
const MANIFEST: &str = "\
[package]
name = \"harness-plugin\"

# What the app's build checks.
[package.metadata.framebind]
kind = \"plugin\"
channel = \"app.harness_plugin\"
# Not sensitive: its messages hold no secret.
sensitive = false
max-message = 64

[dependencies]
";

/// `MANIFEST` with `from` replaced by `to`, once.
fn changed(from: &str, to: &str) -> String {
    assert!(MANIFEST.contains(from), "{from}");
    MANIFEST.replacen(from, to, 1)
}

/// What the old weak checks of a plugin crate asked: each value somewhere in the text.
fn weak_check_passes(manifest: &str, channel: Channel) -> bool {
    manifest.contains(&format!("channel = \"{}\"", channel.name()))
        && manifest.contains(&format!("sensitive = {}", channel.is_sensitive()))
        && manifest.contains(&format!("max-message = {}", channel.message_limit()))
}

#[test]
fn the_contract_holds_for_a_matching_table() {
    assert_channel_contract(PLAIN, MANIFEST);
}

#[test]
fn the_contract_catches_what_contains_missed() {
    // A limit with a digit more, a flag only in a comment, and the value in another table:
    // each passes the old `contains` checks and fails the strict one.
    let cases = [
        (
            changed("max-message = 64", "max-message = 640"),
            "`max-message`",
        ),
        (
            changed("sensitive = false", "sensitive = true # sensitive = false"),
            "`sensitive`",
        ),
        (
            changed("[dependencies]\n", "[dependencies]\n# kind = \"plugin\"\n").replacen(
                "kind = \"plugin\"\nchannel",
                "kind = \"widget\"\nchannel",
                1,
            ),
            "`kind`",
        ),
    ];
    for (manifest, key) in cases {
        assert!(weak_check_passes(&manifest, PLAIN), "{key}");
        let message = panic_message(|| assert_channel_contract(PLAIN, &manifest));
        assert!(message.contains(key), "{key}: {message}");
    }
}

#[test]
fn the_contract_refuses_a_wrong_table() {
    let missing_key = changed("max-message = 64\n", "");
    let extra_key = changed("max-message = 64\n", "max-message = 64\nlabel = \"x\"\n");
    let reordered = changed(
        "sensitive = false\nmax-message = 64",
        "max-message = 64\nsensitive = false",
    );
    let other_spacing = changed("sensitive = false", "sensitive=false");
    let two_tables = format!("{MANIFEST}[package.metadata.framebind]\nkind = \"plugin\"\n");
    let no_table = changed("[package.metadata.framebind]", "[package.metadata.other]");
    let flag = changed("sensitive = false", "sensitive = true");
    let name = changed("app.harness_plugin", "app.other");
    for manifest in [
        missing_key,
        extra_key,
        reordered,
        other_spacing,
        two_tables,
        no_table,
        flag,
        name,
    ] {
        panic_message(|| assert_channel_contract(PLAIN, &manifest));
    }
    let message = panic_message(|| assert_channel_contract(SECRET, MANIFEST));
    assert!(message.contains("`channel`"), "{message}");
}

#[test]
fn the_limit_holds_on_both_forms() {
    assert_channel_limit(&mut TestApp::bare(), PLAIN, 3);
    assert_channel_limit(&mut TestApp::bare(), SECRET, 1);
}

#[test]
fn the_handle_limit_holds_for_its_channel() {
    let mut app = TestApp::bare();
    let handle = app.update(|| SECRET.blocking());
    assert_blocking_limit(&mut app, handle, SECRET, 2);
}

/// A channel with `PLAIN`'s limit and flag under another name.
const NEIGHBOUR: Channel = Channel::new("app.harness_neighbour").max_message(64);

#[test]
fn a_handle_of_another_channel_fails_the_check() {
    // Same limit and flag, so only the name differs; the check fails as the call reaches the
    // native side, not at the call's timeout.
    let message = panic_message(|| {
        let mut app = TestApp::bare();
        let handle = app.update(|| NEIGHBOUR.blocking());
        assert_blocking_limit(&mut app, handle, PLAIN, 2);
    });
    assert!(
        message.contains("the handle's call: the channel"),
        "{message}"
    );
    assert!(message.contains("app.harness_neighbour"), "{message}");
}

#[test]
fn a_handle_with_another_limit_fails_the_check() {
    let message = panic_message(|| {
        let mut app = TestApp::bare();
        let handle = app.update(|| PLAIN.blocking());
        assert_blocking_limit(&mut app, handle, SECRET, 2);
    });
    assert!(message.contains("at the limit is not sent"), "{message}");
}

#[test]
fn the_limit_check_sets_aside_a_listening_root() {
    let mut app = TestApp::new(|| {
        |cx: &mut framebind_core::BuildCx| {
            PLAIN.listen(|_, _| {});
            cx.element()
        }
    });
    assert_channel_limit(&mut app, PLAIN, 3);
}

#[test]
fn sent_calls_borrow_each_call_in_order() {
    let sent = vec![
        Outgoing::Listen { channel: "a.b" },
        Outgoing::Call {
            id: 4,
            channel: "a.b",
            method: 2,
            sensitive: true,
            payload: vec![9, 8],
        },
        Outgoing::Cancel {
            id: 4,
            channel: "a.b",
        },
        Outgoing::Call {
            id: 5,
            channel: "a.c",
            method: 1,
            sensitive: false,
            payload: Vec::new(),
        },
    ];
    let calls = sent_calls(&sent);
    assert_eq!(calls.len(), 2);
    assert_eq!(
        (
            calls[0].id,
            calls[0].channel,
            calls[0].method,
            calls[0].sensitive
        ),
        (4, "a.b", 2, true)
    );
    assert_eq!(calls[0].payload, [9, 8]);
    assert_eq!((calls[1].id, calls[1].payload.len()), (5, 0));
    let shown = format!("{:?}", calls[0]);
    assert!(shown.contains("payload_len: 2"), "{shown}");
    assert!(!shown.contains('9'), "no payload byte: {shown}");
}

#[test]
fn delivered_hands_back_the_replys_own_buffer() {
    let reply = vec![1, 2, 3, 4];
    let address = reply.as_ptr();
    let payload = delivered(SECRET, 6, reply);
    assert!(payload.is_sensitive());
    let bytes = payload.into_vec();
    assert_eq!(bytes, [1, 2, 3, 4]);
    assert_eq!(bytes.as_ptr(), address, "the reply's buffer, not a copy");
}

#[test]
fn the_announcing_side_tells_of_each_message() {
    let mut app = TestApp::bare();
    let (native, announced) = app.install_announcing_native(|_| {});
    let handle = app.update(|| PLAIN.blocking());
    let caller = thread::spawn(move || handle.call(1, vec![7], Duration::from_secs(30)));
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the call was handed over");
    let sent = native.take();
    let calls = sent_calls(&sent);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].payload, [7]);
    app.app().plugin_bridge().reply(calls[0].id, Ok(vec![1]));
    let reply = caller.join().expect("the caller returns");
    assert_eq!(reply.map(|p| p.into_vec()), Ok(vec![1]));
    assert!(
        announced.try_recv().is_err(),
        "one message, one announcement"
    );
}

#[test]
fn the_announcing_side_needs_a_quiet_app() {
    let message = panic_message(|| {
        let mut app = TestApp::new(|| {
            PLAIN.call(1, Vec::new(), |_| {});
            |cx: &mut framebind_core::BuildCx| {
                PLAIN.listen(|_, _| {});
                cx.element()
            }
        });
        app.install_announcing_native(|_| {});
    });
    assert!(message.contains("no held call"), "{message}");
}

/// An app whose `ui_channel` runs values 1 to `last`, each sent by the one before it, so
/// each takes a delivery of its own; value 1 is sent. The values run so far are in the list.
fn chain_of(last: u32) -> (TestApp, Rc<RefCell<Vec<u32>>>) {
    let mut app = TestApp::bare();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let slot: Rc<RefCell<Option<UiSender<u32>>>> = Rc::default();
    let (keep, again) = (Rc::clone(&seen), Rc::clone(&slot));
    let sender = app.update(|| {
        ui_channel(move |value: u32| {
            keep.borrow_mut().push(value);
            if value < last {
                let next = again.borrow();
                let sender = next.as_ref().expect("set before the first send");
                sender.send(value + 1).expect("room");
            }
        })
    });
    *slot.borrow_mut() = Some(sender.clone());
    sender.send(1).expect("room");
    (app, seen)
}

#[test]
fn deliver_plugins_runs_values_queued_by_values() {
    let (mut app, seen) = chain_of(5);
    app.deliver_plugins();
    assert_eq!(*seen.borrow(), [1, 2, 3, 4, 5]);
}

#[test]
fn deliver_plugins_makes_at_most_32_deliveries() {
    let (mut app, seen) = chain_of(32);
    app.deliver_plugins();
    assert_eq!(seen.borrow().len(), 32, "32 deliveries pass");
    let (mut app, seen) = chain_of(33);
    let message = panic_message(|| app.deliver_plugins());
    assert_eq!(message, "deliveries still waiting after 32 of them");
    assert_eq!(seen.borrow().len(), 32, "the 33rd value does not run");
}

#[test]
fn deliver_plugins_fails_on_an_endless_chain() {
    let (mut app, _seen) = chain_of(u32::MAX);
    let message = panic_message(|| app.deliver_plugins());
    assert!(message.contains("still waiting"), "{message}");
}

/// A crate's `src` folder in the test's own temporary folder, with `files` written in it.
fn source_tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let src = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("no-logging")
        .join(name)
        .join("src");
    if src.exists() {
        fs::remove_dir_all(&src).expect("an old tree is removed");
    }
    for (path, text) in files {
        let file = src.join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("folders made");
        fs::write(&file, text).expect("file written");
    }
    src
}

#[test]
fn the_scan_passes_a_clean_tree() {
    let src = source_tree(
        "clean",
        &[
            ("lib.rs", "mod catalog;\nfn f() { catalog::open(); }\n"),
            ("deep/inner.rs", "fn dialog() { dialog::show(); }\n"),
        ],
    );
    let files = assert_no_logging(&src, &[concat!("NS", "Log")]);
    assert_eq!(files.len(), 2);
    assert!(files.iter().any(|path| path.ends_with("deep/inner.rs")));
}

#[test]
fn the_scan_finds_each_needle_at_any_depth() {
    let calls = [
        concat!("print", "ln!(\"x\");"),
        concat!("eprint", "!(\"x\");"),
        concat!("db", "g!(1);"),
        concat!("lo", "g::info!(\"x\");"),
        concat!("std::io::std", "err();"),
        concat!("std", "out().flush();"),
        concat!("// a comment: print", "ln!"),
    ];
    for (index, call) in calls.iter().enumerate() {
        let src = source_tree(
            &format!("dirty-{index}"),
            &[("lib.rs", "fn f() {}\n"), ("a/b.rs", call)],
        );
        let message = panic_message(|| {
            assert_no_logging(&src, &[]);
        });
        assert!(message.contains("b.rs:1"), "{call}: {message}");
    }
}

#[test]
fn the_scan_finds_a_crates_own_needle() {
    let src = source_tree(
        "extra",
        &[("lib.rs", concat!("fn f() { NS", "Log(x); }\n"))],
    );
    assert_no_logging(&src, &[]);
    let message = panic_message(|| {
        assert_no_logging(&src, &[concat!("NS", "Log")]);
    });
    assert!(message.contains("lib.rs:1"), "{message}");
}

#[test]
fn the_scan_needs_the_crate_root() {
    let src = source_tree("rootless", &[("main.rs", "fn main() {}\n")]);
    let message = panic_message(|| {
        assert_no_logging(&src, &[]);
    });
    assert!(message.contains("the walk reads"), "{message}");
}
