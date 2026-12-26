// ax-dump: reads an app's accessibility tree through the Mac's Accessibility API (AXUIElement) and
// prints one tab-separated line per element, in depth-first order. scripts/ax-compare.ts reads the
// output of two apps (the gallery, on Mac Catalyst or native, and the SwiftUI twin) and compares them.
//
// Build: DEVELOPER_DIR=/Applications/Xcode-beta.app/Contents/Developer xcrun swiftc -O -warnings-as-errors \
//          benchmarks/apple-swiftui/tools/ax-dump.swift -o target/apple/tools/ax-dump
// Usage: ax-dump --pid <pid> [--press <label>] [--repeat <n>]
//        ax-dump --self-test
//   --press performs AXPress on the first element with that title that has the action, waits, then dumps.
//   --repeat times n walks of the whole tree and prints a `# walks=` line; the dump is of the first walk.
//   --self-test checks the line format and the walk on a fake tree, with no grant and no app.
// Exit codes: 0 done, 1 bad arguments, an app that cannot be read or a process that is not one of the
// four apps, 2 no Accessibility permission.
//
// The line: depth, AXRole, AXSubrole, actions (comma-separated), frame (x,y,w,h, points rounded),
// title (AXTitle, else AXDescription), value, flags (`modal`, `disabled`). An absent field is `-`.
// The value column never holds a value's text: it is the character count of a text value, `#` for a
// value that is not text, and `*` for a secure text field, whose value is not even read.
// The title column does hold labels and static text in full: SwiftUI and Catalyst carry a static
// text's text there. So the tool reads only the gallery and the SwiftUI twin (their bundle
// identifiers are listed below) and refuses any other process: an app that shows a note or a
// revealed secret as static text would be printed. A tool that reads every app's screen must not
// become a way to copy a password out of one.
import AppKit
import ApplicationServices
import Foundation

let noGrantMessage = "ax-dump: the Accessibility permission is missing. Open System Settings, Privacy & Security, Accessibility, "
    + "turn on the app that runs this command (the terminal), and run it again."
/// The only apps this tool reads: the gallery on Mac Catalyst and as a native Mac app, and the SwiftUI twin as both.
let allowedBundleIdentifiers: Set<String> = [
    "dev.framebind.gallery", "dev.framebind.gallery.mac", "dev.framebind.swiftuitwin", "dev.framebind.swiftuitwin.mac",
]
let refusedMessage = "ax-dump: refused: this tool reads only the gallery and the SwiftUI twin, because its title column holds "
    + "on-screen text in full."
let usageMessage = "usage: ax-dump --pid <pid> [--press <label>] [--repeat <n>] | ax-dump --self-test"

/// The tree is walked to at most this depth and this many elements, so a loop or a huge app stops it.
let maxDepth = 60
let maxElements = 20_000
/// A SwiftUI page change is animated; the tree is read after this wait (microseconds).
let settleAfterPressMicroseconds: useconds_t = 500_000
let maxTitleCharacters = 200
let maxRepeat = 1_000

enum ValueKind {
    case none
    case text(Int)
    case other
    case hidden

    var column: String {
        switch self {
        case .none: return "-"
        case .text(let length): return String(length)
        case .other: return "#"
        case .hidden: return "*"
        }
    }
}

/// Keeps only what a value is: its length when it is text. The text itself goes no further than this call.
func kindOfValue(_ raw: Any?) -> ValueKind {
    guard let raw else { return .none }
    if let text = raw as? String { return .text(text.count) }
    return .other
}

/// The refusal line for a process whose bundle identifier is not one of the four apps, or nil when it is read.
func gateRefusal(bundleIdentifier: String?) -> String? {
    guard let bundleIdentifier, allowedBundleIdentifiers.contains(bundleIdentifier) else { return refusedMessage }
    return nil
}

/// Rounded to points. An app controls these numbers, and `Int(_:)` traps on NaN, infinity and a value
/// out of range, so a part that is not a sane number makes the whole frame absent.
func roundedFrame(_ rect: CGRect) -> String? {
    var parts: [String] = []
    for value in [rect.origin.x, rect.origin.y, rect.size.width, rect.size.height] {
        guard value.isFinite, abs(value) < 1e9 else { return nil }
        parts.append(String(Int(value.rounded())))
    }
    return parts.joined(separator: ",")
}

