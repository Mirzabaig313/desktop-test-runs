//! The field's reveal reaches its error line (`BuildCx::bind_reveal_below`): a focused field asks
//! its `on_reveal` ancestor to show the line under the box, so the keyboard does not cover it.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{App, BuildCx, EditBuffer, ElementId, Env, Signal, View, signal};

use crate::tests::{Slot, painter, probe};
use crate::{SPACE, column, text_field};

const SCALE: f32 = 2.0;
/// One caption line at font scale 1: 13 dp on an 18 dp line.
const CAPTION_LINE: f32 = 18.0;

/// A column that records the reveals it is asked for, holding one field with `error`.
struct Revealing {
    app: App,
    env: Env,
    message: Signal<Option<&'static str>>,
    field: ElementId,
    asks: Rc<RefCell<Vec<(f32, f32)>>>,
}

/// The env and the message signal, made inside the root's build.
type Made = Rc<RefCell<Option<(Env, Signal<Option<&'static str>>)>>>;

fn revealing(error: Option<&'static str>) -> Revealing {
    let asks: Rc<RefCell<Vec<(f32, f32)>>> = Rc::default();
    let made: Made = Rc::default();
    let field = Slot::default();
    let (a, e, fs) = (asks.clone(), made.clone(), field.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let message = signal(error);
            *e.borrow_mut() = Some((cx.env(), message));
            let buffer = signal(EditBuffer::new("x"));
            let field = text_field(buffer).error(move || message.get().map(str::to_owned));
            let root = column((probe(field.placeholder("Email"), &fs),)).build(cx);
            let a = a.clone();
            cx.on_reveal(root, move |t, b| a.borrow_mut().push((t, b)));
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    let (env, message) = made.borrow().expect("built");
    Revealing {
        app,
        env,
        message,
        field: field.get().expect("built"),
        asks,
    }
}

impl Revealing {
    /// Focuses the field and returns the reveal its frame asks for.
    fn focus(&mut self) -> (f32, f32) {
        let (focus, field) = (self.env.focus, self.field);
        self.app.update(move || focus.set(Some(field)));
        self.app.frame(16_000_000).expect("the focus move draws");
        *self.asks.borrow().last().expect("a reveal was asked for")
    }
}

#[test]
fn a_focused_fields_reveal_reaches_the_bottom_of_its_error_line() {
    let mut r = revealing(Some("Enter an email address"));
    let (_, bottom) = r.focus();
    let field = r.app.layout_of(r.field).expect("alive");
    let line_bottom = field.y + field.h + SPACE.xs + CAPTION_LINE;
    assert!(
        bottom >= line_bottom,
        "the reveal ends at {bottom}, the error line at {line_bottom}"
    );
}

#[test]
fn without_an_error_the_reveal_is_the_caret_plus_its_margin() {
    let mut with = revealing(Some("Enter an email address"));
    let mut without = revealing(None);
    let (top, bottom) = without.focus();
    let (t, b) = with.focus();
    assert_eq!(t, top, "the same caret");
    assert_eq!(
        b,
        bottom + SPACE.xs + CAPTION_LINE,
        "only the error line's room is added"
    );
}

/// The usual order: the field has the focus (and the keyboard) when its error appears. The
/// field asks for its reveal again, so the new line is shown too.
#[test]
fn an_error_that_appears_under_a_focused_field_is_revealed() {
    let mut r = revealing(None);
    let (_, before) = r.focus();
    let asked = r.asks.borrow().len();
    let message = r.message;
    r.app
        .update(move || message.set(Some("Enter an email address")));
    r.app.frame(32_000_000).expect("the error draws");
    r.app.frame(48_000_000);
    let asks = r.asks.borrow();
    assert!(asks.len() > asked, "asked again once the line appeared");
    let (_, after) = *asks.last().expect("an ask");
    assert_eq!(
        after,
        before + SPACE.xs + CAPTION_LINE,
        "the line's room is in it"
    );
}
