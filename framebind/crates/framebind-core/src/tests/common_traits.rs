//! The common traits an app counts on: which types cross threads, which are map keys, and what
//! `Debug` leaves out.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use crate::image::ImageError;
use crate::plugin::{
    BlockingChannel, CancelToken, Channel, DecodeError, Payload, PluginBridge, PluginError,
};
use crate::{
    ActionError, App, BuildCx, Dimension, EditBuffer, EditColors, ElementId, EnterAction,
    FlingCurve, GlassLevel, HostValueError, InputConfig, InputKind, Key, KeyEvent, LayoutStyle,
    Modifiers, Rgba, TextInputConfig, UiSendError, UiSender, signal,
};

/// Fails to compile when one of these types stops being `Send` and `Sync`: an app hands them to
/// its own threads, and the public API's record does not show it.
const _: () = {
    const fn crosses_threads<T: Send + Sync>() {}
    crosses_threads::<UiSender<u8>>();
    crosses_threads::<UiSendError<u8>>();
    crosses_threads::<BlockingChannel>();
    crosses_threads::<CancelToken>();
    crosses_threads::<Channel>();
    crosses_threads::<Payload>();
    crosses_threads::<PluginBridge>();
    crosses_threads::<PluginError>();
    crosses_threads::<DecodeError>();
    crosses_threads::<ActionError>();
    crosses_threads::<HostValueError>();
    crosses_threads::<ImageError>();
};

#[test]
fn a_key_event_is_a_set_member() {
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let bound = HashSet::from([KeyEvent::new(Key::Char('s'), ctrl)]);
    assert!(bound.contains(&KeyEvent::new(Key::Char('s'), ctrl)));
    assert!(!bound.contains(&KeyEvent::new(Key::Char('s'), Modifiers::default())));
}

#[test]
fn defaults_are_the_named_ones() {
    assert_eq!(GlassLevel::default(), GlassLevel::DEFAULT);
    assert_eq!(FlingCurve::default(), FlingCurve::Spline);
}

#[test]
fn debug_shows_no_text() {
    const SECRET: &str = "correct horse";
    let shown = Rc::new(RefCell::new(Vec::new()));
    let log = shown.clone();
    let mut app = App::new(super::painter(), move || {
        move |cx: &mut BuildCx| -> ElementId {
            log.borrow_mut().push(format!("{cx:?}"));
            let field = cx.element();
            cx.bind_layout(field, || LayoutStyle {
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            let buffer = signal(EditBuffer::new(SECRET));
            let ink = Rgba(0, 0, 0, 255);
            let editable = cx.editable(
                field,
                buffer,
                || false,
                || false,
                move || EditColors::new(ink, ink, ink),
            );
            log.borrow_mut().push(format!("{editable:?}"));
            let input = TextInputConfig::new(editable, buffer, || {
                InputConfig::new(
                    InputKind::Text,
                    EnterAction::Done,
                    false,
                    crate::Capitalize::None,
                )
            });
            log.borrow_mut().push(format!("{input:?}"));
            field
        }
    });
    app.set_viewport(400, 400, 1.0);
    let frame = app.frame(0).expect("a first frame");
    shown.borrow_mut().push(format!("{frame:?}"));
    shown.borrow_mut().push(format!("{app:?}"));

    let shown = shown.borrow();
    let names = [
        "BuildCx",
        "Editable",
        "TextInputConfig",
        "FrameOutput",
        "App",
    ];
    assert_eq!(shown.len(), names.len());
    for (line, name) in shown.iter().zip(names) {
        assert!(line.starts_with(name), "{line}");
        assert!(!line.contains("horse"), "{line}");
    }
}
