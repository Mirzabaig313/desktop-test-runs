//! The slots a search field adds to a text field: a leading icon, a clear button at the end
//! that shows while there is text, and Escape clearing the text while the field has the focus.
//! They are crate-private: [`TextField`] has no public option for them.

use framebind_core::{
    Align, BuildCx, Cursor, Dimension, Direction, Edges, ElementId, EnabledValue, Justify, Key,
    LayoutStyle, Memo, Modifiers, Offsets, Position, Role, Semantics, Visual, memo, signal,
    untrack,
};

use super::{Parts, Reader, TextField, edit, is_enabled};
use crate::containers::hidden;
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended};
use crate::icons;
use crate::theme::RADIUS;

/// The side of the leading icon and of the clear button's icon, in dp. An icon is drawn at the
/// size its caller picks, so it does not follow the density.
const ICON_DP: f32 = 18.0;

/// What a search field adds to its text field.
pub(crate) struct Slots {
    /// The accessibility name of the box; `None`: the placeholder.
    name: Option<Reader>,
    /// The accessibility name of the clear button.
    clear_label: Reader,
}

impl TextField {
    /// Makes the field a search field: the look's search shape, a leading magnifier, a clear
    /// button while there is text, and Escape that clears it. `name` is the box's accessibility
    /// name in place of the placeholder, and `clear_label` the clear button's.
    pub(crate) fn with_search_slots(mut self, name: Option<Reader>, clear_label: Reader) -> Self {
        self.slots = Some(Slots { name, clear_label });
        self
    }
}

impl Slots {
    /// The clear button's accessibility name.
    pub(super) fn clear_label(&self) -> Reader {
        self.clear_label.clone()
    }

    /// The box's accessibility name: the search field's own, else `placeholder`.
    pub(super) fn name_or(&self, placeholder: Option<Reader>) -> Option<Reader> {
        self.name.clone().or(placeholder)
    }
}

/// The leading magnifier, in `OnSurfaceFaint`, hidden from accessibility services (the box is
/// named already).
pub(super) fn build_leading(cx: &mut BuildCx, p: Parts) -> ElementId {
    let source = p.source;
    let glyph = cx.icon(icons::SEARCH, ICON_DP, move || {
        source.get().colors.on_surface_faint
    });
    cx.bind_semantics(glyph, hidden);
    glyph
}

/// The clear button's slot at the box's end, and Escape: the slot is an empty absolute box that
/// builds the button only while the buffer holds text, and a second one that binds Escape only
/// while the field has the focus and holds text.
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

/// The button: an `x` in a circle as wide as the box is tall, pressed fill while a finger is on
/// it and `Hover` under a pointer, tapped over the look's target above and below. It empties the
/// buffer and takes no focus, so a field that had the focus keeps it and its keyboard.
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
    cx.bind_hit_outset(root, move || {
        let controls = source.get().controls;
        let side = ((controls.min_target - controls.control_height) / 2.0).max(0.0);
        Edges {
            top: side,
            bottom: side,
            ..Edges::ZERO
        }
    });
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
    // A button, not text: the field's own cursor ends here.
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

/// An empty box that holds Escape's binding while the field has the focus and holds text, so a
/// key the field did not take is only swallowed when it clears something.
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
