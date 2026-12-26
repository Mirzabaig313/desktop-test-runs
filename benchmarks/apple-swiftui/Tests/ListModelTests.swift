import XCTest

@testable import TwinModel

/// The List page's model against the gallery's `list_data.rs` and the shared vectors of its
/// tests (`src/tests/list_data.rs`), read as text.
final class ListModelTests: XCTestCase {
    private func data() throws -> String {
        try rustSource("crates/framebind-gallery/src/list_data.rs")
    }

    private func vectors() throws -> String {
        try rustSource("crates/framebind-gallery/src/tests/list_data.rs")
    }

    /// A Rust integer literal, `10_003` included.
    private func integer(_ literal: String) throws -> Int {
        try XCTUnwrap(Int(literal.replacingOccurrences(of: "_", with: "")), literal)
    }

    /// A `TimeSection` variant's name in the Rust source.
    private func section(named name: String) throws -> TimeSection {
        let byName: [String: TimeSection] = [
            "Today": .today, "EarlierToday": .earlierToday, "Yesterday": .yesterday,
            "Older": .older,
        ]
        return try XCTUnwrap(byName[name], "no section \(name)")
    }

    func testGroupedEntriesMatchTheGallerysVectors() throws {
        let source = try vectors()
        let start = try XCTUnwrap(source.range(of: "const GROUPED:"))
        let rest = source[start.upperBound...]
        let block = String(rest[..<(try XCTUnwrap(rest.range(of: "];")).lowerBound)])
        let found = try regexMatches(
            #"\(([\d_]+), Entry::(Header|Row)\((?:TimeSection::)?(\w+)\)\)"#, in: block)
        XCTAssertEqual(found.count, 12, "every vector of GROUPED is read")
        let model = ListModel()
        for vector in found {
            let index = try integer(vector[0])
            let expected: ListEntry =
                vector[1] == "Header"
                ? .header(try section(named: vector[2])) : .row(try integer(vector[2]))
            XCTAssertEqual(model.entry(at: index), expected, "entry \(index)")
        }
        let length = try regexMatches(#"m\.grouped_len\(\), ([\d_]+), "the rows and four"#, in: source)
        XCTAssertEqual(length.count, 1)
        XCTAssertEqual(model.entryCount, try integer(length[0][0]))
        XCTAssertNil(model.entry(at: model.entryCount), "past the end")
    }

    func testRowsMatchTheGallerysVectors() throws {
        let found = try regexMatches(
            #"vector\(\s*([\d_]+),\s*\("([^"]*)", "([^"]*)"\),\s*\("([^"]*)", "([^"]*)"\),\s*\((?:true|false), (?:true|false)\),\s*"([^"]*)",?\s*\)"#,
            in: try vectors())
        XCTAssertEqual(found.count, 10, "every vector of VECTORS is read")
        for vector in found {
            let id = try integer(vector[0])
            XCTAssertEqual(ListModel.title(id), vector[1], "title of \(id)")
            XCTAssertEqual(ListModel.subtitle(id), vector[2], "subtitle of \(id)")
            XCTAssertEqual(ListModel.initials(id), vector[3], "initials of \(id)")
            XCTAssertEqual(ListModel.timeText(id), vector[4], "time of \(id)")
            XCTAssertEqual(ListModel.timeSection(id).label, vector[5], "section of \(id)")
        }
    }

    func testConstantsAndLabelsAreTheGallerys() throws {
        let source = try data()
        func constant(_ name: String) throws -> String {
            let found = try regexMatches(#"const \#(name): [\w&']+ = ([^;]*);"#, in: source)
            XCTAssertEqual(found.count, 1, name)
            return found[0][0]
        }
        XCTAssertEqual(ListModel.itemCount, try integer(try constant("ITEMS")))
        XCTAssertEqual("\"\(ListModel.itemCountLabel)\"", try constant("ITEMS_LABEL"))
        XCTAssertEqual(ListModel.stepMinutes, try integer(try constant("STEP_MINUTES")))
        XCTAssertEqual(
            ListModel.todayWindowMinutes, try integer(try constant("TODAY_WINDOW_MINUTES")))
        let first = try regexMatches(#"^(\d+) \* 60 \+ (\d+)$"#, in: try constant("FIRST_ROW_MINUTES"))
        XCTAssertEqual(first.count, 1)
        XCTAssertEqual(
            ListModel.firstRowMinutes, try integer(first[0][0]) * 60 + (try integer(first[0][1])))
        let labels = try regexMatches(#"TimeSection::(\w+) => "([^"]*)""#, in: source)
        XCTAssertEqual(labels.count, TimeSection.allCases.count)
        for label in labels {
            XCTAssertEqual(try section(named: label[0]).label, label[1])
        }
        XCTAssertEqual(TimeSection.allCases.map(\.label), labels.map { $0[1] }, "in list order")
    }

    func testAnEmptiedSectionDropsItsHeader() {
        var model = ListModel()
        var selection = Set<Int>()
        for id in 1...9 { model.delete(id: id, selection: &selection) }
        XCTAssertEqual(model.entryCount, 9_991 + 3)
        XCTAssertEqual(model.entry(at: 0), .header(.earlierToday))
        XCTAssertEqual(model.entry(at: 1), .row(10))
        XCTAssertEqual(model.sections.map(\.section), [.earlierToday, .yesterday, .older])
    }

    func testDeleteTakesTheRowOutOfItsSectionAndTheSelection() {
        var model = ListModel()
        var selection: Set<Int> = [3, 4]
        XCTAssertTrue(model.delete(id: 3, selection: &selection))
        XCTAssertEqual(model.sections[0].ids, [1, 2, 4, 5, 6, 7, 8, 9])
        XCTAssertEqual(selection, [4])
        XCTAssertEqual(model.entryCount, 10_003)
    }

    func testDeleteOfAnAbsentRowChangesNothing() {
        var model = ListModel()
        var selection: Set<Int> = [7]
        model.delete(id: 3, selection: &selection)
        XCTAssertFalse(model.delete(id: 3, selection: &selection))
        XCTAssertFalse(model.delete(id: 0, selection: &selection))
        XCTAssertFalse(model.delete(id: 10_001, selection: &selection))
        XCTAssertEqual(selection, [7], "a row not deleted stays selected")
        XCTAssertEqual(model.entryCount, 10_003)
    }
}
