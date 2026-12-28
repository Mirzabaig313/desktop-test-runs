struct PlatformCard: Equatable {
    let module: String
    let title: String
    let hint: String
}

enum PlatformStrings {
    static let title = "Platform"

    static let liveUpdate = PlatformCard(
        module: "live_update", title: "Live update", hint: "a phone notification")
    static let permission = PlatformCard(
        module: "permission", title: "Permission", hint: "notifications")
    static let connectivity = PlatformCard(
        module: "connectivity", title: "Connectivity", hint: "live")
    static let file = PlatformCard(module: "file", title: "File", hint: "document picker")

    static let builtCards = [liveUpdate, permission, connectivity, file]
    static let leftOutCards = ["actions", "values"]

    static let advance = "Advance"
    static let end = "End"
    static let checkAccess = "Check access"
    static let allowNotifications = "Allow notifications"
    static let liveButtons: [String] =
        LiveSample.allCases.map(\.button) + [advance] + LockChoice.allCases.map(\.button)
        + [end, checkAccess, allowNotifications]
    static let leftOutLiveButtons = ["Advance every second", "End all", "Promotion settings"]

    static let checkNotificationAccess = "Check notification access"
    static let askForAccess = "Ask for access"
    static let openAppSettings = "Open app settings"
    static let pick = "Pick"
}

enum NetworkKind: String, CaseIterable {
    case none
    case wifi = "Wi-Fi"
    case cellular
    case wired
    case other
}

struct PathReading {
    enum Status {
        case satisfied
        case unsatisfied
        case requiresConnection
        case unknown
    }

    var status: Status
    var isExpensive = false
    var isConstrained = false
    var usesWifi = false
    var usesCellular = false
    var usesWired = false
}

struct NetworkSummary: Equatable {
    let online: Bool
    let metered: Bool
    let kind: NetworkKind

    static let noNetwork = NetworkSummary(online: false, metered: false, kind: .none)

    static func of(_ path: PathReading) -> NetworkSummary? {
        switch path.status {
        case .satisfied:
            NetworkSummary(
                online: true, metered: path.isExpensive || path.isConstrained, kind: kind(of: path))
        case .unsatisfied, .requiresConnection: noNetwork
        case .unknown: nil
        }
    }

    private static func kind(of path: PathReading) -> NetworkKind {
        if path.usesWifi { return .wifi }
        if path.usesCellular { return .cellular }
        return path.usesWired ? .wired : .other
    }

    static func line(_ state: NetworkSummary?) -> String {
        guard let state else { return "Not known" }
        let online = state.online ? "Online" : "Offline"
        let metered = state.metered ? "metered" : "not metered"
        return "\(online), \(metered), \(state.kind.rawValue)"
    }
}

enum NotificationStatus: Equatable {
    case notDetermined
    case denied
    case allowed
    case unknown

    static func word(_ status: NotificationStatus?) -> String {
        switch status {
        case nil: "not read"
        case .notDetermined: "Denied"
        case .denied: "Blocked"
        case .allowed: "Granted"
        case .unknown: "unavailable"
        }
    }

    static func accessLine(_ status: NotificationStatus?) -> String {
        "Access: \(word(status))"
    }

    var liveAccessLine: String {
        "notifications \(self == .allowed ? "on" : "off"), promotion unsupported, platform level 0"
    }
}

enum LiveSample: CaseIterable {
    case progress
    case journey
    case countdown

    var button: String {
        switch self {
        case .progress: "Start"
        case .journey: "Start journey"
        case .countdown: "Start countdown"
        }
    }

    var title: String {
        switch self {
        case .progress: "Sample progress"
        case .journey: "Sample journey"
        case .countdown: "Sample countdown"
        }
    }

    static let text = "Fixed sample text from the gallery"
}

enum LockChoice: String, CaseIterable {
    case hidden
    case publicTitle = "public title"
    case shown

    var button: String { "Lock: \(rawValue)" }
}

struct LivePost: Equatable {
    let run: Int
    let title: String
    let body: String?
    let isFirst: Bool
}

enum PostAnswer {
    case posted
    case notAllowed
    case failed
}

