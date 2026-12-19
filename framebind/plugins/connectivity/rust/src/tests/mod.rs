use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::BuildCx;
use framebind_core::plugin::{Outgoing, PluginError, TestNative, Writer};
use framebind_test::TestApp;

use crate::{CHANNEL, Connectivity, NetworkKind, connectivity};

mod calls;
mod vectors;
mod watch;

/// The id of the `STATE` method and of the `CHANGED` event, as the vectors give them.
const STATE: u32 = 1;
const CHANGED: u32 = 1;

/// Writes `state` as the platform half does: the reply of `STATE` and the payload of `CHANGED`.
fn encode(state: Connectivity) -> Vec<u8> {
    let kind = match state.kind {
        NetworkKind::None => 0,
        NetworkKind::Wifi => 1,
        NetworkKind::Cellular => 2,
        NetworkKind::Wired => 3,
        NetworkKind::Other => 4,
    };
    let mut w = Writer::new();
    w.bool(state.online).bool(state.metered).u8(kind);
    w.finish()
}

/// A call that reached the platform half: its method, sensitive flag and payload.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    method: u32,
    sensitive: bool,
    payload: Vec<u8>,
}

/// An app with a bare root and a fake platform half.
struct Phone {
    app: TestApp,
    native: Arc<TestNative>,
}

impl Phone {
    /// A platform half that answers every call of the channel with `answer()`.
    fn answering(
        answer: impl Fn() -> Result<Vec<u8>, PluginError> + Send + Sync + 'static,
    ) -> Phone {
        let mut app = TestApp::new(|| |cx: &mut BuildCx| cx.element());
        let native = app.install_native(|native| {
            native.answer(CHANNEL.name(), move |_, _| answer());
        });
        Phone { app, native }
    }

    /// A platform half that answers nothing unless a test replies by hand.
    fn silent() -> Phone {
        let mut app = TestApp::new(|| |cx: &mut BuildCx| cx.element());
        let native = app.install_native(|_| {});
        Phone { app, native }
    }

    fn update<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.app.update(f)
    }

    /// Delivers what waits for the UI thread until nothing is left.
    fn deliver(&mut self) {
        for _ in 0..32 {
            if !self.app.app_mut().deliver_plugin() {
                break;
            }
        }
    }

    /// The platform half sends event `event` with `payload`, and it is delivered.
    fn emit(&mut self, event: u32, payload: Vec<u8>) {
        self.app
            .app()
            .plugin_bridge()
            .event(CHANNEL.name(), event, payload);
        self.deliver();
    }

    /// Everything the platform half received since the last take.
    fn received(&self) -> Vec<Outgoing> {
        self.native.take()
    }

    /// The calls the platform half received since the last take, oldest first.
    fn calls(&self) -> Vec<Sent> {
        self.received()
            .into_iter()
            .filter_map(|message| match message {
                Outgoing::Call {
                    method,
                    sensitive,
                    ref payload,
                    ..
                } => Some(Sent {
                    method,
                    sensitive,
                    payload: payload.clone(),
                }),
                _ => None,
            })
            .collect()
    }
}

/// Asks for the state once and returns the reply, `None` when no reply was delivered.
fn ask(phone: &mut Phone) -> Option<Result<Connectivity, PluginError>> {
    let seen = Rc::new(RefCell::new(None));
    let keep = Rc::clone(&seen);
    phone.update(|| {
        connectivity(move |reply| {
            *keep.borrow_mut() = Some(reply);
        })
    });
    phone.deliver();
    seen.take()
}

/// What the reply to `STATE` is when the platform half answers it with `bytes`.
fn reply_to(bytes: &[u8]) -> Result<Connectivity, PluginError> {
    let bytes = bytes.to_vec();
    let mut phone = Phone::answering(move || Ok(bytes.clone()));
    ask(&mut phone).expect("the reply is delivered")
}
