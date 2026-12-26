// The `--open` argument: which page the app shows first. Plain Swift, so `swift test` can read it.

enum OpenArgument: Equatable {
    case list
    case fields
    case text
    case desktop
    case controls
    case platform

    /// The page named by `--open <name>` among `arguments`, or nil. The match is exact and
    /// case-sensitive; the last `--open` that names a page wins, and any other value is ignored.
    static func parse(_ arguments: [String]) -> OpenArgument? {
        var page: OpenArgument?
        var index = 0
        while index + 1 < arguments.count {
            if arguments[index] == "--open", let named = OpenArgument(name: arguments[index + 1]) {
                page = named
            }
            index += 1
        }
        return page
    }

    init?(name: String) {
        switch name {
        case "list": self = .list
        case "fields": self = .fields
        case "text": self = .text
        case "desktop": self = .desktop
        // The Controls page has no row of the sidebar and no tab: only `--open` reaches it.
        case "controls": self = .controls
        // Nor has the Platform page: its cards are on the gallery's Plugins page.
        case "platform": self = .platform
        default: return nil
        }
    }
}
