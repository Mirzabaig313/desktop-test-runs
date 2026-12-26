// The Text page's strings (crates/framebind-gallery/src/text.rs). TextSamplesTests parses text.rs
// and fails when a string differs. No SwiftUI import, so `swift test` can read it.

/// A caption naming the sample, then the sample.
struct TextSample: Equatable {
    let label: String
    let text: String
}

enum TextSamples {
    /// The three cards' title and status, in page order.
    static let cardHeaders = [
        ("Scripts", "a font per run"),
        ("Emoji", "ZWJ sequences and flags"),
        ("Mixed", "wraps between words"),
    ]

    static let scripts = [
        TextSample(label: "Latin", text: "The quick brown fox jumps over the lazy dog."),
        TextSample(label: "Japanese", text: "日本語のテキスト：ひらがな、カタカナ、漢字。"),
        TextSample(label: "Chinese", text: "中文文本：简体中文与繁體中文。"),
        TextSample(label: "Korean", text: "한국어 텍스트입니다."),
        TextSample(label: "Digits", text: "0123456789 · 3.14159 · 1,234,567"),
        TextSample(label: "Arabic", text: "النص العربي ١٢٣"),
    ]

    static let emoji = [
        TextSample(label: "Faces and hands", text: "😀 👍 👍🏽 ❤️ 🎉 🚀 🔥 🌈"),
        TextSample(label: "ZWJ sequence", text: "👨‍👩‍👧 family, 🧑‍💻 coder"),
        TextSample(label: "Keycap", text: "1️⃣"),
        TextSample(label: "Flags", text: "🇯🇵 🇩🇪 🇧🇦 🇺🇳"),
    ]

    /// Every `sample` of the gallery's page, in order.
    static var allSamples: [TextSample] { scripts + emoji }

    static let mixed =
        "Text shows up in many scripts: a meeting on 12 March with 田中さん about "
        + "the 東京 office 🏢, a recipe for 김치찌개 🍲 that serves 4, a note in 中文 from "
        + "the Shanghai trip ✈️, and a reminder to call the family 👨‍👩‍👧 before the "
        + "flight to 🇩🇪 at 07:45. Long lines like this one wrap at the card's edge, and "
        + "each run keeps the font that covers it."
}
