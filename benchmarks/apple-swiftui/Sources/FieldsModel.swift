struct FieldsModel {
    var name = ""
    var email = ""
    var note = ""

    static let emailErrorText = "Enter an email address"

    static let stateErrorText = "This field has an error"

    static let readOnlyText = "A value to copy"

    static let placeholders = [
        "Name", "Email", "Password", "Note", "Code", "Nickname", "Read only", "Disabled", "Error",
        "Digits",
    ]

    static let searchPlaceholder = "Search"

    static let searchClearLabel = "Clear search"

    static let sections = [
        ("Account", "Next, Next, Done; Continue checks the email"),
        ("Note", "the keyboard opens over it"),
        ("States", "a code, and a field in each state"),
    ]

    static let continueTitle = "Continue"

    static let revealLabel = "Show password"
    static let showWord = "Show"
    static let hideWord = "Hide"

    static let codeRevealLabel = "Show code"

    var echoLine: String {
        "name \(name.count) · email \(email.count) <\(email)> · note \(note.count)"
    }

    func canContinue(passwordFilled: Bool) -> Bool { !email.isEmpty && passwordFilled }

    static func emailError(for email: String) -> String? {
        email.contains("@") ? nil : emailErrorText
    }

    static func nicknameButtonTitle(enabled: Bool) -> String {
        enabled ? "Disable" : "Enable"
    }
}
