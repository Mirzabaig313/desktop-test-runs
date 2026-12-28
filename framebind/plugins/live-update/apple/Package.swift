// swift-tools-version:6.0
// Only `swift test` reads this file: an app's build compiles the files with swiftc
// (`swift/build-live-activity.sh`). The package holds the parts that use neither ActivityKit nor
// WidgetKit, so that their tests run on the Mac.
import PackageDescription

let package = Package(
    name: "LiveActivityParts",
    platforms: [.macOS(.v14)],
    targets: [
        .systemLibrary(name: "FramebindLiveActivity", path: "include"),
        .target(
            name: "LiveActivityParts",
            dependencies: ["FramebindLiveActivity"],
            path: ".",
            exclude: [
                "Cargo.toml", "LICENSE-APACHE", "LICENSE-MIT", "README.md", "include", "lab", "src",
                "tests", "extension/Info.plist", "extension/LiveActivityWidget.swift",
                "swift/LiveActivityShim.swift", "swift/Tests", "swift/build-live-activity.sh",
                "swift/build-live-activity-test.sh",
            ],
            sources: [
                "swift/LiveAttributes.swift", "swift/LiveContentCopy.swift",
                "swift/LiveAnswer.swift", "swift/LiveCalls.swift", "swift/LiveSupport.swift",
                "swift/LiveEnding.swift", "swift/LiveActivities.swift",
                "extension/LiveViewContent.swift", "extension/LiveViews.swift",
            ],
            swiftSettings: [.unsafeFlags(["-warnings-as-errors"])]
        ),
        .testTarget(
            name: "LiveActivityPartsTests", dependencies: ["LiveActivityParts"],
            path: "swift/Tests"
        ),
    ]
)
