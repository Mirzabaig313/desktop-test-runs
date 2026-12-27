//! A text that replaces a range of the field: one batch, and all of it in the field it began in,
//! wherever the app moves the focus meanwhile.

use super::*;
use framebind_core::{
    Capitalize, EditColors, EnterAction, ImeEdit, InputConfig, InputKind, PlatformRequest, Rgba,
    TextInputConfig, effect,
};
use framebind_text::{EditBuffer, TextStyle};

const INK: Rgba = Rgba(20, 20, 20, 255);

/// When the app moves its focus from the first field to the second, from the first's buffer.
type Hop = fn(&EditBuffer) -> bool;

/// The two fields' buffers and what moves the focus.
#[derive(Clone, Copy)]
struct Parts {
    first: Signal<EditBuffer>,
    secret: Signal<EditBuffer>,
    hop: Signal<Option<Hop>>,
}

fn field(cx: &mut BuildCx, buffer: Signal<EditBuffer>) -> ElementId {
    let id = cx.text(String::new, || (TextStyle::new(16.0), INK));
    let colors = || EditColors::new(INK, INK, INK);
    let editable = cx.editable(id, buffer, || false, || true, colors);
    let config = InputConfig::new(InputKind::Text, EnterAction::Done, false, Capitalize::None);
    cx.text_input(id, TextInputConfig::new(editable, buffer, move || config));
    id
}

/// A host with a plain field holding "other", which has the focus, and a secret one holding
/// "hunter2".
fn two_fields() -> (HostCore, Parts) {
    let parts: Rc<Cell<Option<Parts>>> = Rc::default();
    let kept = Rc::clone(&parts);
    let mut core = attached_core_of(AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let first = signal(EditBuffer::new("other"));
            let mut secret = EditBuffer::new_secret();
            secret.insert("hunter2");
            let secret = signal(secret);
            let ids = [field(cx, first), field(cx, secret)];
            cx.set_children(root, &ids);
            let focus = cx.env().focus;
            focus.set(Some(ids[0]));
            let hop = signal(None::<Hop>);
            effect(move || {
                if hop.get().is_some_and(|when| first.with(when)) {
                    focus.set(Some(ids[1]));
                }
            });
            kept.set(Some(Parts { first, secret, hop }));
            root
        }
    }));
    core.frame(FRAME_NS, &mut NoAccessibility);
    (core, parts.get().expect("the root was built"))
}

/// A field's text, its selection and its composing range.
type State = (String, (usize, usize), Option<(usize, usize)>);

fn state(core: &mut HostCore, buffer: Signal<EditBuffer>) -> State {
    core.app.update(|| {
        buffer.with(|b| {
            (
                b.text().to_owned(),
                b.selection_utf16(),
                b.composing_utf16(),
            )
        })
    })
}

fn commit(text: &str) -> ImeEdit {
    ImeEdit::Commit {
        text: text.to_owned(),
        cursor: 1,
    }
}

fn compose(text: &str) -> ImeEdit {
    ImeEdit::Compose {
        text: text.to_owned(),
        cursor: 1,
    }
}

#[test]
fn a_text_replaces_the_range() {
    let (mut core, parts) = two_fields();
    assert!(core.ime_replace(Some((1, 3)), commit("XYZ"), None));
    let field = state(&mut core, parts.first);
    assert_eq!(field, ("oXYZer".to_owned(), (4, 4), None));
    assert!(core.ime_replace(None, commit("!"), None), "at the caret");
    assert_eq!(state(&mut core, parts.first).0, "oXYZ!er");
}

#[test]
fn a_composition_keeps_its_text_unless_it_is_the_range() {
    let (mut core, parts) = two_fields();
    assert!(core.ime_replace(None, compose("ka"), None));
    let field = state(&mut core, parts.first);
    assert_eq!(field, ("otherka".to_owned(), (7, 7), Some((5, 7))));
    // The range is the composition: it is replaced, with a part of the new one selected.
    assert!(core.ime_replace(Some((5, 7)), compose("kana"), Some((1, 3))));
    let field = state(&mut core, parts.first);
    assert_eq!(field, ("otherkana".to_owned(), (6, 8), Some((5, 9))));
    // Another range: the composition ends and stays.
    assert!(core.ime_replace(Some((0, 1)), commit("O"), None));
    let field = state(&mut core, parts.first);
    assert_eq!(field, ("Otherkana".to_owned(), (1, 1), None));
}

#[test]
fn a_replacement_stops_where_the_app_moves_the_focus() {
    let untouched = ("hunter2".to_owned(), (7, 7), None);
    // The selection of the range moves the focus, before the text is in.
    for edit in [commit("k"), compose("k")] {
        let (mut core, parts) = two_fields();
        core.app
            .update(|| parts.hop.set(Some(|b| b.selection_utf16().0 == 0)));
        core.ime_replace(Some((0, 1)), edit, Some((0, 1)));
        assert_eq!(state(&mut core, parts.secret), untouched);
        assert_eq!(state(&mut core, parts.first).0, "other", "nothing went in");
    }
    // The text itself moves it: what follows is not for the secret.
    let (mut core, parts) = two_fields();
    core.app
        .update(|| parts.hop.set(Some(|b| b.text().len() > 5)));
    core.ime_replace(None, compose("ka"), Some((0, 1)));
    assert_eq!(state(&mut core, parts.secret), untouched);
    assert_eq!(state(&mut core, parts.first).0, "otherka");
}

#[test]
fn a_panic_in_the_middle_leaves_no_batch_open() {
    let (mut core, parts) = two_fields();
    let hop = parts.hop;
    core.app.update(|| {
        hop.set(Some(|b| {
            assert!(b.selection_utf16().0 != 0, "in the app");
            false
        }));
    });
    // The selection of the range runs the app's code, which panics.
    let ran = catch_unwind(AssertUnwindSafe(|| {
        core.ime_replace(Some((0, 1)), commit("k"), None)
    }));
    assert!(ran.is_err(), "the app's panic is told on");
    core.app.update(|| hop.set(None));
    assert_eq!(state(&mut core, parts.first).0, "other", "nothing went in");
    while core.next_request().is_some() {}
    // The host goes on: an edit is reported at once, which an open batch would hold back.
    assert!(core.ime_edit(commit("!")));
    let told = std::iter::from_fn(|| core.next_request())
        .any(|(request, _)| matches!(request, PlatformRequest::SelectionChanged(_)));
    assert!(told, "no batch is open");
}
