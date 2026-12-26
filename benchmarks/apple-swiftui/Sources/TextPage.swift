import SwiftUI

/// The Text page (crates/framebind-gallery/src/text.rs) as a grouped `Form`: the Scripts, Emoji
/// and Mixed sections, every run drawn by the system's own font fallback. The strings are
/// `TextSamples`, which a test reads against text.rs.
struct TextPage: View {
    var body: some View {
        Form {
            SamplesSection(header: TextSamples.cardHeaders[0], samples: TextSamples.scripts)
            SamplesSection(header: TextSamples.cardHeaders[1], samples: TextSamples.emoji)
            MixedSection(header: TextSamples.cardHeaders[2])
        }
        .formStyle(.grouped)
    }
}

/// A section of samples: each is a secondary Caption naming it, then the sample in Body type.
private struct SamplesSection: View {
    let header: (String, String)
    let samples: [TextSample]

    var body: some View {
        Section {
            ForEach(samples, id: \.label) { sample in
                VStack(alignment: .leading, spacing: 0) {
                    Text(sample.label)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Text(sample.text).font(.body)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } header: {
            SectionTitle(title: header.0, status: header.1)
        }
    }
}

private struct MixedSection: View {
    let header: (String, String)

    var body: some View {
        Section {
            Text(TextSamples.mixed)
                .font(.body)
                .frame(maxWidth: .infinity, alignment: .leading)
        } header: {
            SectionTitle(title: header.0, status: header.1)
        }
    }
}
