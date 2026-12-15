//! A text input whose config says `read_only`: it takes the focus and keeps its selection,
//! moves, Copy and Select all, and its Enter action, but starts no keyboard and refuses every
//! edit from the keyboard and from hardware keys. Its accessibility node says so.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_layout::{Dimension, Edges, LayoutStyle, Offsets, Position};
use framebind_text::EditBuffer;

use super::{CTRL, LEFT, Log, NONE, PAD, SCALE, SHIFT, TOP_A, TOP_B, config, painter, style};
use crate::{
    App, BuildCx, EditColors, ElementId, FocusHandle, ImeEdit, InputKind, Key, KeyEvent,
    MenuAction, PlatformRequest, PointerEvent, PointerPhase, Signal, TextInputConfig,
    clipboard_cut, signal,
};

/// Field a follows `read_only`; field b is an ordinary one below it.
struct Pair {
    app: App,
    a: ElementId,
    a_buffer: Signal<EditBuffer>,
    b_buffer: Signal<EditBuffer>,
    read_only: Signal<bool>,
    focus: Signal<Option<ElementId>>,
    /// Bound to field a.
    handle: FocusHandle,
    /// What field a's `on_action` and `on_menu` got.
    log: Log,
}

/// One field of the pair: a 300 x 100 dp editable at `top`.
fn input(
    cx: &mut BuildCx,
    buffer: Signal<EditBuffer>,
    kind: InputKind,
    read_only: Signal<bool>,
    top: f32,
    log: &Log,
) -> ElementId {
    let focus = cx.env().focus;
    let text = cx.text(String::new, style);
    cx.bind_layout(text, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(LEFT),
            top: Some(top),
            ..Offsets::default()
        },
        width: Dimension::Dp(300.0),
        height: Dimension::Dp(100.0),
        padding: Edges::all(PAD),
        ..LayoutStyle::default()
    });
    let editable = cx.editable(
        text,
        buffer,
        || false,
        || true,
        || EditColors {
            caret: super::INK,
            selection: super::INK,
            composing: super::INK,
        },
    );
    cx.on_tap(text, move || focus.set(Some(text)));
    let (l_action, l_menu) = (log.clone(), log.clone());
    cx.text_input(
        text,
        TextInputConfig {
            editable,
            buffer,
            input_config: Box::new(move || config(kind).with_read_only(read_only.get())),
            on_action: Some(Box::new(move |a| {
                l_action.borrow_mut().push(format!("{a:?}"));
            })),
            on_menu: Some(Box::new(move |m| {
                l_menu.borrow_mut().push(format!("{m:?}"));
                // What the widget does for Cut, which it refuses in a read-only field.
                if m == MenuAction::Cut {
                    clipboard_cut(buffer);
                }
            })),
        },
    );
    text
}

fn pair(text: &str, kind: InputKind, read_only: bool) -> Pair {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let ro = signal(read_only);
            let a_buffer = signal(EditBuffer::new(text));
            let b_buffer = signal(EditBuffer::new("b"));
            let a = input(cx, a_buffer, kind, ro, TOP_A, &l);
            let b = input(cx, b_buffer, InputKind::Text, signal(false), TOP_B, &l);
            let handle = FocusHandle::new();
            cx.bind_focus_handle(a, &handle);
            o.set(Some((a, a_buffer, b_buffer, ro, cx.env().focus, handle)));
            cx.set_children(root, &[a, b]);
            root
        }
    });
    let (a, a_buffer, b_buffer, read_only, focus, handle) = out.take().expect("built");
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    assert_eq!(app.take_requests(), []);
    Pair {
        app,
        a,
        a_buffer,
        b_buffer,
        read_only,
        focus,
        handle,
        log,
    }
}

impl Pair {
    fn tap(&mut self, top: f32) {
        let (x, y) = ((LEFT + 150.0) * SCALE, (top + 10.0) * SCALE);
        self.app
            .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
        self.app
            .pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
    }

    fn a_text(&mut self) -> String {
        let buffer = self.a_buffer;
        self.app.update(|| buffer.with(|b| b.text().to_owned()))
    }

    fn a_selection(&mut self) -> (usize, usize) {
        let buffer = self.a_buffer;
        self.app.update(|| buffer.with(|b| (b.anchor(), b.focus())))
    }

    fn set_read_only(&mut self, on: bool) {
        let read_only = self.read_only;
        self.app.update(|| read_only.set(on));
    }

    fn key(&mut self, key: Key) -> bool {
        self.app.key_event(KeyEvent::new(key, NONE))
    }

