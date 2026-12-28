import FramebindHostFFI
import Foundation
import os

/// Writes Rust's log lines to the system log. They hold fixed words and numbers only, so they are
/// public. A check run writes them to standard error as well.
enum HostLog {
    private static let logger = Logger(subsystem: "dev.framebind.host", category: "host")

    private static let mirrorsToStandardError: Bool = {
        #if FRAMEBIND_LAB
            if LabArgument.value != nil { return true }
        #endif
        return CommandLine.arguments.contains(HostSession.checkArgument)
    }()

    /// Rust keeps this callback for the rest of the process and calls it from any thread.
    static let callback: framebind_log_fn = { level, utf8, length in
        guard let utf8, length > 0 else { return }
        let line = String(decoding: UnsafeBufferPointer(start: utf8, count: length), as: UTF8.self)
        if level == FRAMEBIND_LOG_ERROR {
            logger.error("\(line, privacy: .public)")
        } else {
            logger.info("\(line, privacy: .public)")
        }
        if mirrorsToStandardError {
            fputs(line + "\n", stderr)
        }
    }
}
