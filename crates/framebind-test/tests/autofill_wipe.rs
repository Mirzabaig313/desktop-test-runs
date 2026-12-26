//! A filled password leaves no copy behind: not when it goes in, not when the field refuses it, not
//! when the field's edit filter changes it or panics, and not when the next fill replaces it. The
//! spy allocator is this binary's global allocator, so it is its own test binary; `watch` counts the
//! blocks freed holding the text. The text a host hands over is the host's to wipe, so it is a
//! `'static` literal here.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use framebind_core::{
    AutofillHint, AutofillId, BuildCx, Capitalize, Dimension, EditBuffer, EditColors, EditFilter,
    ElementId, EnterAction, InputConfig, InputKind, LayoutStyle, Rgba, Signal, TextInputConfig,
    TextStyle, signal,
};
use framebind_test::TestApp;
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const MARKER: &str = "hunter-marker-word";
/// The marker with a character the filters below refuse in front.
const REFUSED: &str = "!hunter-marker-word";

const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const INK: Rgba = Rgba(20, 20, 20, 255);

struct Field {
    app: TestApp,
    buffer: Signal<EditBuffer>,
    id: AutofillId,
}

/// One hinted field of `kind` over `start`, with `filter`, not focused.
fn field(kind: InputKind, start: EditBuffer, filter: EditFilter) -> Field {
    let out: Rc<Cell<Option<Signal<EditBuffer>>>> = Rc::default();
    let given = Rc::clone(&out);
    let mut app = TestApp::new(move || {
        let buffer = signal(start);
        given.set(Some(buffer));
        move |cx: &mut BuildCx| -> ElementId {
            let text = cx.text(String::new, || (TextStyle::new(16.0), INK));
            cx.bind_layout(text, || LayoutStyle {
                width: Dimension::Dp(300.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            let colors = || EditColors::new(INK, INK, INK);
            let editable = cx.editable(text, buffer, move || kind == HIDDEN, || true, colors);
            let hint = match kind.holds_secret(false) {
                true => AutofillHint::Password,
                false => AutofillHint::Username,
            };
            let config = move || {
                InputConfig::new(kind, EnterAction::Done, false, Capitalize::None)
                    .with_autofill(hint)
            };
            cx.text_input(text, TextInputConfig::new(editable, buffer, config));
            cx.set_edit_filter(text, filter);
            let root = cx.element();
            cx.set_children(root, &[text]);
            root
        }
    });
    let mut fields = Vec::new();
    app.app_mut().autofill_fields(&mut fields);
    assert_eq!(fields.len(), 1);
    Field {
        app,
        buffer: out.get().expect("built"),
        id: fields[0].id,
    }
}

impl Field {
    /// Fills `text`, draws two frames, then lets the app and all it holds go, while watching for
    /// the marker. Whether the text went in and the blocks freed holding it.
    fn fill_watched(mut self, text: &'static str) -> (bool, u32) {
        let id = self.id;
        watch(MARKER, move || {
            let filled = self.app.app_mut().autofill(id, text);
            self.app.frames(2);
            drop(self);
            filled
        })
    }
}

#[test]
fn a_filled_secret_is_never_freed_unwiped() {
    let f = field(HIDDEN, EditBuffer::new_secret(), EditFilter::new());
    assert_eq!(f.fill_watched(MARKER), (true, 0));
}

/// The app made the buffer plain; the fill turns it secret before the text goes in.
#[test]
fn a_fill_over_a_plain_buffer_leaves_none() {
    let f = field(HIDDEN, EditBuffer::new(""), EditFilter::new());
    assert_eq!(f.fill_watched(MARKER), (true, 0));
}

#[test]
fn a_filtered_fill_leaves_none() {
    let filter = EditFilter::new().with_accept(|c| c != '!');
    let f = field(HIDDEN, EditBuffer::new_secret(), filter);
    assert_eq!(f.fill_watched(REFUSED), (true, 0));
}

/// The filter copies the text without the refused character, then the limit leaves nothing of it.
#[test]
fn a_refused_fill_leaves_none() {
    let filter = EditFilter::new()
        .with_accept(|c| c != '!')
        .with_max_chars(0);
    let f = field(HIDDEN, EditBuffer::new_secret(), filter);
    assert_eq!(f.fill_watched(REFUSED), (false, 0));
}

/// The filter refuses the first character, so the app copies the rest, and panics at its end.
#[test]
fn a_filters_panic_leaves_none() {
    let seen = Cell::new(0);
    let filter = EditFilter::new().with_accept(move |c| {
        seen.set(seen.get() + 1);
        assert!(seen.get() < REFUSED.len(), "the filter's own panic");
        c != '!'
    });
    let mut f = field(HIDDEN, EditBuffer::new_secret(), filter);
    let id = f.id;
    let (ran, freed) = watch(MARKER.split_at(12).0, || {
        catch_unwind(AssertUnwindSafe(|| f.app.app_mut().autofill(id, REFUSED)))
    });
    assert!(ran.is_err());
    assert_eq!(freed, 0, "the half-made copy was freed unwiped");
    let buffer = f.buffer;
    assert!(f.app.update(move || buffer.with(|b| b.text().is_empty())));
}

/// The next fill wipes the text it replaces.
#[test]
fn a_replaced_fill_leaves_none() {
    let mut f = field(HIDDEN, EditBuffer::new_secret(), EditFilter::new());
    let id = f.id;
    let ((), freed) = watch(MARKER, || {
        assert!(f.app.app_mut().autofill(id, MARKER));
        assert!(
            f.app
                .app_mut()
                .autofill(id, "a longer text than the one before it")
        );
        f.app.frames(2);
    });
    assert_eq!(freed, 0);
}

/// The control: a plain field frees what it replaces, and the watch sees it.
#[test]
fn a_plain_field_frees_its_text_unwiped() {
    let mut f = field(InputKind::Text, EditBuffer::new(""), EditFilter::new());
    let id = f.id;
    let ((), freed) = watch(MARKER, || {
        assert!(f.app.app_mut().autofill(id, MARKER));
        assert!(
            f.app
                .app_mut()
                .autofill(id, "a longer text than the one before it")
        );
    });
    assert!(freed > 0);
}
