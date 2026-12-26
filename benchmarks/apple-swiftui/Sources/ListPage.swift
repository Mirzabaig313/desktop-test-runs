import SwiftUI

/// The page's state, made when the page opens and dropped when it goes away, as the gallery
/// frees a popped page's scope.
final class ListStore: ObservableObject {
    @Published var model = ListModel()
}

/// The List page (crates/framebind-gallery/src/list_glass.rs): 10,000 rows in the system's
/// `List`, in sections under the time headers of `ListModel` ("Today", "Earlier today",
/// "Yesterday", "Older"). A row is an avatar, a title, a subtitle and a time. A swipe to the
/// right deletes it, and a section left empty goes with its header. The selection is the
/// `List`'s own: a click on the Mac, Edit on an iPhone. It is held apart from the store, so a
/// click does not publish the 10,000-row model again.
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

/// One row: the neutral avatar with the row's initials, the title (Body, medium) over the
/// subtitle (secondary), and the time (secondary) at the end. To accessibility services it is
/// one element; the system lists the swipe action as its Delete action.
private struct ListRow: View {
    let id: Int

    var body: some View {
        // 12 points after the avatar: the Glass look's `leading_gap` on the iPhone.
        HStack(spacing: 12) {
            Avatar(initials: ListModel.initials(id), selected: false)
            VStack(alignment: .leading, spacing: 2) {
                // Weight 500, the gallery's row title.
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
