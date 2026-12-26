import Foundation

#if os(iOS) && !targetEnvironment(macCatalyst)
    import ActivityKit

    extension FramebindLiveUpdateAttributesV1: ActivityAttributes {}
#endif

/// The data of a live update's Live Activity, compiled into the app and into its widget extension:
/// the app encodes it, ActivityKit carries it, and the extension decodes it.
///
/// **The name never changes after a release, and no field is renamed or removed.** ActivityKit finds
/// an app's activities by the type's name, without its module, and stores the fields as they are. An
/// app update must still find and read an activity that the version before it started, or it can never
/// end it, and its text stays on the Lock Screen. A field added later is optional. Data that cannot
/// follow these rules gets a second type, `...V2`, and an end then covers both.
struct FramebindLiveUpdateAttributesV1: Codable, Hashable, Sendable {
    /// The most bytes of the attributes and the state together, encoded. Apple: "can't exceed a
    /// combined size of 4 KB".
    static let maxEncodedBytes = 4_096

    /// The live update's slot, 0 to 3: how an end finds an activity of an earlier run.
    let slot: Int
    /// The app's name as the home screen shows it.
    let appName: String

    /// What the views show now.
    struct ContentState: Codable, Hashable, Sendable {
        var title: String
        var text: String?
        var chipText: String?
        /// `nil` when every view shows the content. Otherwise the views that a locked phone can show
        /// keep to the public form, and this is all that the Lock Screen's view shows.
        var lockScreenTitle: String?
        var progress: LiveProgress?
        var countdownEnd: Date?
    }
}

/// A live update's progress.
struct LiveProgress: Codable, Hashable, Sendable {
    enum Kind: Int, Codable, Sendable {
        case indeterminate, determinate, journey
    }

    var kind: Kind
    var value: UInt32 = 0
    var max: UInt32 = 0
    /// The parts of a journey's bar, in order from its start.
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
    /// Whether ActivityKit takes these attributes with `state`.
    func fits(_ state: ContentState) -> Bool {
        let encoder = JSONEncoder()
        guard let own = try? encoder.encode(self), let states = try? encoder.encode(state) else {
            return false
        }
        return own.count + states.count <= Self.maxEncodedBytes
    }
}

/// Lengths only: a state that ends up in a message carries no text there.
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
