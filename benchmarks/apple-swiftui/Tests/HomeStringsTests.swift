import XCTest

@testable import TwinModel

/// The Home and Pages pages' words against the gallery's Glass trees (`home_glass.rs`,
/// `pages_glass.rs`), and the controls and theme names both Home trees build from `home.rs`, read
/// as text.
final class HomeStringsTests: XCTestCase {
    private func homeGlass() throws -> String {
        try rustSource("crates/framebind-gallery/src/home_glass.rs")
    }

    private func home() throws -> String {
        try rustSource("crates/framebind-gallery/src/home.rs")
    }

    private func strings(_ pattern: String, in source: String) throws -> [String] {
        try regexMatches(pattern, in: source).map { $0[0] }
    }

    func testTitleAndSubtitleAreTheGlassHomes() throws {
        let source = try homeGlass()
        XCTAssertEqual(try strings(#"top_bar\("([^"]*)"\)\.large\(\)"#, in: source), [HomeStrings.title])
        XCTAssertEqual(
            try strings(#"const SUBTITLE: &str = "([^"]*)";"#, in: source), [HomeStrings.subtitle])
    }

    func testSectionsAreTheGlassHomesInOrder() throws {
        let found = try strings(#"list_section\(\s*"([^"]*)""#, in: try homeGlass())
        XCTAssertEqual(found, HomeStrings.sections)
    }

    func testCounterAndAppearanceWordsAreTheGlassHomes() throws {
        let glass = try homeGlass()
        XCTAssertEqual(try strings(#"text\("([^"]*)"\)"#, in: glass), [HomeStrings.countLabel])
        // The Glass groups hold the controls both Home trees build from `home.rs`.
        let groups =
            try rustFunction("counter_section", in: glass) + rustFunction("appearance_section", in: glass)
        XCTAssertEqual(
            try strings(#"(counter_buttons|theme_control|reduce_motion_row)\(g\)"#, in: groups),
            ["counter_buttons", "theme_control", "reduce_motion_row"])
        let source = try home()
        XCTAssertEqual(
            try strings(#"button\("([^"]*)"\)"#, in: source), [HomeStrings.addOne, HomeStrings.reset])
        XCTAssertEqual(try strings(#"\.label\("([^"]*)"\)"#, in: source), [HomeStrings.themeLabel])
        XCTAssertEqual(
            try strings(#"switch_row\("([^"]*)"\)"#, in: source), [HomeStrings.reduceMotion])
        XCTAssertEqual(
            try strings(#"\.subtitle\("([^"]*)"\)"#, in: source), [HomeStrings.reduceMotionSubtitle])
    }

    func testThemeNamesAreTheGallerys() throws {
        let home = try rustSource("crates/framebind-gallery/src/home.rs")
        let names = try strings(#"\(ThemeMode::\w+, "([^"]*)"\)"#, in: home)
        XCTAssertEqual(names, ThemeMode.allCases.map(\.title))
    }

    func testPagesPageTitleIsTheGlassPagesPages() throws {
        let pages = try rustSource("crates/framebind-gallery/src/pages_glass.rs")
        XCTAssertEqual(try strings(#"top_bar\("([^"]*)"\)\.large\(\)"#, in: pages), [HomeStrings.pagesTitle])
        // The page's one group is the Glass home's Pages group, under its header.
        XCTAssertEqual(try strings(#"(pages_section)\(g\)"#, in: pages), ["pages_section"])
        let group = try rustFunction("pages_section", in: try homeGlass())
        XCTAssertEqual(try strings(#"list_section\(\s*"([^"]*)""#, in: group), [HomeStrings.pagesTitle])
    }
}
