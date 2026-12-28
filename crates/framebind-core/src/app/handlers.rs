//! The handler slots of an [`Element`], for [`App::call`](super::App) to take a handler out and put
//! it back. `None` for an element without any.

use crate::element::{
    ActionHandler, ActivateHandler, AdjustHandler, BackHandler, DownHandler, Element, HoverHandler,
    KeyHandler, LongPressHandler, MenuHandler, PanHandler, PointHandler, PressHandler,
    RevealHandler, ScrollInputHandler, ScrollPageHandler, TapHandler,
};

pub(super) fn tap_slot(e: &mut Element) -> Option<&mut Option<TapHandler>> {
    Some(&mut e.rare.made()?.on_tap)
}

pub(super) fn tap_at_slot(e: &mut Element) -> Option<&mut Option<PointHandler>> {
    Some(&mut e.rare.made()?.on_tap_at)
}

pub(super) fn double_tap_slot(e: &mut Element) -> Option<&mut Option<PointHandler>> {
    Some(&mut e.rare.made()?.on_double_tap_at)
}

pub(super) fn long_press_at_slot(e: &mut Element) -> Option<&mut Option<PointHandler>> {
    Some(&mut e.rare.made()?.on_long_press_at)
}

pub(super) fn press_slot(e: &mut Element) -> Option<&mut Option<PressHandler>> {
    Some(&mut e.rare.made()?.on_press)
}

pub(super) fn long_press_slot(e: &mut Element) -> Option<&mut Option<LongPressHandler>> {
    Some(&mut e.rare.made()?.on_long_press)
}

pub(super) fn long_press_drag_slot(e: &mut Element) -> Option<&mut Option<PanHandler>> {
    Some(&mut e.rare.made()?.on_long_press_drag)
}

pub(super) fn pan_slot(e: &mut Element) -> Option<&mut Option<PanHandler>> {
    Some(&mut e.rare.made()?.on_pan)
}

pub(super) fn down_slot(e: &mut Element) -> Option<&mut Option<DownHandler>> {
    Some(&mut e.rare.made()?.on_down)
}

pub(super) fn hover_slot(e: &mut Element) -> Option<&mut Option<HoverHandler>> {
    Some(&mut e.rare.made()?.on_hover_change)
}

pub(super) fn back_slot(e: &mut Element) -> Option<&mut Option<BackHandler>> {
    Some(&mut e.rare.made()?.on_back)
}

pub(super) fn ime_action_slot(e: &mut Element) -> Option<&mut Option<ActionHandler>> {
    Some(&mut e.rare.made()?.on_ime_action)
}

pub(super) fn menu_slot(e: &mut Element) -> Option<&mut Option<MenuHandler>> {
    Some(&mut e.rare.made()?.on_menu)
}

pub(super) fn reveal_slot(e: &mut Element) -> Option<&mut Option<RevealHandler>> {
    Some(&mut e.rare.made()?.on_reveal)
}

pub(super) fn activate_slot(e: &mut Element) -> Option<&mut Option<ActivateHandler>> {
    Some(&mut e.rare.made()?.on_activate)
}

pub(super) fn scroll_page_slot(e: &mut Element) -> Option<&mut Option<ScrollPageHandler>> {
    Some(&mut e.rare.made()?.on_scroll_page)
}

pub(super) fn scroll_input_slot(e: &mut Element) -> Option<&mut Option<ScrollInputHandler>> {
    Some(&mut e.rare.made()?.on_scroll_input)
}

pub(super) fn context_key_slot(e: &mut Element) -> Option<&mut Option<ActivateHandler>> {
    Some(&mut e.rare.made()?.on_context_key)
}

pub(super) fn key_slot(e: &mut Element) -> Option<&mut Option<KeyHandler>> {
    Some(&mut e.rare.made()?.on_key)
}

pub(super) fn adjust_slot(e: &mut Element) -> Option<&mut Option<AdjustHandler>> {
    Some(&mut e.rare.made()?.on_adjust)
}

pub(super) fn secondary_click_slot(e: &mut Element) -> Option<&mut Option<PointHandler>> {
    Some(&mut e.rare.made()?.on_secondary_click_at)
}
