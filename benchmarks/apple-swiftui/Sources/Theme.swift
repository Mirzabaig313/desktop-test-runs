// What is left of the twin's theme after the move to the system's own styles: the theme choice of
// Home's Theme card and two strings of the gallery. The twin copies no colour, size or radius
// from theme.rs. Plain Swift with no SwiftUI import, so `swift test` can read it.

/// The theme the app shows: the system's, or one chosen on Home (the gallery's `ThemeMode`).
enum ThemeMode: CaseIterable {
    case system
    case light
    case dark

    func isDark(systemDark: Bool) -> Bool {
        switch self {
        case .system: systemDark
        case .light: false
        case .dark: true
        }
    }

    /// The name on the Theme card's choice.
    var title: String {
        switch self {
        case .system: "System"
        case .light: "Light"
        case .dark: "Dark"
        }
    }
}

enum GalleryStrings {
    /// What the gallery's footer shows before the host sends the first statistics line
    /// (`NO_STATS` in the gallery's lib.rs). The twin's footer shows it always.
    static let footerPlaceholder = "ui -- ms · render -- ms · gpu -- ms"

    /// The Theme card's status line (home.rs).
    static func themeStatus(systemDark: Bool, shownDark: Bool) -> String {
        "system \(systemDark ? "dark" : "light"), showing \(shownDark ? "dark" : "light")"
    }
}
