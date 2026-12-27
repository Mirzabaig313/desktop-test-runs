//! A frame that a panic in the app's code takes after its paint: the screen goes on showing the one before
//! it, so `App::shows_secret`, the dirt and the wipe's note are of that one, and the lost one is drawn again.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use super::{FRAME_NS, INK, PAGE, filled, painter, placed};
use crate::{
    App, BuildCx, Capitalize, EditBuffer, EditColors, ElementId, EnterAction, InputConfig,
    InputKind, Signal, TextInputConfig, TextStyle, effect, signal, wipe_sensitive,
};

/// The steps after the paint that run the app's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Late {
    Hover,
    Geometry,
    Reveal,
}

/// What the page's handlers do when they run.
#[derive(Clone, Default)]
struct Does {
    panics: Rc<Cell<Option<Late>>>,
    wipes: Rc<Cell<bool>>,
}

impl Does {
    fn at(&self, step: Late) {
        if step == Late::Hover && self.wipes.get() {
            wipe_sensitive();
        }
        assert!(self.panics.get() != Some(step), "{step:?} fails");
    }
}

/// A sensitive text for as long as `secret`, and below it a field at `top` dp in a box that is asked to
/// reveal it.
struct Page {
    app: App,
    does: Does,
    secret: Signal<bool>,
    top: Signal<f32>,
    focus: Signal<Option<ElementId>>,
    field: ElementId,
}

fn text_field(cx: &mut BuildCx, top: Signal<f32>, does: &Does) -> ElementId {
    let buffer = signal(EditBuffer::new("plum"));
    let field = cx.text(String::new, || (TextStyle::new(16.0), INK));
    cx.bind_layout(field, move || placed(0.0, top.get(), 200.0, 40.0));
    let colors = || EditColors::new(INK, INK, INK);
    let editable = cx.editable(field, buffer, || false, || false, colors);
    let config = || InputConfig::new(InputKind::Text, EnterAction::Done, false, Capitalize::None);
    cx.text_input(field, TextInputConfig::new(editable, buffer, config));
    let (hovers, moves) = (does.clone(), does.clone());
    cx.on_hover_change(field, move |_| hovers.at(Late::Hover));
    let geometry = editable.geometry();
    effect(move || {
        let _ = geometry.get();
        moves.at(Late::Geometry);
    });
    field
}

/// The page after its first frame, with the pointer over the field.
fn page() -> Page {
    let does = Does::default();
    let handlers = does.clone();
    let mut made = None;
    let mut app = App::new(painter(), || {
        let (secret, top) = (signal(true), signal(0.0));
        let hand = &mut made;
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || filled(PAGE));
            let style = move || (TextStyle::new(16.0).with_sensitive(secret.get()), INK);
            let line = cx.text(|| "kumquat".to_owned(), style);
            cx.bind_layout(line, || placed(0.0, 0.0, 200.0, 40.0));
            let holder = cx.element();
            cx.bind_layout(holder, || placed(0.0, 100.0, 300.0, 400.0));
            let field = text_field(cx, top, &handlers);
            cx.set_children(holder, &[field]);
            cx.on_reveal(holder, move |_, _| handlers.at(Late::Reveal));
            cx.set_children(root, &[line, holder]);
            *hand = Some((secret, top, cx.env().focus, field));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    app.hover(50.0, 120.0, 0);
    let (secret, top, focus, field) = made.expect("set while building");
    Page {
        app,
        does,
        secret,
        top,
        focus,
        field,
    }
}

impl Page {
    /// Takes the secret away, moves the field from under the pointer and gives it the focus: each step
    /// after the next paint has something to do.
    fn hide(&mut self) {
        let (secret, top, focus, field) = (self.secret, self.top, self.focus, self.field);
        self.app.update(move || {
            secret.set(false);
            top.set(200.0);
            focus.set(Some(field));
        });
    }

    fn lose_frame(&mut self, n: i64) {
        let lost = catch_unwind(AssertUnwindSafe(|| self.app.frame(n * FRAME_NS).is_some()));
        assert!(lost.is_err(), "the panic is raised");
    }
}

/// The user hides the secret and the frame that does so is lost: the glass shows the secret until the
/// frame that is drawn again.
#[test]
fn a_frame_lost_after_its_paint_is_drawn_again() {
    for step in [Late::Hover, Late::Geometry, Late::Reveal] {
        let mut page = page();
        page.does.panics.set(Some(step));
        page.hide();
        page.lose_frame(1);
        assert!(page.app.shows_secret(), "{step:?}: still on the screen");
        assert_eq!(page.app.next_deadline_ns(), Some(FRAME_NS), "{step:?}");
        page.does.panics.set(None);
        assert!(page.app.frame(2 * FRAME_NS).is_some(), "{step:?}: drawn");
        assert!(!page.app.shows_secret(), "{step:?}: gone with it");
        assert_eq!(page.app.next_deadline_ns(), None, "{step:?}: at rest");
    }
}

#[test]
fn an_app_that_panics_in_every_frame_rests() {
    let mut page = page();
    page.does.panics.set(Some(Late::Geometry));
    page.hide();
    page.lose_frame(1);
    let top = page.top;
    page.app.update(move || top.set(100.0));
    page.lose_frame(2);
    assert_eq!(page.app.next_deadline_ns(), None, "one more try, no third");
    assert!(page.app.shows_secret());
    page.does.panics.set(None);
    page.app.frame(3 * FRAME_NS).expect("a frame all the same");
    page.does.panics.set(Some(Late::Geometry));
    page.app.update(move || top.set(300.0));
    page.lose_frame(4);
    let again = page.app.next_deadline_ns();
    assert_eq!(again, Some(4 * FRAME_NS), "a new loss has its own try");
}

/// A hover handler locks the app right after the paint: the wipe empties the walk's lists, and the frame,
/// with its secret, goes to the screen.
#[test]
fn a_wipe_after_the_paint_keeps_the_answer() {
    let mut page = page();
    page.does.wipes.set(true);
    let top = page.top;
    page.app.update(move || top.set(200.0));
    assert!(!page.app.take_purge_request());
    page.app.frame(FRAME_NS).expect("the field moved");
    assert!(page.app.take_purge_request(), "wiped after the paint");
    assert!(page.app.shows_secret());
}

/// The scenes the renderer still holds are from before the wipe for as long as no frame came after it.
#[test]
fn a_lost_frame_leaves_older_scenes_to_be_wiped() {
    let mut page = page();
    page.app.repaint_all();
    let drawn = page.app.frame(FRAME_NS).expect("a frame").scene;
    page.app.wipe_sensitive();
    page.does.panics.set(Some(Late::Geometry));
    page.hide();
    page.lose_frame(2);
    let wipes = page.app.scene_wipes();
    page.app.recycle_scene(drawn);
    assert_eq!(page.app.scene_wipes() - wipes, 1);
}
