import SwiftUI
import UniformTypeIdentifiers

#if os(iOS)
import UIKit
#endif

/// The gallery's Platform cards, with the system called directly.
struct PlatformPage: View {
    @StateObject private var live = LiveUpdateStore()
    @StateObject private var permission = PermissionStore()
    @StateObject private var path = PathStore()
    @StateObject private var file = FileStore()

    var body: some View {
        container
            .fileImporter(isPresented: $file.isPicking, allowedContentTypes: [.item]) { result in
                file.picked(result)
            }
            .onChange(of: file.isPicking) { isPicking in
                if !isPicking { file.pickerClosed() }
            }
            .onAppear { path.start() }
            .onDisappear {
                path.stop()
                live.close()
                permission.close()
                file.close()
            }
            .navigationTitle(PlatformStrings.title)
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
        LiveUpdateSection(live: live)
        PermissionSection(permission: permission)
        PlatformSection(card: PlatformStrings.connectivity) {
            StatusLine(name: PlatformStrings.connectivity.title, line: NetworkSummary.line(path.state))
        }
        PlatformSection(card: PlatformStrings.file) {
            AppButton(title: PlatformStrings.pick) { file.pick() }
            ForEach(file.shown.lines, id: \.self) { Text($0) }
        }
    }
}

private struct PlatformSection<Content: View>: View {
    let card: PlatformCard
    @ViewBuilder let content: () -> Content

    var body: some View {
        Section {
            content()
        } header: {
            SectionTitle(title: card.title, status: card.hint)
        }
    }
}

private struct StatusLine: View {
    let name: String
    let line: String

    var body: some View {
        Text(line)
            .accessibilityLabel(name)
            .accessibilityValue(line)
    }
}

private struct ButtonRow<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { content() }
            VStack(alignment: .leading, spacing: 8) { content() }
        }
    }
}

private struct LiveUpdateSection: View {
    @ObservedObject var live: LiveUpdateStore

    var body: some View {
        PlatformSection(card: PlatformStrings.liveUpdate) {
            ButtonRow {
                ForEach(LiveSample.allCases, id: \.self) { sample in
                    AppButton(title: sample.button) { live.start(sample) }
                }
            }
            AppButton(title: PlatformStrings.advance, variant: .tonal) { live.advance() }
            ButtonRow {
                ForEach(LockChoice.allCases, id: \.self) { choice in
                    AppButton(title: choice.button, variant: .tonal) { live.card.lock = choice }
                        .accessibilityAddTraits(live.card.lock == choice ? .isSelected : [])
                }
            }
            AppButton(title: PlatformStrings.end, variant: .tonal) { live.end() }
            ButtonRow {
                AppButton(title: PlatformStrings.checkAccess, variant: .tonal) { live.checkAccess() }
                AppButton(title: PlatformStrings.allowNotifications, variant: .tonal) {
                    live.allowNotifications()
                }
            }
            StatusLine(name: PlatformStrings.liveUpdate.title, line: live.card.line)
            StatusLine(name: "Lock screen", line: live.card.lock.rawValue)
            StatusLine(name: "Access", line: live.access)
        }
    }
}

private struct PermissionSection: View {
    @ObservedObject var permission: PermissionStore
    @Environment(\.openURL) private var openURL

    var body: some View {
        PlatformSection(card: PlatformStrings.permission) {
            StatusLine(
                name: "Notification access",
                line: NotificationStatus.accessLine(permission.status))
            AppButton(title: PlatformStrings.checkNotificationAccess) { permission.check() }
            AppButton(title: PlatformStrings.askForAccess) { permission.ask() }
            #if os(iOS)
            // A Mac app has no settings page of its own to open.
            if permission.status == .denied {
                AppButton(title: PlatformStrings.openAppSettings) {
                    if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                }
            }
            #endif
        }
    }
}
