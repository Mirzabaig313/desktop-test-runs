// For measuring Framebind itself. An app has neither the compilation condition nor the Rust feature
// "lab" that it needs.
#if FRAMEBIND_LAB
import Foundation

/// The launch argument `--lab <value>`, which picks the start page and turns the frame report on or
/// off. Rust checks the value.
enum LabArgument {
    static let name = "--lab"

    /// The text after the first `--lab`, empty when nothing follows, nil without the argument.
    static let value: [UInt8]? = value(in: CommandLine.arguments)

    static func value(in arguments: [String]) -> [UInt8]? {
        guard let index = arguments.firstIndex(of: name) else { return nil }
        guard index + 1 < arguments.count else { return [] }
        return Array(arguments[index + 1].utf8)
    }
}
#endif
