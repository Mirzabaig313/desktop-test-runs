enum Pushed: Hashable {
    case page(SidebarPage)
    case controls
    case platform

    static func rowless(arguments: [String]) -> Pushed? {
        switch OpenArgument.parse(arguments) {
        case .controls: .controls
        case .platform: .platform
        default: nil
        }
    }
}

enum TwinTab: CaseIterable, Hashable {
    case home
    case pages
    case fields
    case lab

    var title: String {
        switch self {
        case .home: "Home"
        case .pages: "Pages"
        case .fields: "Fields"
        case .lab: "Lab"
        }
    }

    var symbol: String {
        switch self {
        case .home: "house"
        case .pages: "square.grid.2x2"
        case .fields: "character.cursor.ibeam"
        case .lab: "testtube.2"
        }
    }

    var root: SidebarPage? {
        switch self {
        case .home: .home
        case .pages: nil
        case .fields: .fields
        case .lab: .lab
        }
    }
}

struct TabStart: Equatable {
    let tab: TwinTab
    let pushed: [Pushed]

    static func phone(arguments: [String]) -> TabStart {
        if let page = Pushed.rowless(arguments: arguments) {
            return TabStart(tab: .home, pushed: [page])
        }
        return place(of: SidebarPage.first(arguments: arguments))
    }

    static func place(of page: SidebarPage) -> TabStart {
        if let tab = TwinTab.allCases.first(where: { $0.root == page }) {
            return TabStart(tab: tab, pushed: [])
        }
        return TabStart(tab: .pages, pushed: [.page(page)])
    }
}

struct SplitStart: Equatable {
    let row: SidebarPage
    let pushed: [Pushed]

    static func split(arguments: [String]) -> SplitStart {
        SplitStart(
            row: SidebarPage.first(arguments: arguments),
            pushed: Pushed.rowless(arguments: arguments).map { [$0] } ?? [])
    }
}
