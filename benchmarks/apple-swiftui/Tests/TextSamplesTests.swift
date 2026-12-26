import XCTest

@testable import TwinModel

/// The Text page's strings against the gallery's `text.rs`, read as text.
final class TextSamplesTests: XCTestCase {
    private func source() throws -> String {
        try rustSource("crates/framebind-gallery/src/text.rs")
    }

    func testSamplesMatchTheGallery() throws {
        let found = try regexMatches(#"sample\("([^"]*)", "([^"]*)"\)"#, in: try source())
        XCTAssertEqual(found.count, 10)
        XCTAssertEqual(
            found.map { scalars($0[0]) + [0] + scalars($0[1]) },
            TextSamples.allSamples.map { scalars($0.label) + [0] + scalars($0.text) })
    }

    /// A string as its scalars, so a canonically equal but different spelling (a composed and a
    /// decomposed Hangul syllable) still differs.
    private func scalars(_ text: String) -> [UInt32] {
        text.unicodeScalars.map(\.value)
    }

    func testMixedParagraphMatchesTheGallery() throws {
        let body = try rustFunction("mixed_card", in: try source())
        let head = try XCTUnwrap(body.range(of: "text(\n"))
        let literal = try regexMatches(
            #""((?:[^"\\]|\\[\s\S])*)""#, in: String(body[head.upperBound...]))
        XCTAssertEqual(literal.count, 1)
        // A backslash at a line's end joins it to the next line without its leading blanks.
        let joined = literal[0][0].replacingOccurrences(
            of: #"\\\n\s*"#, with: "", options: .regularExpression)
        XCTAssertFalse(joined.contains("\\"))
        XCTAssertEqual(scalars(TextSamples.mixed), scalars(joined))
    }

    func testCardHeadersMatchTheGallery() throws {
        let found = try regexMatches(#"card_header\("([^"]*)", "([^"]*)"\)"#, in: try source())
        XCTAssertEqual(
            found.map { [$0[0], $0[1]] },
            TextSamples.cardHeaders.map { [$0.0, $0.1] })
    }

    func testSamplesGroupIntoTheGalleryCards() throws {
        let page = try source()
        let sample = #"sample\("([^"]*)", "([^"]*)"\)"#
        let scripts = try regexMatches(sample, in: try rustFunction("scripts_card", in: page))
        let emoji = try regexMatches(sample, in: try rustFunction("emoji_card", in: page))
        func pairs(_ list: [TextSample]) -> [[UInt32]] {
            list.map { scalars($0.label) + [0] + scalars($0.text) }
        }
        XCTAssertEqual(scripts.map { scalars($0[0]) + [0] + scalars($0[1]) }, pairs(TextSamples.scripts))
        XCTAssertEqual(emoji.map { scalars($0[0]) + [0] + scalars($0[1]) }, pairs(TextSamples.emoji))
        XCTAssertEqual(TextSamples.allSamples, TextSamples.scripts + TextSamples.emoji)
    }
}
