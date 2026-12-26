import SwiftUI

/// What Home keeps while another page shows: the split view builds the detail column anew for
/// each row, and the gallery's Home keeps its count and its Reduce motion choice while a page is
/// open.
struct HomeState {
    var count = 0
    var reduceMotion = false
}

/// The home screen (crates/framebind-gallery/src/home_glass.rs) as a grouped `Form`: the large
/// title "Gallery" and the subtitle, then the Counter, Appearance and Pages sections. A page's
/// row pushes that page.
struct HomePage: View {
    @Binding var state: HomeState
    @Binding var mode: ThemeMode

    var body: some View {
        Form {
            #if os(iOS)
            // The line under the large title; a Mac window shows it as the title bar's subtitle.
            Section {
                Text(HomeStrings.subtitle).foregroundStyle(.secondary)
            }
            .listRowBackground(Color.clear)
            #endif
            CounterSection(count: $state.count)
            AppearanceSection(mode: $mode, reduceMotion: $state.reduceMotion)
            PagesSection()
        }
        .formStyle(.grouped)
        .navigationTitle(HomeStrings.title)
        .largeTitle()
        #if os(macOS)
        .navigationSubtitle(HomeStrings.subtitle)
        #endif
    }
}

/// A section's header: the gallery's words as they are, without the system's upper-casing.
private func header(_ index: Int) -> some View {
    Text(HomeStrings.sections[index]).textCase(nil)
}

private struct CounterSection: View {
    @Binding var count: Int

    var body: some View {
        Section {
            LabeledContent(HomeStrings.countLabel) {
                Text(String(count)).font(.title2).monospacedDigit()
            }
            HStack(spacing: 8) {
                AppButton(title: HomeStrings.addOne) {
                    count = count == Int.max ? count : count + 1
                }
                AppButton(title: HomeStrings.reset, variant: .tonal) { count = 0 }
            }
        } header: {
            header(0)
        }
    }
}

private struct AppearanceSection: View {
    @Binding var mode: ThemeMode
    @Binding var reduceMotion: Bool

    var body: some View {
        Section {
            Picker(HomeStrings.themeLabel, selection: $mode) {
                ForEach(ThemeMode.allCases, id: \.self) { choice in
                    Text(choice.title).tag(choice)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            Toggle(isOn: $reduceMotion) {
                Text(HomeStrings.reduceMotion)
                Text(HomeStrings.reduceMotionSubtitle)
            }
        } header: {
            header(1)
        }
    }
}
