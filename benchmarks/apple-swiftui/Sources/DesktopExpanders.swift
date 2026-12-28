import SwiftUI

/// The Desktop page's expander section.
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

    private var openLine: String {
        func word(_ open: Bool) -> String { open ? "open" : "closed" }
        return "Details \(word(details)), Shortcuts \(word(shortcuts))"
    }
}
