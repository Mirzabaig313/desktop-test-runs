import SwiftUI

/// The gallery's Desktop page.
struct DesktopPage: View {
    private static let notes = ["Groceries", "Travel plans", "Recipes", "Book list"]
    private static let chips = ["All", "Pinned", "Shared"]

    @State private var note: String? = DesktopPage.notes[0]
    @State private var chip = 0
    @State private var volume = 0.5
    @State private var title = ""

    var body: some View {
        container
    }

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
