import SwiftUI

/// The SwiftUI comparison app for the gallery's pages, in the system's own look.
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
        .preferredColorScheme(mode.scheme)
        .transaction { transaction in
            if home.reduceMotion { transaction.disablesAnimations = true }
        }
    }
}

extension ThemeMode {
    var scheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }
}

private struct SplitRoot: View {
    @Binding var home: HomeState
    @Binding var mode: ThemeMode
    @State private var selection: SidebarPage?
    @State private var path: [Pushed]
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

    @ViewBuilder
    private func root(_ item: TwinTab) -> some View {
        if let page = item.root {
            PageContent(page: page, home: $home, mode: $mode, root: true)
        } else {
            PagesPage().withFooter()
        }
    }
}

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
    func withFooter() -> some View {
        safeAreaInset(edge: .bottom, spacing: 0) { Footer() }
    }
}
