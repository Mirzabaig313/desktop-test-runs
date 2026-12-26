// The Platform page's words, values and rules (crates/framebind-gallery/src/plugins/: the live
// update card and the Platform cards), apart from the system's calls. Plain Swift, so `swift test`
// can read it.

/// A card of the page: the gallery's module of it, its title and its hint.
struct PlatformCard: Equatable {
    let module: String
    let title: String
    let hint: String
}

enum PlatformStrings {
    /// The page's title, the Compose twin's.
    static let title = "Platform"

    static let liveUpdate = PlatformCard(
        module: "live_update", title: "Live update", hint: "a phone notification")
    static let permission = PlatformCard(
        module: "permission", title: "Permission", hint: "notifications")
    static let connectivity = PlatformCard(
        module: "connectivity", title: "Connectivity", hint: "live")
    static let file = PlatformCard(module: "file", title: "File", hint: "document picker")

    /// The cards the page builds, in the order of the gallery's Plugins page.
    static let builtCards = [liveUpdate, permission, connectivity, file]
    /// The Platform cards the page leaves out: host requests and host values, no plugin's.
    static let leftOutCards = ["actions", "values"]

    static let advance = "Advance"
    static let end = "End"
    static let checkAccess = "Check access"
    static let allowNotifications = "Allow notifications"
    /// The live update card's buttons the page builds, in the gallery's order.
    static let liveButtons: [String] =
        LiveSample.allCases.map(\.button) + [advance] + LockChoice.allCases.map(\.button)
        + [end, checkAccess, allowNotifications]
    /// The ones it leaves out: a timer that posts what Advance posts, a second name for End where
    /// there is one notification, and a settings page of Live Activities.
    static let leftOutLiveButtons = ["Advance every second", "End all", "Promotion settings"]

    static let checkNotificationAccess = "Check notification access"
    static let askForAccess = "Ask for access"
    static let openAppSettings = "Open app settings"
    static let pick = "Pick"
}

// MARK: - Connectivity

/// The kind of the network in use, as the connectivity plugin's `NetworkKind`.
enum NetworkKind: String, CaseIterable {
    case none
    case wifi = "Wi-Fi"
    case cellular
    case wired
    case other
}

/// What the page reads of one network path.
struct PathReading {
    enum Status {
        case satisfied
        case unsatisfied
        case requiresConnection
        /// A status this code does not know.
        case unknown
    }

    var status: Status
    var isExpensive = false
    /// Low Data Mode.
    var isConstrained = false
    var usesWifi = false
    var usesCellular = false
    var usesWired = false
}

/// The three values of a path, as the connectivity plugin's `Connectivity`.
struct NetworkSummary: Equatable {
    let online: Bool
    let metered: Bool
    let kind: NetworkKind

    static let noNetwork = NetworkSummary(online: false, metered: false, kind: .none)

    /// The state `path` means, by the rule of the plugin's Apple half, or nil when its status tells
    /// nothing. Only a path with a usable route is online; without one nothing is metered.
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

    /// The card's line; "Not known" before the first path, never "Offline".
    static func line(_ state: NetworkSummary?) -> String {
        guard let state else { return "Not known" }
        let online = state.online ? "Online" : "Offline"
        let metered = state.metered ? "metered" : "not metered"
        return "\(online), \(metered), \(state.kind.rawValue)"
    }
}

// MARK: - Notification access

/// The notification authorization status, as far as the page tells its cases apart.
enum NotificationStatus: Equatable {
    /// The user was not asked.
    case notDetermined
    case denied
    /// Authorized, provisional (quiet notifications) or ephemeral (an app clip).
    case allowed
    /// A status this code does not know.
    case unknown

    /// The Permission card's word, by the rule of the demo plugin's Apple half: before the first
    /// ask the state is "Denied", since asking may show the dialog, and a refusal is "Blocked",
    /// since only the settings change it.
    static func word(_ status: NotificationStatus?) -> String {
        switch status {
        case nil: "not read"
        case .notDetermined: "Denied"
        case .denied: "Blocked"
        case .allowed: "Granted"
        case .unknown: "unavailable"
        }
    }

