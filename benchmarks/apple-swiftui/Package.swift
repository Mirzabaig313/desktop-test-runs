// swift-tools-version:5.9
// Only `swift test` reads this file: the app is built by the compile line in README.md (swiftc).
// The package holds the plain parts (no SwiftUI) so their tests run on the Mac without Catalyst.
import PackageDescription

let package = Package(
    name: "TwinModel",
    targets: [
        .target(
            name: "TwinModel",
            path: "Sources",
            exclude: [
                "TwinApp.swift", "HomePage.swift", "ListPage.swift", "Components.swift",
                "FieldsPage.swift", "TextPage.swift", "PagesPage.swift", "ControlsPage.swift",
                "DesktopPage.swift", "DesktopExpanders.swift", "PlatformPage.swift",
                "PlatformStores.swift",
            ]
        ),
        .testTarget(name: "TwinModelTests", dependencies: ["TwinModel"], path: "Tests"),
    ]
)
