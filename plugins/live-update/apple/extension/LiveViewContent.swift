import Foundation

enum LivePlace: Sendable {
    /// Also in Notification Center and in the banner.
    case lockScreen
    /// The Dynamic Island, held open.
    case expanded
    /// The end of the closed Dynamic Island.
    case compact
    /// The small view beside another app's. StandBy shows it on the Lock Screen.
    case minimal
}

/// What one view draws. An empty one shows the app's icon.
struct LiveViewContent: Equatable, Sendable {
    var title: String?
    var text: String?
    var chipText: String?
    var bar: LiveBar?
    var countdownEnd: Date?
}

extension LiveViewContent {
    /// With a public form (`lockScreenTitle`) the Lock Screen's view has that title alone and the
    /// minimal view nothing, since a locked phone shows both. Stale content is not shown:
    /// ActivityKit can keep it for hours after the app has stopped.
    init(_ place: LivePlace, _ state: FramebindLiveUpdateAttributesV1.ContentState, appName: String, isStale: Bool) {
        self.init()
        switch place {
        case .lockScreen where isStale, .expanded where isStale:
            title = appName
        case .compact where isStale, .minimal where isStale:
            break
        case .lockScreen where state.lockScreenTitle != nil:
            title = state.lockScreenTitle
        case .minimal where state.lockScreenTitle != nil:
            break
        case .lockScreen, .expanded:
            title = state.title
            text = state.text
            chipText = state.chipText
            bar = LiveBar(state.progress)
            countdownEnd = state.countdownEnd
        case .compact:
            chipText = state.chipText
            if chipText == nil { countdownEnd = state.countdownEnd }
            if chipText == nil, countdownEnd == nil { bar = LiveBar(state.progress) }
        case .minimal:
            bar = LiveBar(state.progress)
        }
    }

    /// What VoiceOver calls a view without a title. It says no more than the view may show.
    static func name(
        of place: LivePlace, _ state: FramebindLiveUpdateAttributesV1.ContentState, appName: String, isStale: Bool
    ) -> String {
        let isPublic = state.lockScreenTitle != nil && place == .minimal
        return isStale || isPublic ? appName : state.title
    }
}

/// A progress bar. Positions are parts of its length, 0 to 1.
struct LiveBar: Equatable, Sendable {
    struct Part: Equatable, Sendable {
        var start: Double
        var end: Double
        /// 0xRRGGBBAA, or nil for the tint colour.
        var color: UInt32?
    }

    struct Point: Equatable, Sendable {
        var at: Double
        var color: UInt32
    }

    /// Nil when the end is not known.
    var fraction: Double?
    var parts = [Part(start: 0, end: 1, color: nil)]
    var points: [Point] = []

    /// Nil when there is nothing to draw. Doubles, since sums of the numbers could overflow.
    init?(_ progress: LiveProgress?) {
        guard let progress else { return nil }
        if progress.kind == .indeterminate { return }
        guard progress.max > 0 else { return nil }
        let whole = Double(progress.max)
        let place = { (at: Double) in min(at / whole, 1) }
        fraction = place(Double(progress.value))
        guard progress.kind == .journey else { return }
        var length = 0.0
        let segments = progress.segments.map { segment in
            defer { length += Double(segment.at) }
            return Part(
                start: place(length), end: place(length + Double(segment.at)), color: segment.color)
        }
        if !segments.isEmpty { parts = segments.filter { $0.start < $0.end } }
        points = progress.points.map { Point(at: place(Double($0.at)), color: $0.color) }
    }
}
