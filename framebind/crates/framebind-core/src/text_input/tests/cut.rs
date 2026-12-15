//! A cut's text goes only from the field it was cut in, while that field keeps the focus and
//! stays enabled from the cut to the platform's confirmation ([`App::confirm_copy`]).

use std::cell::Cell;
use std::rc::Rc;

use framebind_layout::{Dimension, LayoutStyle};
use framebind_text::EditBuffer;

use super::{INK, config, painter, style};
use crate::{
    App, BuildCx, EditColors, ElementId, InputKind, PlatformRequest, Semantics, Signal,
    TextInputConfig, clipboard_cut, signal,
};

/// One field and a button, each 300 × 40 dp in a column. The field's semantics follow
/// `disabled`; the button does nothing.
struct Form {
    app: App,
    field: ElementId,
    button: ElementId,
    buffer: Signal<EditBuffer>,
    disabled: Signal<bool>,
    focus: Signal<Option<ElementId>>,
}

fn sized(cx: &mut BuildCx, e: ElementId) {
    cx.bind_layout(e, || LayoutStyle {
        width: Dimension::Dp(300.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    });
}

fn form(text: &str) -> Form {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let text = text.to_owned();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let buffer = signal(EditBuffer::new(&text));
            let disabled = signal(false);
            let field = cx.text(String::new, style);
            sized(cx, field);
            let editable = cx.editable(
                field,
                buffer,
                || false,
                || true,
                || EditColors::new(INK, INK, INK),
            );
            cx.text_input(
                field,
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(|| config(InputKind::Text)),
                    on_action: None,
                    on_menu: None,
                },
            );
            cx.bind_semantics(field, move || Semantics {
                disabled: disabled.get(),
                ..Semantics::default()
            });
            let button = cx.element();
            sized(cx, button);
            cx.on_tap(button, || {});
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                direction: framebind_layout::Direction::Column,
                ..LayoutStyle::default()
            });
            cx.set_children(root, &[field, button]);
            o.set(Some((field, button, buffer, disabled, cx.env().focus)));
            root
        }
    });
    let (field, button, buffer, disabled, focus) = out.get().expect("built");
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    Form {
        app,
        field,
        button,
        buffer,
        disabled,
        focus,
    }
}

impl Form {
    fn focus(&mut self, e: Option<ElementId>) {
        let focus = self.focus;
        self.app.update(move || focus.set(e));
    }

    fn select(&mut self, start: usize, end: usize) {
        let buffer = self.buffer;
        self.app
            .update(move || buffer.update(|b| b.select(start, end)));
    }

    fn set_disabled(&mut self, on: bool) {
        let disabled = self.disabled;
        self.app.update(move || disabled.set(on));
    }

    fn text(&mut self) -> String {
        let buffer = self.buffer;
        self.app
            .update(move || buffer.with(|b| b.text().to_owned()))
    }

    /// Cuts the selection and returns the serial of its copy.
    fn cut(&mut self) -> u64 {
        let buffer = self.buffer;
        self.app.take_requests();
        self.app.update(move || clipboard_cut(buffer));
        let requests = self.app.take_requests();
        requests
            .iter()
            .find_map(|r| match r {
                PlatformRequest::Copy { serial, .. } => Some(*serial),
                _ => None,
            })
            .unwrap_or_else(|| panic!("a copy: {requests:?}"))
    }

    /// The field focused, "hello world" with "hello" selected.
    fn ready(&mut self) {
        let field = self.field;
        self.focus(Some(field));
        self.select(0, 5);
    }
}

#[test]
fn a_cut_confirmed_while_its_field_has_the_focus_deletes() {
    let mut f = form("hello world");
    f.ready();
    let serial = f.cut();
    assert!(f.app.confirm_copy(serial));
    assert_eq!(f.text(), " world");
}

#[test]
fn a_cut_confirmed_on_a_disabled_field_deletes_nothing() {
    let mut f = form("hello world");
    f.ready();
    let serial = f.cut();
    f.set_disabled(true);
    assert_eq!(f.app.update(|| f.focus.get_untracked()), Some(f.field));
    assert!(!f.app.confirm_copy(serial));
    assert_eq!(f.text(), "hello world");
}

#[test]
fn a_cut_whose_field_was_disabled_then_enabled_with_the_same_range_reselected_deletes_nothing() {
    let mut f = form("hello world");
    f.ready();
    let serial = f.cut();
    f.set_disabled(true);
    f.select(5, 5);
    f.set_disabled(false);
    f.select(0, 5);
    // Same text, same selection, focused and enabled again: the user did not cut this time.
    assert!(!f.app.confirm_copy(serial));
    assert_eq!(f.text(), "hello world");
}

#[test]
fn a_cut_whose_field_lost_the_focus_deletes_nothing_even_when_it_is_back() {
    let mut f = form("hello world");
    f.ready();
    let serial = f.cut();
    f.focus(Some(f.button));
    let field = f.field;
    f.focus(Some(field));
    assert_eq!(f.app.update(|| f.focus.get_untracked()), Some(field));
    assert!(!f.app.confirm_copy(serial));
    assert_eq!(f.text(), "hello world");
}

#[test]
fn a_cut_of_a_buffer_whose_field_has_no_focus_deletes_nothing() {
    let mut f = form("hello world");
    f.select(0, 5);
    let serial = f.cut();
    assert!(!f.app.confirm_copy(serial));
    assert_eq!(f.text(), "hello world");
}
