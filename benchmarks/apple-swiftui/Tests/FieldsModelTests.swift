import XCTest

@testable import TwinModel

/// The Fields page's plain part against the gallery's `fields.rs`, read as text.
final class FieldsModelTests: XCTestCase {
    func testEchoNeverHoldsThePassword() {
        var model = FieldsModel()
        model.name = "Ada"
        model.email = "ada@example.com"
        model.note = "hi"
        let password = "correct horse battery"
        // Continue's rule reads whether the password is filled in, never the password.
        XCTAssertTrue(model.canContinue(passwordFilled: !password.isEmpty))
        XCTAssertFalse(model.echoLine.contains("correct"))
        // Not even its length (21 graphemes) reaches the line.
        XCTAssertFalse(model.echoLine.contains("21"))
        // The model has no property that could hold it.
        let stored = Mirror(reflecting: model).children.compactMap(\.label)
        XCTAssertEqual(stored, ["name", "email", "note"])
    }

    func testEmailWithoutAtIsAnError() throws {
        XCTAssertEqual(FieldsModel.emailError(for: "ada.example.com"), "Enter an email address")
        XCTAssertNil(FieldsModel.emailError(for: "ada@example.com"))
        // The text is the gallery's own constant.
        let source = try rustSource("crates/framebind-gallery/src/fields.rs")
        let found = try regexMatches(#"EMAIL_ERROR: &str = "([^"]*)";"#, in: source)
        XCTAssertEqual(found.count, 1)
        XCTAssertEqual(FieldsModel.emailErrorText, found[0][0])
    }

    func testContinueNeedsEmailAndPassword() {
        var model = FieldsModel()
        XCTAssertFalse(model.canContinue(passwordFilled: false))
        model.email = "a@b"
        XCTAssertFalse(model.canContinue(passwordFilled: false))
        XCTAssertTrue(model.canContinue(passwordFilled: true))
        model.email = ""
        XCTAssertFalse(model.canContinue(passwordFilled: true))
    }

    func testEchoMatchesTheGalleryFormat() throws {
        let source = try rustSource("crates/framebind-gallery/src/fields.rs")
        let body = try rustFunction("echo_line", in: source)
        let found = try regexMatches(#""(name \{\} [^"]*)""#, in: body)
        XCTAssertEqual(found.count, 1)
        // Fill the format's four `{}` in order: name length, email length, email, note length.
        var line = found[0][0]
        for value in ["3", "15", "ada@example.com", "2"] {
            let slot = try XCTUnwrap(line.range(of: "{}"))
            line.replaceSubrange(slot, with: value)
        }
        XCTAssertFalse(line.contains("{}"))
        var model = FieldsModel()
        model.name = "Ada"
        model.email = "ada@example.com"
        model.note = "hi"
        XCTAssertEqual(model.echoLine, line)
        // Before any typing the gallery's echo is all zeros.
        XCTAssertEqual(FieldsModel().echoLine, "name 0 · email 0 <> · note 0")
    }

    func testLengthsCountGraphemes() {
        var model = FieldsModel()
        model.name = "👨‍👩‍👧é"
        XCTAssertEqual(model.echoLine, "name 2 · email 0 <> · note 0")
    }

    func testLabelsMatchTheGallery() throws {
        let source = try rustSource("crates/framebind-gallery/src/fields.rs")
        let placeholders = try regexMatches(#"\.placeholder\("([^"]*)"\)"#, in: source)
        XCTAssertEqual(placeholders.map { $0[0] }, FieldsModel.placeholders)
        // `section(label, Some(hint), body)`, the call spread over lines or not.
        let sections = try regexMatches(#"section\(\s*"([^"]*)",\s*Some\("([^"]*)"\)"#, in: source)
        XCTAssertEqual(sections.map { [$0[0], $0[1]] }, FieldsModel.sections.map { [$0.0, $0.1] })
        let labels = try regexMatches(#"\.reveal_label\("([^"]*)"\)"#, in: source)
        XCTAssertEqual(labels.map { $0[0] }, [FieldsModel.codeRevealLabel])
    }

    func testStateTextsMatchTheGallery() throws {
        let source = try rustSource("crates/framebind-gallery/src/fields.rs")
        func constant(_ name: String) throws -> String {
            let found = try regexMatches(#"const \#(name): &str = "([^"]*)";"#, in: source)
            XCTAssertEqual(found.count, 1, name)
            return found[0][0]
        }
        XCTAssertEqual(FieldsModel.readOnlyText, try constant("READ_ONLY_TEXT"))
        XCTAssertEqual(FieldsModel.stateErrorText, try constant("STATE_ERROR"))
    }

    func testSearchFieldKeepsTheWidgetsDefaultPlaceholder() throws {
        // The gallery's search field sets no placeholder of its own ...
        let source = try rustSource("crates/framebind-gallery/src/fields.rs")
        let calls = try regexMatches(#"search_field\([^)]*\)(\.placeholder)?"#, in: source)
        XCTAssertEqual(calls.count, 1)
        XCTAssertEqual(calls[0][0], "")
        // ... so it shows the widget's default, which the twin copies.
        let widget = try rustSource("crates/framebind-widgets/src/search_field.rs")
        let found = try regexMatches(#"const DEFAULT_SEARCH: &str = "([^"]*)";"#, in: widget)
        XCTAssertEqual(found.count, 1)
        XCTAssertEqual(FieldsModel.searchPlaceholder, found[0][0])
        let clear = try regexMatches(#"const DEFAULT_CLEAR: &str = "([^"]*)";"#, in: widget)
        XCTAssertEqual(clear.count, 1)
        XCTAssertEqual(FieldsModel.searchClearLabel, clear[0][0])
    }

    func testButtonWordsMatchTheGallery() throws {
        let fields = try rustSource("crates/framebind-gallery/src/fields.rs")
        let continues = try regexMatches(#"button\("([^"]*)"\)"#, in: fields)
        XCTAssertEqual(continues.map { $0[0] }, [FieldsModel.continueTitle])
        let arms = try regexMatches(#"if on\.get\(\) \{ "([^"]*)" \} else \{ "([^"]*)" \}"#, in: fields)
        XCTAssertEqual(arms.count, 1)
        XCTAssertEqual(FieldsModel.nicknameButtonTitle(enabled: true), arms[0][0])
        XCTAssertEqual(FieldsModel.nicknameButtonTitle(enabled: false), arms[0][1])
    }

    func testEyeWordsMatchTheWidget() throws {
        let eye = try rustSource("crates/framebind-widgets/src/field/eye.rs")
        func constant(_ name: String) throws -> String {
            let found = try regexMatches(#"const \#(name): &str = "([^"]*)";"#, in: eye)
            XCTAssertEqual(found.count, 1, name)
            return found[0][0]
        }
        XCTAssertEqual(FieldsModel.revealLabel, try constant("DEFAULT_REVEAL_LABEL"))
        XCTAssertEqual(FieldsModel.showWord, try constant("DEFAULT_SHOW"))
        XCTAssertEqual(FieldsModel.hideWord, try constant("DEFAULT_HIDE"))
    }
}
