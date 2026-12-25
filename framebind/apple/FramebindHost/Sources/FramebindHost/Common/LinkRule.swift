import Foundation

/// The shell's own check of a link before it opens it. `framebind-apple`'s `ime::opens` already
/// dropped every link that breaks core's rule; a link from Rust is hostile input all the same: at
/// most `maxBytes`, printable ASCII only (no space, no control byte), a scheme of `schemes` in
/// lower case as core queues it, and a host for a web link.
///
/// Foundation must also give the link back as it was written. It escapes some characters instead
/// of refusing them (`https://a.b\@evil.org/` becomes `https://a.b%5C@evil.org/`), and then what
/// opens is not what was checked. So a link with a raw `"`, `<`, `>`, `[`, `]`, `^`, a backtick,
/// `{`, `|` or `}` in its path, query or fragment, a second `@` before the host, a second `#`, or
/// a `%` without two hex digits after it, does not open here, though core takes it: the app
/// percent-encodes them.
enum LinkRule {
    /// Core's `URL_SCHEMES`.
    static let schemes: Set<String> = ["https", "http", "mailto", "tel"]

    /// Core's `MAX_URL_BYTES`.
    static let maxBytes = 8_192

    /// The link as a `URL` when it passes the rule, nil otherwise.
    static func url(_ text: String) -> URL? {
        let bytes = text.utf8
        guard !bytes.isEmpty, bytes.count <= maxBytes,
            bytes.allSatisfy({ (0x21...0x7e).contains($0) }),
            let colon = text.firstIndex(of: ":"), schemes.contains(String(text[..<colon])),
            let url = URL(string: text), url.absoluteString == text,
            let scheme = url.scheme, schemes.contains(scheme)
        else { return nil }
        if scheme == "https" || scheme == "http" {
            guard let host = url.host, !host.isEmpty else { return nil }
        }
        return url
    }
}