    fn log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }

    /// Whether field a's node says read-only in the accessibility tree.
    fn node_is_read_only(&mut self) -> bool {
        let update = self.app.accessibility_tree();
        let inputs: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == accesskit::Role::TextInput)
            .collect();
        assert_eq!(inputs.len(), 2, "both fields are text inputs");
        // Field a is painted above field b.
        let by_top = inputs
            .iter()
            .min_by(|(_, x), (_, y)| {
                x.bounds()
                    .expect("bounds")
                    .y0
                    .total_cmp(&y.bounds().expect("bounds").y0)
            })
            .expect("one");
        by_top.1.is_read_only()
    }
}

#[test]
fn a_read_only_input_takes_the_focus_and_starts_no_keyboard() {
    let mut p = pair("hello", InputKind::Text, true);
    p.tap(TOP_A);
    let focus = p.focus;
    assert_eq!(p.app.update(|| focus.get_untracked()), Some(p.a));
    assert_eq!(p.app.take_requests(), [], "no StartInput, no ShowKeyboard");
    // A second tap asks for no keyboard either.
    p.tap(TOP_A);
    assert_eq!(p.app.take_requests(), []);
}

#[test]
fn an_editable_input_still_starts_the_keyboard() {
    let mut p = pair("hello", InputKind::Text, false);
    p.tap(TOP_A);
    assert!(matches!(
        p.app.take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
}

#[test]
fn a_read_only_input_refuses_every_keyboard_edit() {
    let mut p = pair("hello", InputKind::Text, true);
    p.tap(TOP_A);
    for edit in [
        ImeEdit::Commit {
            text: "x".into(),
            cursor: 1,
        },
        ImeEdit::Compose {
            text: "x".into(),
            cursor: 1,
        },
        ImeEdit::ComposeRegion { start: 0, end: 2 },
        ImeEdit::DeleteSurrounding {
            before: 2,
            after: 0,
        },
        ImeEdit::DeleteSurroundingCodePoints {
            before: 2,
            after: 0,
        },
    ] {
        assert!(!p.app.ime_edit(edit), "refused");
    }
    assert_eq!(p.a_text(), "hello");
    // What does not change the text still works.
    assert!(p.app.ime_edit(ImeEdit::SetSelection { start: 1, end: 3 }));
    assert_eq!(p.a_selection(), (1, 3));
    assert_eq!(p.app.take_requests(), []);
}

#[test]
fn a_read_only_input_refuses_edit_keys_and_keeps_moves_and_actions() {
    let mut p = pair("hello", InputKind::Text, true);
    p.tap(TOP_A);
    for key in [Key::Char('x'), Key::Backspace, Key::Delete] {
        assert!(!p.key(key), "refused");
    }
    assert_eq!(p.a_text(), "hello");
    // Moves and selection by keys work.
    assert!(p.key(Key::Home));
    assert_eq!(p.a_selection(), (0, 0));
    assert!(p.app.key_event(KeyEvent::new(Key::Right, SHIFT)));
    assert_eq!(p.a_selection(), (0, 1));
    // Copy, Select all and the field's Enter action reach the widget's handlers (core gates
    // only what it edits itself, so Cut and Paste are the widget's to refuse).
    assert!(p.app.key_event(KeyEvent::new(Key::Char('c'), CTRL)));
    assert!(p.app.key_event(KeyEvent::new(Key::Char('a'), CTRL)));
    assert!(p.key(Key::Enter));
    assert_eq!(p.log(), ["Copy", "SelectAll", "Done"]);
    assert_eq!(p.a_text(), "hello");
    assert_eq!(p.app.take_requests(), []);
}

#[test]
fn a_read_only_multiline_input_takes_no_newline() {
    let mut p = pair("one", InputKind::Multiline, true);
    p.tap(TOP_A);
    assert!(!p.key(Key::Enter));
    assert_eq!(p.a_text(), "one");
    assert_eq!(p.log(), Vec::<String>::new());
}

#[test]
fn another_input_beside_a_read_only_one_is_unaffected() {
    let mut p = pair("hello", InputKind::Text, true);
    p.tap(TOP_B);
    assert!(matches!(
        p.app.take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
    assert!(p.key(Key::Char('x')));
    let b = p.b_buffer;
    assert_eq!(p.app.update(|| b.with(|b| b.text().to_owned())), "bx");
}

#[test]
fn moving_the_focus_to_a_read_only_input_hides_the_keyboard_once() {
    let mut p = pair("hello", InputKind::Text, true);
    p.tap(TOP_B);
    p.app.take_requests();
    p.tap(TOP_A);
    assert_eq!(p.app.take_requests(), [PlatformRequest::HideKeyboard]);
    // Leaving it asks for nothing: no keyboard is up.
    let focus = p.focus;
    p.app.update(|| focus.set(None));
    assert_eq!(p.app.take_requests(), []);
}

#[test]
fn turning_read_only_on_while_focused_hides_the_keyboard_and_ends_the_composition() {
    let mut p = pair("", InputKind::Text, false);
    p.tap(TOP_A);
    p.app.take_requests();
    assert!(p.app.ime_edit(ImeEdit::Compose {
        text: "hel".into(),
        cursor: 1,
    }));
    p.app.take_requests();
    p.set_read_only(true);
    assert_eq!(p.app.take_requests(), [PlatformRequest::HideKeyboard]);
    assert_eq!(p.a_text(), "hel", "the text stays");
    let buffer = p.a_buffer;
    assert_eq!(p.app.update(|| buffer.with(|b| b.composing())), None);
    assert!(!p.key(Key::Char('x')), "and it takes no more");

    // Back to editable: input starts again, and keys edit.
    p.set_read_only(false);
    assert!(matches!(
        p.app.take_requests()[..],
        [PlatformRequest::StartInput {
            focus_moved: false,
            ..
        }]
    ));
    assert!(p.key(Key::Char('x')));
    assert_eq!(p.a_text(), "helx");
}

#[test]
fn a_reset_does_not_start_a_keyboard_for_a_read_only_input() {
    let mut p = pair("hello", InputKind::Text, true);
    p.tap(TOP_A);
    assert_eq!(p.app.take_requests(), []);
    assert!(p.app.ime_edit(ImeEdit::Reset));
    // Still no keyboard to hide: nothing was started.
    let focus = p.focus;
    p.app.update(|| focus.set(None));
    assert_eq!(p.app.take_requests(), []);
}

#[test]
fn the_accessibility_node_says_read_only() {
    let mut p = pair("hello", InputKind::Text, true);
    assert!(p.node_is_read_only());
    assert!(p.app.take_accessibility_change());
    // A change is reported once, and the flip back and forth is a change each time.
    assert!(!p.app.take_accessibility_change());
    p.set_read_only(false);
    assert!(p.app.take_accessibility_change(), "the flip is reported");
    assert!(!p.node_is_read_only());
    p.set_read_only(true);
    assert!(p.app.take_accessibility_change());
    assert!(p.node_is_read_only());

    let plain = pair("hello", InputKind::Text, false);
    let mut plain = plain;
    assert!(!plain.node_is_read_only());
}

/// Taps field a, then asks again to show its keyboard the two ways other than a tap, and
/// returns the requests.
fn second_asks(read_only: bool) -> Vec<PlatformRequest> {
    let mut p = pair("hello", InputKind::Text, read_only);
    p.tap(TOP_A);
    p.app.take_requests();
    let node = {
        p.app.accessibility_tree();
        p.app.a11y_node(p.a).expect("field a has a node")
    };
    assert!(p.app.accessibility_action(accesskit::ActionRequest {
        action: accesskit::Action::Click,
        target_tree: accesskit::TreeId::ROOT,
        target_node: node,
        data: None,
    }));
    let mut asked = p.app.take_requests();
    let handle = p.handle;
    p.app.update(move || handle.focus());
    asked.extend(p.app.take_requests());
    asked
}

#[test]
fn a_second_ask_shows_the_keyboard_only_of_an_editable_input() {
    assert_eq!(
        second_asks(false),
        [PlatformRequest::ShowKeyboard, PlatformRequest::ShowKeyboard],
        "an accessibility click and a focus request"
    );
    assert_eq!(second_asks(true), []);
}

#[test]
fn a_read_only_input_takes_no_paste() {
    let mut p = pair("hello", InputKind::Text, true);
    p.tap(TOP_A);
    assert!(!p.app.paste("pasted"), "refused");
    assert_eq!(p.a_text(), "hello");
    // An editable one takes it.
    let mut q = pair("hello", InputKind::Text, false);
    q.tap(TOP_A);
    assert!(q.app.paste("!"));
    assert_eq!(q.a_text(), "hello!");
}

#[test]
fn a_cut_confirmed_after_the_input_turned_read_only_deletes_nothing() {
    let mut p = pair("hello", InputKind::Text, false);
    p.tap(TOP_A);
    p.app.take_requests();
    assert!(p.app.ime_edit(ImeEdit::SetSelection { start: 0, end: 5 }));
    assert!(p.app.ime_edit(ImeEdit::Menu(MenuAction::Cut)));
    let serial = p
        .app
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::Copy { serial, .. } => Some(serial),
            _ => None,
        })
        .expect("the cut asked for a copy");
    p.set_read_only(true);
    assert!(!p.app.confirm_copy(serial), "nothing deleted");
    assert_eq!(p.a_text(), "hello");
}
