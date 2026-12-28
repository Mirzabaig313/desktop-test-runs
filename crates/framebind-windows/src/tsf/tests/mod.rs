//! The text store over an app with two fields. The tests call it as a text service would. The
//! machine tests in `win32` use the real framework.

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

/// `RequestLock`'s flags, from `textstor.h`.
const TS_LF_SYNC: u32 = 0x1;
const TS_LF_READ: u32 = 0x2;
const TS_LF_READWRITE: u32 = 0x6;

fn config(kind: InputKind) -> InputConfig {
    InputConfig::new(kind, EnterAction::Done, true, Capitalize::None)
}

#[derive(Clone, Copy)]
struct Field {
    id: ElementId,
    buffer: Signal<EditBuffer>,
}

/// Whether the app now moves its focus, from the second field's buffer.
type Hop = fn(&EditBuffer) -> bool;

/// Two fields: a test can change the config of the first, and the second is a plain text field.
struct Typist {
    fixture: Fixture<WindowsInput>,
    first: Field,
    second: Field,
    first_config: Signal<InputConfig>,
    focus: Signal<Option<ElementId>>,
    /// Moves the focus from the second field to the first. Unset at first.
    hop: Signal<Option<Hop>>,
    /// Moves the focus back to the second field right after that.
    comes_back: Signal<bool>,
    /// Makes the second field a secret. Unset at first.
    hides: Signal<Option<Hop>>,
    now_ns: i64,
}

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

/// The first field holds `text`. The second holds "other" and refuses "x". No field has the focus.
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
    /// Runs `f` as the app's own code.
    fn app(&mut self, f: impl FnOnce()) {
        self.fixture.driver.core.app_mut().update(f);
        self.now_ns += FRAME_NS;
        let _ = self.fixture.driver.input(false, self.now_ns);
    }

    /// Also draws a frame, so the field is laid out.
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

    fn blur(&mut self) {
        let focus = self.focus;
        self.app(|| focus.set(None));
    }

    fn draw(&mut self) {
        self.now_ns += FRAME_NS;
        let _ = self.fixture.driver.tick(self.now_ns);
    }

    fn set_first_config(&mut self, config: InputConfig) {
        let first_config = self.first_config;
        self.app(|| first_config.set(config));
    }

    /// Sets the text as the app's own code does.
    fn set_first(&mut self, text: &str) {
        let buffer = self.first.buffer;
        let text = text.to_owned();
        self.app(move || buffer.update(|b| b.set_text(&text)));
    }

    fn first_text(&mut self) -> String {
        let buffer = self.first.buffer;
        let app = self.fixture.driver.core.app_mut();
        app.update(|| buffer.with(|b| b.text().to_owned()))
    }

    fn second_text(&mut self) -> String {
        let buffer = self.second.buffer;
        let app = self.fixture.driver.core.app_mut();
        app.update(|| buffer.with(|b| b.text().to_owned()))
    }

    /// Runs a method of the store.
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

    /// Runs `body` under a lock and releases it.
    fn locked<R>(&mut self, flags: u32, body: impl FnOnce(&mut Typist) -> R) -> R {
        let granted = self.store().locks.request(flags);
        assert!(matches!(granted, LockAnswer::Granted(_)), "{granted:?}");
        let result = body(self);
        assert_eq!(self.store().locks.release(), None);
        result
    }

    fn store(&mut self) -> &mut TextStore {
        &mut self.fixture.driver.shell_input.store
    }

    /// Takes the work for the window.
    fn work(&mut self) -> TextWork {
        self.fixture.driver.text_work(false)
    }

    /// Takes the work and returns its focus change.
    fn focus_work(&mut self) -> Option<(TsfFocus, bool)> {
        self.work().focus.map(|change| (change.focus, change.fresh))
    }
}