/// A label or an action name: one line, no tab, no comma (the actions column is comma-separated), at most 200 characters.
func cleaned(_ text: String, commas: Bool = false) -> String? {
    var out = text.map { $0 == "\t" || $0 == "\n" || $0 == "\r" ? " " : $0 }
    if commas { out = out.map { $0 == "," ? ";" : $0 } }
    let trimmed = String(out.prefix(maxTitleCharacters)).trimmingCharacters(in: .whitespaces)
    return trimmed.isEmpty ? nil : trimmed
}

/// One element, as the walk sees it. `AXNode` reads the real API; the self-test uses a fake.
protocol TreeNode {
    var role: String { get }
    var subrole: String? { get }
    var title: String? { get }
    var actionNames: [String] { get }
    var frameColumn: String? { get }
    var flags: [String] { get }
    /// Called for no secure field: the walk does not ask a secure field for its value.
    func valueKind() -> ValueKind
    func children() -> [TreeNode]
    func press() -> Bool
}

func isSecure(_ node: TreeNode) -> Bool {
    node.subrole == "AXSecureTextField" || node.role == "AXSecureTextField"
}

func line(depth: Int, node: TreeNode) -> String {
    let value = isSecure(node) ? ValueKind.hidden.column : node.valueKind().column
    let actions = node.actionNames.compactMap { cleaned($0, commas: true) }.sorted()
    let fields: [String] = [
        String(depth), node.role, node.subrole ?? "-", actions.isEmpty ? "-" : actions.joined(separator: ","),
        node.frameColumn ?? "-", node.title ?? "-", value, node.flags.isEmpty ? "-" : node.flags.joined(separator: ","),
    ]
    return fields.joined(separator: "\t")
}

struct WalkResult {
    var lines: [String] = []
    var count = 0
    var truncated = false
}

/// The menu bar is the same in every app and holds hundreds of items, so its line is printed and its items are not walked.
func walk(_ node: TreeNode, depth: Int, into result: inout WalkResult, collect: Bool) {
    guard result.count < maxElements else {
        result.truncated = true
        return
    }
    result.count += 1
    if collect { result.lines.append(line(depth: depth, node: node)) }
    if node.role == "AXMenuBar" { return }
    let children = node.children()
    guard depth < maxDepth else {
        if !children.isEmpty { result.truncated = true }
        return
    }
    for child in children { walk(child, depth: depth + 1, into: &result, collect: collect) }
}

func findPressable(_ node: TreeNode, label: String, depth: Int = 0) -> TreeNode? {
    if node.title == label && node.actionNames.contains("AXPress") { return node }
    if node.role == "AXMenuBar" || depth >= maxDepth { return nil }
    for child in node.children() {
        if let found = findPressable(child, label: label, depth: depth + 1) { return found }
    }
    return nil
}

// MARK: - The real tree

final class AXNode: TreeNode {
    let element: AXUIElement

    init(_ element: AXUIElement) { self.element = element }

    private func attribute(_ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
    }

    private func text(_ name: String) -> String? {
        (attribute(name) as? String).flatMap { cleaned($0) }
    }

    var role: String { (attribute("AXRole") as? String) ?? "AXUnknown" }
    var subrole: String? { (attribute("AXSubrole") as? String).flatMap { cleaned($0) } }
    var title: String? { text("AXTitle") ?? text("AXDescription") }

    var actionNames: [String] {
        var names: CFArray?
        guard AXUIElementCopyActionNames(element, &names) == .success else { return [] }
        return (names as? [String]) ?? []
    }

    var frameColumn: String? {
        var point = CGPoint.zero
        var size = CGSize.zero
        guard let position = attribute("AXPosition"), CFGetTypeID(position) == AXValueGetTypeID(),
            let extent = attribute("AXSize"), CFGetTypeID(extent) == AXValueGetTypeID(),
            AXValueGetValue(position as! AXValue, .cgPoint, &point),
            AXValueGetValue(extent as! AXValue, .cgSize, &size)
        else { return nil }
        return roundedFrame(CGRect(origin: point, size: size))
    }

    var flags: [String] {
        var out: [String] = []
        if (attribute("AXModal") as? Bool) == true { out.append("modal") }
        if (attribute("AXEnabled") as? Bool) == false { out.append("disabled") }
        return out
    }

    func valueKind() -> ValueKind { kindOfValue(attribute("AXValue")) }

    func children() -> [TreeNode] {
        ((attribute("AXChildren") as? [AXUIElement]) ?? []).map(AXNode.init)
    }

    func press() -> Bool { AXUIElementPerformAction(element, "AXPress" as CFString) == .success }
}

// MARK: - Self-test

