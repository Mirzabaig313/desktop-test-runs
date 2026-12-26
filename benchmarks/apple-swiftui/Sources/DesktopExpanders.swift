import SwiftUI

/// The Desktop page's expander section (crates/framebind-gallery/src/desktop/expanders.rs): two
/// `DisclosureGroup`s, "Details" closed and "Shortcuts" open at start, under a header line that
/// says which are open, with the gallery card's words.
struct DesktopExpanders: View {
    @State private var details = false
    @State private var shortcuts = true

    var body: some View {
        Section {
            DisclosureGroup("Details", isExpanded: $details) {
                Text("Created on 12 December")
                Text("The body is built while the expander is open.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            DisclosureGroup("Shortcuts", isExpanded: $shortcuts) {
                Text("Enter or Space opens and closes")
                Text("Right opens")
                Text("Left closes")
            }
        } header: {
            VStack(alignment: .leading) {
                DesktopHeader(title: "Expanders", hint: "a click, Enter, Space, Left and Right")
                Text(openLine).font(.caption).textCase(nil)
            }
        }
    }

    /// Which of the two groups are open, as the gallery's header reads it.
    private var openLine: String {
        func word(_ open: Bool) -> String { open ? "open" : "closed" }
        return "Details \(word(details)), Shortcuts \(word(shortcuts))"
    }
}
