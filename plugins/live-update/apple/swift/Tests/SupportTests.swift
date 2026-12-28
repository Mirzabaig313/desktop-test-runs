import Foundation
import XCTest

@testable import LiveActivityParts

/// Which apps are built for Live Activities. The others get a notification.
final class SupportTests: XCTestCase {
    private let folder = FileManager.default.temporaryDirectory
        .appendingPathComponent("framebind-live-support-\(UUID().uuidString)")

    override func tearDown() { try? FileManager.default.removeItem(at: folder) }

    /// An app as an iPhone has it, with the key and with extensions of these kinds.
    private func app(key: Any?, extensions: [(kind: String, mark: Any?)]) throws -> Bundle {
        let app = folder.appendingPathComponent("\(UUID().uuidString).app")
        var info: [String: Any] = ["CFBundleIdentifier": "dev.framebind.test"]
        info["NSSupportsLiveActivities"] = key
        try write(info, app)
        for (at, (kind, mark)) in extensions.enumerated() {
            var info: [String: Any] = [
                "CFBundleIdentifier": "dev.framebind.test.\(at)",
                "NSExtension": ["NSExtensionPointIdentifier": kind],
            ]
            info[LiveSupport.mark] = mark
            try write(info, app.appendingPathComponent("PlugIns/\(at).appex"))
        }
        return try XCTUnwrap(Bundle(url: app))
    }

    private func write(_ info: [String: Any], _ bundle: URL) throws {
        try FileManager.default.createDirectory(at: bundle, withIntermediateDirectories: true)
        let data = try PropertyListSerialization.data(
            fromPropertyList: info, format: .xml, options: 0)
        try data.write(to: bundle.appendingPathComponent("Info.plist"))
    }

    private let widget: (String, Any?) = ("com.apple.widgetkit-extension", true)
    private let ownWidget: (String, Any?) = ("com.apple.widgetkit-extension", nil)
    private let share: (String, Any?) = ("com.apple.share-services", true)

    func testTheKeyAndThePluginsExtensionAreBothNeeded() throws {
        XCTAssertTrue(LiveSupport.isBuiltIn(try app(key: true, extensions: [share, ownWidget, widget])))
        for (key, extensions) in [
            (nil, [widget]), (false, [widget]), ("YES", [widget]), (true, []), (true, [share]),
            (true, [ownWidget]),
        ] as [(Any?, [(String, Any?)])] {
            let app = try app(key: key, extensions: extensions)
            XCTAssertFalse(LiveSupport.isBuiltIn(app), "\(String(describing: key)) \(extensions)")
        }
    }
}
