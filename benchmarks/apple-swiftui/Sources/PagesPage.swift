import SwiftUI

/// The Pages page (crates/framebind-gallery/src/pages_glass.rs): the large title and one grouped
/// section of the twelve pages, rows as on Home.
struct PagesPage: View {
    var body: some View {
        Form { PagesSection() }
            .formStyle(.grouped)
            .navigationTitle(HomeStrings.pagesTitle)
            .largeTitle()
    }
}

/// The Pages section: a row for each page in the order of the gallery's `Page::ALL`. Home and the
/// Pages page both show it.
struct PagesSection: View {
    var body: some View {
        Section {
            ForEach(SidebarPage.pages, id: \.self) { PageRow(page: $0) }
        } header: {
            Text(HomeStrings.pagesTitle).textCase(nil)
        }
    }
}

/// A page's row: its symbol in its tile colour, its title, its count where it has one, and the
/// system's chevron. A tap pushes the page on the navigation stack the row is in.
private struct PageRow: View {
    let page: SidebarPage

    var body: some View {
        NavigationLink(value: Pushed.page(page)) {
            LabeledContent {
                if let count = page.count { Text(count) }
            } label: {
                Label {
                    Text(page.title)
                } icon: {
                    Image(systemName: page.symbol).foregroundStyle(page.tile.color)
                }
            }
        }
    }
}

extension Tile {
    /// The system colour of the same name.
    var color: Color {
        switch self {
        case .blue: .blue
        case .orange: .orange
        case .purple: .purple
        case .indigo: .indigo
        case .green: .green
        }
    }
}
