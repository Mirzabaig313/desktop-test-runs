import SwiftUI

/// The gallery's Text page, with the system's font fallback.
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
