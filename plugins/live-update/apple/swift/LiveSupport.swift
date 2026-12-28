import Foundation

/// Whether the app is built for Live Activities: its Info.plist declares them, and a widget
/// extension is marked as the one that draws them. ActivityKit does not check the extension.
/// Without one it starts an activity that nothing draws.
enum LiveSupport {
    /// Read once, since a bundle does not change while the app runs.
    static let isBuiltIn = isBuiltIn(.main)

    static func isBuiltIn(_ app: Bundle) -> Bool {
        let declares = app.object(forInfoDictionaryKey: "NSSupportsLiveActivities") as? Bool
        guard declares == true else { return false }
        let extensions = app.urls(forResourcesWithExtension: "appex", subdirectory: "PlugIns")
        return (extensions ?? []).contains(where: isWidget)
    }

    /// The key in the extension's Info.plist. It tells the plugin's extension from another widget
    /// extension of the app.
    static let mark = "FramebindLiveUpdates"

    private static let widgetPoint = "com.apple.widgetkit-extension"

    private static func isWidget(_ file: URL) -> Bool {
        guard let bundle = Bundle(url: file) else { return false }
        let point = bundle.object(forInfoDictionaryKey: "NSExtension") as? [String: Any]
        let isWidget = point?["NSExtensionPointIdentifier"] as? String == widgetPoint
        return isWidget && bundle.object(forInfoDictionaryKey: mark) as? Bool == true
    }
}
