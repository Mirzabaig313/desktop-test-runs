//! The eye of a secret field, and the effects that mask a shown secret again.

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

const DEFAULT_REVEAL_LABEL: &str = "Show password";
const DEFAULT_SHOW: &str = "Show";
const DEFAULT_HIDE: &str = "Hide";

impl TextField {
    /// The eye's name for screen readers, in place of "Show password", such as "Show code". It is
    /// the same whether the secret shows or not. Never put any part of the secret into it. Does
    /// nothing on a field that is not secret.
    pub fn reveal_label(mut self, label: impl Into<TextValue>) -> Self {
        self.reveal_label = Some(label.into());
        self
    }
}

impl TextField {
    /// The eye's visible words, in place of "Show" and "Hide". Screen readers read
    /// [`TextField::reveal_label`] instead, so set that in the same language. Does nothing on a
    /// field that is not secret.
    pub fn reveal_text(mut self, show: impl Into<TextValue>, hide: impl Into<TextValue>) -> Self {
        self.reveal_text = Some((show.into(), hide.into()));
        self
    }

    /// Says why the eye shows nothing while the screen is recorded, mirrored or shared
    /// ([`Env::secrets_hidden`](framebind_core::Env::secrets_hidden)), such as "Not shown while the
    /// screen is recorded or shared".
    ///
    /// A press on the eye then shows and announces the reason under the field, in place of an
    /// error, until the capture ends. Without this call the eye is disabled during a capture. Does
    /// nothing on a field that is not secret.
    pub fn reveal_blocked_text(mut self, reason: impl Into<TextValue>) -> Self {
        self.reveal_blocked = Some(reason.into());
        self
    }
}

/// What the eye does while secrets are hidden for a capture.
#[derive(Clone, Copy)]
pub(super) struct Blocked {
    /// The user pressed the eye during this capture.
    asked: Signal<bool>,
    /// The app's reason while it shows.
    pub(super) notice: Option<Memo<Option<String>>>,
}

impl Blocked {
    pub(super) fn new(p: Parts, reason: Option<TextValue>) -> Blocked {
        let (asked, hidden) = (signal(false), p.env.secrets_hidden);
        let read = reason.map(TextValue::into_reader);
        let notice = read.map(|read| memo(move || (hidden.get() && asked.get()).then(|| read())));
        Blocked { asked, notice }
    }

    fn explain(self) {
        self.asked.set(true);
        if let Some(reason) = self.notice.and_then(|n| n.get_untracked()) {
            announce(reason, Urgency::Assertive);
        }
    }
}

/// The eye: a word that toggles `revealed`.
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
    // The eye holds both words, and the one that does not apply has no height. It is then as wide
    // as the wider one, and a tap moves nothing.
    let labels = [(show, false), (hide, true)]
        .map(|(read, when_revealed)| word(cx, read, when_revealed, revealed, p));
    cx.set_children(eye, &labels);
    // One name, with the state in the toggle, as in Material.
    cx.bind_semantics(eye, move || Semantics {
        role: Role::Button,
        label: Some(name()),
        toggled: Some(revealed.get()),
        // With a reason to give, the eye still takes the press.
        disabled: !is_enabled(enabled) || (hidden.get() && blocked.notice.is_none()),
        ..Semantics::default()
    });
    style_eye(cx, eye, source, enabled);
    if let Some(value) = enabled {
        cx.bind_enabled(eye, value);
    }
    cx.on_tap(eye, move || {
        if hidden.get_untracked() {
            return blocked.explain();
        }
        let show = !revealed.get_untracked();
        revealed.set(show);
        // The eye takes the focus when it was elsewhere, so the secret is masked when the focus
        // moves on.
        let now = focus.get_untracked();
        if show && now != Some(field) && now != Some(eye) {
            focus.set(Some(eye));
        }
    });
    mask_when_unused(cx, field, eye, revealed, env);
    mask_when_hidden(revealed, blocked, hidden);
    eye
}

/// One of the eye's two words. It has a height only while `revealed` is `when_revealed`.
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

/// The eye is as tall as the box, and at least as wide as the look's smallest target.
fn style_eye(cx: &mut BuildCx, eye: ElementId, source: ThemeSource, enabled: Option<EnabledValue>) {
    let (pressed, hover) = (signal(false), Hover::new());
    cx.on_press_change(eye, move |down| pressed.set(down));
    hover.follow_while(cx, eye, move || is_enabled(enabled));
    // The field's text cursor ends here.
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

/// Masks a shown secret when a capture starts, and drops the reason when it ends.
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

/// Masks a shown secret when the focus leaves the field, on a press outside it, and in the
/// background.
fn mask_when_unused(
    cx: &mut BuildCx,
    field: ElementId,
    eye: ElementId,
    revealed: Signal<bool>,
    env: Env,
) {
    let focus = env.focus;
    // The eye, the handles and the menu are inside the field, so Copy keeps the secret shown. The
    // press is watched as well because a press on a button takes no focus.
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