final class FakeNode: TreeNode {
    let role: String
    let subrole: String?
    let title: String?
    let actionNames: [String]
    let frameColumn: String?
    let flags: [String]
    let rawValue: String?
    let kids: [FakeNode]
    var valueReads = 0
    var presses = 0

    init(
        _ role: String, subrole: String? = nil, title: String? = nil, actions: [String] = [], frame: String? = nil,
        flags: [String] = [], value: String? = nil, kids: [FakeNode] = []
    ) {
        self.role = role
        self.subrole = subrole
        self.title = title
        self.actionNames = actions
        self.frameColumn = frame
        self.flags = flags
        self.rawValue = value
        self.kids = kids
    }

    func valueKind() -> ValueKind {
        valueReads += 1
        return kindOfValue(rawValue)
    }

    func children() -> [TreeNode] { kids }

    func press() -> Bool {
        presses += 1
        return true
    }
}

func runSelfTest() -> Int32 {
    var failures: [String] = []
    var checks = 0
    func check(_ ok: Bool, _ name: String) {
        checks += 1
        if !ok { failures.append(name) }
    }

    let secret = "hunter2-secret"
    let secure = FakeNode("AXTextField", subrole: "AXSecureTextField", title: "Password", value: secret)
    let secureLine = line(depth: 3, node: secure)
    check(secure.valueReads == 0, "a secure field's value is not read")
    check(!secureLine.contains(secret) && !secureLine.contains(String(secret.count)), "a secure field's line holds no text and no length")
    check(secureLine == "3\tAXTextField\tAXSecureTextField\t-\t-\tPassword\t*\t-", "a secure field's line")

    let secureRole = FakeNode("AXSecureTextField", title: "Code", value: secret)
    let secureRoleLine = line(depth: 2, node: secureRole)
    check(secureRole.valueReads == 0, "a field with the secure role has its value unread")
    check(secureRoleLine == "2\tAXSecureTextField\t-\t-\t-\tCode\t*\t-", "a field with the secure role prints *")

    check(gateRefusal(bundleIdentifier: "dev.framebind.gallery") == nil, "the gallery is read")
    check(gateRefusal(bundleIdentifier: "dev.framebind.gallery.mac") == nil, "the native Mac gallery is read")
    check(gateRefusal(bundleIdentifier: "dev.framebind.swiftuitwin") == nil, "the twin is read")
    check(gateRefusal(bundleIdentifier: "dev.framebind.swiftuitwin.mac") == nil, "the macOS twin is read")
    check(gateRefusal(bundleIdentifier: "com.apple.finder") == refusedMessage, "another app is refused")
    check(gateRefusal(bundleIdentifier: "dev.framebind.gallery.other") != nil, "a name that only starts like the gallery is refused")
    check(gateRefusal(bundleIdentifier: nil) != nil, "a process with no bundle identifier is refused")

    let shown = FakeNode("AXTextField", title: "Email", actions: ["AXConfirm"], frame: "1,2,3,4", flags: ["disabled"], value: "ab@cd.ef")
    let shownLine = line(depth: 1, node: shown)
    check(!shownLine.contains("ab@cd.ef"), "a text value's text is not printed")
    check(shownLine == "1\tAXTextField\t-\tAXConfirm\t1,2,3,4\tEmail\t8\tdisabled", "a text value prints its length")
    check(line(depth: 0, node: FakeNode("AXSlider")).split(separator: "\t").count == 8, "a line has eight fields")
    check(kindOfValue(3.5).column == "#" && kindOfValue(nil).column == "-", "a number is #, no value is -")

    check(cleaned("a\tb\nc") == "a b c" && cleaned("   ") == nil, "a label is one line and a blank one is absent")
    check(roundedFrame(CGRect(x: 10.4, y: 20.5, width: 99.6, height: 30)) == "10,21,100,30", "a frame is rounded to points")
    check(roundedFrame(CGRect(x: CGFloat.nan, y: 0, width: 1, height: 1)) == nil, "a NaN frame part makes the frame absent")
    check(roundedFrame(CGRect(x: 0, y: 0, width: CGFloat.infinity, height: 1)) == nil, "an infinite frame part makes the frame absent")
    check(roundedFrame(CGRect(x: 0, y: 0, width: 1, height: -CGFloat.infinity)) == nil, "a negative infinite frame part makes the frame absent")
    check(roundedFrame(CGRect(x: 1e300, y: 0, width: 1, height: 1)) == nil, "a frame part out of range makes the frame absent")
    let actions = FakeNode("AXRow", actions: ["Name:Delete, now Target:0x0", "AXPress"])
    check(line(depth: 0, node: actions).contains("\tAXPress,Name:Delete; now Target:0x0\t"), "actions are sorted, commas replaced")

    let menu = FakeNode("AXMenuBar", kids: [FakeNode("AXMenuBarItem")])
    var menuWalk = WalkResult()
    walk(menu, depth: 1, into: &menuWalk, collect: true)
    check(menuWalk.count == 1, "the menu bar's items are not walked")

    var deep = FakeNode("AXGroup")
    for _ in 0..<(maxDepth + 5) { deep = FakeNode("AXGroup", kids: [deep]) }
    var deepWalk = WalkResult()
    walk(deep, depth: 0, into: &deepWalk, collect: false)
    check(deepWalk.truncated && deepWalk.count == maxDepth + 1, "a tree deeper than the limit is cut and marked")

    let target = FakeNode("AXButton", title: "List", actions: ["AXPress"])
    let tree = FakeNode("AXApplication", kids: [FakeNode("AXWindow", kids: [FakeNode("AXButton", title: "List"), target])])
    check((findPressable(tree, label: "List") as? FakeNode) === tree.kids[0].kids[1], "press finds the first titled element with AXPress")
    check(findPressable(tree, label: "Missing") == nil, "press finds nothing for an absent label")

    if failures.isEmpty {
        print("ax-dump: self-test passed (\(checks) checks)")
        return 0
    }
    for name in failures { FileHandle.standardError.write(Data("ax-dump: self-test failed: \(name)\n".utf8)) }
    return 1
}

