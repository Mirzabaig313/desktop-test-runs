//! A password that autofill puts in leaves no unwiped copy. The text a host hands over is the
//! host's to wipe, so it is a `'static` literal here.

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
/// The marker behind a character that the filters below refuse.
const REFUSED: &str = "!hunter-marker-word";

const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const INK: Rgba = Rgba(20, 20, 20, 255);

struct Field {
    app: TestApp,
    buffer: Signal<EditBuffer>,
    id: AutofillId,
}

/// One unfocused field of `kind` over `start`, with an autofill hint and `filter`.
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
    /// Fills in `text`, draws two frames and drops the app. Returns whether the text went in, and
    /// the blocks freed with the marker in them.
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

/// The app made the buffer plain. The fill must turn it secret before the text goes in.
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

/// The filter copies the text without the refused character, then the limit drops it all.
#[test]
fn a_refused_fill_leaves_none() {
    let filter = EditFilter::new()
        .with_accept(|c| c != '!')
        .with_max_chars(0);
    let f = field(HIDDEN, EditBuffer::new_secret(), filter);
    assert_eq!(f.fill_watched(REFUSED), (false, 0));
}

/// The filter refuses the first character, so the rest is copied, and panics near the end.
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

/// The control: the watch sees what a plain field frees.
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
