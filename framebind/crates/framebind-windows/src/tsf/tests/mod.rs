//! The text store over a driver of an app with two text fields, and the window's state over a
//! scripted client and fake calls of Windows. No text service runs here: each call is made as
//! one would make it, by hand (the machine tests of `win32` run the real framework).

use std::rc::Rc;

use framebind_core::{
    BuildCx, Capitalize, Dimension, EditColors, EditFilter, ElementId, EnterAction, InputConfig,
    InputKind, LayoutStyle, Offsets, Position, Rgba, Signal, TextInputConfig, effect, signal,
};
use framebind_host::AppConfig;
use framebind_host::driver::testing::{FRAME_NS, Fixture, fixture_with};
use framebind_host::host::HostCore;
use framebind_text::{EditBuffer, TextStyle};

use super::store::{StoreCalls, TextStore};
use super::{TextWork, TsfFocus};
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::test_support::fonts;
use crate::tsf_map::lock::LockAnswer;

mod focus;
mod keys;
mod lock;
mod methods;
mod store;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the framework's calls a text service makes, and an edit session of the test's"
)]
mod win32;
mod window;

/// After every settling frame.
const T: i64 = FRAME_NS * 300;

/// `RequestLock`'s flags (`textstor.h`).
const TS_LF_SYNC: u32 = 0x1;
const TS_LF_READ: u32 = 0x2;
const TS_LF_READWRITE: u32 = 0x6;

/// A field's config of `kind`, with suggestions.
fn config(kind: InputKind) -> InputConfig {
    InputConfig::new(kind, EnterAction::Done, true, Capitalize::None)
}

/// One of the app's fields.
#[derive(Clone, Copy)]
struct Field {
    id: ElementId,
    buffer: Signal<EditBuffer>,
}

/// When the app moves its focus from the second field to the first, from that field's buffer.
type Hop = fn(&EditBuffer) -> bool;

/// An app with two fields, the first of a config the test changes, the second a plain text one,
/// over the driver with the Windows input.
struct Typist {
    fixture: Fixture<WindowsInput>,
    first: Field,
    second: Field,
    first_config: Signal<InputConfig>,
    focus: Signal<Option<ElementId>>,
    /// Never, until a test sets it.
    hop: Signal<Option<Hop>>,
    /// The focus comes back to the second field at once when it moved to the first.
    comes_back: Signal<bool>,
    /// When the second field becomes a secret, from its buffer. Never, until a test sets it.
    hides: Signal<Option<Hop>>,
    now_ns: i64,
}

/// A text field at `top_dp` over `buffer`, with the config `config` reads.
fn field(
    cx: &mut BuildCx,
    top_dp: f32,
    buffer: Signal<EditBuffer>,
    config: Signal<InputConfig>,
) -> Field {
    const INK: Rgba = Rgba(20, 20, 20, 255);
    let id = cx.text(String::new, || (TextStyle::new(16.0), INK));
    cx.bind_layout(id, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(top_dp),
            ..Offsets::default()
        },
        width: Dimension::Dp(400.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    });
    let editable = cx.editable(
        id,
        buffer,
        || false,
        || true,
        || EditColors::new(INK, INK, INK),
    );
    cx.text_input(
        id,
        TextInputConfig::new(editable, buffer, move || config.get()),
    );
    Field { id, buffer }
}

/// The app with the first field of `first_config` holding `text` (in a secret buffer for a
/// secret kind), the second holding "other" and refusing "x" (its edit filter), no focus.
fn typist(first_config: InputConfig, text: &str) -> Typist {
    type Made = (
        Field,
        Field,
        Signal<InputConfig>,
        Signal<Option<ElementId>>,
        Signal<Option<Hop>>,
        Signal<bool>,
        Signal<Option<Hop>>,
    );
    let made: Rc<std::cell::Cell<Option<Made>>> = Rc::default();
    let kept = Rc::clone(&made);
    let text = text.to_owned();
    let app = AppConfig::new(move || {
        let (kept, text) = (Rc::clone(&kept), text.clone());
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Percent(100.0),
                height: Dimension::Percent(100.0),
                ..LayoutStyle::default()
            });
            let first_config = signal(first_config);
            let first_buffer = signal(if first_config.get_untracked().kind.holds_secret(false) {
                let mut secret = EditBuffer::new_secret();
                secret.insert(&text);
                secret
            } else {
                EditBuffer::new(&text)
            });
            let first = field(cx, 0.0, first_buffer, first_config);
            let second_config = signal(config(InputKind::Text));
            let second = field(cx, 60.0, signal(EditBuffer::new("other")), second_config);
            cx.set_edit_filter(second.id, EditFilter::new().with_accept(|c| c != 'x'));
            cx.set_children(root, &[first.id, second.id]);
            let focus = cx.env().focus;
            let hop = signal(None::<Hop>);
            effect(move || {
                if let Some(when) = hop.get()
                    && second.buffer.with(when)
                {
                    focus.set(Some(first.id));
                }
            });
            let comes_back = signal(false);
            effect(move || {
                if comes_back.get() && focus.get() == Some(first.id) {
                    focus.set(Some(second.id));
                }
            });
            let hides = signal(None::<Hop>);
            effect(move || {
                if let Some(when) = hides.get()
                    && second.buffer.with(when)
                {
                    second_config.set(config(InputKind::Secret { revealed: false }));
                }
            });
            kept.set(Some((
                first,
                second,
                first_config,
                focus,
                hop,
                comes_back,
                hides,
            )));
            root
        }
    });
    let fixture = fixture_with(fonts(), app, FIELD_KEYS, WindowsInput::new());
    let (first, second, first_config, focus, hop, comes_back, hides) =
        made.get().expect("the root was built");
    Typist {
        fixture,
        first,
        second,
        first_config,
        focus,
        hop,
        comes_back,
        hides,
        now_ns: T,
    }
}

