//! What the Fields and Lab pages (the Soft trees) share: the page's top bar, and a labelled
//! section for a group that is not a list of rows (fields in a card, buttons in a card).

use framebind_core::{
    Align, BuildCx, Direction, Edges, ElementId, LayoutStyle, Role, Semantics, View,
};
use framebind_widgets::{TopBar, TypeRole, theme_source, top_bar};

use crate::Gallery;

/// How far a section's label sits in from the card's edge, and the space under it, in dp: the
/// numbers of a `list_section`'s label line, so a section here lines up with one.
const LABEL_INSET_DP: f32 = 4.0;
const LABEL_GAP_DP: f32 = 8.0;

/// The weight of a section's label.
const LABEL_WEIGHT: u16 = 500;

/// A tab root's top bar is the large title; the same page pushed from a row has the standard
/// bar with Back, which pops it.
pub(crate) fn page_bar(g: Gallery, title: &'static str, pushed: bool) -> TopBar {
    let bar = top_bar(title);
    if pushed { bar.back(g.nav) } else { bar.large() }
}

/// A section: the `label` in caption type, with `hint` at the end of its line when there is
/// one, above `body`, which is the section's card. To accessibility services it is a group named
/// by the label; the visible label and hint are not read again.
pub(crate) fn section(
    label: &'static str,
    hint: Option<&'static str>,
    body: impl View,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let header = label_line(cx, label, hint);
        let body = body.build(cx);
        let section = cx.element();
        cx.set_children(section, &[header, body]);
        cx.bind_layout(section, || LayoutStyle {
            direction: Direction::Column,
            ..LayoutStyle::default()
        });
        cx.bind_semantics(section, move || Semantics {
            role: Role::Group,
            label: Some(label.to_owned()),
            ..Semantics::default()
        });
        section
    }
}

/// The label line: the label, then the hint pushed to the end, with the gap above that
/// separates a section from the one before it.
fn label_line(cx: &mut BuildCx, label: &'static str, hint: Option<&'static str>) -> ElementId {
    let source = theme_source(cx);
    let caption = move |cx: &mut BuildCx, content: &'static str, weight: Option<u16>| {
        cx.text(
            move || content.to_owned(),
            move || {
                let theme = source.get();
                let mut style = theme.type_scale.get(TypeRole::Caption);
                if let Some(weight) = weight {
                    style = style.with_weight(weight);
                }
                (style.text_style(), theme.colors.on_surface_muted)
            },
        )
    };
    let mut parts = vec![caption(cx, label, Some(LABEL_WEIGHT))];
    if let Some(hint) = hint {
        let gap = cx.element();
        cx.bind_layout(gap, || LayoutStyle {
            grow: 1.0,
            ..LayoutStyle::default()
        });
        parts.push(gap);
        parts.push(caption(cx, hint, None));
    }
    let line = cx.element();
    cx.set_children(line, &parts);
    cx.bind_layout(line, move || LayoutStyle {
        direction: Direction::Row,
        align_items: Align::Center,
        padding: Edges {
            top: source.get().controls.list.section_gap,
            bottom: LABEL_GAP_DP,
            start: LABEL_INSET_DP,
            end: LABEL_INSET_DP,
        },
        ..LayoutStyle::default()
    });
    cx.bind_semantics(line, || Semantics {
        hidden: true,
        ..Semantics::default()
    });
    line
}
