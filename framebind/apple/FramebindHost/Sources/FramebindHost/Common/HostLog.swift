import FramebindHostFFI
import Foundation
import os

/// Where Rust's log lines go. Rust writes fixed words and numbers only, so each line is public
/// text. Swift logs nothing of its own. In a `--check` run each line is also written to standard
/// error, which the build script reads. So it is in a run of a lab build (`LabArgument.swift`) with a
/// `--lab` argument, for the person who measures.
enum HostLog {
    private static let logger = Logger(subsystem: "dev.framebind.host", category: "host")

    /// Read from any thread, so it is a constant fixed at first use.
    private static let mirrorsToStandardError: Bool = {
        #if FRAMEBIND_LAB
            if LabArgument.value != nil { return true }
        #endif
        return CommandLine.arguments.contains(HostSession.checkArgument)
    }()

    /// The callback `framebind_host_create` keeps for the rest of the process.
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
