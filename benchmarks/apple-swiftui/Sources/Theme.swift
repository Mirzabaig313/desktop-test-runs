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

    var title: String {
        switch self {
        case .system: "System"
        case .light: "Light"
        case .dark: "Dark"
        }
    }
}

enum GalleryStrings {
    static let footerPlaceholder = "ui -- ms · render -- ms · gpu -- ms"

    static func themeStatus(systemDark: Bool, shownDark: Bool) -> String {
        "system \(systemDark ? "dark" : "light"), showing \(shownDark ? "dark" : "light")"
    }
}
