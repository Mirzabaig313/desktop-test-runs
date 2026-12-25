//! The Fields page, the Glass tree: four inset groups. "Account" holds form rows (a label at the
//! start, its field after it) for the name, the email and the password with its eye, then
//! Continue; "Note" the echo line and the note; "States" the code, the digits, the nickname with
//! the button that disables it, and the read-only, disabled, error and search fields, in the Soft
//! tree's order; "Keys" the box that takes the arrow keys. A tab root has the large title in the
//! content, so it scrolls away with it; the page pushed from a row has the standard bar with
//! Back.
//!
//! It is a view only: every field and button is a `fields.rs` part over the one [`FieldsState`]
//! the page's root makes, so text typed in one tree shows in the other and the secret rules are
//! the Soft tree's. Left out: the Soft tree's empty space above the note, which puts the note
//! under the phone's keyboard for its scroll test (that test drives the Soft tree).

use framebind_core::{Align, BuildCx, Dimension, ElementId, LayoutStyle, Semantics, View};
use framebind_widgets::{SPACE, TypeRole, column, list_section, row, scroll_view, text, top_bar};

use crate::Gallery;
use crate::fields::{
    FieldsState, code_field, continue_button, digits_field, disable_button, disabled_field,
    echo_text, email_field, error_field, keys_box, keys_hint, name_field, nickname_counter,
    nickname_field, note_field, password_field, read_only_field, search,
};
use crate::home::room_below;
use crate::section::page_bar;

/// The width of a form row's label at font scale 1, in dp: room for "Read only" and "Nickname" in
/// Body type. It grows with the font scale, so a label keeps one line.
const LABEL_DP: f32 = 96.0;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    /// How many times this thread built the Glass Fields page.
    static BUILDS: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(Cell::get)
}

/// The Glass Fields page over `s`: a tab's root, or pushed from a row when `pushed`.
pub(crate) fn tree(g: Gallery, s: FieldsState, pushed: bool) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        #[cfg(test)]
        BUILDS.with(|builds| builds.set(builds.get() + 1));
        let groups = column((
            account_group(g, s),
            note_group(s),
            states_group(s),
            keys_group(s),
            room_below(),
        ))
        .gap(SPACE.m)
        .padding_xy(SPACE.l, 0.0);
        if pushed {
            column((
                page_bar(g, "Fields", true),
                scroll_view((groups,)).under_bars(),
            ))
            .grow(1.0)
            .build(cx)
        } else {
            column((scroll_view((column((top_bar("Fields").large(), groups)),)).under_bars(),))
                .grow(1.0)
                .build(cx)
        }
    }
}

/// Name, Email and Password as form rows, then Continue.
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

/// The echo line over the note.
fn note_group(s: FieldsState) -> impl View {
    list_section(
        "Note",
        (padded(column((echo_text(s), note_field(s))).gap(SPACE.s)),),
    )
}

/// The field states, in the Soft tree's order.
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

/// The box that takes the arrow keys.
fn keys_group(s: FieldsState) -> impl View {
    list_section(
        "Keys",
        (padded(column((keys_hint(), keys_box(s))).gap(SPACE.s)),),
    )
}

/// A form row: `label` at the start, `field` taking the rest of the row. The field names itself
/// to accessibility services, so the label is hidden from them and read once.
fn form_row(label: &'static str, field: impl View + 'static) -> impl View {
    padded(
        row((row_label(label), column((field,)).grow(1.0)))
            .align(Align::Center)
            .gap(SPACE.m),
    )
}

/// A form row's label, in Body type, at the width that lines the fields up: [`LABEL_DP`] times
/// the font scale, read in a layout binding, so a font scale change lays it out again and builds
/// nothing.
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
        cx.bind_semantics(slot, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        slot
    }
}

/// `content` with a group row's padding, as the Glass home's rows that are not list rows.
fn padded(content: impl View + 'static) -> impl View {
    column((content,)).padding_xy(SPACE.l, SPACE.s)
}
