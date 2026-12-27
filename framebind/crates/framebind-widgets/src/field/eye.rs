//! The secret field's eye: the button that shows and hides the secret, and the three effects
//! that mask a shown secret again once it is not in use.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Cursor, Dimension, Direction, Edges, ElementId, EnabledValue, Env, Justify,
    LayoutStyle, Memo, Offsets, Position, Role, Semantics, Signal, Urgency, Visual, announce,
    effect, memo, signal,
};

use super::{Parts, TextField, is_enabled};
use crate::containers::hidden;
use crate::controls::{Reach, bind_target_reach};
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended};
use crate::look::ThemeSource;
use crate::text_value::TextValue;
use crate::theme::{RADIUS, SPACE, TypeRole};

/// The eye's accessibility name without a [`TextField::reveal_label`].
const DEFAULT_REVEAL_LABEL: &str = "Show password";
/// The eye's visible words without a [`TextField::reveal_text`]: the secret is masked, shown.
const DEFAULT_SHOW: &str = "Show";
const DEFAULT_HIDE: &str = "Hide";

impl TextField {
    /// The accessibility name of a [`secret_field`](crate::secret_field)'s eye, in place of
    /// "Show password": "Show code" for a one-time code, say. It is the eye's one name in both
    /// states; the toggle tells whether the secret shows; the visible words
    /// ([`TextField::reveal_text`]) are not read. The app's text: never the secret or any part
    /// of it. A closure follows the signals it reads (a translated name changes with the
    /// language). On a field that is not secret it does nothing (there is no eye).
    pub fn reveal_label(mut self, label: impl Into<TextValue>) -> Self {
        self.reveal_label = Some(label.into());
        self
    }
}

impl TextField {
    /// The eye's visible words of a [`secret_field`](crate::secret_field), in place of "Show"
    /// (what the eye offers while the secret is masked) and "Hide" (while it shows), for an
    /// app in another language. One option takes both, so the two words are set together and
    /// the eye never reads half in English. The eye is as wide as the longer of its words
    /// needs, at least `Controls::min_target`, and the box gives it that room at its end. A closure follows the
    /// signals it reads. The words are not read to accessibility services beside the eye's name
    /// ([`TextField::reveal_label`]), which stays the eye's one name in both states, so set
    /// that in the same language. On a field that is not secret it does nothing (there is no
    /// eye).
    pub fn reveal_text(mut self, show: impl Into<TextValue>, hide: impl Into<TextValue>) -> Self {
        self.reveal_text = Some((show.into(), hide.into()));
        self
    }

    /// Why the eye of a [`secret_field`](crate::secret_field) reveals nothing while the screen is
    /// recorded, mirrored or shared
    /// ([`Env::secrets_hidden`](framebind_core::Env::secrets_hidden)), in the app's own words and
    /// language: "Not shown while the screen is recorded or shared". A press on the dimmed eye then
    /// shows it under the field, in the error line's place and in `OnSurfaceMuted`, and announces it,
    /// until the capture ends. Without this call the framework says nothing, as it has no words of its
    /// own for it: the eye is dimmed and disabled. A closure follows the signals it reads. On a field
    /// that is not secret it does nothing.
    pub fn reveal_blocked_text(mut self, reason: impl Into<TextValue>) -> Self {
        self.reveal_blocked = Some(reason.into());
        self
    }
}

/// What the eye does while secrets are hidden.
#[derive(Clone, Copy)]
pub(super) struct Blocked {
    /// The user pressed the eye in vain since secrets were hidden.
    asked: Signal<bool>,
    /// The app's reason, while it shows; `None`: the app gave none.
    pub(super) notice: Option<Memo<Option<String>>>,
}

impl Blocked {
    /// For the field of `p`, whose app gave `reason`.
    pub(super) fn new(p: Parts, reason: Option<TextValue>) -> Blocked {
        let (asked, hidden) = (signal(false), p.env.secrets_hidden);
        let read = reason.map(TextValue::into_reader);
        let notice = read.map(|read| memo(move || (hidden.get() && asked.get()).then(|| read())));
        Blocked { asked, notice }
    }

    /// Shows the reason and announces it, at each press.
    fn explain(self) {
        self.asked.set(true);
        if let Some(reason) = self.notice.and_then(|n| n.get_untracked()) {
            announce(reason, Urgency::Assertive);
        }
    }
}

/// The eye at the end of a secret field: a label ("Show" or "Hide", or the words of
/// [`TextField::reveal_text`]) that toggles `revealed`, a
/// toggle button named `reveal_label` ("Show password" when `None`) to accessibility services,
/// disabled with the field. Masks the secret again when it is not in use ([`mask_when_unused`]).
pub(super) fn build_eye(
    cx: &mut BuildCx,
    p: Parts,
    reveal_label: Option<TextValue>,
    reveal_text: Option<(TextValue, TextValue)>,
    blocked: Blocked,
) -> ElementId {
    let Parts {
        field,
        revealed,
        env,
        source,
        enabled,
        ..
    } = p;
    let (focus, hidden) = (env.focus, env.secrets_hidden);
    let name = reveal_label
        .unwrap_or_else(|| TextValue::from(DEFAULT_REVEAL_LABEL))
        .into_reader();
    let (show, hide) = reveal_text.unwrap_or_else(|| (DEFAULT_SHOW.into(), DEFAULT_HIDE.into()));
    let (show, hide) = (show.into_reader(), hide.into_reader());
    let eye = cx.element();
    // Both words are in the eye and only the one for the current state has a height, so the
    // eye is as wide as the wider word in both states and a tap moves nothing.
    let labels = [(show, false), (hide, true)]
        .map(|(read, when_revealed)| word(cx, read, when_revealed, revealed, p));
    cx.set_children(eye, &labels);
    // Material's pattern: one name, and the toggle tells the state ("Show password,
    // toggle button, checked" while shown). The name is read only when the state changes.
    cx.bind_semantics(eye, move || Semantics {
        role: Role::Button,
        label: Some(name()),
        toggled: Some(revealed.get()),
        // One with a reason to give still takes the press that asks for it.
        disabled: !is_enabled(enabled) || (hidden.get() && blocked.notice.is_none()),
        ..Semantics::default()
    });
    style_eye(cx, eye, source, enabled);
    // No tap and no pressed look while the field is disabled.
    if let Some(value) = enabled {
        cx.bind_enabled(eye, value);
    }
    cx.on_tap(eye, move || {
        if hidden.get_untracked() {
            return blocked.explain();
        }
        let show = !revealed.get_untracked();
        revealed.set(show);
        // Shown with the focus elsewhere, the eye takes it, so the secret masks
        // again when the focus moves on.
        let now = focus.get_untracked();
        if show && now != Some(field) && now != Some(eye) {
            focus.set(Some(eye));
        }
    });
    mask_when_unused(cx, field, eye, revealed, env);
    mask_when_hidden(revealed, blocked, hidden);
    eye
}