    /// The Permission card's line.
    static func accessLine(_ status: NotificationStatus?) -> String {
        "Access: \(word(status))"
    }

    /// The live update card's Access line. The page posts notifications only, so the promotion is
    /// the plugin's answer where there are no Live Activities; Apple systems have the level 0.
    var liveAccessLine: String {
        "notifications \(self == .allowed ? "on" : "off"), promotion unsupported, platform level 0"
    }
}

// MARK: - The live update

/// What a Start button starts.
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

/// What the lock picker chose, for the next post. The raw value is the card's line.
enum LockChoice: String, CaseIterable {
    case hidden
    case publicTitle = "public title"
    case shown

    var button: String { "Lock: \(rawValue)" }
}

/// One post of the page's notification.
struct LivePost: Equatable {
    /// The start it belongs to.
    let run: Int
    let title: String
    let body: String?
    /// Whether it raises a banner: a start does, an update replaces the notification quietly.
    let isFirst: Bool
}

/// What became of a post.
enum PostAnswer {
    case posted
    case notAllowed
    case failed
}

/// The live update card's state: which sample runs and the card's lines.
struct LiveUpdateCard {
    static let notStarted = "not started"
    static let starting = "starting"
    static let shown = "shown, promotion unsupported"
    static let notificationsOff = "refused: notifications off"
    static let failed = "refused: failed"
    static let ended = "ended"
    static let accessUnread = "not read yet"

    /// The mode of the next post.
    var lock = LockChoice.hidden
    private(set) var line = LiveUpdateCard.notStarted
    private var running: LiveSample?
    private var run = 0

    /// Starts `sample` in place of the one that runs: the post replaces its notification.
    mutating func start(_ sample: LiveSample) -> LivePost {
        run += 1
        running = sample
        line = Self.starting
        return post(sample, isFirst: true)
    }

    /// An update of what runs, or nil when nothing does, or a countdown, which has no steps. No
    /// notification shows the bar, so the page keeps no value of it.
    func advance() -> LivePost? {
        guard let running, running != .countdown else { return nil }
        return post(running, isFirst: false)
    }

    /// The system's answer to `post`; one that came after its live update ended changes nothing.
    /// True when the live update is over by it, and its notification is to be removed.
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

    /// Ends what runs. False when nothing does.
    mutating func end() -> Bool {
        guard running != nil else { return false }
        running = nil
        line = Self.ended
        return true
    }

    /// A start the user does not allow. True when it ended a live update.
    mutating func refuse() -> Bool {
        let hasEnded = end()
        line = Self.notificationsOff
        return hasEnded
    }

    /// A hidden live update shows its title only: Apple has no way to keep one notification off
    /// the lock screen (the plugin's Apple half).
    private func post(_ sample: LiveSample, isFirst: Bool) -> LivePost {
        LivePost(
            run: run, title: sample.title, body: lock == .hidden ? nil : LiveSample.text,
            isFirst: isFirst)
    }
}

// MARK: - The picked file

/// What the File card shows: a status, or the lines of a file. The bytes are in neither.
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
    /// The largest file, the file picker's `MAX_PICKED_FILE_BYTES`.
    static let maxBytes = 33_554_432
    /// The most bytes of one read.
    static let chunkBytes = 65_536
    /// The longest type, the file picker's `MAX_TYPE_BYTES`.
    static let maxTypeBytes = 127
    static let noName = "(no name)"
    /// The type of a file the system gives none for, as the file picker's.
    static let octetStream = "application/octet-stream"

    enum Content: Equatable {
        /// The whole file: its size and the 32-bit sum of its bytes, each unsigned.
        case whole(size: Int, sum: UInt32)
        case tooLarge
        case unreadable
    }

    /// Reads a file to its end through one buffer of `chunkBytes`. `fill` puts the next bytes at the
    /// start of the room it is given and answers their count, 0 at the end and less on a failure.
    ///
    /// A `reportedSize` over `cap` is refused before any read. The bytes read decide otherwise,
    /// since the reported size may be wrong: never more than one byte past the cap is asked for.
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

    /// The type to show: the system's in lower case when it is one `type/subtype` of the file
    /// picker's grammar, else `octetStream`.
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