struct LiveUpdateCard {
    static let notStarted = "not started"
    static let starting = "starting"
    static let shown = "shown, promotion unsupported"
    static let notificationsOff = "refused: notifications off"
    static let failed = "refused: failed"
    static let ended = "ended"
    static let accessUnread = "not read yet"

    var lock = LockChoice.hidden
    private(set) var line = LiveUpdateCard.notStarted
    private var running: LiveSample?
    private var run = 0

    mutating func start(_ sample: LiveSample) -> LivePost {
        run += 1
        running = sample
        line = Self.starting
        return post(sample, isFirst: true)
    }

    func advance() -> LivePost? {
        guard let running, running != .countdown else { return nil }
        return post(running, isFirst: false)
    }

    mutating func answered(_ post: LivePost, _ answer: PostAnswer) -> Bool {
        guard running != nil, post.run == run else { return false }
        switch answer {
        case .posted:
            line = Self.shown
            return false
        case .notAllowed: line = Self.notificationsOff
        case .failed: line = Self.failed
        }
        running = nil
        return true
    }

    mutating func end() -> Bool {
        guard running != nil else { return false }
        running = nil
        line = Self.ended
        return true
    }

    mutating func refuse() -> Bool {
        let hasEnded = end()
        line = Self.notificationsOff
        return hasEnded
    }

    /// A hidden live update still shows its title: Apple cannot keep one notification off the lock
    /// screen.
    private func post(_ sample: LiveSample, isFirst: Bool) -> LivePost {
        LivePost(
            run: run, title: sample.title, body: lock == .hidden ? nil : LiveSample.text,
            isFirst: isFirst)
    }
}

enum FileShown: Equatable {
    case noFile
    case tooLarge
    case unreadable
    case read(name: String, type: String, size: Int, sum: UInt32)

    var lines: [String] {
        switch self {
        case .noFile: ["No file picked"]
        case .tooLarge: ["File too large"]
        case .unreadable: ["File unreadable"]
        case .read(let name, let type, let size, let sum):
            ["Name: \(name)", "Type: \(type)", "Size: \(size) bytes", "Sum: \(sum)"]
        }
    }
}

enum PickedFile {
    static let maxBytes = 33_554_432
    static let chunkBytes = 65_536
    static let maxTypeBytes = 127
    static let noName = "(no name)"
    static let octetStream = "application/octet-stream"

    enum Content: Equatable {
        case whole(size: Int, sum: UInt32)
        case tooLarge
        case unreadable
    }

    static func readCapped(
        reportedSize: Int?, cap: Int = maxBytes,
        fill: (UnsafeMutableBufferPointer<UInt8>) -> Int
    ) -> Content {
        if let reportedSize, reportedSize > cap { return .tooLarge }
        let buffer = UnsafeMutableBufferPointer<UInt8>.allocate(capacity: chunkBytes)
        buffer.initialize(repeating: 0)
        defer { buffer.deallocate() }
        var size = 0
        var sum: UInt32 = 0
        while true {
            let room = min(chunkBytes, cap - size + 1)
            let count = fill(UnsafeMutableBufferPointer(rebasing: buffer[..<room]))
            guard (0...room).contains(count) else { return .unreadable }
            if count == 0 { return .whole(size: size, sum: sum) }
            size += count
            if size > cap { return .tooLarge }
            for byte in buffer[..<count] { sum &+= UInt32(byte) }
        }
    }

    static func shownType(_ raw: String?) -> String {
        guard let raw, raw.utf8.count <= maxTypeBytes, raw.utf8.allSatisfy({ $0 < 0x80 }) else {
            return octetStream
        }
        let lower = raw.lowercased()
        let parts = lower.utf8.split(
            separator: UInt8(ascii: "/"), omittingEmptySubsequences: false)
        let isType = parts.count == 2 && parts.allSatisfy { !$0.isEmpty && $0.allSatisfy(isTypeByte) }
        return isType ? lower : octetStream
    }

    private static func isTypeByte(_ byte: UInt8) -> Bool {
        switch byte {
        case UInt8(ascii: "a")...UInt8(ascii: "z"), UInt8(ascii: "0")...UInt8(ascii: "9"): true
        default: "!#$%&'+-.^_`|~".utf8.contains(byte)
        }
    }

    static func shownName(_ raw: String) -> String {
        raw.isEmpty ? noName : raw
    }
}
