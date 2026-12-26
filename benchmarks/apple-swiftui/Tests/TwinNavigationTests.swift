import XCTest

@testable import TwinModel

/// The iPhone's tabs against the gallery's `tab_form.rs`, and where each `--open` starts in the
/// tab form and in the split view.
final class TwinNavigationTests: XCTestCase {
    func testTabsAreTheGallerysInOrder() throws {
        let source = try rustSource("crates/framebind-gallery/src/tab_form.rs")
        let all = try regexMatches(#"const ALL: \[Tab; \d+\] = \[([^\]]*)\]"#, in: source)
        XCTAssertEqual(all.count, 1)
        let order = try regexMatches(#"Tab::(\w+)"#, in: all[0][0]).map { $0[0] }
        let start = try XCTUnwrap(source.range(of: "fn label(self)"))
        let rest = source[start.upperBound...]
        let body = String(rest[..<(rest.range(of: "\n    fn ")?.lowerBound ?? rest.endIndex)])
        let labels = try regexMatches(#"Tab::(\w+) => "([^"]*)""#, in: body)
        let byName = Dictionary(uniqueKeysWithValues: labels.map { ($0[0], $0[1]) })
        let titles = try order.map { try XCTUnwrap(byName[$0], "no label for \($0)") }
        XCTAssertEqual(TwinTab.allCases.map(\.title), titles)
    }

    /// Each tab's icon is the SF Symbol the twin pairs with the gallery's Lucide icon for it, so a
    /// new icon in `Tab::icon` fails here until the twin picks a symbol for it.
    func testTabSymbolsFollowTheGallerysIcons() throws {
        let source = try rustSource("crates/framebind-gallery/src/tab_form.rs")
        let start = try XCTUnwrap(source.range(of: "fn icon(self)"))
        let rest = source[start.upperBound...]
        let body = String(rest[..<(rest.range(of: "\n    }\n")?.lowerBound ?? rest.endIndex)])
        let icons = try regexMatches(#"Tab::(\w+) => icons::(\w+)"#, in: body)
        let symbolOf = [
            "HOUSE": "house", "LAYOUT_GRID": "square.grid.2x2",
            "TEXT_CURSOR_INPUT": "character.cursor.ibeam", "FLASK_CONICAL": "testtube.2",
        ]
        XCTAssertEqual(icons.count, TwinTab.allCases.count)
        for tab in TwinTab.allCases {
            let lucide = try XCTUnwrap(icons.first { $0[0] == tab.title }?[1], "no icon for \(tab)")
            XCTAssertEqual(tab.symbol, symbolOf[lucide], "\(tab.title): \(lucide)")
        }
    }

    /// Each tab opens on the gallery's page for it (`root_page`): Home, the Pages page (which has
    /// no sidebar row, so `root` is nil), Fields and Lab.
    func testTabRootsAreTheGallerysPages() throws {
        let source = try rustSource("crates/framebind-gallery/src/tab_form.rs")
        let body = try rustFunction("root_page", in: source)
        let arms = try regexMatches(#"Tab::(\w+) => Box::new\(.*?(\w+)::screen\("#, in: body)
        XCTAssertEqual(arms.count, TwinTab.allCases.count)
        for tab in TwinTab.allCases {
            let module = try XCTUnwrap(arms.first { $0[0] == tab.title }?[1], "no root for \(tab)")
            XCTAssertEqual(tab.root?.title.lowercased() ?? "pages", module, tab.title)
        }
    }

    /// Every page sits where the gallery's tab form shows it: a page that is the root of a tab
    /// (`root_page`) is at that tab's root, and any other is pushed over the Pages page, which lists
    /// them.
    func testPagesSitWhereTheGallerysTabFormPutsThem() throws {
        let source = try rustSource("crates/framebind-gallery/src/tab_form.rs")
        let body = try rustFunction("root_page", in: source)
        let arms = try regexMatches(#"Tab::(\w+) => Box::new\(.*?(\w+)::screen\("#, in: body)
        let tabOf = Dictionary(uniqueKeysWithValues: arms.map { ($0[1], $0[0]) })
        XCTAssertEqual(tabOf["pages"], TwinTab.pages.title)
        XCTAssertEqual(TabStart.place(of: .home), TabStart(tab: .home, pushed: []))
        for page in SidebarPage.pages {
            let want: TabStart
            if let title = tabOf[page.title.lowercased()] {
                let own = try XCTUnwrap(TwinTab.allCases.first { $0.title == title }, title)
                want = TabStart(tab: own, pushed: [])
            } else {
                want = TabStart(tab: .pages, pushed: [.page(page)])
            }
            XCTAssertEqual(TabStart.place(of: page), want, page.title)
        }
    }

    func testOpenStartsTheTabForm() {
        func start(_ name: String?) -> TabStart {
            TabStart.phone(arguments: ["twin"] + (name.map { ["--open", $0] } ?? []))
        }
        XCTAssertEqual(start(nil), TabStart(tab: .home, pushed: []))
        XCTAssertEqual(start("fields"), TabStart(tab: .fields, pushed: []))
        XCTAssertEqual(start("list"), TabStart(tab: .pages, pushed: [.page(.list)]))
        XCTAssertEqual(start("text"), TabStart(tab: .pages, pushed: [.page(.text)]))
        XCTAssertEqual(start("controls"), TabStart(tab: .home, pushed: [.controls]))
        XCTAssertEqual(start("platform"), TabStart(tab: .home, pushed: [.platform]))
        XCTAssertEqual(start("Controls"), TabStart(tab: .home, pushed: []))
    }

    func testOpenStartsTheSplitView() {
        func start(_ name: String) -> SplitStart {
            SplitStart.split(arguments: ["twin", "--open", name])
        }
        XCTAssertEqual(start("list"), SplitStart(row: .list, pushed: []))
        XCTAssertEqual(start("fields"), SplitStart(row: .fields, pushed: []))
        XCTAssertEqual(start("text"), SplitStart(row: .text, pushed: []))
        XCTAssertEqual(start("controls"), SplitStart(row: .home, pushed: [.controls]))
        XCTAssertEqual(start("platform"), SplitStart(row: .home, pushed: [.platform]))
        XCTAssertEqual(start("lab"), SplitStart(row: .home, pushed: []))
        XCTAssertEqual(SplitStart.split(arguments: ["twin"]), SplitStart(row: .home, pushed: []))
    }

    func testControlsHasNoSidebarRow() {
        XCTAssertEqual(OpenArgument.parse(["twin", "--open", "controls"]), .controls)
        XCTAssertFalse(SidebarPage.allCases.contains { $0.openArgument == .controls })
        XCTAssertEqual(SidebarPage.first(arguments: ["twin", "--open", "controls"]), .home)
    }

    func testPlatformHasNoSidebarRow() {
        XCTAssertFalse(SidebarPage.allCases.contains { $0.openArgument == .platform })
        XCTAssertEqual(SidebarPage.first(arguments: ["twin", "--open", "platform"]), .home)
    }
}
