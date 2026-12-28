import CoreText
import Foundation
import FramebindHostFFI

/// A font face for Rust: UTF-8 without a NUL, and a `FRAMEBIND_FONT_*` kind.
struct FontFile {
    let path: [UInt8]
    let postscriptName: [UInt8]
    let kind: Int32
}

/// Asks CoreText for the system font and for the fonts of the scripts it lacks. Rust checks the
/// paths, merges faces and orders them by the user's language.
enum FontDiscovery {
    private struct Probe {
        let sample: String
        let language: String?
        let kind: Int32
    }

    /// The three Chinese probes differ by language only, since Han fonts share their characters.
    private static let probes = [
        Probe(sample: "あ", language: "ja", kind: FRAMEBIND_FONT_PROBE_JAPANESE),
        Probe(sample: "个", language: "zh-Hans", kind: FRAMEBIND_FONT_PROBE_CHINESE_SIMPLIFIED),
        Probe(sample: "個", language: "zh-Hant", kind: FRAMEBIND_FONT_PROBE_CHINESE_TRADITIONAL),
        Probe(sample: "個", language: "zh-HK", kind: FRAMEBIND_FONT_PROBE_CHINESE_HONG_KONG),
        Probe(sample: "한", language: "ko", kind: FRAMEBIND_FONT_PROBE_KOREAN),
        Probe(sample: "ก", language: "th", kind: FRAMEBIND_FONT_PROBE_THAI),
        Probe(sample: "क", language: "hi", kind: FRAMEBIND_FONT_PROBE_DEVANAGARI),
        Probe(sample: "😀", language: nil, kind: FRAMEBIND_FONT_PROBE_EMOJI),
    ]

    /// The system font, the files of its cascade list and one font for each probe. The cascade is
    /// cut to fit `FRAMEBIND_MAX_FONT_ENTRIES`, so no probe is dropped. Nil when the system font
    /// has no file.
    static func chain(languages: [String] = Locale.preferredLanguages) -> [FontFile]? {
        guard let ui = CTFontCreateUIFontForLanguage(.system, 0, nil),
            let primary = file(of: ui, kind: FRAMEBIND_FONT_PRIMARY)
        else { return nil }
        let room = Int(FRAMEBIND_MAX_FONT_ENTRIES) - 1 - probes.count
        let cascade = cascadeFiles(of: ui, languages: languages).prefix(room)
        let probeFiles = probes.compactMap { probe in
            file(of: probed(ui, probe), kind: probe.kind)
        }
        return [primary] + cascade + probeFiles
    }

    /// Leaves out Apple's virtual fonts, such as `.AppleJapaneseFont`, which have no file. The
    /// probes find the files behind them.
    private static func cascadeFiles(of ui: CTFont, languages: [String]) -> [FontFile] {
        let list = CTFontCopyDefaultCascadeListForLanguages(ui, languages as CFArray)
        let descriptors = (list as? [CTFontDescriptor]) ?? []
        return descriptors.compactMap { descriptor in
            file(of: CTFontCreateWithFontDescriptor(descriptor, 0, nil), kind: FRAMEBIND_FONT_FALLBACK)
        }
    }

    private static func probed(_ ui: CTFont, _ probe: Probe) -> CTFont {
        let range = CFRange(location: 0, length: probe.sample.utf16.count)
        return CTFontCreateForStringWithLanguage(ui, probe.sample as CFString, range, probe.language as CFString?)
    }

    private static func file(of font: CTFont, kind: Int32) -> FontFile? {
        guard let url = CTFontCopyAttribute(font, kCTFontURLAttribute) as? URL else { return nil }
        let postscriptName = CTFontCopyPostScriptName(font) as String
        return FontFile(path: Array(url.path.utf8), postscriptName: Array(postscriptName.utf8), kind: kind)
    }
}
