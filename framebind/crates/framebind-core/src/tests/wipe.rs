//! The wipe for lock and background ([`App::wipe_sensitive`], [`wipe_sensitive`]): what it
//! empties, when a request from app code runs, and that it asks for one purge and one frame.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};

use accesskit::{Action, ActionRequest, TreeId};
use framebind_render::backend::TextureUpload;
use framebind_text::{EditBuffer, TextLayout};

use super::{FRAME_NS, INK, body, painter, placed, quads, slot, take, tap_at};
use crate::element::wipes;
use crate::{
    App, BackEvent, BuildCx, Capitalize, EditColors, ElementId, EnterAction, ImeEdit, InputConfig,
    InputKind, Key, KeyEvent, LayoutFrame, Modifiers, Signal, TextInputConfig, after,
    clipboard_copy, effect, signal, testing, ui_channel, wipe_sensitive,
};

/// Where the lock button of [`shown`] is, in dp (the viewport's scale is 1).
const LOCK: (f32, f32) = (200.0, 750.0);

/// An app that shows a text, "Vault 日本", and a plain text input holding "hunter2" (an
/// editor), drawn once, with a lock button at [`LOCK`] whose tap runs `on_lock`.
struct Shown {
    app: App,
    text: ElementId,
    field: ElementId,
    /// The field's buffer.
    buffer: Signal<EditBuffer>,
    lock: ElementId,
    /// Set by the lock button's tap before it calls `on_lock`, so an effect can watch it.
    locked: Signal<bool>,
    /// The text's width in dp, 300 at the start.
    width: Signal<f32>,
}

