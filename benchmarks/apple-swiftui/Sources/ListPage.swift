import SwiftUI

final class ListStore: ObservableObject {
    @Published var model = ListModel()
}

struct ListPage: View {
    @StateObject private var store = ListStore()
    @State private var selection = Set<Int>()

    var body: some View {
        List(selection: $selection) {
            ForEach(store.model.sections) { section in
                Section {
                    ForEach(section.ids, id: \.self) { id in
                        ListRow(id: id)
                            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                                Button(role: .destructive) {
                                    store.model.delete(id: id, selection: &selection)
                                } label: {
                                    Text("Delete")
                                }
                            }
                    }
                } header: {
                    Text(section.section.label).textCase(nil)
                }
            }
        }
        #if os(iOS)
        .listStyle(.insetGrouped)
        .toolbar { EditButton() }
        #else
        .listStyle(.inset)
        #endif
    }
}

private struct ListRow: View {
    let id: Int

    var body: some View {
        HStack(spacing: 12) {
            Avatar(initials: ListModel.initials(id), selected: false)
            VStack(alignment: .leading, spacing: 2) {
                Text(ListModel.title(id)).font(.body).fontWeight(.medium).lineLimit(1)
                Text(ListModel.subtitle(id))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            Text(ListModel.timeText(id))
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .lineLimit(1)
        }
        .accessibilityElement(children: .combine)
    }
}
