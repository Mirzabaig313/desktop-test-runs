import Foundation
import XCTest

/// Rules that the compiler does not keep, read from the sources.
final class SourceTests: XCTestCase {
    private static let folder = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()

    /// The code of every shipped Swift file, by its name, with no comment.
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

    /// A text goes to ActivityKit and nowhere else, and no line stops the app with one in its message.
    func testNoTextIsLoggedOrStored() throws {
        let sources = try sources()
        XCTAssertGreaterThanOrEqual(sources.count, 9)
        let words = [
            "print(", "dump(", "NSLog", "os_log", "Logger", "OSLog", "signpost", "UserDefaults",
            "AppStorage", "FileManager", ".write(", "FileHandle", "fatalError", "precondition",
            "assert(", "assertionFailure", "try!", "as!", "UIPasteboard", "NSUserActivity",
        ]
        for (name, code) in sources {
            for word in words where code.contains(word) { XCTFail("\(name) has \(word)") }
        }
    }

    /// `@_cdecl` compiles a function whose signature is not the header's.
    func testTheCompilerComparesEachFunction() throws {
        let shim = try XCTUnwrap(sources().first { $0.name == "LiveActivityShim.swift" }).code
        XCTAssertFalse(shim.contains("_cdecl"))
        XCTAssertFalse(shim.contains("_silgen_name"))
        let functions = shim.components(separatedBy: "public func framebind_live_activity_").count - 1
        XCTAssertEqual(functions, 5)
        XCTAssertEqual(shim.components(separatedBy: "@c @implementation").count - 1, functions)
    }
}
