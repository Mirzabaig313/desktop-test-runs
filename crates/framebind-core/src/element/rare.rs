//! What few elements have, kept apart so that the others stay small.

use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use framebind_layout::LayoutFrame;

use super::{
    ActionHandler, ActivateHandler, AdjustHandler, ArrowHandler, BackHandler, DownHandler,
    HoverHandler, KeyHandler, LongPressHandler, MenuHandler, MenuKeys, PanHandler, PointHandler,
    PressHandler, RevealBelow, RevealHandler, ScrollInputHandler, ScrollPageHandler, ShortcutSlot,
    TapHandler,
};
use crate::activation::EnabledValue;
use crate::gesture::Axis;
use crate::reactive::{Scope, Signal};
use crate::semantics::A11yAction;
use crate::text_input::{EditFilter, TextInputSlot};

/// The handlers and other parts that most elements do without.
pub(crate) struct Rare {
    pub on_tap: Option<TapHandler>,
    pub on_tap_at: Option<PointHandler>,
    pub on_double_tap_at: Option<PointHandler>,
    pub on_press: Option<PressHandler>,
    pub on_long_press: Option<LongPressHandler>,
    pub on_long_press_at: Option<PointHandler>,
    /// Gets the moves after the element's long press won.
    pub on_long_press_drag: Option<PanHandler>,
    pub on_pan: Option<PanHandler>,
    /// The axis `on_pan` follows.
    pub pan_axis: Axis,
    /// Called when a touch goes down on the element or below it, and when one it swallowed ends.
    pub on_down: Option<DownHandler>,
    pub on_hover_change: Option<HoverHandler>,
    pub on_back: Option<BackHandler>,
    pub back_enabled: Option<Signal<bool>>,
    /// The element's layout frame, made on first request.
    pub frame_signal: Option<Signal<LayoutFrame>>,
    pub text_input: Option<TextInputSlot>,
    pub on_ime_action: Option<ActionHandler>,
    pub on_menu: Option<MenuHandler>,
    /// Shared, so it runs with no tree borrow held.
    pub edit_filter: Option<Rc<EditFilter>>,
    /// Scrolls to show the focused element.
    pub on_reveal: Option<RevealHandler>,
    pub reveal_below: Option<RevealBelow>,
    /// What an accessibility click does.
    pub on_activate: Option<ActivateHandler>,
    pub on_scroll_page: Option<ScrollPageHandler>,
    pub on_scroll_input: Option<ScrollInputHandler>,
    /// The axis `on_scroll_input` follows.
    pub scroll_input_axis: Axis,
    pub on_secondary_click_at: Option<PointHandler>,
    pub on_context_key: Option<ActivateHandler>,
    pub on_key: Option<KeyHandler>,
    pub menu_keys: Option<MenuKeys>,
    pub on_arrow: Option<ArrowHandler>,
    pub on_adjust: Option<AdjustHandler>,
    /// At most one for each key with its modifiers.
    pub shortcuts: Vec<ShortcutSlot>,
    /// `(offset, max)` along the scroll axis, in dp.
    pub scroll_position: Option<(f32, f32)>,
    pub a11y_actions: Vec<A11yAction>,
    /// `None` runs the activation handlers always.
    pub enabled: Option<EnabledValue>,
    // As the bindings of `Element`.
    pub transform_binding: Option<Scope>,
    pub pass_through_binding: Option<Scope>,
    pub hit_outset_binding: Option<Scope>,
    pub editable_binding: Option<Scope>,
    pub scroll_position_binding: Option<Scope>,
}

impl Rare {
    const NONE: Rare = Rare {
        on_tap: None,
        on_tap_at: None,
        on_double_tap_at: None,
        on_press: None,
        on_long_press: None,
        on_long_press_at: None,
        on_long_press_drag: None,
        on_pan: None,
        pan_axis: Axis::Both,
        on_down: None,
        on_hover_change: None,
        on_back: None,
        back_enabled: None,
        frame_signal: None,
        text_input: None,
        on_ime_action: None,
        on_menu: None,
        edit_filter: None,
        on_reveal: None,
        reveal_below: None,
        on_activate: None,
        on_scroll_page: None,
        on_scroll_input: None,
        scroll_input_axis: Axis::Both,
        on_secondary_click_at: None,
        on_context_key: None,
        on_key: None,
        menu_keys: None,
        on_arrow: None,
        on_adjust: None,
        shortcuts: Vec::new(),
        scroll_position: None,
        a11y_actions: Vec::new(),
        enabled: None,
        transform_binding: None,
        pass_through_binding: None,
        hit_outset_binding: None,
        editable_binding: None,
        scroll_position_binding: None,
    };
}

/// An element's [`Rare`]. It reads as one with nothing in it until something is written, which
/// makes the box.
#[derive(Default)]
pub(crate) struct RareBox(Option<Box<Rare>>);

impl RareBox {
    /// For a change of what is there already. `None` when nothing is, and no box is made.
    pub(crate) fn made(&mut self) -> Option<&mut Rare> {
        self.0.as_deref_mut()
    }

    #[cfg(test)]
    pub(crate) fn is_made(&self) -> bool {
        self.0.is_some()
    }
}

impl Deref for RareBox {
    type Target = Rare;

    fn deref(&self) -> &Rare {
        const EMPTY: &Rare = &Rare::NONE;
        self.0.as_deref().unwrap_or(EMPTY)
    }
}

impl DerefMut for RareBox {
    fn deref_mut(&mut self) -> &mut Rare {
        self.0.get_or_insert_with(|| Box::new(Rare::NONE))
    }
}
