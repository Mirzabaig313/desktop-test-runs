//! What a search field adds to a text field: a magnifier, a button that clears the text, and
//! Escape, which does the same.

use framebind_core::{
    Align, BuildCx, Cursor, Dimension, Direction, ElementId, EnabledValue, Justify, Key,
    LayoutStyle, Memo, Modifiers, Offsets, Position, Role, Semantics, Visual, memo, signal,
    untrack,
};

use super::{Parts, Reader, TextField, edit, is_enabled};
use crate::containers::hidden;
use crate::controls::{Reach, bind_target_reach};
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended};
use crate::icons;
use crate::theme::RADIUS;

/// In dp, at every density.
const ICON_DP: f32 = 18.0;

pub(crate) struct Slots {
    /// `None` is the placeholder.
    name: Option<Reader>,
    clear_label: Reader,
}

impl TextField {
    /// `name` replaces the placeholder as the box's name for screen readers. `clear_label` is the
    /// clear button's.
    pub(crate) fn with_search_slots(mut self, name: Option<Reader>, clear_label: Reader) -> Self {
        self.slots = Some(Slots { name, clear_label });
        self
    }
}

impl Slots {
    pub(super) fn clear_label(&self) -> Reader {
        self.clear_label.clone()
    }

    pub(super) fn name_or(&self, placeholder: Option<Reader>) -> Option<Reader> {
        self.name.clone().or(placeholder)
    }
}

pub(super) fn build_leading(cx: &mut BuildCx, p: Parts) -> ElementId {
    let source = p.source;
    let glyph = cx.icon(icons::SEARCH, ICON_DP, move || {
        source.get().colors.on_surface_faint
    });
    cx.bind_semantics(glyph, hidden);
    glyph
}

/// The clear button and Escape's binding. Each is in a slot that is empty while it has nothing to
/// do.
pub(super) fn build_clear(
    cx: &mut BuildCx,
    p: Parts,
    clear_label: Reader,
    enabled: Option<EnabledValue>,
) -> [ElementId; 2] {
    let empty = p.empty;
    let has_text = memo(move || !empty.get());
    let slot = cx.element();
    cx.bind_layout(slot, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            end: Some(0.0),
            top: Some(0.0),
            bottom: Some(0.0),
            ..Offsets::default()
        },
        direction: Direction::Row,
        align_items: Align::Center,
        ..LayoutStyle::default()
    });
    cx.bind_children(slot, move |cx| {
        if !has_text.get() {
            return Vec::new();
        }
        let label = clear_label.clone();
        vec![untrack(|| clear_button(cx, p, label, enabled))]
    });
    [slot, escape_slot(cx, p, has_text)]
}

/// Empties the buffer. It takes no focus, so the field keeps its keyboard.
fn clear_button(
    cx: &mut BuildCx,
    p: Parts,
    label: Reader,
    enabled: Option<EnabledValue>,
) -> ElementId {
    let (source, buffer) = (p.source, p.buffer);
    let (pressed, hover) = (signal(false), Hover::new());
    let root = cx.element();
    let glyph = cx.icon(icons::X, ICON_DP, move || {
        source.get().colors.on_surface_faint
    });
    cx.bind_semantics(glyph, hidden);
    cx.set_children(root, &[glyph]);
    cx.bind_layout(root, move || {
        let side = source.get().controls.control_height;
        LayoutStyle {
            align_items: Align::Center,
            justify: Justify::Center,
            width: Dimension::Dp(side),
            height: Dimension::Dp(side),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    bind_target_reach(cx, root, source, Reach::Vertical);
    cx.bind_visual(root, move || {
        let theme = source.get();
        let c = theme.colors;
        let hover = hover.strength(is_enabled(enabled));
        let fill = if pressed.get() {
            Some(c.fill_pressed)
        } else {
            blended(None, c.hover, hover)
        };
        let visual = Visual::default().background(fill).radii([RADIUS.full; 4]);
        focus_ring(visual, &theme, c.get(theme.controls.search.fill))
    });
    if let Some(value) = enabled {
        cx.bind_enabled(root, value);
    }
    cx.on_press_change(root, move |down| pressed.set(down));
    hover.follow_while(cx, root, move || is_enabled(enabled));
    // The field's text cursor ends here.
    cx.set_cursor(root, Cursor::Default);
    cx.on_tap(root, move || edit(buffer, |b| b.set_text("")));
    cx.bind_semantics(root, move || Semantics {
        role: Role::Button,
        label: Some(label()),
        disabled: !is_enabled(enabled),
        ..Semantics::default()
    });
    root
}

/// Binds Escape only while it has something to clear, so the key is not swallowed otherwise.
fn escape_slot(cx: &mut BuildCx, p: Parts, has_text: Memo<bool>) -> ElementId {
    let (focused, buffer) = (p.focused, p.buffer);
    let active = memo(move || focused.get() && has_text.get());
    let slot = cx.element();
    cx.bind_layout(slot, || LayoutStyle {
        position: Position::Absolute,
        width: Dimension::Dp(0.0),
        height: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    cx.bind_children(slot, move |cx| {
        if !active.get() {
            return Vec::new();
        }
        let holder = cx.element();
        untrack(|| {
            cx.on_shortcut(holder, Key::Escape, Modifiers::default(), move || {
                edit(buffer, |b| b.set_text(""));
            });
        });
        vec![holder]
    });
    slot
}
