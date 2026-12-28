enum OpenArgument: Equatable {
    case list
    case fields
    case text
    case desktop
    case controls
    case platform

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
        case "controls": self = .controls
        case "platform": self = .platform
        default: return nil
        }
    }
}
