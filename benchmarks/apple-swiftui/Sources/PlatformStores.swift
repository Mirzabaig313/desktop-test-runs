import Network
import SwiftUI
import UniformTypeIdentifiers
import UserNotifications

@MainActor
final class PathStore: ObservableObject {
    @Published private(set) var state: NetworkSummary?
    private var monitor: NWPathMonitor?

    func start() {
        guard monitor == nil else { return }
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let state = NetworkSummary.of(PathReading(path))
            MainActor.assumeIsolated { self.state = state }
        }
        monitor.start(queue: .main)
        self.monitor = monitor
    }

    func stop() {
        monitor?.cancel()
        monitor = nil
    }
}

extension PathReading {
    init(_ path: NWPath) {
        let status: Status =
            switch path.status {
            case .satisfied: .satisfied
            case .unsatisfied: .unsatisfied
            case .requiresConnection: .requiresConnection
            @unknown default: .unknown
            }
        self.init(
            status: status, isExpensive: path.isExpensive, isConstrained: path.isConstrained,
            usesWifi: path.usesInterfaceType(.wifi),
            usesCellular: path.usesInterfaceType(.cellular),
            usesWired: path.usesInterfaceType(.wiredEthernet))
    }
}

enum Notifications {
    private static let identifier = "dev.framebind.swiftuitwin.live_update"

    static func status() async -> NotificationStatus {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        switch settings.authorizationStatus {
        case .notDetermined: return .notDetermined
        case .denied: return .denied
        case .authorized, .provisional: return .allowed
        #if os(iOS)
        case .ephemeral: return .allowed
        #endif
        default: return .unknown
        }
    }

    static func ask() async -> NotificationStatus {
        _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert])
        return await status()
    }

    static func post(_ post: LivePost) async -> PostAnswer {
        let content = UNMutableNotificationContent()
        content.title = post.title
        if let body = post.body { content.body = body }
        content.interruptionLevel = post.isFirst ? .active : .passive
        let request = UNNotificationRequest(
            identifier: identifier, content: content, trigger: nil)
        do {
            try await UNUserNotificationCenter.current().add(request)
            return .posted
        } catch {
            let code = (error as? UNError)?.code
            return code == .notificationsNotAllowed ? .notAllowed : .failed
        }
    }

    static func remove() {
        let center = UNUserNotificationCenter.current()
        center.removePendingNotificationRequests(withIdentifiers: [identifier])
        center.removeDeliveredNotifications(withIdentifiers: [identifier])
    }

    @MainActor
    static func showInFront() {
        UNUserNotificationCenter.current().delegate = NotificationDelegate.shared
    }
}

private final class NotificationDelegate: NSObject, UNUserNotificationCenterDelegate, Sendable {
    static let shared = NotificationDelegate()

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        let isFirst = notification.request.content.interruptionLevel == .active
        completionHandler(isFirst ? [.list, .banner] : .list)
    }
}

@MainActor
final class PermissionStore: ObservableObject {
    @Published private(set) var status: NotificationStatus?
    private var call: Task<Void, Never>?

    func check() { read { await Notifications.status() } }

    func ask() { read { await Notifications.ask() } }

    func close() { call?.cancel() }

    private func read(_ status: @escaping @Sendable () async -> NotificationStatus) {
        call?.cancel()
        call = Task {
            let answer = await status()
            if !Task.isCancelled { self.status = answer }
        }
    }
}

@MainActor
final class LiveUpdateStore: ObservableObject {
    @Published var card = LiveUpdateCard()
    @Published private(set) var access = LiveUpdateCard.accessUnread
    private var request: Task<Void, Never>?
    private var accessCall: Task<Void, Never>?
    private var last: Task<Void, Never>?

    func start(_ sample: LiveSample) {
        request?.cancel()
        request = Task {
            let status = await Notifications.ask()
            if Task.isCancelled { return }
            if status == .allowed {
                Notifications.showInFront()
                send(card.start(sample))
            } else if card.refuse() {
                remove()
            }
        }
    }

    func advance() {
        if let post = card.advance() { send(post) }
    }

    func end() {
        if card.end() { remove() }
    }

    func close() {
        request?.cancel()
        accessCall?.cancel()
        end()
    }

    func checkAccess() { readAccess { await Notifications.status() } }

    func allowNotifications() { readAccess { await Notifications.ask() } }

    private func readAccess(_ status: @escaping @Sendable () async -> NotificationStatus) {
        accessCall?.cancel()
        accessCall = Task {
            let answer = await status()
            if !Task.isCancelled { access = answer.liveAccessLine }
        }
    }

    private func send(_ post: LivePost) {
        let before = last
        last = Task {
            await before?.value
            let answer = await Notifications.post(post)
            if card.answered(post, answer) { Notifications.remove() }
        }
    }

    private func remove() {
        let before = last
        last = Task {
            await before?.value
            Notifications.remove()
        }
    }
}

@MainActor
final class FileStore: ObservableObject {
    @Published var isPicking = false
    @Published private(set) var shown = FileShown.noFile
    private var awaitsPick = false
    private var read: Task<Void, Never>?

    func pick() {
        read?.cancel()
        awaitsPick = true
        isPicking = true
    }

    func picked(_ result: Result<URL, any Error>) {
        awaitsPick = false
        guard case .success(let url) = result else {
            shown = .unreadable
            return
        }
        read?.cancel()
        read = Task {
            let file = await Self.readFile(at: url)
            if !Task.isCancelled { shown = file }
        }
    }

    func pickerClosed() {
        if awaitsPick {
            awaitsPick = false
            shown = .noFile
        }
    }

    func close() { read?.cancel() }

    private static func readFile(at url: URL) async -> FileShown {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(returning: FileShown.reading(url))
            }
        }
    }
}

extension FileShown {
    fileprivate static func reading(_ url: URL) -> FileShown {
        let isGranted = url.startAccessingSecurityScopedResource()
        defer { if isGranted { url.stopAccessingSecurityScopedResource() } }
        if let refusal = refusalReason(currentValues(of: url.resolvingSymlinksInPath())) { return refusal }
        var shown = FileShown.unreadable
        NSFileCoordinator().coordinate(
            readingItemAt: url, options: [.withoutChanges, .resolvesSymbolicLink], error: nil
        ) { place in
            shown = reading(place, named: url.lastPathComponent)
        }
        return shown
    }

    private static func reading(_ place: URL, named name: String) -> FileShown {
        let values = currentValues(of: place)
        if let refusal = refusalReason(values) { return refusal }
        guard let stream = InputStream(url: place) else { return .unreadable }
        stream.open()
        defer { stream.close() }
        if stream.streamStatus == .error { return .unreadable }
        let content = PickedFile.readCapped(reportedSize: values?.fileSize) { room in
            guard let start = room.baseAddress else { return -1 }
            return stream.read(start, maxLength: room.count)
        }
        switch content {
        case .tooLarge: return .tooLarge
        case .unreadable: return .unreadable
        case .whole(let size, let sum):
            return .read(
                name: PickedFile.shownName(name),
                type: PickedFile.shownType(values?.contentType?.preferredMIMEType), size: size, sum: sum)
        }
    }

    private static func currentValues(of url: URL) -> URLResourceValues? {
        var url = url
        url.removeAllCachedResourceValues()
        return try? url.resourceValues(forKeys: [.contentTypeKey, .fileSizeKey, .isRegularFileKey])
    }

    private static func refusalReason(_ values: URLResourceValues?) -> FileShown? {
        if values?.isRegularFile == false { return .unreadable }
        if let size = values?.fileSize, size > PickedFile.maxBytes { return .tooLarge }
        return nil
    }
}
