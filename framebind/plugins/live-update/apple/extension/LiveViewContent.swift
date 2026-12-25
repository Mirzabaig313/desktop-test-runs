import Foundation

/// Where the system draws a Live Activity.
enum LivePlace: Sendable {
    /// The Lock Screen's view, which Notification Center and the banner show too.
    case lockScreen
    /// The Dynamic Island, held open.
    case expanded
    /// The end of the closed Dynamic Island. Its start holds the app's icon.
    case compact
    /// The smallest view, beside another app's. StandBy draws it on the Lock Screen.
    case minimal
}

/// What one view draws. A view with nothing to draw shows the app's icon.
struct LiveViewContent: Equatable, Sendable {
    var title: String?
    var text: String?
    var chipText: String?
    var bar: LiveBar?
    var countdownEnd: Date?
}

extension LiveViewContent {
    /// - **The public form** (`lockScreenTitle`) binds the two views that a locked phone shows: the
    ///   Lock Screen's has that title alone, and the minimal one nothing.
    /// - **Stale content** is not shown. Android removes such a live update. ActivityKit keeps it, for
    ///   hours when the app no longer runs, so it says no more than which app it is from.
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

    /// What a screen reader calls a view that draws no title: never more than a view in this place
    /// may show.
    static func name(
        of place: LivePlace, _ state: FramebindLiveUpdateAttributesV1.ContentState, appName: String, isStale: Bool
    ) -> String {
        let isPublic = state.lockScreenTitle != nil && place == .minimal
        return isStale || isPublic ? appName : state.title
    }
}

/// A progress bar, as parts of its whole length.
struct LiveBar: Equatable, Sendable {
    struct Part: Equatable, Sendable {
        var start: Double
        var end: Double
        /// 0xRRGGBBAA, or `nil` for the system's.
        var color: UInt32?
    }

    struct Point: Equatable, Sendable {
        var at: Double
        var color: UInt32
    }

    /// How much is done, 0 to 1; `nil` when the end is not known.
    var fraction: Double?
    var parts = [Part(start: 0, end: 1, color: nil)]
    var points: [Point] = []

    /// `nil` when there is nothing to draw. The numbers are doubles, so that no sum overflows.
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
