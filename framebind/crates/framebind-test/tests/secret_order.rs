//! A plain buffer in a secret field turns secret before the keyboard, a key or a cut changes
//! its text, never after: only a secret buffer wipes the bytes an edit replaces, so an edit
//! on a plain buffer frees the old text unwiped. The spy allocator is this binary's global
//! allocator, so it is its own test binary; `watch` counts the blocks freed holding the text.
//!
//! The app writes after the last flush through a closure it hands the core (a field's config,
//! an element's enabled value), which the core calls just before it edits, or at the end of a
//! flush: the write lands with no flush between it and the edit, as a write from other code
//! does.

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

/// The text the buffer holds. A `'static` literal: the heap copies of it are the buffer's.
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
    /// A plain buffer for the field, written when the core reads the field's config.
    buffer: Cell<Option<EditBuffer>>,
    /// A kind for the field, written when the core reads the field's enabled value.
    kind: Cell<Option<InputKind>>,
    /// How many times an effect that reads the buffer has run: a write the core makes to the
    /// buffer wakes it, and it runs at the next flush.
    buffer_effect_runs: Cell<u32>,
}

struct Field {
    app: TestApp,
    buffer: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
    /// Written to make the field's enabled value read again.
    tick: Signal<u32>,
    id: ElementId,
    planted: Rc<Planted>,
}

/// One text field holding a plain buffer of `MARKER` (the caret at its end), of `kind`.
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
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(move || {
                        if let Some(plain) = for_config.buffer.take() {
                            buffer.set(plain);
                        }
                        InputConfig::new(kind.get(), EnterAction::Done, false, Capitalize::None)
                    }),
                    on_action: None,
                    on_menu: None,
                },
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
    /// Focuses the field, which starts the keyboard for it.
    fn focus(&mut self) {
        let (focus, id) = (self.focus, self.id);
        self.app.update(|| focus.set(Some(id)));
        assert!(matches!(
            self.app.app_mut().take_requests()[..],
            [PlatformRequest::StartInput { .. }]
        ));
    }

    /// The text the buffer holds now.
    fn text(&mut self) -> String {
        let buffer = self.buffer;
        self.app
            .update(move || buffer.with(|b| b.text().to_owned()))
    }

    /// The next time the core reads the field's config, the app has written a plain buffer of
    /// `MARKER` into the field (as it does when it sets a fresh value after the last flush).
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

/// A cut of a plain field's whole text, waiting for the platform's confirmation: its serial.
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
    // Between the cut and its confirmation the field's kind became secret, with no flush after
    // the change: the flush's last step reads the field's enabled value, which writes the kind.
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
