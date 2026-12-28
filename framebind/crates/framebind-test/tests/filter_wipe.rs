//! A secret field's edit filter leaves no copy of the text it removes. The filter edits the
//! keyboard's text in place, so the removed characters stay in the block past the text's end until
//! its whole capacity is wiped. A filtered paste makes a copy, which must be wiped too.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Capitalize, Dimension, EditBuffer, EditColors, EditFilter, ElementId, EnterAction,
    ImeEdit, InputConfig, InputKind, LayoutStyle, PlatformRequest, Rgba, Signal, TextInputConfig,
    TextStyle, signal,
};
use framebind_test::TestApp;
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// Letters that a digits-only filter refuses.
const MARKER: &str = "hunter-marker-word";

const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const INK: Rgba = Rgba(20, 20, 20, 255);

struct Field {
    app: TestApp,
    buffer: Signal<EditBuffer>,
}

/// One focused field of `kind` over an empty buffer, with `filter`.
fn field(kind: InputKind, filter: impl FnOnce() -> EditFilter + 'static) -> Field {
    let out: Rc<Cell<Option<Built>>> = Rc::default();
    let given = Rc::clone(&out);
    let mut app = TestApp::new(move || {
        let start = if kind.holds_secret(false) {
            EditBuffer::new_secret()
        } else {
            EditBuffer::new("")
        };
        let buffer = signal(start);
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
                move || kind == HIDDEN,
                || true,
                || EditColors::new(INK, INK, INK),
            );
            cx.text_input(
                text,
                TextInputConfig::new(editable, buffer, move || {
                    InputConfig::new(kind, EnterAction::Done, false, Capitalize::None)
                }),
            );
            cx.set_edit_filter(text, filter());
            given.set(Some((buffer, cx.env().focus, text)));
            let root = cx.element();
            cx.set_children(root, &[text]);
            root
        }
    });
    let (buffer, focus, id) = out.get().expect("built");
    app.update(|| focus.set(Some(id)));
    assert!(matches!(
        app.app_mut().take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
    Field { app, buffer }
}

/// The buffer, the focus signal and the field.
type Built = (Signal<EditBuffer>, Signal<Option<ElementId>>, ElementId);

fn digits() -> EditFilter {
    EditFilter::new().with_accept(|c| c.is_ascii_digit())
}

/// Commits "1234" and [`MARKER`]. Returns the field's text and the blocks freed with the marker in
/// them.
fn commit_watched(f: &mut Field) -> (String, u32) {
    let edit = ImeEdit::Commit {
        text: format!("1234{MARKER}"),
        cursor: 1,
    };
    let (ran, freed) = watch(MARKER, || f.app.app_mut().ime_edit(edit));
    assert!(ran);
    let buffer = f.buffer;
    let text = f.app.update(move || buffer.with(|b| b.text().to_owned()));
    (text, freed)
}

#[test]
fn a_secret_commit_leaves_no_refused_text() {
    let mut f = field(HIDDEN, digits);
    let (text, freed) = commit_watched(&mut f);
    assert_eq!(text, "1234");
    assert_eq!(freed, 0, "the refused letters were freed unwiped");
}

#[test]
fn a_secret_commit_leaves_no_cut_text() {
    // The filter takes every character, and the limit cuts the marker off.
    let mut f = field(HIDDEN, || EditFilter::new().with_max_chars(4));
    let (text, freed) = commit_watched(&mut f);
    assert_eq!(text, "1234");
    assert_eq!(freed, 0, "the cut end was freed unwiped");
}

#[test]
fn a_plain_commit_frees_its_text_unwiped() {
    // The control: the watch sees what a plain field frees.
    let mut f = field(InputKind::Text, digits);
    let (text, freed) = commit_watched(&mut f);
    assert_eq!(text, "1234");
    assert!(freed > 0, "the watch sees a block freed holding the marker");
}

#[test]
fn a_filtered_paste_copy_is_wiped() {
    // The filter refuses the "!", so the paste is copied without it.
    let mut f = field(HIDDEN, || EditFilter::new().with_accept(|c| c != '!'));
    let pasted = format!("!{MARKER}");
    let (ran, freed) = watch(MARKER, || f.app.app_mut().paste(&pasted));
    assert!(ran);
    assert_eq!(freed, 0, "the filtered copy was freed unwiped");
    let buffer = f.buffer;
    let text = f.app.update(move || buffer.with(|b| b.text().to_owned()));
    assert_eq!(text, MARKER);
}
