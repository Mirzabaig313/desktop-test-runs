import Foundation

#if os(iOS) && !targetEnvironment(macCatalyst)
    import ActivityKit

    extension FramebindLiveUpdateAttributesV1: ActivityAttributes {}
#endif

/// The data of a Live Activity, compiled into the app and its widget extension.
///
/// **Never rename this type, and never rename or remove a field.** ActivityKit finds activities by
/// the type's name and stores the fields as they are. An updated app has to read an activity that
/// the version before it started, or it cannot end it and the text stays on the Lock Screen. A new
/// field has to be optional.
struct FramebindLiveUpdateAttributesV1: Codable, Hashable, Sendable {
    /// ActivityKit's limit of 4 KB for the attributes and the state together.
    static let maxEncodedBytes = 4_096

    /// 0 to 3. An end finds the activities of an earlier run by it.
    let slot: Int
    /// As the Home Screen shows it.
    let appName: String

    struct ContentState: Codable, Hashable, Sendable {
        var title: String
        var text: String?
        var chipText: String?
        /// Nil when every view may show the content. Otherwise the text of the Lock Screen's view,
        /// and the minimal view shows only the app's icon.
        var lockScreenTitle: String?
        var progress: LiveProgress?
        var countdownEnd: Date?
    }
}

struct LiveProgress: Codable, Hashable, Sendable {
    enum Kind: Int, Codable, Sendable {
        case indeterminate, determinate, journey
    }

    var kind: Kind
    var value: UInt32 = 0
    var max: UInt32 = 0
    /// In order from the bar's start.
    var segments: [LiveMark] = []
    var points: [LiveMark] = []
}

/// A segment's length or a point's position, in the units of the progress, and its colour as
/// 0xRRGGBBAA.
struct LiveMark: Codable, Hashable, Sendable {
    var at: UInt32
    var color: UInt32
}

extension FramebindLiveUpdateAttributesV1 {
    func fits(_ state: ContentState) -> Bool {
        let encoder = JSONEncoder()
        guard let own = try? encoder.encode(self), let states = try? encoder.encode(state) else {
            return false
        }
        return own.count + states.count <= Self.maxEncodedBytes
    }
}

/// Lengths only, so that no log or message shows a text.
extension FramebindLiveUpdateAttributesV1.ContentState: CustomStringConvertible, CustomDebugStringConvertible {
    var description: String {
        "ContentState(titleBytes: \(title.utf8.count), textBytes: \(text?.utf8.count ?? 0), "
            + "chipBytes: \(chipText?.utf8.count ?? 0))"
    }

    var debugDescription: String { description }
}

extension FramebindLiveUpdateAttributesV1.ContentState: CustomReflectable {
    var customMirror: Mirror { Mirror(self, children: []) }
}
