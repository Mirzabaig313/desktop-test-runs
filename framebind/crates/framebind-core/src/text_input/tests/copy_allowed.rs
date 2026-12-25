//! A field whose config allows no copy ([`InputConfig::with_copy_allowed`]): Copy and Cut reach its
//! menu handler neither from a key nor from the keyboard's menu, and the other actions do.

use super::*;

const TEXT: &str = "hello";

/// A focused field over [`TEXT`], all of it selected, whose config allows a copy or not. What its
/// menu handler gets is in the log.
fn selected(copy_allowed: bool) -> (App, Log) {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let made = Rc::new(Cell::new(None));
    let (l, m) = (log.clone(), made.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let buffer = signal(EditBuffer::new(TEXT));
            let text = cx.text(String::new, style);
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
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(move || {
                        config(InputKind::Text).with_copy_allowed(copy_allowed)
                    }),
                    on_action: None,
                    on_menu: Some(Box::new(move |a| l.borrow_mut().push(format!("{a:?}")))),
                },
            );
            m.set(Some((text, buffer, cx.env().focus)));
            text
        }
    });
    let (text, buffer, focus) = made.take().expect("built");
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    app.update(|| {
        focus.set(Some(text));
        buffer.update(EditBuffer::select_all);
    });
    (app, log)
}

fn ctrl(app: &mut App, letter: char) -> bool {
    let mods = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    app.key_event(KeyEvent::new(Key::Char(letter), mods))
}

#[test]
fn copy_is_allowed_unless_said_otherwise() {
    assert!(config(InputKind::Text).copy_allowed);
    let new = InputConfig::new(
        InputKind::Text,
        EnterAction::Done,
        true,
        Capitalize::Sentences,
    );
    assert!(new.copy_allowed);
    assert!(!new.with_copy_allowed(false).copy_allowed);
}

#[test]
fn a_field_without_copy_refuses_the_keys() {
    let (mut app, log) = selected(false);
    assert!(ctrl(&mut app, 'c'), "taken, so no shortcut runs for it");
    assert!(ctrl(&mut app, 'x'));
    assert_eq!(*log.borrow(), [] as [String; 0]);
    assert!(ctrl(&mut app, 'a') && ctrl(&mut app, 'v'));
    assert_eq!(*log.borrow(), ["SelectAll", "Paste"]);
}

#[test]
fn a_field_without_copy_refuses_the_menus() {
    let (mut app, log) = selected(false);
    assert!(!app.ime_edit(ImeEdit::Menu(MenuAction::Copy)));
    assert!(!app.ime_edit(ImeEdit::Menu(MenuAction::Cut)));
    assert_eq!(*log.borrow(), [] as [String; 0]);
    assert!(app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll)));
    assert!(app.ime_edit(ImeEdit::Menu(MenuAction::Paste)));
    assert_eq!(*log.borrow(), ["SelectAll", "Paste"]);
}

#[test]
fn a_field_with_copy_takes_both() {
    let (mut app, log) = selected(true);
    assert!(ctrl(&mut app, 'c') && ctrl(&mut app, 'x'));
    assert!(app.ime_edit(ImeEdit::Menu(MenuAction::Copy)));
    assert!(app.ime_edit(ImeEdit::Menu(MenuAction::Cut)));
    assert_eq!(*log.borrow(), ["Copy", "Cut", "Copy", "Cut"]);
}

#[test]
fn the_app_tells_the_host_whether_copy_is_allowed() {
    for allowed in [false, true] {
        let (app, _) = selected(allowed);
        let told = app.input_config().expect("a focused field");
        assert_eq!(told.copy_allowed, allowed);
    }
}
