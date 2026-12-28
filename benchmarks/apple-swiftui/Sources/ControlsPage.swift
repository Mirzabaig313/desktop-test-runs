import SwiftUI

/// The gallery's Controls section, with the cards that have a system control.
struct ControlsPage: View {
    @State private var mode = ThemeMode.system
    @State private var switches = ControlsStrings.switches.map(\.on)
    @State private var reduceMotion = false
    @State private var filter = 0
    @State private var firstChosen = false
    @State private var query = ""

    var body: some View {
        container
            .searchable(text: $query)
            .navigationTitle("Controls")
            .inlineTitle()
    }

    @ViewBuilder
    private var container: some View {
        #if os(iOS)
        List { sections }.listStyle(.insetGrouped)
        #else
        Form { sections }.formStyle(.grouped)
        #endif
    }

    @ViewBuilder
    private var sections: some View {
        Section {
            Picker(HomeStrings.themeLabel, selection: $mode) {
                ForEach(ThemeMode.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
        } header: {
            Text("Segmented control").textCase(nil)
        }
        switchSection
        chipSection
        peopleSection
        GroupedListSections()
        SliderSection()
    }

    private var switchSection: some View {
        Section {
            ForEach(ControlsStrings.switches.indices, id: \.self) { index in
                Toggle(ControlsStrings.switches[index].label, isOn: $switches[index])
                    .disabled(!ControlsStrings.switches[index].enabled)
            }
            Toggle(isOn: $reduceMotion) {
                Text(HomeStrings.reduceMotion)
                Text(HomeStrings.reduceMotionSubtitle)
            }
        } header: {
            Text("Switch").textCase(nil)
        }
    }

    private var chipSection: some View {
        Section {
            HStack(spacing: 8) {
                ForEach(ControlsStrings.filters.indices, id: \.self) { index in
                    Chip(title: ControlsStrings.filters[index], chosen: filter == index) {
                        filter = index
                    }
                }
            }
            HStack(spacing: 8) {
                let states = ControlsStrings.chipStates
                Chip(title: states[0], chosen: false) {}
                Chip(title: states[1], chosen: true) {}
                Chip(title: states[2], symbol: "star", chosen: true) {}
                Chip(title: states[3], chosen: false) {}.disabled(true)
            }
        } header: {
            Text("Chips").textCase(nil)
        }
    }

    private var peopleSection: some View {
        Section {
            ForEach(shownPeople, id: \.name) { person in
                personRow(person)
            }
        } header: {
            Text("Avatar").textCase(nil)
        }
    }

    private var shownPeople: [ControlsStrings.Person] {
        let needle = query.lowercased()
        return needle.isEmpty
            ? ControlsStrings.people
            : ControlsStrings.people.filter { $0.name.lowercased().contains(needle) }
    }

    private func personRow(_ person: ControlsStrings.Person) -> some View {
        let first = person.name == ControlsStrings.people[0].name
        let always = person.name == ControlsStrings.people[2].name
        return Button {
            if first { firstChosen.toggle() }
        } label: {
            HStack(spacing: 12) {
                Avatar(initials: person.initials, selected: always || (first && firstChosen))
                TitleAndSubtitle(title: person.name, subtitle: person.subtitle)
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .plainRow()
    }
}

private struct GroupedListSections: View {
    @State private var taps = 0
    @State private var chosen = false
    @State private var reduceMotion = false

    private let rows = ControlsStrings.listStates

    var body: some View {
        Section {
            Button { taps += 1 } label: {
                LabeledContent {
                    Trailing(value: String(taps), chevron: true)
                } label: {
                    iconRow(rows[0], symbol: "list.bullet", tint: Tile.orange.color)
                }
            }
            .plainRow()
            Button { chosen.toggle() } label: {
                LabeledContent {
                    if chosen { Image(systemName: "checkmark").foregroundStyle(.tint) }
                } label: {
                    iconRow(rows[1], symbol: "star", tint: Tile.purple.color)
                }
            }
            .plainRow()
            .accessibilityAddTraits(chosen ? .isSelected : [])
            TitleAndSubtitle(title: rows[2].title, subtitle: rows[2].subtitle)
            iconRow(rows[3], symbol: "gearshape", tint: Tile.green.color).disabled(true)
        } header: {
            Text(ControlsStrings.statesSection).textCase(nil)
        }
        Section {
            Toggle(isOn: $reduceMotion) {
                Text(ControlsStrings.reduceMotion)
                Text(HomeStrings.reduceMotionSubtitle)
            }
            Button {} label: {
                LabeledContent(ControlsStrings.themeRow) {
                    Trailing(value: ControlsStrings.themeValue, chevron: true)
                }
            }
            .plainRow()
        } header: {
            Text(ControlsStrings.switchSection).textCase(nil)
        }
    }

    private func iconRow(
        _ row: ControlsStrings.ListRowWords, symbol: String, tint: Color
    ) -> some View {
        Label {
            TitleAndSubtitle(title: row.title, subtitle: row.subtitle)
        } icon: {
            Image(systemName: symbol).foregroundStyle(tint)
        }
    }
}

private struct SliderSection: View {
    @State private var values = ControlsStrings.sliders.map(\.value)

    var body: some View {
        Section {
            ForEach(ControlsStrings.sliders.indices, id: \.self) { index in
                VStack(alignment: .leading, spacing: 4) {
                    caption(ControlsStrings.sliders[index].caption)
                    slider(index)
                        .labelsHidden()
                        .disabled(!ControlsStrings.sliders[index].enabled)
                    if index == 0 { caption(ControlsStrings.sliderValue(values[index])) }
                }
            }
        } header: {
            Text(ControlsStrings.sliderTitle).textCase(nil)
        }
    }

    @ViewBuilder
    private func slider(_ index: Int) -> some View {
        let shown = ControlsStrings.sliders[index]
        if let step = shown.step {
            Slider(value: $values[index], in: shown.range, step: step) { Text(shown.label) }
        } else {
            Slider(value: $values[index], in: shown.range) { Text(shown.label) }
        }
    }

    private func caption(_ text: String) -> some View {
        Text(text).font(.subheadline).foregroundStyle(.secondary)
    }
}

private struct Trailing: View {
    let value: String
    let chevron: Bool

    var body: some View {
        HStack(spacing: 6) {
            Text(value).foregroundStyle(.secondary)
            if chevron {
                Image(systemName: "chevron.right")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
            }
        }
    }
}

private struct TitleAndSubtitle: View {
    let title: String
    let subtitle: String

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).foregroundStyle(.primary)
            Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
        }
    }
}

extension View {
    @ViewBuilder
    fileprivate func plainRow() -> some View {
        #if os(macOS)
        buttonStyle(.plain)
        #else
        self
        #endif
    }
}
