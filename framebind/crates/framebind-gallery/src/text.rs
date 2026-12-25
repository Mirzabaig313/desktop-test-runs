//! The Text page: Latin, Japanese, Chinese, Korean, Arabic, digits and emoji (with ZWJ
//! sequences and flags), and a long mixed paragraph that wraps. Each run is drawn with the
//! first font of the system fallback chain that has it.

use framebind_core::View;
use framebind_widgets::{ColorRole, SPACE, TypeRole, card, column, scroll_view, text};

use crate::{Gallery, card_header, color_line, top_bar};

/// Runs in the screen's own scope.
pub(crate) fn screen(g: Gallery) -> impl View {
    column((
        top_bar(g, "Text"),
        scroll_view((column((scripts_card(), emoji_card(g), mixed_card()))
            .gap(SPACE.m)
            .padding(SPACE.l),))
        .under_bars(),
    ))
    .grow(1.0)
}

/// A caption naming the sample, then the sample in body type.
fn sample(name: &'static str, s: &'static str) -> impl View {
    column((
        text(name)
            .style(TypeRole::Caption)
            .color(ColorRole::OnSurfaceMuted),
        text(s),
    ))
}

fn scripts_card() -> impl View {
    card((
        card_header("Scripts", "a font per run"),
        sample("Latin", "The quick brown fox jumps over the lazy dog."),
        sample("Japanese", "日本語のテキスト：ひらがな、カタカナ、漢字。"),
        sample("Chinese", "中文文本：简体中文与繁體中文。"),
        sample("Korean", "한국어 텍스트입니다."),
        sample("Digits", "0123456789 · 3.14159 · 1,234,567"),
        sample("Arabic", "النص العربي ١٢٣"),
    ))
    .gap(SPACE.s)
}

fn emoji_card(g: Gallery) -> impl View {
    let color = g.env.color_emoji;
    card((
        card_header("Emoji", "ZWJ sequences and flags"),
        text(move || color_line(color.get()))
            .style(TypeRole::Label)
            .color(ColorRole::OnSurfaceMuted),
        sample("Faces and hands", "😀 👍 👍🏽 ❤️ 🎉 🚀 🔥 🌈"),
        sample("ZWJ sequence", "👨‍👩‍👧 family, 🧑‍💻 coder"),
        sample("Keycap", "1️⃣"),
        sample("Flags", "🇯🇵 🇩🇪 🇧🇦 🇺🇳"),
    ))
    .gap(SPACE.s)
}

fn mixed_card() -> impl View {
    card((
        card_header("Mixed", "wraps between words"),
        text(
            "Text shows up in many scripts: a meeting on 12 March with 田中さん about \
             the 東京 office 🏢, a recipe for 김치찌개 🍲 that serves 4, a note in 中文 from \
             the Shanghai trip ✈️, and a reminder to call the family 👨‍👩‍👧 before the \
             flight to 🇩🇪 at 07:45. Long lines like this one wrap at the card's edge, and \
             each run keeps the font that covers it.",
        ),
    ))
    .gap(SPACE.s)
}
