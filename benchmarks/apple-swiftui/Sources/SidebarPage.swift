enum SidebarPage: CaseIterable, Hashable {
    case home
    case list
    case lists
    case gestures
    case motion
    case text
    case fields
    case plugins
    case drawing
    case widgets
    case lab
    case desktop
    case images

    var title: String {
        switch self {
        case .home: "Home"
        case .list: "List"
        case .lists: "Lists"
        case .gestures: "Gestures"
        case .motion: "Motion"
        case .text: "Text"
        case .fields: "Fields"
        case .plugins: "Plugins"
        case .drawing: "Drawing"
        case .widgets: "Widgets"
        case .lab: "Lab"
        case .desktop: "Desktop"
        case .images: "Images"
        }
    }

    static var pages: [SidebarPage] { Array(allCases.dropFirst()) }

    var tile: Tile {
        let index = Self.pages.firstIndex(of: self) ?? 0
        return Tile.allCases[index % Tile.allCases.count]
    }

    var count: String? {
        switch self {
        case .list: ListModel.itemCountLabel
        case .plugins: "7"
        default: nil
        }
    }

    var symbol: String {
        switch self {
        case .home: "house"
        case .list: "list.bullet"
        case .lists: "square.grid.3x3"
        case .gestures: "hand.tap"
        case .motion: "waveform.path"
        case .text: "textformat"
        case .fields: "character.cursor.ibeam"
        case .plugins: "puzzlepiece.extension"
        case .drawing: "scribble.variable"
        case .widgets: "square.grid.2x2"
        case .lab: "testtube.2"
        case .desktop: "line.3.horizontal"
        case .images: "photo"
        }
    }

    var openArgument: OpenArgument? {
        OpenArgument(name: title.lowercased())
    }

    static func first(arguments: [String]) -> SidebarPage {
        guard let argument = OpenArgument.parse(arguments) else { return .home }
        return allCases.first { $0.openArgument == argument } ?? .home
    }
}

enum Tile: String, CaseIterable {
    case blue = "Blue"
    case orange = "Orange"
    case purple = "Purple"
    case indigo = "Indigo"
    case green = "Green"
}
