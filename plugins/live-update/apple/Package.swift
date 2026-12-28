// swift-tools-version:6.0
// For `swift test` only. An app's build compiles the files with `swift/build-live-activity.sh`. The
// package leaves out what needs ActivityKit or WidgetKit, so that the tests run on a Mac.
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
