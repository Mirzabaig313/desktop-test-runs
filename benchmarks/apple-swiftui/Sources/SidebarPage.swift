// The rows of the sidebar and which one `--open` selects. Plain Swift with no SwiftUI import, so
// `swift test` can read it.

/// The sidebar's thirteen rows: Home, then the gallery's twelve pages in the order of its
/// `Page::ALL`. The twin builds List, Text, Fields and Desktop; the other rows show a page with
/// their title only.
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

    /// The twelve pages, the rows of the Pages groups (Home's and the Pages page's).
    static var pages: [SidebarPage] { Array(allCases.dropFirst()) }

    /// The colour of the page's icon: the gallery's five tile colours in turn, in page order
    /// (`Page::tile`).
    var tile: Tile {
        let index = Self.pages.firstIndex(of: self) ?? 0
        return Tile.allCases[index % Tile.allCases.count]
    }

    /// The figure at the end of the page's row, for the List's rows and the plugins
    /// (`Page::count`).
    var count: String? {
        switch self {
        case .list: ListModel.itemCountLabel
        case .plugins: "2"
        default: nil
        }
    }

    /// The row's SF Symbol: the nearest system symbol to the gallery's Lucide icon.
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

    /// The page the twin builds for this row, nil for a row whose page the twin lacks.
    var openArgument: OpenArgument? {
        OpenArgument(name: title.lowercased())
    }

    /// The row `--open` selects, or Home when the arguments name no page.
    static func first(arguments: [String]) -> SidebarPage {
        guard let argument = OpenArgument.parse(arguments) else { return .home }
        return allCases.first { $0.openArgument == argument } ?? .home
    }
}

/// The gallery's tile colours (`ColorRole::Tile*`), in the order `Page::tile` takes them. The
/// raw value is the role's name after `Tile`.
enum Tile: String, CaseIterable {
    case blue = "Blue"
    case orange = "Orange"
    case purple = "Purple"
    case indigo = "Indigo"
    case green = "Green"
}
