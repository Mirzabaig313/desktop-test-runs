import Foundation
import XCTest

/// Rules that the compiler does not check, read from the sources.
final class SourceTests: XCTestCase {
    private static let folder = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()

    private func sources() throws -> [(name: String, code: String)] {
        try ["swift", "extension"].flatMap { part in
            let folder = Self.folder.appendingPathComponent(part)
            return try FileManager.default
                .contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
                .filter { $0.pathExtension == "swift" }
                .map { file in
                    let lines = try String(contentsOf: file, encoding: .utf8).split(separator: "\n")
                    let code = lines.filter { !$0.drop(while: { $0 == " " }).hasPrefix("//") }
                    return (file.lastPathComponent, code.joined(separator: "\n"))
                }
        }
    }

    /// Texts go to ActivityKit only. A line that can stop the app could show one in its message.
    func testNoTextIsLoggedOrStored() throws {
        let sources = try sources()
        XCTAssertGreaterThanOrEqual(sources.count, 10)
        let words = [
            "print(", "dump(", "NSLog", "os_log", "Logger", "OSLog", "signpost", "UserDefaults",
            "AppStorage", "FileManager", ".write(", "FileHandle", "fatalError", "precondition",
            "assert(", "assertionFailure", "try!", "as!", "UIPasteboard", "NSUserActivity",
        ]
        for (name, code) in sources {
            for word in words where code.contains(word) { XCTFail("\(name) has \(word)") }
        }
    }

    /// No test on the Mac runs the shim. Another dismissal policy would leave the text on the Lock
    /// Screen for hours, and another reading of a state would finish an end too early.
    func testTheShimEndsAtOnceAndReadsDismissedAlone() throws {
        let shim = try XCTUnwrap(sources().first { $0.name == "LiveActivityShim.swift" }).code
        let count = { (text: String) in shim.components(separatedBy: text).count - 1 }
        XCTAssertEqual(count("activity.end("), 1)
        XCTAssertEqual(count("activity.end(nil, dismissalPolicy: .immediate)"), 1)
        XCTAssertEqual(count("dismissalPolicy"), 1)
        XCTAssertEqual(count("self = .dismissed"), 1)
        XCTAssertEqual(count("case .dismissed: self = .dismissed"), 1)
    }

    /// `@_cdecl` compiles a function whose signature differs from the header's.
    func testTheCompilerComparesEachFunction() throws {
        let shim = try XCTUnwrap(sources().first { $0.name == "LiveActivityShim.swift" }).code
        XCTAssertFalse(shim.contains("_cdecl"))
        XCTAssertFalse(shim.contains("_silgen_name"))
        let functions = shim.components(separatedBy: "public func framebind_live_activity_").count - 1
        XCTAssertEqual(functions, 5)
        XCTAssertEqual(shim.components(separatedBy: "@c @implementation").count - 1, functions)
    }
}
