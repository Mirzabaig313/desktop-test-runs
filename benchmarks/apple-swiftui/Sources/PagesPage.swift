import SwiftUI

/// The gallery's Pages page.
struct PagesPage: View {
    var body: some View {
        Form { PagesSection() }
            .formStyle(.grouped)
            .navigationTitle(HomeStrings.pagesTitle)
            .largeTitle()
    }
}

struct PagesSection: View {
    var body: some View {
        Section {
            ForEach(SidebarPage.pages, id: \.self) { PageRow(page: $0) }
        } header: {
            Text(HomeStrings.pagesTitle).textCase(nil)
        }
    }
}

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
