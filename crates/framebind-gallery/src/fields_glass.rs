//! The Fields page in the Glass layout: five inset groups of form rows, over the state and the
//! field functions of `fields.rs`.

use framebind_core::{Align, BuildCx, Dimension, ElementId, LayoutStyle, View};
use framebind_widgets::{SPACE, TypeRole, column, list_section, row, text, top_bar};

use crate::fields::{
    FieldsState, capture_choice, code_field, continue_button, digits_field, disable_button,
    disabled_field, echo_text, email_field, error_field, keys_box, keys_hint, name_field,
    nickname_counter, nickname_field, note_field, password_field, read_only_field, search,
};
use crate::home::room_below;
use crate::layout::{fixed_bar_page, page_bar, scrolling_title_page};
use crate::{Gallery, hide_from_readers};

/// A label's width at font scale 1, in dp. "Read only" and "Nickname" fit on one line.
const LABEL_DP: f32 = 96.0;

pub(crate) fn tree(g: Gallery, s: FieldsState, pushed: bool) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        #[cfg(test)]
        crate::build_counts::bump(crate::build_counts::Tree::FieldsGlass);
        let groups = (
            account_group(g, s),
            note_group(s),
            capture_group(g),
            states_group(s),
            keys_group(s),
            room_below(),
        );
        if pushed {
            fixed_bar_page(page_bar(g, "Fields", true), groups, None).build(cx)
        } else {
            scrolling_title_page(top_bar("Fields").large(), groups, None).build(cx)
        }
    }
}

fn account_group(g: Gallery, s: FieldsState) -> impl View {
    list_section(
        "Account",
        (
            form_row("Name", name_field(s)),
            form_row("Email", email_field(s)),
            form_row("Password", password_field(g, s)),
            padded(row((continue_button(g, s),))),
        ),
    )
}

fn note_group(s: FieldsState) -> impl View {
    list_section(
        "Note",
        (padded(column((echo_text(s), note_field(s))).gap(SPACE.s)),),
    )
}

fn states_group(s: FieldsState) -> impl View {
    list_section(
        "States",
        (
            form_row("Code", code_field(s)),
            form_row("Digits", digits_field(s)),
            form_row("Nickname", nickname_field(s)),
            padded(nickname_counter(s)),
            padded(row((disable_button(s),))),
            form_row("Read only", read_only_field(s)),
            form_row("Disabled", disabled_field(s)),
            form_row("Error", error_field(s)),
            form_row("Search", search(s)),
        ),
    )
}

fn keys_group(s: FieldsState) -> impl View {
    list_section(
        "Keys",
        (padded(column((keys_hint(), keys_box(s))).gap(SPACE.s)),),
    )
}

fn capture_group(g: Gallery) -> impl View {
    list_section("Screen capture", (padded(capture_choice(g)),))
}

/// `label` beside `field`. The field names itself, so the label is hidden from screen readers.
fn form_row(label: &'static str, field: impl View + 'static) -> impl View {
    padded(
        row((row_label(label), column((field,)).grow(1.0)))
            .align(Align::Center)
            .gap(SPACE.m),
    )
}

/// The label at [`LABEL_DP`] times the font scale, which the layout binding tracks.
fn row_label(label: &'static str) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let words = text(label).style(TypeRole::Body).build(cx);
        let slot = cx.element();
        let font_scale = cx.env().font_scale;
        cx.set_children(slot, &[words]);
        cx.bind_layout(slot, move || LayoutStyle {
            width: Dimension::Dp(LABEL_DP * font_scale.get()),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        hide_from_readers(cx, slot);
        slot
    }
}

fn padded(content: impl View + 'static) -> impl View {
    column((content,)).padding_xy(SPACE.l, SPACE.s)
}
