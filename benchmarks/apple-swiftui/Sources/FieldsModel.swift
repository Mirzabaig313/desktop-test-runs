// The Fields page's plain part (crates/framebind-gallery/src/fields.rs): the echo line, the email
// check, Continue's rule and the labels. No SwiftUI import, so `swift test` can read it.

struct FieldsModel {
    var name = ""
    var email = ""
    var note = ""
    // No password: the page keeps it and tells `canContinue` only whether it is filled in, as the
    // gallery's `both_filled` reads whether the buffer is empty and nothing more.

    /// The email's error when Continue finds no `@` in it: a fixed text, never the email's.
    static let emailErrorText = "Enter an email address"

    /// What the error field says: a fixed text, never the field's (`STATE_ERROR`).
    static let stateErrorText = "This field has an error"

    /// The text the read-only field holds and shows (`READ_ONLY_TEXT`).
    static let readOnlyText = "A value to copy"

    /// The placeholders, in the order `fields.rs` sets them: name, email, password, note, code,
    /// nickname, read only, disabled, error, digits. The search field has the widget's default
    /// instead. The gallery's digits field (a plain field that takes digits only) sits after the
    /// code on its page; the twin's page has no such field.
    static let placeholders = [
        "Name", "Email", "Password", "Note", "Code", "Nickname", "Read only", "Disabled", "Error",
        "Digits",
    ]

    /// The search field's placeholder and name: the widget's default (`DEFAULT_SEARCH`), which
    /// the gallery's search field does not replace.
    static let searchPlaceholder = "Search"

    /// The search field's clear button name (`DEFAULT_CLEAR`).
    static let searchClearLabel = "Clear search"

    /// The three sections' label and hint, in page order (`section(label, Some(hint), body)`).
    static let sections = [
        ("Account", "Next, Next, Done; Continue checks the email"),
        ("Note", "the keyboard opens over it"),
        ("States", "a code, and a field in each state"),
    ]

    /// Continue's label.
    static let continueTitle = "Continue"

    /// The eye's accessibility name and its two words (`eye.rs`).
    static let revealLabel = "Show password"
    static let showWord = "Show"
    static let hideWord = "Hide"

    /// The one-time code's eye is named this to accessibility services.
    static let codeRevealLabel = "Show code"

    /// The echo line: each field's length in graphemes, and the email's text. The password has
    /// no part in it, not even its length.
    var echoLine: String {
        "name \(name.count) · email \(email.count) <\(email)> · note \(note.count)"
    }

    /// Continue is enabled while the email and the password are both filled in.
    func canContinue(passwordFilled: Bool) -> Bool { !email.isEmpty && passwordFilled }

    /// Continue's check: an email without `@` has the error text, a good one none.
    static func emailError(for email: String) -> String? {
        email.contains("@") ? nil : emailErrorText
    }

    /// The nickname button's title: it switches the field off and on.
    static func nicknameButtonTitle(enabled: Bool) -> String {
        enabled ? "Disable" : "Enable"
    }
}