/// One of the eye's two words, read by `read`: it has its height while `revealed` is
/// `when_revealed` and none otherwise, so it is measured for the eye's width but never drawn.
/// Hidden from accessibility services: the eye's name is [`TextField::reveal_label`].
fn word(
    cx: &mut BuildCx,
    read: Rc<dyn Fn() -> String>,
    when_revealed: bool,
    revealed: Signal<bool>,
    p: Parts,
) -> ElementId {
    let (source, captured) = (p.source, p.env.secrets_hidden);
    let label = cx.text(
        move || read(),
        move || {
            let t = source.get();
            let style = t
                .type_scale
                .get(TypeRole::Label)
                .text_style()
                .with_max_lines(Some(1));
            let color = if captured.get() {
                t.colors.on_surface_muted
            } else {
                t.colors.primary
            };
            (style, color)
        },
    );
    cx.bind_layout(label, move || LayoutStyle {
        height: if revealed.get() == when_revealed {
            Dimension::Auto
        } else {
            Dimension::Dp(0.0)
        },
        ..LayoutStyle::default()
    });
    cx.bind_semantics(label, hidden);
    label
}

/// The eye's pressed and hovered look, focus ring and place: at the field's trailing edge, as tall
/// as the box and as wide as its words need, at least the look's smallest target. Its tap area
/// reaches the target above and below too.
fn style_eye(cx: &mut BuildCx, eye: ElementId, source: ThemeSource, enabled: Option<EnabledValue>) {
    // Its label, the pressed background while a finger is on it and the hover one under a
    // pointer (as a text button), and its focus ring from the keyboard.
    let (pressed, hover) = (signal(false), Hover::new());
    cx.on_press_change(eye, move |down| pressed.set(down));
    hover.follow_while(cx, eye, move || is_enabled(enabled));
    // A button, not text: the field's own cursor ends here.
    cx.set_cursor(eye, Cursor::Default);
    bind_target_reach(cx, eye, source, Reach::Vertical);
    cx.bind_visual(eye, move || {
        let theme = source.get();
        let c = theme.colors;
        let hover = hover.strength(is_enabled(enabled));
        let fill = if pressed.get() {
            Some(c.surface_pressed)
        } else {
            blended(None, c.hover, hover)
        };
        let visual = Visual::default().background(fill).radii([RADIUS.full; 4]);
        focus_ring(visual, &theme, c.surface)
    });
    cx.bind_layout(eye, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            end: Some(0.0),
            top: Some(0.0),
            bottom: Some(0.0),
            ..Offsets::default()
        },
        // As wide as its words need (the app's words may be longer than English's), but at
        // least a touch target; the box keeps that much room at its end.
        min_width: Dimension::Dp(source.get().controls.min_target),
        padding: Edges {
            start: SPACE.xs,
            end: SPACE.xs,
            ..Edges::ZERO
        },
        direction: Direction::Column,
        align_items: Align::Center,
        justify: Justify::Center,
        ..LayoutStyle::default()
    });
}

/// Masks a shown secret when secrets are hidden for a capture, in the frame that follows; it stays
/// masked when they no longer are, and the reason is no longer shown.
fn mask_when_hidden(revealed: Signal<bool>, blocked: Blocked, hidden: Signal<bool>) {
    effect(move || {
        let stale = if hidden.get() {
            revealed
        } else {
            blocked.asked
        };
        if stale.get_untracked() {
            stale.set(false);
        }
    });
}

/// The three effects that mask a shown secret again: the focus leaving, a press outside the
/// field, the background.
fn mask_when_unused(
    cx: &mut BuildCx,
    field: ElementId,
    eye: ElementId,
    revealed: Signal<bool>,
    env: Env,
) {
    let focus = env.focus;
    // A shown secret masks itself again once it is not in use: when
    // the focus moves off the field (its eye is part of it), when the user presses
    // anything outside the field (its eye, handles and menu are in it, so Copy keeps
    // it shown; a press on a button takes no focus), and in the background.
    effect(move || {
        let now = focus.get();
        if now != Some(field) && now != Some(eye) && revealed.get_untracked() {
            revealed.set(false);
        }
    });
    let (press, inside) = (env.press, cx.within(field));
    effect(move || {
        let pressed = press.get();
        if !pressed.is_some_and(&inside) && revealed.get_untracked() {
            revealed.set(false);
        }
    });
    let foreground = env.foreground;
    effect(move || {
        if !foreground.get() && revealed.get_untracked() {
            revealed.set(false);
        }
    });
}
