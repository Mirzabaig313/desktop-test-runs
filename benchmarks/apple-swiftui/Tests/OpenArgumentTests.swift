import XCTest

@testable import TwinModel

final class OpenArgumentTests: XCTestCase {
    func testOpenListNamesTheListPage() {
        XCTAssertEqual(OpenArgument.parse(["twin", "--open", "list"]), .list)
    }

    func testFieldsOpens() {
        XCTAssertEqual(OpenArgument.parse(["twin", "--open", "fields"]), .fields)
        XCTAssertNil(OpenArgument.parse(["twin", "--open", "Fields"]))
    }

    func testTextOpens() {
        XCTAssertEqual(OpenArgument.parse(["twin", "--open", "text"]), .text)
        XCTAssertNil(OpenArgument.parse(["twin", "--open", "texts"]))
    }

    func testDesktopOpens() {
        XCTAssertEqual(OpenArgument.parse(["twin", "--open", "desktop"]), .desktop)
        XCTAssertNil(OpenArgument.parse(["twin", "--open", "Desktop"]))
    }

    func testPlatformOpens() {
        XCTAssertEqual(OpenArgument.parse(["twin", "--open", "platform"]), .platform)
        XCTAssertNil(OpenArgument.parse(["twin", "--open", "Platform"]))
    }

    func testNoArgumentOpensNothing() {
        XCTAssertNil(OpenArgument.parse([]))
        XCTAssertNil(OpenArgument.parse(["twin"]))
    }

    func testTheMatchIsExactAndCaseSensitive() {
        XCTAssertNil(OpenArgument.parse(["twin", "--open", "List"]))
        XCTAssertNil(OpenArgument.parse(["twin", "--open", "lists"]))
        XCTAssertNil(OpenArgument.parse(["twin", "--Open", "list"]))
        XCTAssertNil(OpenArgument.parse(["twin", "--open=list"]))
    }

    func testAnUnknownPageIsIgnored() {
        XCTAssertNil(OpenArgument.parse(["twin", "--open", "feed"]))
    }

    func testTheValueNeedsTheFlagBeforeIt() {
        XCTAssertNil(OpenArgument.parse(["twin", "list"]))
        XCTAssertNil(OpenArgument.parse(["twin", "--open"]))
        XCTAssertNil(OpenArgument.parse(["twin", "list", "--open"]))
    }

    func testOtherArgumentsAroundItAreIgnored() {
        XCTAssertEqual(OpenArgument.parse(["twin", "-x", "--open", "list", "--y"]), .list)
    }
}
