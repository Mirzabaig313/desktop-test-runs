// The tab form's tabs, and where `--open` starts in the tab form and in the split view. Plain
// Swift, so `swift test` can read it.

/// A page pushed over a tab's root or over the split view's detail.
enum Pushed: Hashable {
    case page(SidebarPage)
    case controls
    case platform

    /// The page of an `--open` that has no sidebar row and no tab, nil for any other.
    static func rowless(arguments: [String]) -> Pushed? {
        switch OpenArgument.parse(arguments) {
        case .controls: .controls
        case .platform: .platform
        default: nil
        }
    }
}

/// The tabs of the tab form's tab bar, in the gallery's order (`tab_form.rs`).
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

    /// The tab's SF Symbol: the gallery's Lucide icons' nearest system symbols.
    var symbol: String {
        switch self {
        case .home: "house"
        case .pages: "square.grid.2x2"
        case .fields: "character.cursor.ibeam"
        case .lab: "testtube.2"
        }
    }

    /// The page the tab opens on (the gallery's `root_page`); nil for the Pages page, which has
    /// no sidebar row.
    var root: SidebarPage? {
        switch self {
        case .home: .home
        case .pages: nil
        case .fields: .fields
        case .lab: .lab
        }
    }
}

/// The tab, and the pages pushed over its root, that the tab form starts on: `--open fields` is
/// the Fields tab, `--open list` and `--open text` push their page over the Pages tab, as a row
/// of the gallery's Pages page does, and `--open controls` and `--open platform` push their page
/// over Home.
struct TabStart: Equatable {
    let tab: TwinTab
    let pushed: [Pushed]

    static func phone(arguments: [String]) -> TabStart {
        if let page = Pushed.rowless(arguments: arguments) {
            return TabStart(tab: .home, pushed: [page])
        }
        return place(of: SidebarPage.first(arguments: arguments))
    }

    /// Where `page` shows in the tab form, as the gallery's tab form shows it: Home, Fields and
    /// Lab are the roots of their tabs, and any other page is pushed over the Pages page.
    static func place(of page: SidebarPage) -> TabStart {
        if let tab = TwinTab.allCases.first(where: { $0.root == page }) {
            return TabStart(tab: tab, pushed: [])
        }
        return TabStart(tab: .pages, pushed: [.page(page)])
    }
}

/// The sidebar row, and the pages pushed over its page, that the split view starts on: a page
/// with a row selects it; `--open controls` and `--open platform`, which have no row, push their page
/// over Home.
struct SplitStart: Equatable {
    let row: SidebarPage
    let pushed: [Pushed]

    static func split(arguments: [String]) -> SplitStart {
        SplitStart(
            row: SidebarPage.first(arguments: arguments),
            pushed: Pushed.rowless(arguments: arguments).map { [$0] } ?? [])
    }
}
