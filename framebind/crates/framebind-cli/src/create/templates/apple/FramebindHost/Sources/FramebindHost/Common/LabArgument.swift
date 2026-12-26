// Framebind's own lab, in a build with the compilation condition FRAMEBIND_LAB only, which
// `scripts/build-apple.sh` sets for the gallery beside the Rust crate's `lab` feature. An app has
// neither: no file of the shell reads the argument. With the condition and without the feature the app
// does not link, since Rust then exports no lab function.
#if FRAMEBIND_LAB
import Foundation

/// The launch argument `--lab <value>`, which starts an app that allows it on a chosen page with
/// the frame report on or off (`--lab report=0,open=list`), for a measure with no person at the
/// device. A release build reads it too, since a measure needs one. Rust checks the value and
/// decides what it may do (`framebind_host_create_lab`); nothing here logs it.
enum LabArgument {
    static let name = "--lab"

    /// The bytes of the argument after the first `--lab`: none of them when nothing follows it,
    /// which Rust refuses, and nil without a `--lab`. Read from any thread, so it is a constant
    /// fixed at first use.
    static let value: [UInt8]? = value(in: CommandLine.arguments)

    static func value(in arguments: [String]) -> [UInt8]? {
        guard let index = arguments.firstIndex(of: name) else { return nil }
        guard index + 1 < arguments.count else { return [] }
        return Array(arguments[index + 1].utf8)
    }
}
#endif
