import XCTest

@testable import TwinModel

final class SidebarPageTests: XCTestCase {
    /// The gallery's `Page::ALL` in order, each with its `title()` text (lib.rs).
    private func galleryTitles() throws -> [String] {
        let lib = try rustSource("crates/framebind-gallery/src/lib.rs")
        let all = try regexMatches(#"const ALL: \[Page; \d+\] = \[([^\]]*)\]"#, in: lib)
        XCTAssertEqual(all.count, 1)
        let names = try regexMatches(#"Page::(\w+)"#, in: all[0][0]).map { $0[0] }
        // Only `title()`'s arms: `subtitle()` has an arm for each page too.
        let start = try XCTUnwrap(lib.range(of: "fn title(self)"))
        let rest = lib[start.upperBound...]
        let titleFunction = String(rest[..<(rest.range(of: "\n    fn ")?.lowerBound ?? rest.endIndex)])
        let titles = try regexMatches(#"Page::(\w+) => "([^"]*)""#, in: titleFunction)
        let byName = Dictionary(uniqueKeysWithValues: titles.map { ($0[0], $0[1]) })
        return try names.map { try XCTUnwrap(byName[$0], "no title for \($0)") }
    }

    func testTheRowsAreHomeThenTheGalleryPagesInOrder() throws {
        let titles = SidebarPage.allCases.map(\.title)
        XCTAssertEqual(titles.count, 13)
        XCTAssertEqual(titles.first, "Home")
        XCTAssertEqual(Array(titles.dropFirst()), try galleryTitles())
        XCTAssertEqual(titles.last, "Images")
    }

    func testOnlyListFieldsTextAndDesktopHaveATwinPage() {
        let built = SidebarPage.allCases.filter { $0.openArgument != nil }.map(\.title)
        XCTAssertEqual(built, ["List", "Text", "Fields", "Desktop"])
    }

    func testTheOpenArgumentOfARowIsItsPage() {
        XCTAssertEqual(SidebarPage.list.openArgument, .list)
        XCTAssertEqual(SidebarPage.text.openArgument, .text)
        XCTAssertEqual(SidebarPage.fields.openArgument, .fields)
        XCTAssertEqual(SidebarPage.desktop.openArgument, .desktop)
        XCTAssertNil(SidebarPage.lab.openArgument)
        XCTAssertNil(SidebarPage.images.openArgument)
        XCTAssertNil(SidebarPage.home.openArgument)
    }

    func testOpenSelectsItsRowAndNothingSelectsHome() {
        XCTAssertEqual(SidebarPage.first(arguments: ["twin", "--open", "list"]).title, "List")
        XCTAssertEqual(SidebarPage.first(arguments: ["twin", "--open", "fields"]).title, "Fields")
        XCTAssertEqual(SidebarPage.first(arguments: ["twin", "--open", "text"]).title, "Text")
        XCTAssertEqual(
            SidebarPage.first(arguments: ["twin", "--open", "desktop"]).title, "Desktop")
        XCTAssertEqual(SidebarPage.first(arguments: ["twin"]), .home)
        XCTAssertEqual(SidebarPage.first(arguments: ["twin", "--open", "lab"]), .home)
        XCTAssertEqual(SidebarPage.first(arguments: ["twin", "--open", "List"]), .home)
    }
}