fn shown(on_lock: impl Fn() + 'static) -> Shown {
    type Made = (
        ElementId,
        (ElementId, Signal<EditBuffer>),
        ElementId,
        Signal<bool>,
        Signal<f32>,
    );
    let made = slot::<Made>();
    let m = made.clone();
    let on_lock = Rc::new(on_lock);
    let mut app = App::new(painter(), move || {
        let on_lock = Rc::clone(&on_lock);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let text = cx.text(|| "Vault 日本".to_owned(), body);
            let width = signal(300.0_f32);
            cx.bind_layout(text, move || placed(20.0, 20.0, width.get(), 40.0));
            let field = field(cx);
            let locked = signal(false);
            let lock = cx.element();
            cx.bind_layout(lock, || placed(0.0, 700.0, 400.0, 100.0));
            let on_lock = Rc::clone(&on_lock);
            cx.on_tap(lock, move || {
                locked.set(true);
                on_lock();
            });
            cx.set_children(root, &[text, field.0, lock]);
            m.set(Some((text, field, lock, locked, width)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let (text, (field, buffer), lock, locked, width) = take(&made);
    Shown {
        app,
        text,
        field,
        buffer,
        lock,
        locked,
        width,
    }
}

/// A one-line plain text input holding "hunter2", 300 × 40 dp at (20, 100), and its buffer.
fn field(cx: &mut BuildCx) -> (ElementId, Signal<EditBuffer>) {
    let buffer = signal(EditBuffer::new("hunter2"));
    let text = cx.text(String::new, body);
    cx.bind_layout(text, || placed(20.0, 100.0, 300.0, 40.0));
    let editable = cx.editable(
        text,
        buffer,
        || false,
        || true,
        || EditColors {
            caret: INK,
            selection: INK,
            composing: INK,
        },
    );
    cx.text_input(
        text,
        TextInputConfig::new(editable, buffer, || InputConfig {
            kind: InputKind::Text,
            action: EnterAction::Done,
            suggestions: true,
            capitalize: Capitalize::Sentences,
            read_only: false,
            copy_allowed: true,
            autofill: None,
        }),
    );
    (text, buffer)
}

fn alive(layouts: &[Weak<TextLayout>]) -> usize {
    layouts.iter().filter(|l| l.upgrade().is_some()).count()
}

/// The text's and the field's layouts, the field's painted one among them.
fn every_layout(s: &mut Shown) -> Vec<Weak<TextLayout>> {
    let (text, field) = (s.text, s.field);
    let mut all = s.app.kept_layouts_of(text);
    let field_layouts = s.app.kept_layouts_of(field);
    assert!(
        field_layouts.len() >= 2,
        "the field keeps its laid-out width and its painted layout"
    );
    all.extend(field_layouts);
    all
}

/// Gives the frame's scene back as the recycled one.
fn recycle(s: &mut Shown, n: i64) {
    s.app.repaint_all();
    let scene = s.app.frame(n * FRAME_NS).expect("frame").scene;
    s.app.recycle_scene(scene);
}

#[test]
fn it_empties_paragraphs_atlases_layouts_and_scenes() {
    let mut s = shown(|| {});
    recycle(&mut s, 1);
    drop(s.app.accessibility_tree());
    let layouts = every_layout(&mut s);
    let app = &mut s.app;
    assert!(app.text_painter_mut().cached_paragraphs() > 0);
    assert!(!app.text_painter_mut().atlas().is_empty());
    assert!(!app.a11y_cache_is_empty(), "the field's value is kept");
    assert_eq!(app.a11y_runs_kept(), 1, "and its runs");
    assert!(app.spare_scene_room().is_some());
    drop(app.text_painter_mut().take_uploads());
    let wipes = app.scene_wipes();

    app.wipe_sensitive();

    assert_eq!(app.text_painter_mut().cached_paragraphs(), 0, "paragraphs");
    assert!(app.text_painter_mut().atlas().is_empty(), "the atlas");
    let uploads = app.text_painter_mut().take_uploads();
    assert!(uploads.contains(&TextureUpload::Clear), "the GPU texture");
    assert_eq!(alive(&layouts), 0, "every layout, the painted one too");
    assert!(app.a11y_cache_is_empty(), "the field's value");
    assert_eq!(app.a11y_runs_kept(), 0, "its runs");
    assert_eq!(app.spare_scene_room(), None, "the spare scene goes");
    assert_eq!(app.scene_wipes() - wipes, 1, "the wipe step ran on it");
    let f = app.frame(2 * FRAME_NS).expect("laid out again");
    assert!(
        !testing::instances(&f.scene).glyphs.is_empty(),
        "shown again"
    );
}

#[test]
fn it_sets_one_purge_request() {
    let mut s = shown(|| {});
    assert!(!s.app.take_purge_request(), "none before");
    s.app.wipe_sensitive();
    assert!(s.app.take_purge_request());
    assert!(!s.app.take_purge_request(), "taken once");
}

#[test]
fn clear_text_caches_sets_no_purge_request() {
    let mut s = shown(|| {});
    s.app.clear_text_caches();
    assert!(!s.app.take_purge_request());
}

/// The wipe step runs on the recycled scene before it drops. What `Scene::wipe` writes is
/// proven by `framebind-render`'s own tests; no public name reads a scene's memory here.
#[test]
fn clear_text_caches_runs_the_spare_scene_wipe() {
    let mut s = shown(|| {});
    recycle(&mut s, 1);
    let wipes = s.app.scene_wipes();
    s.app.clear_text_caches();
    assert_eq!(s.app.spare_scene_room(), None);
    assert_eq!(s.app.scene_wipes() - wipes, 1);
}

/// The handler's own code and the effects it wakes run first: both see every layout alive.
/// When the tap returns, the wipe has run.
#[test]
fn the_wipe_runs_after_handler_and_effects() {
    let probe: Rc<std::cell::RefCell<Vec<Weak<TextLayout>>>> = Rc::default();
    let seen_in_handler = Rc::new(Cell::new(None));
    let (p, seen) = (Rc::clone(&probe), Rc::clone(&seen_in_handler));
    let mut s = shown(move || {
        wipe_sensitive();
        seen.set(Some(alive(&p.borrow())));
    });
    let layouts = every_layout(&mut s);
    *probe.borrow_mut() = layouts.clone();
    let seen_in_effect = Rc::new(Cell::new(None));
    let (p, seen, locked) = (Rc::clone(&probe), Rc::clone(&seen_in_effect), s.locked);
    s.app.update(|| {
        effect(move || {
            if locked.get() {
                seen.set(Some(alive(&p.borrow())));
            }
        });
    });
    let n = layouts.len();

    tap_at(&mut s.app, LOCK.0, LOCK.1);

    assert_eq!(seen_in_handler.get(), Some(n), "intact in the handler");
    assert_eq!(seen_in_effect.get(), Some(n), "and in its effects");
    assert_eq!(alive(&layouts), 0, "wiped when the tap returns");
    assert_eq!(s.app.text_painter_mut().cached_paragraphs(), 0);
    assert!(s.app.take_purge_request());
}

/// More calls in one flush wipe once: nothing waits after it, so the frames after the wipe
/// keep what they lay out.
#[test]
fn a_second_call_in_one_flush_adds_nothing() {
    let mut s = shown(|| {
        wipe_sensitive();
        wipe_sensitive();
    });
    let locked = s.locked;
    s.app.update(|| {
        effect(move || {
            if locked.get() {
                wipe_sensitive();
            }
        });
    });
    recycle(&mut s, 1);
    let wipes = s.app.scene_wipes();
    tap_at(&mut s.app, LOCK.0, LOCK.1);
    assert_eq!(s.app.scene_wipes() - wipes, 1, "one wipe");
    assert!(s.app.take_purge_request());
    s.app.frame(2 * FRAME_NS).expect("laid out again");
    let cached = s.app.text_painter_mut().cached_paragraphs();
    assert!(cached > 0);
    tap_at(&mut s.app, 10.0, 10.0);
    s.app.update(|| {});
    assert_eq!(
        s.app.text_painter_mut().cached_paragraphs(),
        cached,
        "no wipe left waiting"
    );
    assert!(!s.app.take_purge_request());
}

#[test]
#[should_panic(expected = "framebind-core reactive API used outside Runtime::enter")]
fn panics_outside_the_runtime_with_its_message() {
    wipe_sensitive();
}

#[test]
fn a_wipe_asks_for_one_frame_only() {
    let mut s = shown(wipe_sensitive);
    assert!(s.app.frame(FRAME_NS).is_none(), "at rest");
    tap_at(&mut s.app, LOCK.0, LOCK.1);
    let f = s
        .app
        .frame(2 * FRAME_NS)
        .expect("the text is laid out again");
    assert!(!f.wants_next);
    assert!(s.app.frame(3 * FRAME_NS).is_none(), "at rest again");
}

/// Two apps on one thread: a request reaches the app whose code made it, and no other.
#[test]
fn a_wipe_reaches_only_the_app_that_asked() {
    let mut asking = shown(wipe_sensitive);
    let mut other = shown(|| {});
    let cached = other.app.text_painter_mut().cached_paragraphs();
    assert!(cached > 0);
    tap_at(&mut asking.app, LOCK.0, LOCK.1);
    assert!(asking.app.take_purge_request());
    other.app.update(|| {});
    assert_eq!(other.app.text_painter_mut().cached_paragraphs(), cached);
    assert!(!other.app.take_purge_request());
}

/// A handler that panics after asking: the wipe runs before the panic goes on, and the next frame
/// draws from the cleared atlas.
#[test]
fn a_panicking_handler_still_wipes() {
    let mut s = shown(|| {
        wipe_sensitive();
        panic!("after the request");
    });
    drop(s.app.text_painter_mut().take_uploads());
    let layouts = every_layout(&mut s);
    let app = &mut s.app;
    let tapped = catch_unwind(AssertUnwindSafe(|| tap_at(app, LOCK.0, LOCK.1)));
    assert!(tapped.is_err());
    assert_eq!(app.text_painter_mut().cached_paragraphs(), 0);
    assert_eq!(alive(&layouts), 0);
    assert!(app.take_purge_request(), "wiped by the call that panicked");
    let f = app.frame(FRAME_NS).expect("a frame is wanted");
    assert!(!testing::instances(&f.scene).glyphs.is_empty());
    let uploads = app.text_painter_mut().take_uploads();
    assert_eq!(
        uploads.first(),
        Some(&TextureUpload::Clear),
        "cleared first"
    );
    assert!(uploads.len() > 1, "then the frame's glyphs");
}

/// The other ways into the app: an effect's panic beside the lock's, a key, a frame's timer and a
/// value from another thread.
#[test]
fn a_panic_beside_a_lock_does_not_stop_its_wipe() {
    fn wiped(app: &mut App, call: impl FnOnce(&mut App)) {
        assert!(app.text_painter_mut().cached_paragraphs() > 0);
        let ran = catch_unwind(AssertUnwindSafe(|| call(app)));
        assert!(ran.is_err(), "the panic goes on");
        assert_eq!(app.text_painter_mut().cached_paragraphs(), 0);
        assert!(app.take_purge_request());
    }
    let lock = || {
        wipe_sensitive();
        panic!("after the request");
    };
    let mut s = shown(wipe_sensitive);
    let locked = s.locked;
    s.app.update(|| {
        effect(move || assert!(!locked.get(), "an effect's own panic"));
    });
    wiped(&mut s.app, |app| {
        tap_at(app, LOCK.0, LOCK.1);
    });

    let mut s = shown(|| {});
    wiped(&mut s.app, |app| app.update(lock));

    let mut s = shown(|| {});
    s.app.update(|| {
        after(0, lock);
    });
    wiped(&mut s.app, |app| {
        app.frame(FRAME_NS);
    });

    let mut s = shown(|| {});
    let sender = s.app.update(|| ui_channel(move |()| lock()));
    sender.send(()).expect("queued");
    wiped(&mut s.app, |app| {
        app.deliver_plugin();
    });
}

/// A timer's request runs before the frame that fired it lays out: that frame draws from a
/// fresh atlas.
#[test]
fn a_timer_wipes_before_its_frame_lays_out() {
    let mut s = shown(|| {
        after(0, wipe_sensitive);
    });
    tap_at(&mut s.app, LOCK.0, LOCK.1);
    assert!(!s.app.take_purge_request(), "the timer has not fired");
    drop(s.app.text_painter_mut().take_uploads());
    let f = s.app.frame(FRAME_NS).expect("the timer's frame");
    assert!(s.app.take_purge_request());
    assert!(!testing::instances(&f.scene).glyphs.is_empty());
    let uploads = s.app.text_painter_mut().take_uploads();
    assert_eq!(uploads.first(), Some(&TextureUpload::Clear));
    assert!(uploads.len() > 1);
}

/// A request made while a frame lays out (an effect of a frame signal) waits for the next
/// frame, which is wanted: the frame being built keeps the glyphs it placed.
#[test]
fn a_wipe_asked_during_a_frame_runs_next() {
    let mut s = shown(|| {});
    let watched = s.text;
    let frame: Signal<LayoutFrame> = s.app.with_cx(|cx| cx.frame_signal(watched));
    let asked = Rc::new(Cell::new(false));
    let (a, width) = (Rc::clone(&asked), s.width);
    s.app.update(|| {
        effect(move || {
            if frame.get().w == 250.0 && !a.replace(true) {
                wipe_sensitive();
            }
        });
    });
    s.app.update(|| width.set(250.0));
    assert!(!asked.get(), "the frame signal moves at the next layout");
    let f = s.app.frame(FRAME_NS).expect("the new width's layout");
    assert!(asked.get(), "asked during that frame");
    assert!(f.wants_next, "the wipe wants the next frame");
    assert!(!s.app.take_purge_request(), "not run inside the frame");
    drop(s.app.text_painter_mut().take_uploads());
    s.app.frame(2 * FRAME_NS).expect("the next frame");
    assert!(s.app.take_purge_request());
    let uploads = s.app.text_painter_mut().take_uploads();
    assert_eq!(uploads.first(), Some(&TextureUpload::Clear));
}

/// Each call into the app that runs app code wipes before it returns when that code asked: an
/// update, a back handler, an effect of the move to the background, a value from another
/// thread and an accessibility click.
#[test]
fn each_entry_point_wipes_before_it_returns() {
    let mut s = shown(wipe_sensitive);
    s.app.update(wipe_sensitive);
    assert!(s.app.take_purge_request(), "an update");

    let (field, buffer) = (s.field, s.buffer);
    let focus = s.app.with_cx(|cx| cx.env().focus);
    s.app.update(|| focus.set(Some(field)));
    s.app.update(|| {
        let first = Cell::new(true);
        effect(move || {
            buffer.with(|_| ());
            if !first.replace(false) {
                wipe_sensitive();
            }
        });
    });
    drop(s.app.take_requests());
    let backspace = KeyEvent {
        key: Key::Backspace,
        modifiers: Modifiers::default(),
        repeat: false,
        soft: false,
        code: crate::KeyCode::UNKNOWN,
    };
    assert!(s.app.key_event(backspace));
    assert!(s.app.take_purge_request(), "a key");
    assert!(s.app.ime_edit(ImeEdit::Commit {
        text: "x".to_owned(),
        cursor: 1,
    }));
    assert!(s.app.take_purge_request(), "a keyboard edit");

    let (text, enabled) = (s.text, s.app.update(|| signal(true)));
    s.app.with_cx(|cx| {
        cx.on_back(text, enabled, |_| {
            wipe_sensitive();
            true
        });
    });
    assert!(s.app.back(BackEvent::Invoked));
    assert!(s.app.take_purge_request(), "a back handler");

    s.app.set_foreground(true);
    let env = s.app.with_cx(|cx| cx.env());
    s.app.update(|| {
        effect(move || {
            if !env.foreground.get() {
                wipe_sensitive();
            }
        });
    });
    assert!(!s.app.take_purge_request(), "in the foreground");
    s.app.set_foreground(false);
    assert!(s.app.take_purge_request(), "an effect of a host setting");

    let sender = s.app.update(|| ui_channel(|()| wipe_sensitive()));
    sender.send(()).expect("sent");
    s.app.deliver_plugin();
    assert!(s.app.take_purge_request(), "a value from another thread");

    let lock = s.lock;
    drop(s.app.accessibility_tree());
    let node = s.app.a11y_node(lock).expect("the lock button's node");
    assert!(s.app.accessibility_action(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }));
    assert!(s.app.take_purge_request(), "an accessibility click");
}

/// A scene drawn before the wipe that the renderer gives back after it is overwritten, not
/// only emptied: kept or dropped, its memory held the glyph instances of what was shown.
#[test]
fn a_scene_returned_after_a_wipe_is_wiped() {
    let mut s = shown(|| {});
    s.app.repaint_all();
    let drawn = s.app.frame(FRAME_NS).expect("frame").scene;
    s.app.wipe_sensitive();
    let wipes = s.app.scene_wipes();
    s.app.recycle_scene(drawn);
    assert_eq!(s.app.scene_wipes() - wipes, 1, "a kept spare");
    s.app.recycle_scene(quads(4_000));
    assert_eq!(
        s.app.scene_wipes() - wipes,
        2,
        "a spare dropped for its size"
    );
}

/// Once a frame was painted after the wipe, a scene given back is emptied as usual: a steady
/// frame does not pay for a wipe.
#[test]
fn a_recycle_after_the_next_paint_only_clears() {
    let mut s = shown(|| {});
    s.app.repaint_all();
    let drawn = s.app.frame(FRAME_NS).expect("frame").scene;
    s.app.wipe_sensitive();
    s.app.frame(2 * FRAME_NS).expect("laid out again");
    let wipes = s.app.scene_wipes();
    s.app.recycle_scene(drawn);
    assert_eq!(s.app.scene_wipes(), wipes);
    assert!(
        s.app.spare_scene_room().is_some(),
        "kept for the next frame"
    );
}

/// The wipe frees the accessibility tables, so the old table's memory (its keys, and the
/// headers of the values it held, which give each value's length) goes back to the allocator.
#[test]
fn the_wipe_frees_the_accessibility_tables() {
    let mut s = shown(|| {});
    drop(s.app.accessibility_tree());
    let (values, runs) = s.app.a11y_table_capacities();
    assert!(values > 0 && runs > 0);
    s.app.wipe_sensitive();
    assert_eq!(s.app.a11y_table_capacities(), (0, 0));
}

/// Text the keyboard sent while no field had it (a field was just closed, or a secret one lost
/// the focus a moment ago) is dropped by the app, so it is wiped on the way out.
#[test]
fn an_ime_edit_with_no_field_is_wiped() {
    let mut s = shown(|| {});
    let before = wipes();
    let commit = ImeEdit::Commit {
        text: "hunter2".to_owned(),
        cursor: 1,
    };
    assert!(!s.app.ime_edit(commit));
    assert_eq!(wipes() - before, 1, "a commit");
    let compose = ImeEdit::Compose {
        text: "hunter2".to_owned(),
        cursor: 1,
    };
    assert!(!s.app.ime_edit(compose));
    assert_eq!(wipes() - before, 2, "a composition");
    assert!(!s.app.ime_edit(ImeEdit::DeleteSurrounding {
        before: 1,
        after: 0,
    }));
    assert_eq!(
        wipes() - before,
        2,
        "an edit with no text has nothing to wipe"
    );
}

/// A copy the host never took (a revealed secret queued just before the app closed) is wiped
/// when the app drops, whether or not it was marked sensitive.
#[test]
fn a_queued_copy_is_wiped_when_the_app_drops() {
    let mut s = shown(|| {});
    s.app.update(|| {
        clipboard_copy("hunter2", true);
        clipboard_copy("plain", false);
    });
    let before = wipes();
    drop(s.app);
    assert_eq!(wipes() - before, 2, "each queued copy's text");
}
