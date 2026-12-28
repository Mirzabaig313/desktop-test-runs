//! Plugins on the Apple host.

#[cfg(target_os = "macos")]
use std::sync::{Mutex, mpsc};

use framebind_core::plugin::{Channel, PluginError};
#[cfg(target_os = "macos")]
use framebind_core::plugin::{HalfCall, PlatformHalf};

use super::*;

pub(super) fn host_with(config: AppConfig) -> i64 {
    let host = create_with(
        config,
        fixture_collected(),
        info_log(Some(record)),
        error_log(Some(record)),
    )
    .expect("the host is built");
    hand_out(host)
}

thread_local! {
    static ANSWER: RefCell<Option<Result<usize, PluginError>>> = const { RefCell::new(None) };
}

#[test]
fn a_call_with_no_half_answers_missing() {
    const OTHER: Channel = Channel::plain("test.other");
    let host = host_with(AppConfig::new(|| {
        OTHER.call(0, Vec::new(), |reply| {
            let answer = reply.map(|payload| payload.len());
            ANSWER.with(|slot| *slot.borrow_mut() = Some(answer));
        });
        |cx: &mut BuildCx| cx.element()
    }));
    framebind_host_deliver(host);
    let answer = ANSWER.with(|slot| slot.borrow_mut().take());
    assert_eq!(answer, Some(Err(PluginError::Missing)));
    framebind_host_destroy(host);
}

/// Its `close` waits until the test lets go of the other end.
#[cfg(target_os = "macos")]
struct StuckHalf(Mutex<mpsc::Receiver<()>>);

#[cfg(target_os = "macos")]
impl PlatformHalf for StuckHalf {
    fn channel(&self) -> Channel {
        Channel::plain("test.half")
    }

    fn call(&self, call: HalfCall) {
        drop(call);
    }

    fn close(&self) {
        let _ = self.0.lock().expect("go lock").recv_timeout(WAIT);
    }
}

/// Only a wait writes the line.
#[cfg(target_os = "macos")]
#[test]
fn the_hosts_end_waits_for_a_half() {
    let (go, stuck) = mpsc::channel();
    let host = host_with(
        AppConfig::new(|| |cx: &mut BuildCx| cx.element())
            .platform_half(StuckHalf(Mutex::new(stuck))),
    );
    take_lines();
    framebind_host_destroy(host);
    let late = (LOG_INFO, "plugin_half_close=late".to_owned());
    assert!(take_lines().contains(&late));
    drop(go);
}

/// The shell tells nothing about the background as the app quits.
#[cfg(target_os = "macos")]
#[test]
fn a_mac_app_gets_its_last_call_in_the_background() {
    let (say, said) = mpsc::channel();
    let host = host_with(AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            framebind_core::on_window_close(move |hold| {
                let was_shown = foreground.get_untracked();
                std::thread::spawn(move || {
                    say.send(was_shown).expect("the test waits");
                    drop(hold);
                });
            });
            cx.element()
        }
    }));
    framebind_host_destroy(host);
    assert_eq!(said.try_recv(), Ok(false), "waited for, and once");
}

/// The app could save a half-changed state over a good file.
#[cfg(target_os = "macos")]
#[test]
fn a_panic_on_the_way_out_gives_no_last_call() {
    let (say, said) = mpsc::channel();
    let host = host_with(AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            effect(move || assert!(foreground.get(), "the app's own panic"));
            framebind_core::on_window_close(move |_| say.send(()).expect("the test waits"));
            cx.element()
        }
    }));
    framebind_host_destroy(host);
    assert!(said.try_recv().is_err());
}
