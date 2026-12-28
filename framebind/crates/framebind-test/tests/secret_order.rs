//! A plain buffer in a secret field turns secret before an edit changes its text. Only a secret
//! buffer wipes the bytes that an edit replaces.
//!
//! To write after the last flush, the app here writes inside closures that the core calls just
//! before an edit or at the end of a flush: the field's config and its enabled value.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Capitalize, Dimension, EditBuffer, EditColors, ElementId, EnterAction, ImeEdit,
    InputConfig, InputKind, Key, KeyEvent, LayoutStyle, Modifiers, PlatformRequest, Rgba, Signal,
    TextInputConfig, TextStyle, clipboard_cut, effect, memo, signal,
};
use framebind_test::TestApp;
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// A `'static` literal, so the only heap copies are the buffer's.
const MARKER: &str = "hunter2-marker-4242";

const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const INK: Rgba = Rgba(20, 20, 20, 255);
const NO_MODS: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// What the app writes between the last flush and the next call into the core.
#[derive(Default)]
struct Planted {
    /// Written when the core reads the field's config.
    buffer: Cell<Option<EditBuffer>>,
    /// Written when the core reads the field's enabled value.
    kind: Cell<Option<InputKind>>,
    /// The runs of an effect that reads the buffer.
    buffer_effect_runs: Cell<u32>,
}

struct Field {
    app: TestApp,
    buffer: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
    /// A write makes the core read the field's enabled value again.
    tick: Signal<u32>,
    id: ElementId,
    planted: Rc<Planted>,
}

/// A text field of `kind` over a plain buffer that holds [`MARKER`].
fn field(kind: InputKind) -> Field {
    let out = Rc::new(Cell::new(None));
    let given = Rc::clone(&out);
    let planted: Rc<Planted> = Rc::default();
    let seen = Rc::clone(&planted);
    let app = TestApp::new(move || {
        let buffer = signal(EditBuffer::new(MARKER));
        let kind = signal(kind);
        let tick = signal(0_u32);
        move |cx: &mut BuildCx| {
            let text = cx.text(String::new, || (TextStyle::new(16.0), INK));
            cx.bind_layout(text, || LayoutStyle {
                width: Dimension::Dp(300.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            let editable = cx.editable(
                text,
                buffer,
                move || matches!(kind.get(), InputKind::Secret { revealed: false }),
                || true,
                || EditColors::new(INK, INK, INK),
            );
            let (for_config, for_enabled, for_effect) =
                (Rc::clone(&seen), Rc::clone(&seen), Rc::clone(&seen));
            effect(move || {
                buffer.with(|_| ());
                for_effect
                    .buffer_effect_runs
                    .set(for_effect.buffer_effect_runs.get() + 1);
            });
            cx.bind_enabled(
                text,
                memo(move || {
                    tick.get();
                    if let Some(k) = for_enabled.kind.take() {
                        kind.set(k);
                    }
                    true
                }),
            );
            cx.text_input(
                text,
                TextInputConfig::new(editable, buffer, move || {
                    if let Some(plain) = for_config.buffer.take() {
                        buffer.set(plain);
                    }
                    InputConfig::new(kind.get(), EnterAction::Done, false, Capitalize::None)
                }),
            );
            given.set(Some((buffer, cx.env().focus, tick, text)));
            let root = cx.element();
            cx.set_children(root, &[text]);
            root
        }
    });
    let (buffer, focus, tick, id) = out.get().expect("built");
    Field {
        app,
        buffer,
        focus,
        tick,
        id,
        planted,
    }
}

impl Field {
    /// Also starts the keyboard.
    fn focus(&mut self) {
        let (focus, id) = (self.focus, self.id);
        self.app.update(|| focus.set(Some(id)));
        assert!(matches!(
            self.app.app_mut().take_requests()[..],
            [PlatformRequest::StartInput { .. }]
        ));
    }

    fn text(&mut self) -> String {
        let buffer = self.buffer;
        self.app
            .update(move || buffer.with(|b| b.text().to_owned()))
    }

    /// Puts a fresh plain buffer in the field the next time the core reads its config.
    fn plant_a_plain_buffer(&self) {
        self.planted.buffer.set(Some(EditBuffer::new(MARKER)));
    }
}

#[test]
fn a_keyboard_edit_secures_the_buffer_first() {
    let mut f = field(HIDDEN);
    f.focus();
    f.plant_a_plain_buffer();
    let edit = ImeEdit::Commit {
        text: "x".to_owned(),
        cursor: 1,
    };
    let (ran, freed) = watch(MARKER, || f.app.app_mut().ime_edit(edit));
    assert!(ran);
    assert_eq!(freed, 0, "an edit freed a plain copy of the text");
    assert_eq!(f.text(), format!("{MARKER}x"));
}

#[test]
fn a_hardware_key_secures_the_buffer_first() {
    let mut f = field(HIDDEN);
    f.focus();
    f.plant_a_plain_buffer();
    let key = KeyEvent::new(Key::Char('x'), NO_MODS);
    let (ran, freed) = watch(MARKER, || f.app.app_mut().key_event(key));
    assert!(ran);
    assert_eq!(freed, 0, "a key freed a plain copy of the text");
    assert_eq!(f.text(), format!("{MARKER}x"));
}

/// Cuts the whole text of a plain field. Returns the serial that waits for the platform's
/// confirmation.
fn cut_everything(f: &mut Field) -> u64 {
    f.focus();
    let buffer = f.buffer;
    f.app.update(|| {
        buffer.update(EditBuffer::select_all);
        clipboard_cut(buffer);
    });
    let requests = f.app.app_mut().take_requests();
    requests
        .iter()
        .find_map(|r| match r {
            PlatformRequest::Copy { serial, .. } => Some(*serial),
            _ => None,
        })
        .unwrap_or_else(|| panic!("a copy of the cut: {requests:?}"))
}

#[test]
fn a_field_turned_secret_keeps_its_cut_text() {
    let mut f = field(InputKind::Text);
    let serial = cut_everything(&mut f);
    // The field turns secret between the cut and its confirmation, with no flush after the change:
    // the last step of a flush reads the enabled value, which writes the kind.
    f.planted.kind.set(Some(HIDDEN));
    let tick = f.tick;
    f.app.update(|| tick.set(1));
    let runs = f.planted.buffer_effect_runs.get();
    let (cut, freed) = watch(MARKER, || f.app.app_mut().confirm_copy(serial));
    assert!(!cut, "a secret field's text is not cut");
    assert_eq!(freed, 0, "the cut freed an unwiped copy of the text");
    assert!(
        f.planted.buffer_effect_runs.get() > runs,
        "the turn to a secret buffer flushed its effects before the call returned"
    );
    assert_eq!(f.text(), MARKER);
}

#[test]
fn a_confirmed_cut_in_a_plain_field_goes() {
    let mut f = field(InputKind::Text);
    let serial = cut_everything(&mut f);
    let (cut, _) = watch(MARKER, || f.app.app_mut().confirm_copy(serial));
    assert!(cut, "the control: a plain field's text is cut");
    assert_eq!(f.text(), "");
}
