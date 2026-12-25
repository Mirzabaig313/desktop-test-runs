import CoreText
import Foundation
import FramebindHostFFI

/// A font face as the C function takes it: UTF-8 bytes, not NUL-terminated, and the entry's kind
/// (`FRAMEBIND_FONT_*`).
struct FontFile {
    let path: [UInt8]
    let postscriptName: [UInt8]
    let kind: Int32
}

/// Asks CoreText which files draw the scripts the primary font lacks. It reports paths and names
/// and trusts nothing: Rust checks each path against the allowed folders, merges entries that
/// name one face, tags the probes and orders the chain by the user's language. This code tags,
/// orders and merges nothing.
enum FontDiscovery {
    /// One probe: the font CoreText gives for a sample character of one script, in the language
    /// that script's fonts are chosen by. `kind` is the probe's code in the header.
    private struct Probe {
        let sample: String
        let language: String?
        let kind: Int32
    }

    /// The fixed list, in this order. The three Chinese ones share a sample character: only the
    /// language tells the fonts apart. Han is the one script where fonts overlap, so Rust orders
    /// these by the user's language. The emoji probe takes no language.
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

    /// The primary font, then the files of CoreText's cascade list for `languages` that have one
    /// (kind fallback, in CoreText's order), then one entry per probe. At most
    /// `FRAMEBIND_MAX_FONT_ENTRIES`: the cascade gives way, so no probe is dropped. `nil` when
    /// the system font has no file.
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

    /// The cascade's entries that are fonts with a file. The virtual fonts (Apple's own
    /// `.AppleJapaneseFont` and the like) have no file, so they are left out; the probes reach
    /// the files behind them.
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

    /// The file and the PostScript name of `font`. The cascade and the probes both come through
    /// here, so one face reaches Rust under one name, which is how Rust sees them as one.
    private static func file(of font: CTFont, kind: Int32) -> FontFile? {
        guard let url = CTFontCopyAttribute(font, kCTFontURLAttribute) as? URL else { return nil }
        let postscriptName = CTFontCopyPostScriptName(font) as String
        return FontFile(path: Array(url.path.utf8), postscriptName: Array(postscriptName.utf8), kind: kind)
    }
}
