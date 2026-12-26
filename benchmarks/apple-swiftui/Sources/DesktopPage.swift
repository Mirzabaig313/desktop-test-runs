import SwiftUI

/// The Desktop page (`--open desktop`; crates/framebind-gallery/src/desktop/): one section for
/// each of the gallery's cards. The first holds the twin of the "Existing widgets" card
/// (`desktop/existing.rs`): its title with its hint at the end of the header, the "Notes" list
/// header over the notes whose rows a click chooses, the filter chips, the "Volume" slider and
/// the "Note title" field, in the system's own styles; the second the twin of the "Expanders"
/// card (`DesktopExpanders`).
struct DesktopPage: View {
    /// The rows and the chips of the gallery's card (`NOTES`, `CHIPS`).
    private static let notes = ["Groceries", "Travel plans", "Recipes", "Book list"]
    private static let chips = ["All", "Pinned", "Shared"]

    @State private var note: String? = DesktopPage.notes[0]
    @State private var chip = 0
    @State private var volume = 0.5
    @State private var title = ""

    var body: some View {
        container
    }

    /// An inset-grouped `List` on iOS, a grouped `Form` on macOS, as the Controls page.
    @ViewBuilder
    private var container: some View {
        #if os(iOS)
        List { existing; DesktopExpanders() }.listStyle(.insetGrouped)
        #else
        Form { existing; DesktopExpanders() }.formStyle(.grouped)
        #endif
    }

    private var existing: some View {
        Section {
            Text("Notes")
                .font(.caption)
                .foregroundStyle(.secondary)
                .accessibilityAddTraits(.isHeader)
            ForEach(Self.notes, id: \.self) { name in
                Button {
                    note = name
                } label: {
                    HStack {
                        Text(name)
                        Spacer()
                        if note == name { Image(systemName: "checkmark") }
                    }
                }
                .buttonStyle(.plain)
            }
            HStack(spacing: 8) {
                ForEach(Self.chips.indices, id: \.self) { index in
                    Chip(title: Self.chips[index], chosen: chip == index) { chip = index }
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Filter")
            Slider(value: $volume) { Text("Volume") }
            TextField("Note title", text: $title)
        } header: {
            DesktopHeader(title: "Existing widgets", hint: "the pointer, the wheel and the keys")
        }
    }
}

/// A Desktop section's header, as the gallery's card label line: the title, then the card's hint
/// at the end of the line.
struct DesktopHeader: View {
    let title: String
    let hint: String

    var body: some View {
        HStack {
            Text(title)
            Spacer()
            Text(hint).font(.caption)
        }
        .textCase(nil)
    }
}
