//! The heap operations of the keyboard's queries on a focused field. A rectangle and an offset make
//! none, and a range of text costs only the text it returns.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Capitalize, Dimension, EditBuffer, EditColors, ElementId, EnterAction, ImeText,
    InputConfig, InputKind, LayoutStyle, PlatformRequest, Rgba, Signal, TextInputConfig, TextStyle,
    signal,
};
use framebind_test::TestApp;
use framebind_test::heap::{CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const INK: Rgba = Rgba(20, 20, 20, 255);
const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const REVEALED: InputKind = InputKind::Secret { revealed: true };

/// The focus signal and the field.
type Built = (Signal<Option<ElementId>>, ElementId);

/// One focused field of `kind` that holds `text`.
fn focused_field(kind: InputKind, text: &str) -> TestApp {
    let text = text.to_owned();
    let made: Rc<Cell<Option<Built>>> = Rc::default();
    let out = Rc::clone(&made);
    let mut app = TestApp::new(move || {
        let buffer = signal(if matches!(kind, InputKind::Secret { .. }) {
            let mut secret = EditBuffer::new_secret();
            secret.insert(&text);
            secret
        } else {
            EditBuffer::new(&text)
        });
        move |cx: &mut BuildCx| {
            let field = cx.text(String::new, || (TextStyle::new(16.0), INK));
            cx.bind_layout(field, || LayoutStyle {
                width: Dimension::Dp(300.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            let editable = cx.editable(
                field,
                buffer,
                move || matches!(kind, InputKind::Secret { revealed: false }),
                || true,
                || EditColors::new(INK, INK, INK),
            );
            cx.text_input(
                field,
                TextInputConfig::new(editable, buffer, move || {
                    InputConfig::new(kind, EnterAction::Done, false, Capitalize::None)
                }),
            );
            out.set(Some((cx.env().focus, field)));
            let root = cx.element();
            cx.set_children(root, &[field]);
            root
        }
    });
    let (focus, field) = made.get().expect("built");
    app.update(|| focus.set(Some(field)));
    assert!(matches!(
        app.app_mut().take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
    app.settle();
    app
}

const SAMPLE: &str = "A line of text that is long enough to matter";

#[test]
fn queries_allocate_nothing() {
    for kind in [InputKind::Text, REVEALED, HIDDEN] {
        let app = focused_field(kind, SAMPLE);
        // The first call may set up something that the runtime keeps.
        app.app().ime_rect(0, 3);
        app.app().ime_offset_at(40.0, 20.0);
        let (rect, ops) = count(|| app.app().ime_rect(2, 9));
        assert!(rect.is_some());
        assert_eq!(ops, 0, "ime_rect of {kind:?}");
        let (caret, ops) = count(|| app.app().ime_rect(5, 5));
        assert!(caret.is_some());
        assert_eq!(ops, 0, "ime_rect of a caret of {kind:?}");
        let (offset, ops) = count(|| app.app().ime_offset_at(60.0, 20.0));
        assert!(offset.is_some());
        assert_eq!(ops, 0, "ime_offset_at of {kind:?}");
    }
}

fn query_ops(kind: InputKind, query: ImeText) -> u64 {
    let app = focused_field(kind, SAMPLE);
    app.app().ime_text(query);
    let (answer, ops) = count(|| app.app().ime_text(query));
    assert!(answer.is_some_and(|text| !text.is_empty()));
    ops
}

/// A plain range is one block for its text. A secret one builds its bullets twice and wipes the
/// first copy.
const PLAIN_RANGE_OPS: u64 = 1;
const SECRET_RANGE_OPS: u64 = 7;

#[test]
fn ime_text_range_counts_its_heap() {
    let range = ImeText::Range { start: 0, end: 12 };
    assert_eq!(query_ops(InputKind::Text, range), PLAIN_RANGE_OPS);
    assert_eq!(query_ops(REVEALED, range), SECRET_RANGE_OPS);
    assert_eq!(query_ops(HIDDEN, range), SECRET_RANGE_OPS);
    // A range costs as much as the text before the caret.
    for kind in [InputKind::Text, REVEALED, HIDDEN] {
        assert_eq!(
            query_ops(kind, ImeText::Before(12)),
            query_ops(kind, range),
            "{kind:?}"
        );
    }
}
