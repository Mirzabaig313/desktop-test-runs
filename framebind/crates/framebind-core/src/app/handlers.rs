//! The handler slots of an [`Element`], one function per kind, for [`App::call`](super::App)
//! and its siblings to take a handler out and put it back.

use crate::element::{
    ActionHandler, ActivateHandler, AdjustHandler, BackHandler, DownHandler, Element, HoverHandler,
    KeyHandler, LongPressHandler, MenuHandler, PanHandler, PointHandler, PressHandler,
    RevealHandler, ScrollInputHandler, ScrollPageHandler, TapHandler,
};

pub(super) fn tap_slot(e: &mut Element) -> &mut Option<TapHandler> {
    &mut e.on_tap
}

pub(super) fn tap_at_slot(e: &mut Element) -> &mut Option<PointHandler> {
    &mut e.on_tap_at
}

pub(super) fn double_tap_slot(e: &mut Element) -> &mut Option<PointHandler> {
    &mut e.on_double_tap_at
}

pub(super) fn long_press_at_slot(e: &mut Element) -> &mut Option<PointHandler> {
    &mut e.on_long_press_at
}

pub(super) fn press_slot(e: &mut Element) -> &mut Option<PressHandler> {
    &mut e.on_press
}

pub(super) fn long_press_slot(e: &mut Element) -> &mut Option<LongPressHandler> {
    &mut e.on_long_press
}

pub(super) fn long_press_drag_slot(e: &mut Element) -> &mut Option<PanHandler> {
    &mut e.on_long_press_drag
}

pub(super) fn pan_slot(e: &mut Element) -> &mut Option<PanHandler> {
    &mut e.on_pan
}

pub(super) fn down_slot(e: &mut Element) -> &mut Option<DownHandler> {
    &mut e.on_down
}

pub(super) fn hover_slot(e: &mut Element) -> &mut Option<HoverHandler> {
    &mut e.on_hover_change
}

pub(super) fn back_slot(e: &mut Element) -> &mut Option<BackHandler> {
    &mut e.on_back
}

pub(super) fn ime_action_slot(e: &mut Element) -> &mut Option<ActionHandler> {
    &mut e.on_ime_action
}

pub(super) fn menu_slot(e: &mut Element) -> &mut Option<MenuHandler> {
    &mut e.on_menu
}

pub(super) fn reveal_slot(e: &mut Element) -> &mut Option<RevealHandler> {
    &mut e.on_reveal
}

pub(super) fn activate_slot(e: &mut Element) -> &mut Option<ActivateHandler> {
    &mut e.on_activate
}

pub(super) fn scroll_page_slot(e: &mut Element) -> &mut Option<ScrollPageHandler> {
    &mut e.on_scroll_page
}

pub(super) fn scroll_input_slot(e: &mut Element) -> &mut Option<ScrollInputHandler> {
    &mut e.on_scroll_input
}

pub(super) fn context_key_slot(e: &mut Element) -> &mut Option<ActivateHandler> {
    &mut e.on_context_key
}

pub(super) fn key_slot(e: &mut Element) -> &mut Option<KeyHandler> {
    &mut e.on_key
}

pub(super) fn adjust_slot(e: &mut Element) -> &mut Option<AdjustHandler> {
    &mut e.on_adjust
}
