import Foundation

/// The shell's own check of a link from Rust before it opens it: printable ASCII, a known scheme,
/// and a host for a web link. The rule is as strict as Rust's or stricter.
///
/// `URL` escapes some characters instead of refusing them: `https://a.b\@evil.org/` becomes
/// `https://a.b%5C@evil.org/`. A link that changes this way would open something that was not
/// checked, so it is refused. An app has to percent-encode such characters itself.
enum LinkRule {
    static let schemes: Set<String> = ["https", "http", "mailto", "tel"]

    static let maxBytes = 8_192

    /// Nil for a link that does not pass.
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
