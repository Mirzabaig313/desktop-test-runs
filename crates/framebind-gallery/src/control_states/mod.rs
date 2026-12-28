//! The controls on the Widgets page: one card per control, with a row for each state.

use framebind_core::View;
use framebind_widgets::{SPACE, column};

mod avatar;
mod checkbox;
mod chip;
mod grouped_list;
mod radio;
mod search_field;
mod slider;
mod switch;
mod tab_bar;
#[cfg(test)]
mod tests;
mod tokens;
mod top_bar;

pub(crate) fn section() -> impl View {
    column((
        tokens::tokens_card(),
        top_bar::top_bar_card(),
        switch::switch_card(),
        chip::chip_card(),
        avatar::avatar_card(),
        grouped_list::grouped_list_card(),
        search_field::search_field_card(),
        tab_bar::tab_bar_card(),
        checkbox::checkbox_card(),
        radio::radio_card(),
        slider::slider_card(),
    ))
    .gap(SPACE.m)
}
