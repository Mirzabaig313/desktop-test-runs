use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::plugin::{Outgoing, PluginError, TestNative};
use framebind_test::TestApp;

use crate::{CHANNEL, Connectivity, connectivity};

mod calls;
mod logging;
pub(crate) mod vectors;
mod watch;

const STATE: u32 = 1;
const CHANGED: u32 = 1;

struct Phone {
    app: TestApp,
    native: Arc<TestNative>,
}

impl Phone {
    fn answering(
        answer: impl Fn() -> Result<Vec<u8>, PluginError> + Send + Sync + 'static,
    ) -> Phone {
        let mut app = TestApp::bare();
        let native = app.install_native(|native| {
            native.answer(CHANNEL.name(), move |_, _| answer());
        });
        Phone { app, native }
    }

    /// A platform half that answers nothing unless a test replies by hand.
    fn silent() -> Phone {
        let mut app = TestApp::bare();
        let native = app.install_native(|_| {});
        Phone { app, native }
    }

    fn update<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.app.update(f)
    }

    fn deliver(&mut self) {
        self.app.deliver_plugins();
    }

    fn emit(&mut self, event: u32, payload: Vec<u8>) {
        self.app
            .app()
            .plugin_bridge()
            .event(CHANNEL.name(), event, payload);
        self.deliver();
    }

    fn received(&self) -> Vec<Outgoing> {
        self.native.take()
    }
}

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

fn reply_to(bytes: &[u8]) -> Result<Connectivity, PluginError> {
    let bytes = bytes.to_vec();
    let mut phone = Phone::answering(move || Ok(bytes.clone()));
    ask(&mut phone).expect("the reply is delivered")
}
