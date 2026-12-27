import Foundation

/// The gallery's and the widgets' Rust source read as text, so a test can fail when a value the
/// twin copies changes there.

/// `path` (relative to the repository's root), found by walking up from this file.
func rustSource(_ path: String) throws -> String {
    var dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    while dir.path != "/" {
        let file = dir.appendingPathComponent(path)
        if FileManager.default.fileExists(atPath: file.path) {
            return try String(contentsOf: file, encoding: .utf8)
        }
        dir.deleteLastPathComponent()
    }
    throw MissingSource(description: "\(path) not found above the test file")
}

/// Every match of `pattern` in `text`, as the list of its groups (a group that took no part in
/// the match is "").
func regexMatches(_ pattern: String, in text: String) throws -> [[String]] {
    let regex = try NSRegularExpression(pattern: pattern)
    let whole = NSRange(text.startIndex..., in: text)
    return regex.matches(in: text, range: whole).map { match in
        (1..<match.numberOfRanges).map { group in
            Range(match.range(at: group), in: text).map { String(text[$0]) } ?? ""
        }
    }
}

/// The source of the function `name` in `source`: after its `fn name(` up to and including the
/// first line that is only `}` (a function at the top level of the file, as the gallery's pages
/// write theirs), or to the end of the file when there is none.
func rustFunction(_ name: String, in source: String) throws -> String {
    let head = try unwrap(source.range(of: "fn \(name)("), "no fn \(name)")
    let rest = source[head.upperBound...]
    let end = rest.range(of: "\n}\n")?.upperBound ?? rest.endIndex
    return String(rest[..<end])
}

struct MissingSource: Error, CustomStringConvertible {
    let description: String
}

private func unwrap<T>(_ value: T?, _ message: String) throws -> T {
    guard let value else { throw MissingSource(description: message) }
    return value
}
