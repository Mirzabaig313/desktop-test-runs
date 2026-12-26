//! The layer's colour before the first present is the app's page colour, which Rust answers
//! (`framebind_host_page_color`). The Swift shell keeps no copy of a theme's background, so a
//! change of the look reaches it with no Swift edit. The files are read as text, so this builds
//! and runs on any host and fails when a colour is written into the shell again.

use std::fs;
use std::path::Path;

const SHELL: &str = "../../apple/FramebindHost/Sources/FramebindHost";

fn read(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read_to_string(path).unwrap_or_else(|_| panic!("a repository file is readable"))
}

/// Whether `line` writes a colour out in numbers: a `CGColor` made from literals, a list of
/// `CGFloat`s, or a `UIColor` or `NSColor` built from them.
fn writes_a_colour(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or("");
    let makes_colour = ["CGColor(", "UIColor(", "NSColor(", "[CGFloat]"]
        .iter()
        .any(|maker| code.contains(maker));
    makes_colour && code.chars().any(|c| c.is_ascii_digit())
}

/// The lines of `source` that write a colour out.
fn colour_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|line| writes_a_colour(line))
        .collect()
}

/// Whether a line of code in `source` holds `needle`: a comment that names it does not count.
fn code_has(source: &str, needle: &str) -> bool {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .any(|code| code.contains(needle))
}

/// Whether `source` calls the export in code.
fn asks_rust(source: &str) -> bool {
    code_has(source, "framebind_host_page_color(")
}

/// Whether `source` gives the view the session's page colour in code.
fn gives_the_view_rusts_colour(source: &str) -> bool {
    code_has(source, "session?.pageColor(dark:")
}

#[test]
fn the_view_keeps_no_colour_copy() {
    let view = read(&format!("{SHELL}/iOS/HostView.swift"));
    assert_eq!(
        colour_lines(&view),
        Vec::<&str>::new(),
        "HostView paints the colour Rust gives, not one written in Swift"
    );
    assert!(
        !view.contains("dark ? ["),
        "no list of channels chosen by the theme"
    );
}

#[test]
fn the_session_asks_the_export() {
    let session = read(&format!("{SHELL}/Common/HostSession.swift"));
    assert!(asks_rust(&session), "the session wraps the page colour");
    let delegate = read(&format!("{SHELL}/iOS/HostSceneDelegate.swift"));
    assert!(
        gives_the_view_rusts_colour(&delegate),
        "the scene delegate gives the view the session's page colour"
    );
}

/// Whether `line` names a fixed colour of the system's in code (`NSColor.windowBackgroundColor`,
/// `CGColor.black`): a colour the shell chose, which a look of the app's cannot change.
fn names_a_fixed_colour(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or("");
    [
        "NSColor.",
        "UIColor.",
        "CGColor.black",
        "CGColor.white",
        "CGColor.clear",
    ]
    .iter()
    .any(|name| code.contains(name))
}

/// The Mac shell's files that colour the window or the layer.
const MAC_FILES: [&str; 3] = ["HostView.swift", "HostWindow.swift", "HostApp.swift"];

#[test]
fn the_mac_shell_keeps_no_colour_copy() {
    for file in MAC_FILES {
        let source = read(&format!("{SHELL}/macOS/{file}"));
        assert_eq!(
            colour_lines(&source),
            Vec::<&str>::new(),
            "macOS/{file} paints the colour Rust gives, not one written in Swift"
        );
        let named: Vec<&str> = source
            .lines()
            .filter(|line| names_a_fixed_colour(line))
            .collect();
        assert_eq!(
            named,
            Vec::<&str>::new(),
            "macOS/{file} names no system colour"
        );
    }
}

#[test]
fn the_mac_app_gives_the_view_rusts_colour() {
    let app = read(&format!("{SHELL}/macOS/HostApp.swift"));
    assert!(
        gives_the_view_rusts_colour(&app),
        "the Mac app delegate gives the view the session's page colour"
    );
}

#[test]
fn scan_finds_fixed_colours_only() {
    assert!(names_a_fixed_colour(
        "window.backgroundColor = NSColor.windowBackgroundColor"
    ));
    assert!(names_a_fixed_colour(
        "layer.backgroundColor = CGColor.black"
    ));
    assert!(!names_a_fixed_colour(
        "window.backgroundColor = NSColor(cgColor: color)"
    ));
    assert!(!names_a_fixed_colour("// not NSColor.black, Rust's colour"));
}

#[test]
fn scan_finds_written_colours_only() {
    let copy = "        let channels: [CGFloat] = dark ? [14, 14, 18] : [247, 247, 250]\n\
                return CGColor(srgbRed: channels[0] / 255, green: 0.5, blue: 1, alpha: 1)\n";
    assert_eq!(colour_lines(copy).len(), 2);
    let clean = "metalLayer.backgroundColor = CGColor(srgbRed: red, green: green, blue: blue, alpha: alpha)\n\
                 // a colour such as CGColor(0.5) in a comment\n";
    assert!(colour_lines(clean).is_empty());
    assert!(asks_rust("framebind_host_page_color(handle, dark)"));
    assert!(!asks_rust("framebind_host_page_dark(handle)"));
    assert!(!asks_rust(
        "/// reads framebind_host_page_color(handle, dark)"
    ));
    assert!(gives_the_view_rusts_colour(
        "view.pageColor = { s?.session?.pageColor(dark: d) }"
    ));
    assert!(!gives_the_view_rusts_colour(
        "// view.pageColor = session?.pageColor(dark: d)"
    ));
    assert!(!gives_the_view_rusts_colour(
        "view.pageColor = { _ in 4294967295 }"
    ));
}
