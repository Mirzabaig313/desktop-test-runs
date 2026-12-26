//! The heap cost of autofill: a host lists the fields after every call while a form is open, so a
//! list allocates nothing once its buffer has room, with a modal element shown too. The counting
//! allocator is this binary's global allocator.

use framebind_core::{
    AutofillField, AutofillHint, BuildCx, Capitalize, Dimension, EditBuffer, EditColors, ElementId,
    EnterAction, InputConfig, InputKind, LayoutStyle, Rgba, Semantics, TextInputConfig, TextStyle,
    signal,
};
use framebind_test::TestApp;
use framebind_test::heap::{CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const INK: Rgba = Rgba(20, 20, 20, 255);

fn field(cx: &mut BuildCx, hint: Option<AutofillHint>) -> ElementId {
    let buffer = signal(EditBuffer::new(""));
    let text = cx.text(String::new, || (TextStyle::new(16.0), INK));
    cx.bind_layout(text, || LayoutStyle {
        width: Dimension::Dp(300.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    });
    let colors = || EditColors::new(INK, INK, INK);
    let editable = cx.editable(text, buffer, || false, || true, colors);
    let config = move || {
        let mut config =
            InputConfig::new(InputKind::Text, EnterAction::Done, false, Capitalize::None);
        config.autofill = hint;
        config
    };
    cx.text_input(text, TextInputConfig::new(editable, buffer, config));
    text
}

/// Three fields in a box, the box a modal element or not.
fn form(modal: bool) -> TestApp {
    TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let boxed = cx.element();
            let fields = [
                field(cx, Some(AutofillHint::Username)),
                field(cx, None),
                field(cx, Some(AutofillHint::City)),
            ];
            cx.set_children(boxed, &fields);
            cx.bind_semantics(boxed, move || Semantics {
                modal,
                ..Semantics::default()
            });
            cx.set_children(root, &[boxed]);
            root
        }
    })
}

#[test]
fn a_list_allocates_nothing_with_room() {
    for modal in [false, true] {
        let mut app = form(modal);
        let mut fields: Vec<AutofillField> = Vec::new();
        app.app_mut().autofill_fields(&mut fields);
        assert_eq!(fields.len(), 2);
        let ((), ops) = count(|| {
            for _ in 0..10 {
                app.app_mut().autofill_fields(&mut fields);
            }
        });
        assert_eq!(ops, 0, "modal: {modal}");
        assert_eq!(fields.len(), 2);
    }
}
