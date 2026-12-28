import Foundation

/// Whether an app is built for Live Activities: its `Info.plist` declares them, and it has the
/// plugin's widget extension to draw them, which its `Info.plist` marks.
///
/// ActivityKit is no help with either. In a simulator `areActivitiesEnabled` is true for an app
/// without the key, and each start is refused as `unsupportedTarget`. For an app with the key and
/// no extension the start succeeds, the activity is active and listed, and nothing is drawn (iOS
/// 26.5 simulator). An app can have a widget extension of its own, which knows nothing of the
/// plugin's activity: hence the mark.
enum LiveSupport {
    /// The app's, read once: a bundle does not change while its app runs.
    static let isBuiltIn = isBuiltIn(.main)

    static func isBuiltIn(_ app: Bundle) -> Bool {
        let declares = app.object(forInfoDictionaryKey: "NSSupportsLiveActivities") as? Bool
        guard declares == true else { return false }
        // Where an iPhone app has its extensions.
        let extensions = app.urls(forResourcesWithExtension: "appex", subdirectory: "PlugIns")
        return (extensions ?? []).contains(where: isWidget)
    }

    /// Says that a widget extension draws the plugin's activity.
    static let mark = "FramebindLiveUpdates"

    private static let widgetPoint = "com.apple.widgetkit-extension"

    private static func isWidget(_ file: URL) -> Bool {
        guard let bundle = Bundle(url: file) else { return false }
        let point = bundle.object(forInfoDictionaryKey: "NSExtension") as? [String: Any]
        let isWidget = point?["NSExtensionPointIdentifier"] as? String == widgetPoint
        return isWidget && bundle.object(forInfoDictionaryKey: mark) as? Bool == true
    }
}
