import XCTest

@testable import TwinModel

/// What `Theme.swift` still holds: the theme choice, the Theme card's status line and the footer's
/// placeholder. The colours, type scale, spacing, radii, shadow, touch size, disabled opacity and
/// button colours it used to copy from theme.rs, containers.rs and button.rs are the system's now,
/// so nothing compares them.
final class ThemeTests: XCTestCase {
    func testFooterPlaceholderMatchesTheGallery() throws {
        let lib = try rustSource("crates/framebind-gallery/src/lib.rs")
        let found = try regexMatches(#"const NO_STATS: &str = "([^"]*)";"#, in: lib)
        XCTAssertEqual(found.count, 1)
        XCTAssertEqual(found[0][0], GalleryStrings.footerPlaceholder)
    }

    func testThemeModeAndStatusLine() {
        XCTAssertTrue(ThemeMode.system.isDark(systemDark: true))
        XCTAssertFalse(ThemeMode.system.isDark(systemDark: false))
        XCTAssertFalse(ThemeMode.light.isDark(systemDark: true))
        XCTAssertTrue(ThemeMode.dark.isDark(systemDark: false))
        XCTAssertEqual(
            GalleryStrings.themeStatus(systemDark: false, shownDark: true),
            "system light, showing dark")
    }
}
