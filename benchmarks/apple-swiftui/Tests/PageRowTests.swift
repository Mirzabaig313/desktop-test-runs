import XCTest

@testable import TwinModel

/// The rows of the Pages groups (Home's and the Pages page's) against `Page`'s table in the
/// gallery's `lib.rs`: the tile colour of each page and the count of the pages that have one.
final class PageRowTests: XCTestCase {
    private func lib() throws -> String {
        try rustSource("crates/framebind-gallery/src/lib.rs")
    }

    /// The body of `Page`'s method `name`, up to the next method.
    private func method(_ name: String, in source: String) throws -> String {
        let start = try XCTUnwrap(source.range(of: "fn \(name)(self)"), name)
        let rest = source[start.upperBound...]
        return String(rest[..<(rest.range(of: "\n    fn ")?.lowerBound ?? rest.endIndex)])
    }

    func testTilesTakeTheGallerysColoursInTurn() throws {
        let source = try lib()
        let all = try regexMatches(#"const ALL: \[Page; (\d+)\]"#, in: source)
        XCTAssertEqual(all.count, 1)
        XCTAssertEqual(SidebarPage.pages.count, Int(all[0][0]), "a row for every page")
        let tile = try method("tile", in: source)
        let table = try regexMatches(#"TILES: \[ColorRole; \d+\] = \[([^\]]*)\]"#, in: tile)
        XCTAssertEqual(table.count, 1)
        let colours = try regexMatches(#"ColorRole::Tile(\w+)"#, in: table[0][0]).map { $0[0] }
        XCTAssertEqual(colours.count, 5)
        for (index, page) in SidebarPage.pages.enumerated() {
            XCTAssertEqual(page.tile.rawValue, colours[index % colours.count], page.title)
        }
    }

    func testCountsAreTheGallerys() throws {
        let source = try lib()
        let arms = try regexMatches(#"Page::(\w+) => Some\("#, in: try method("count", in: source))
        XCTAssertEqual(
            SidebarPage.pages.filter { $0.count != nil }.map(\.title), arms.map { $0[0] })
        let label = try regexMatches(
            #"const ITEMS_LABEL: &str = "([^"]*)";"#,
            in: try rustSource("crates/framebind-gallery/src/list_data.rs"))
        XCTAssertEqual(label.count, 1)
        XCTAssertEqual(SidebarPage.list.count, label[0][0])
        let plugins = try regexMatches(
            #"const PLUGIN_NAMES: \[&str; (\d+)\]"#,
            in: try rustSource("crates/framebind-gallery/src/plugins/mod.rs"))
        XCTAssertEqual(plugins.count, 1)
        XCTAssertEqual(SidebarPage.plugins.count, plugins[0][0])
    }
}
