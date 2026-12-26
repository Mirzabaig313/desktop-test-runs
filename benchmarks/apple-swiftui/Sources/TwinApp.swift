import SwiftUI

/// The SwiftUI twin of the gallery's Glass pages (Home, Pages, List, Fields) and its Text page,
/// with a Controls and a Platform page, in the system's own look. On an iPhone and an iPad the
/// window is a `TabView` with Home, Pages, Fields and Lab; on the Mac idiom and on macOS it is a
/// `NavigationSplitView`.
/// `--open` with `list`, `fields`, `text`, `desktop`, `controls` or `platform` chooses the first
/// page (`TabStart`, `SplitStart`).
@main
struct TwinApp: App {
    var body: some Scene {
        WindowGroup { Root() }
        #if os(macOS)
        .defaultSize(width: 1024, height: 768)
        #endif
    }
}

private struct Root: View {
    @State private var mode = ThemeMode.system
    @State private var home = HomeState()

    var body: some View {
        Group {
            if usesTabBar() {
                TabRoot(home: $home, mode: $mode)
            } else {
                SplitRoot(home: $home, mode: $mode)
            }
        }
        // The whole window, bars and sidebar included, shows the chosen scheme.
        .preferredColorScheme(mode.scheme)
        // Reduce motion turns SwiftUI's own animations off; the system's Reduce Motion setting is
        // not the app's to change.
        .transaction { transaction in
            if home.reduceMotion { transaction.disablesAnimations = true }
        }
    }
}

extension ThemeMode {
    /// The scheme the window is forced to, nil to follow the system.
    var scheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }
}

/// The Mac idiom's and macOS's window: the sidebar of `SidebarPage`'s rows, and the selected
/// row's page in the detail column's navigation stack, over which a page row pushes its page.
private struct SplitRoot: View {
    @Binding var home: HomeState
    @Binding var mode: ThemeMode
    @State private var selection: SidebarPage?
    @State private var path: [Pushed]
    /// The system's hide and show of the sidebar: its toolbar button writes it.
    @State private var columns = NavigationSplitViewVisibility.all

    init(home: Binding<HomeState>, mode: Binding<ThemeMode>) {
        _home = home
        _mode = mode
        let start = SplitStart.split(arguments: CommandLine.arguments)
        _selection = State(initialValue: start.row)
        _path = State(initialValue: start.pushed)
    }

    var body: some View {
        NavigationSplitView(columnVisibility: $columns) {
            Sidebar(selection: $selection)
        } detail: {
            NavigationStack(path: $path) {
                PageContent(page: selection ?? .home, home: $home, mode: $mode, root: true)
                    .navigationDestination(for: Pushed.self) { pushed in
                        PushedContent(pushed: pushed, home: $home, mode: $mode)
                    }
            }
        }
        // Another row drops the pages pushed over the last one.
        .onChange(of: selection) { _ in path = [] }
    }
}

private struct Sidebar: View {
    @Binding var selection: SidebarPage?

    var body: some View {
        List(SidebarPage.allCases, id: \.self, selection: $selection) { page in
            Label(page.title, systemImage: page.symbol)
        }
        #if os(macOS)
        .listStyle(.sidebar)
        #endif
        .navigationTitle(HomeStrings.title)
    }
}

/// The tab form's window (every idiom but the Mac's): four tabs, each a navigation stack over its root page. A tab switch
/// drops the pages pushed on the other tabs, as the gallery's tab bar does.
private struct TabRoot: View {
    @Binding var home: HomeState
    @Binding var mode: ThemeMode
    @State private var tab: TwinTab
    @State private var paths: [TwinTab: [Pushed]]

    init(home: Binding<HomeState>, mode: Binding<ThemeMode>) {
        _home = home
        _mode = mode
        let start = TabStart.phone(arguments: CommandLine.arguments)
        _tab = State(initialValue: start.tab)
        _paths = State(initialValue: [start.tab: start.pushed])
    }

    var body: some View {
        TabView(selection: $tab) {
            ForEach(TwinTab.allCases, id: \.self) { item in
                NavigationStack(path: path(item)) {
                    root(item)
                        .navigationDestination(for: Pushed.self) { pushed in
                            PushedContent(pushed: pushed, home: $home, mode: $mode)
                        }
                }
                .tabItem { Label(item.title, systemImage: item.symbol) }
                .tag(item)
            }
        }
        .onChange(of: tab) { shown in paths = paths.filter { $0.key == shown } }
    }

    private func path(_ item: TwinTab) -> Binding<[Pushed]> {
        Binding(get: { paths[item] ?? [] }, set: { paths[item] = $0 })
    }

    /// The tab's root page (`TwinTab.root`), or the Pages page for the Pages tab.
    @ViewBuilder
    private func root(_ item: TwinTab) -> some View {
        if let page = item.root {
            PageContent(page: page, home: $home, mode: $mode, root: true)
        } else {
            PagesPage().withFooter()
        }
    }
}

/// A pushed page: a page row's page, or the Controls or the Platform page.
private struct PushedContent: View {
    let pushed: Pushed
    @Binding var home: HomeState
    @Binding var mode: ThemeMode

    var body: some View {
        switch pushed {
        case .page(let page): PageContent(page: page, home: $home, mode: $mode, root: false)
        case .controls: ControlsPage().withFooter()
        case .platform: PlatformPage().withFooter()
        }
    }
}

/// A page by its sidebar row, with its title and the footer under it. Home sets its own large
/// title. The Fields and Lab pages at a root (a tab's or the split view's) have a large title,
/// as the gallery's tab roots do; a pushed page and the List and Text pages an inline one.
private struct PageContent: View {
    let page: SidebarPage
    @Binding var home: HomeState
    @Binding var mode: ThemeMode
    let root: Bool

    var body: some View {
        content.withFooter()
    }

    @ViewBuilder
    private var content: some View {
        switch page {
        case .home: HomePage(state: $home, mode: $mode)
        case .list: titled(ListPage())
        case .fields: titled(FieldsPage())
        case .text: titled(TextPage())
        case .desktop: titled(DesktopPage())
        default:
            titled(
                Text(page.title).font(.title2).frame(maxWidth: .infinity, maxHeight: .infinity))
        }
    }

    @ViewBuilder
    private func titled(_ view: some View) -> some View {
        if root && (page == .fields || page == .lab) {
            view.navigationTitle(page.title).largeTitle()
        } else {
            view.navigationTitle(page.title).inlineTitle()
        }
    }
}

extension View {
    /// The gallery's footer line under the page.
    func withFooter() -> some View {
        safeAreaInset(edge: .bottom, spacing: 0) { Footer() }
    }
}