impl Typist {
    /// The app's own code, and what the driver does after a call into it.
    fn app(&mut self, f: impl FnOnce()) {
        self.fixture.driver.core.app_mut().update(f);
        self.now_ns += FRAME_NS;
        let _ = self.fixture.driver.input(false, self.now_ns);
    }

    /// Gives the focus to the first field, and draws, so it is laid out.
    fn focus_first(&mut self) {
        let (focus, id) = (self.focus, self.first.id);
        self.app(|| focus.set(Some(id)));
        self.draw();
    }

    fn focus_second(&mut self) {
        let (focus, id) = (self.focus, self.second.id);
        self.app(|| focus.set(Some(id)));
        self.draw();
    }

    /// Takes the focus from the fields.
    fn blur(&mut self) {
        let focus = self.focus;
        self.app(|| focus.set(None));
    }

    /// One frame.
    fn draw(&mut self) {
        self.now_ns += FRAME_NS;
        let _ = self.fixture.driver.tick(self.now_ns);
    }

    /// The first field's config becomes `config`.
    fn set_first_config(&mut self, config: InputConfig) {
        let first_config = self.first_config;
        self.app(|| first_config.set(config));
    }

    /// The first field's text becomes `text`, as the app's own code sets it.
    fn set_first(&mut self, text: &str) {
        let buffer = self.first.buffer;
        let text = text.to_owned();
        self.app(move || buffer.update(|b| b.set_text(&text)));
    }

    /// The first field's text.
    fn first_text(&mut self) -> String {
        let buffer = self.first.buffer;
        let app = self.fixture.driver.core.app_mut();
        app.update(|| buffer.with(|b| b.text().to_owned()))
    }

    /// The second field's text.
    fn second_text(&mut self) -> String {
        let buffer = self.second.buffer;
        let app = self.fixture.driver.core.app_mut();
        app.update(|| buffer.with(|b| b.text().to_owned()))
    }

    /// One method of the store, as the window's state runs it.
    fn call<R>(&mut self, body: impl FnOnce(&mut HostCore, &mut TextStore) -> (R, bool)) -> R {
        let mut body = Some(body);
        let mut result = None;
        self.now_ns += FRAME_NS;
        let _ = self.fixture.driver.store_call(
            &mut |core, store| match body.take() {
                Some(body) => {
                    let (value, wanted) = body(core, store);
                    result = Some(value);
                    wanted
                }
                None => false,
            },
            self.now_ns,
        );
        result.expect("the body ran")
    }

    /// `body` inside a lock of `flags`, granted as `RequestLock` grants it, then released.
    fn locked<R>(&mut self, flags: u32, body: impl FnOnce(&mut Typist) -> R) -> R {
        let granted = self.store().locks.request(flags);
        assert!(matches!(granted, LockAnswer::Granted(_)), "{granted:?}");
        let result = body(self);
        assert_eq!(self.store().locks.release(), None);
        result
    }

    /// The store's bookkeeping.
    fn store(&mut self) -> &mut TextStore {
        &mut self.fixture.driver.shell_input.store
    }

    /// The work for the window, taken.
    fn work(&mut self) -> TextWork {
        self.fixture.driver.text_work(false)
    }

    /// The focus the window's work moves to, taken; `None` when it does not move.
    fn focus_work(&mut self) -> Option<(TsfFocus, bool)> {
        self.work().focus.map(|change| (change.focus, change.fresh))
    }
}