// MARK: - Command line

struct Options {
    var pid: pid_t?
    var press: String?
    var repeatCount = 1
    var selfTest = false
}

func parse(_ args: [String]) -> Options? {
    var options = Options()
    var index = 0
    func next() -> String? {
        index += 1
        return index < args.count ? args[index] : nil
    }
    while index < args.count {
        switch args[index] {
        case "--pid":
            guard let text = next(), let pid = pid_t(text), pid > 0 else { return nil }
            options.pid = pid
        case "--press":
            guard let label = next(), !label.isEmpty else { return nil }
            options.press = label
        case "--repeat":
            guard let text = next(), let n = Int(text), (1...maxRepeat).contains(n) else { return nil }
            options.repeatCount = n
        case "--self-test": options.selfTest = true
        default: return nil
        }
        index += 1
    }
    return options.selfTest || options.pid != nil ? options : nil
}

func fail(_ message: String, code: Int32 = 1) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(code)
}

func main() -> Never {
    guard let options = parse(Array(CommandLine.arguments.dropFirst())) else { fail(usageMessage) }
    if options.selfTest { exit(runSelfTest()) }
    guard AXIsProcessTrusted() else { fail(noGrantMessage, code: 2) }
    guard let pid = options.pid else { fail(usageMessage) }
    if let refusal = gateRefusal(bundleIdentifier: NSRunningApplication(processIdentifier: pid)?.bundleIdentifier) { fail(refusal) }

    let application = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(application, 3)
    let root = AXNode(application)
    guard root.role != "AXUnknown" else { fail("ax-dump: no accessibility element for pid \(pid)") }

    var pressed: String?
    if let label = options.press {
        guard let target = findPressable(root, label: label), target.press() else { fail("ax-dump: nothing to press labelled \"\(label)\"") }
        pressed = label
        usleep(settleAfterPressMicroseconds)
    }

    let start = DispatchTime.now().uptimeNanoseconds
    var first = WalkResult()
    walk(root, depth: 0, into: &first, collect: true)
    for _ in 1..<max(options.repeatCount, 1) {
        var again = WalkResult()
        walk(root, depth: 0, into: &again, collect: false)
    }
    let elapsedMs = Double(DispatchTime.now().uptimeNanoseconds - start) / 1e6

    print("# ax-dump 1 pid=\(pid)")
    if let pressed { print("# pressed \(pressed.replacingOccurrences(of: "\n", with: " "))") }
    first.lines.forEach { print($0) }
    let perWalk = String(format: "%.2f", elapsedMs / Double(options.repeatCount))
    print("# walks=\(options.repeatCount) elements=\(first.count) total_ms=\(String(format: "%.2f", elapsedMs)) per_walk_ms=\(perWalk)")
    if first.truncated { fail("ax-dump: the tree is cut at \(maxElements) elements or depth \(maxDepth)") }
    exit(0)
}

main()
