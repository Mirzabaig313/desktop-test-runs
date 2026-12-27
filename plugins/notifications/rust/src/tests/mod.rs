use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::plugin::{Outgoing, PluginError, TestNative};
use framebind_core::{Scope, create_scope};
use framebind_test::TestApp;
use framebind_test::plugin::sent_calls;

use crate::{CHANNEL, Notification, NotificationError, NotificationId, show};

mod calls;
mod content;
mod errors;
mod logging;
mod queue;
mod refused_clear;
mod taps;
pub(crate) mod vectors;

/// What a show, a schedule, a remove or a clear came to.
type Outcome = Result<(), NotificationError>;

/// A call that reached the platform half.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    id: u64,
    method: u32,
    sensitive: bool,
    payload: Vec<u8>,
}

/// An app with a bare root and a fake platform half that answers nothing unless a test says so.
struct Phone {
    app: TestApp,
    native: Arc<TestNative>,
}

impl Phone {
    fn new() -> Phone {
        let mut app = TestApp::bare();
        let native = app.install_native(|_| {});
        Phone { app, native }
    }

    /// A platform half that answers every call with `answer(method)`.
    fn answering(
        answer: impl Fn(u32) -> Result<Vec<u8>, PluginError> + Send + Sync + 'static,
    ) -> Phone {
        let mut app = TestApp::bare();
        let native = app.install_native(|native| {
            native.answer(CHANNEL.name(), move |method, _| answer(method));
        });
        Phone { app, native }
    }

    fn update<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.app.update(f)
    }

    /// Delivers what waits for the UI thread until nothing is left.
    fn deliver(&mut self) {
        self.app.deliver_plugins();
    }

    /// Everything the platform half received since the last take.
    fn received(&self) -> Vec<Outgoing> {
        self.native.take()
    }

    /// The calls it received since the last take, oldest first.
    fn calls(&self) -> Vec<Sent> {
        sent_calls(&self.received())
            .into_iter()
            .map(|call| Sent {
                id: call.id,
                method: call.method,
                sensitive: call.sensitive,
                payload: call.payload.to_vec(),
            })
            .collect()
    }

    /// The platform half answers the call `id`, and the answer is delivered.
    fn reply(&mut self, id: u64, result: Result<Vec<u8>, PluginError>) {
        self.app.app().plugin_bridge().reply(id, result);
        self.deliver();
    }

    /// Shows `notification` under `number`, and returns where its outcome goes.
    fn show(&mut self, number: u32, notification: Notification) -> Heard {
        let heard = Heard::default();
        let on_result = heard.listener();
        self.update(|| show(id(number), notification, on_result));
        heard
    }
}

/// The outcomes a callback got, in order.
#[derive(Clone, Default)]
struct Heard(Rc<RefCell<Vec<Outcome>>>);

impl Heard {
    fn listener(&self) -> impl FnOnce(Outcome) + 'static {
        let heard = Rc::clone(&self.0);
        move |outcome| heard.borrow_mut().push(outcome)
    }

    /// What came since the last take.
    fn take(&self) -> Vec<Outcome> {
        self.0.take()
    }
}

fn id(number: u32) -> NotificationId {
    NotificationId::try_new(number).expect("an id of the test's is in range")
}

/// A scope that stands for a screen: code run in it has the same owner as a tap's handler there.
fn screen(phone: &mut Phone) -> Scope {
    phone.update(|| create_scope(None))
}
