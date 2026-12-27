import QuartzCore
import XCTest

/// What a real iPhone shows while the gallery leaves the screen and comes back (the privacy cover, task
/// AR11), run by `scripts/lab-cover.sh`. It records and judges nothing: `read-cover.py` reads the
/// pictures. Each picture's name holds the time it was asked for and the time it was there, in ms of the
/// clock the app's `LABT` lines have.
///
/// Three apps: the gallery with the cover, the same gallery built from a tree without it (the control:
/// its page must show, or the pictures prove nothing), and the glass probe (`GlassTurnsLab.swift`).
class LabCase: XCTestCase {
    static let covered = "dev.framebind.gallery"
    static let control = "dev.framebind.gallery.control"
    let home = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    var app = XCUIApplication(bundleIdentifier: LabCase.covered)

    override func setUp() { continueAfterFailure = true }

    // MARK: Pictures and lines

    @MainActor
    func record(_ key: String, _ value: Any) {
        let at = String(format: "%.4f", CACurrentMediaTime())
        XCTContext.runActivity(named: "LAB \(at) \(key)=\(value)") { _ in }
    }

    func pause(_ seconds: TimeInterval) { RunLoop.current.run(until: Date().addingTimeInterval(seconds)) }

    @MainActor
    func look(_ name: String) {
        let burst = Burst(name)
        burst.takeOne()
        attach(burst)
    }

    /// Pictures one after the other, from another thread, while `body` runs and `after` seconds more.
    @MainActor
    func film(_ name: String, after: TimeInterval, shift: TimeInterval = 0, _ body: () -> Void) {
        let burst = Burst(name)
        burst.start()
        pause(0.15 + shift)
        record("film \(name)", "begin")
        body()
        record("film \(name)", "done")
        pause(after)
        burst.stop()
        attach(burst)
    }

    @MainActor
    private func attach(_ burst: Burst) {
        for shot in burst.shots {
            let picture = XCTAttachment(screenshot: shot.picture)
            picture.name = "\(burst.name.replacingOccurrences(of: ".", with: "_"))@\(Int(shot.asked * 1000))-\(Int(shot.there * 1000))"
            picture.lifetime = .keepAlways
            add(picture)
        }
    }

    // MARK: The phone

    /// From SpringBoard's own size: the runner has no launch screen, so its screen is a small old one.
    @MainActor
    lazy var hasHomeButton = max(home.frame.width, home.frame.height) < 700

    /// Home, without XCTest's own waits for the app to rest before and after.
    func quickHome() { press(page: 0x0C, usage: 0x40) }

    /// A key of the HID tables, sent as XCUIDevice sends Home, through the same private call: the public one
    /// knows no other key and waits. The phone takes one such key at a time and refuses one sent in the
    /// half second after another, so two presses of Home are never a double press.
    private func press(page: UInt32, usage: UInt32) {
        let make = NSSelectorFromString("deviceEventWithPage:usage:duration:")
        let perform = NSSelectorFromString("performDeviceEvent:completion:")
        typealias Make = @convention(c) (AnyObject, Selector, UInt32, UInt32, Double) -> Unmanaged<AnyObject>?
        typealias Done = @convention(block) (Bool, NSError?) -> Void
        typealias Perform = @convention(c) (AnyObject, Selector, AnyObject, @escaping Done) -> Void
        guard let kind = NSClassFromString("XCDeviceEvent") as? NSObject.Type,
            let daemon = NSClassFromString("XCTRunnerDaemonSession") as? NSObject.Type,
            let session = daemon.perform(NSSelectorFromString("sharedSession"))?.takeUnretainedValue(),
            let making = class_getClassMethod(kind, make),
            let sending = class_getInstanceMethod(object_getClass(session), perform),
            let event = unsafeBitCast(method_getImplementation(making), to: Make.self)(kind, make, page, usage, 0.01)
        else { return XCTFail("no device events") }
        let sent = CACurrentMediaTime()
        unsafeBitCast(method_getImplementation(sending), to: Perform.self)(
            session, perform, event.takeUnretainedValue(),
            { taken, _ in print("LABH \(sent) key \(page)/\(usage) taken=\(taken) done=\(CACurrentMediaTime())") })
    }

    /// The app switcher: a slow swipe up from the bottom edge that is held, or, on a phone with a Home
    /// button, the Mac keyboard's key for all windows (Apple's own page of the tables), which opens it too.
    @MainActor
    func openSwitcher(slow: Bool) {
        if hasHomeButton {
            press(page: 0xFF01, usage: 0x10)
            pause(1)
        } else {
            let low = home.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.999))
            let middle = home.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: slow ? 0.45 : 0.55))
            low.press(
                forDuration: 0.05, thenDragTo: middle, withVelocity: slow ? 180 : 500, thenHoldForDuration: 1)
        }
        pause(1.2)
    }

    /// The app's card in the switcher, as SpringBoard names it.
    @MainActor
    func card() -> XCUIElement {
        let name = "card:\(bundle):"
        return home.descendants(matching: .any)
            .matching(NSPredicate(format: "identifier BEGINSWITH %@", name)).firstMatch
    }

    var bundle = LabCase.covered

    /// Says where the card is, so that the reader can cut it out.
    @MainActor
    func recordCard(_ name: String) {
        let found = card()
        record("card \(name)", found.exists ? "\(found.frame)" : "missing")
        record("state \(name)", app.state.rawValue)
    }

    @MainActor
    func tapCard() {
        let found = card()
        guard found.exists else {
            record("card", "missing at tap")
            return app.activate()
        }
        let frame = found.frame
        home.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: frame.midX, dy: frame.midY)).tap()
    }

    // MARK: The gallery

    @MainActor
    func open(_ bundle: String, _ lab: String = "report=0", extra: [String] = []) {
        self.bundle = bundle
        app = XCUIApplication(bundleIdentifier: bundle)
        app.launchArguments = ["--lab", lab] + extra
        app.launch()
        record("home_button", hasHomeButton)
        record("start \(bundle) '\(lab)' \(extra)", app.wait(for: .runningForeground, timeout: 20))
        pause(2.5)
    }

    @MainActor
    func element(_ label: String, prefix: Bool = false) -> XCUIElement {
        let test = prefix ? "label BEGINSWITH %@" : "label == %@"
        return app.descendants(matching: .any).matching(NSPredicate(format: test, label)).firstMatch
    }

    @MainActor
    func tapTab(_ label: String) {
        let button = app.buttons.matching(NSPredicate(format: "label == %@", label)).allElementsBoundByIndex
            .filter { $0.frame.midY > app.frame.height * 0.85 }.max { $0.frame.midY < $1.frame.midY }
        guard let button else { return record("tab '\(label)'", "missing") }
        button.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        pause(1)
    }

    /// Taps an element, scrolled to between the bars first: a page has no element for a row far below.
    @MainActor
    func tap(_ label: String, prefix: Bool = false) {
        let found = element(label, prefix: prefix)
        for _ in 0..<12 {
            let middle = found.exists ? found.frame.midY / app.frame.height : 1
            if middle > 0.12 && middle < 0.8 { break }
            let step = middle < 0.12 ? 0.25 : -0.25
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.06, dy: 0.5)).press(
                forDuration: 0.02, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.06, dy: 0.5 + step)),
                withVelocity: 500, thenHoldForDuration: 0.2)
            pause(0.3)
        }
        guard found.exists else { return record("tap '\(label)'", "missing") }
        found.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        pause(1)
    }

    @MainActor
    func type(_ text: String) {
        for letter in text.map(String.init) {
            let keys = [letter, letter.uppercased()].map { app.keys[$0] }
            guard let key = keys.first(where: { $0.exists }) else {
                record("key '\(letter)'", "missing")
                continue
            }
            key.tap()
            pause(0.2)
        }
        pause(0.5)
    }

    @MainActor
    func closeKeyboard() {
        for name in ["Done", "done", "Return", "return"] where app.keyboards.buttons[name].exists {
            app.keyboards.buttons[name].tap()
            break
        }
        pause(1)
        record("keyboard_closed", !app.keyboards.firstMatch.exists)
    }

    /// Taps a field until the keyboard is up; it is slow to come the first time.
    @MainActor
    func openKeyboard(at field: XCUIElement) {
        let keyboard = app.keyboards.firstMatch
        for _ in 0..<3 where !keyboard.exists {
            field.tap()
            _ = keyboard.waitForExistence(timeout: 6)
        }
        record("keyboard_shown", keyboard.exists)
        pause(1)
    }

    /// The Fields page with a password shown in clear.
    @MainActor
    func revealSecret() {
        let secret = element("Password")
        guard secret.waitForExistence(timeout: 3) else { return record("field Password", "missing") }
        openKeyboard(at: secret)
        type("kumquat")
        closeKeyboard()
        // A slow phone can miss the first tap while the keyboard goes.
        for _ in 0..<3 where secret.value as? String != "kumquat" {
            secret.coordinate(withNormalizedOffset: CGVector(dx: 0.91, dy: 0.5)).tap()
            pause(1)
        }
        record("password_shown", secret.value ?? "none")
    }

    /// One trip: the switcher over an app that is only inactive, and back; then Home, the card iOS keeps,
    /// and the return through it.
    @MainActor
    func trip(_ name: String) {
        look("\(name).0-page")
        film("\(name).1-switcher-inactive", after: 0.3) { openSwitcher(slow: true) }
        recordCard("\(name).2")
        look("\(name).2-switcher-card-inactive")
        film("\(name).3-back-from-inactive", after: 1.2) { tapCard() }
        film("\(name).4-home", after: 1) { quickHome() }
        pause(2)
        openSwitcher(slow: false)
        recordCard("\(name).5")
        look("\(name).5-switcher-card-kept")
        film("\(name).6-return", after: 1.5) { tapCard() }
        look("\(name).7-after")
        record("state \(name).7", app.state.rawValue)
    }
}

final class CoverLab: LabCase {
    @MainActor
    func test01Secret() {
        open(Self.covered, "report=0,open=fields")
        revealSecret()
        trip("secret")
        record("password_after", element("Password").value ?? "none")
    }

    /// The control: the app without the cover, on the same page and on the photos.
    @MainActor
    func test02ControlSecret() {
        open(Self.control, "report=0,open=fields")
        revealSecret()
        trip("control-secret")
    }

    @MainActor
    func test03ControlPhotos() {
        open(Self.control, "report=0,open=images")
        trip("control-photos")
    }

    @MainActor
    func test04Photos() {
        open(Self.covered, "report=0,open=images")
        trip("photos")
    }

    /// The control for what a trip does to a page of many scripts, whose fonts load late.
    @MainActor
    func test03ControlText() {
        open(Self.control, "report=0,open=text")
        look("control-text.0-page")
        quickHome()
        pause(3)
        film("control-text.6-return", after: 1.5) { app.activate() }
        look("control-text.7-after")
    }

    /// The photos first, then a page of text: a return that shows an old picture may show the photos.
    @MainActor
    func test05PageBefore() {
        open(Self.covered)
        tapTab("Pages")
        tap("Images", prefix: true)
        pause(1)
        look("before.photos")
        tap("Back")
        tap("Text", prefix: true)
        trip("before")
    }

    @MainActor
    func test06Keyboard() {
        open(Self.covered, "report=0,open=fields")
        openKeyboard(at: element("Name"))
        type("ada")
        trip("keyboard")
        record("keyboard_after", app.keyboards.firstMatch.exists)
        type("b")
        record("name_after", element("Name").value ?? "none")
    }

    @MainActor
    func test07ShareSheet() {
        open(Self.covered)
        tapTab("Pages")
        tap("Plugins", prefix: true)
        // The sheet is the system's, in a process of its own, and slow to come the first time.
        let sheet = app.descendants(matching: .any)
            .matching(NSPredicate(format: "identifier IN {'ActivityListView', 'UIActivityContentView'}")).firstMatch
        for _ in 0..<3 where !sheet.exists {
            tap("Share text")
            _ = sheet.waitForExistence(timeout: 6)
        }
        record("share_sheet", sheet.exists)
        pause(1)
        trip("share")
    }

    /// The light or dark setting changed while the app is away.
    @MainActor
    func test09Theme() {
        open(Self.covered, "report=0,open=text")
        let before = XCUIDevice.shared.appearance
        quickHome()
        pause(1.5)
        XCUIDevice.shared.appearance = before == .dark ? .light : .dark
        record("appearance", "\(before.rawValue) to \(XCUIDevice.shared.appearance.rawValue)")
        pause(1.5)
        look("theme.0-home")
        openSwitcher(slow: false)
        recordCard("theme.1")
        look("theme.1-switcher-card-kept")
        film("theme.2-return", after: 1.5) { tapCard() }
        look("theme.3-after")
        XCUIDevice.shared.appearance = before
        pause(1.5)
        look("theme.4-set-back-in-front")
    }

    /// A return ended by Home at once. The app's own lines say how long it was in front.
    @MainActor
    func test10CutShort() {
        open(Self.covered, "report=0,open=text")
        for (index, wait) in [0.0, 0.15, 0.3, 0.6].enumerated() {
            quickHome()
            pause(1.5)
            openSwitcher(slow: false)
            film("cut.\(index)-return-and-home", after: 1) {
                tapCard()
                Thread.sleep(forTimeInterval: wait)
                quickHome()
            }
            openSwitcher(slow: false)
            recordCard("cut.\(index)")
            look("cut.\(index)-switcher-card-kept")
            film("cut.\(index)-second-return", after: 1.5) { tapCard() }
            look("cut.\(index)-after")
        }
    }

    @MainActor
    func test11TenTrips() {
        open(Self.covered, "report=0,open=images")
        for index in 0..<10 {
            quickHome()
            pause(1.2)
            film("ten.\(index)-return", after: 0.6) { app.activate() }
        }
        look("ten.after")
        record("rest", "from now")
        pause(6)
        record("rest", "until now")
    }

    @MainActor
    func test12ControlCentre() {
        open(Self.covered, "report=0,open=text")
        film("centre.1-open", after: 1) {
            let from = hasHomeButton ? CGVector(dx: 0.5, dy: 0.999) : CGVector(dx: 0.93, dy: 0.003)
            let to = CGVector(dx: from.dx, dy: 0.5)
            app.coordinate(withNormalizedOffset: from).press(
                forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: to), withVelocity: 400,
                thenHoldForDuration: 0.1)
        }
        look("centre.2-shown")
        film("centre.3-close", after: 3.5) {
            if hasHomeButton {
                quickHome()
            } else {
                home.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)).tap()
            }
        }
        look("centre.4-after")
        record("state centre", app.state.rawValue)
    }

    @MainActor
    func test13ColdStart() {
        app.terminate()
        pause(1)
        app.launchArguments = ["--lab", "report=0,open=text"]
        film("cold.1-start", after: 2) { app.launch() }
        look("cold.2-after")
    }

    /// The cover turned off by the app, a password in clear on the page: in sight on the live card, and
    /// covered in the picture iOS keeps.
    @MainActor
    func test14Uncovered() {
        open(Self.covered, "report=0,open=fields", extra: ["--lab-uncovered"])
        revealSecret()
        trip("uncovered")
    }

    /// A return takes less than a second and a picture about 0.1 s, so between two pictures much is not
    /// seen. Here are 30 returns with the secret shown in clear before each Home, the pictures of each 7 ms
    /// later than the last one's: together they see the return in steps of a few ms.
    @MainActor
    func test16ManyReturns() {
        open(Self.covered, "report=0,open=fields")
        revealSecret()
        let eye = element("Password").coordinate(withNormalizedOffset: CGVector(dx: 0.91, dy: 0.5)).screenPoint
        let place = home.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: eye.x, dy: eye.y))
        for index in 0..<30 {
            if index > 0 { place.tap() }
            pause(0.6)
            look("many.\(index).0-before")
            quickHome()
            pause(1.2)
            film("many.\(index).1-return", after: 0.7, shift: Double(index % 15) * 0.007) { app.activate() }
        }
    }

    /// The cover turned off and a page with no secret: the picture iOS keeps is the page as it was.
    @MainActor
    func test18UncoveredPlain() {
        open(Self.covered, "report=0,open=text", extra: ["--lab-uncovered"])
        trip("plain")
    }

    /// The cover turned off, twenty times over: is the revealed secret in the picture iOS keeps?
    @MainActor
    func test17UncoveredKept() {
        open(Self.covered, "report=0,open=fields", extra: ["--lab-uncovered"])
        revealSecret()
        let eye = element("Password").coordinate(withNormalizedOffset: CGVector(dx: 0.91, dy: 0.5)).screenPoint
        let place = home.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: eye.x, dy: eye.y))
        for index in 0..<20 {
            if index > 0 { place.tap() }
            pause(1)
            look("kept.\(index).0-before")
            quickHome()
            pause(index % 5 < 4 ? 2 : 6)
            openSwitcher(slow: false)
            recordCard("kept.\(index).1")
            look("kept.\(index).1-switcher-card-kept")
            tapCard()
            pause(1.5)
        }
    }

    /// Last: SpringBoard's own coordinates may stay turned after it.
    @MainActor
    func test15Rotation() {
        open(Self.covered, "report=0,open=text")
        quickHome()
        pause(1.5)
        XCUIDevice.shared.orientation = .landscapeLeft
        pause(1)
        film("rotation.1-return", after: 1.5) { app.activate() }
        record("rotation_frame", app.frame)
        look("rotation.2-after")
        film("rotation.3-home", after: 1) { quickHome() }
        XCUIDevice.shared.orientation = .portrait
        pause(2)
        openSwitcher(slow: false)
        recordCard("rotation.4")
        look("rotation.4-switcher-card-kept")
        film("rotation.5-return", after: 1.5) { tapCard() }
        record("rotation_frame_after", app.frame)
        look("rotation.6-after")
    }
}

/// Pictures of the screen from a thread of its own, with the time each was asked for and was there.
final class Burst: @unchecked Sendable {
    struct Shot {
        let asked: Double
        let there: Double
        let picture: XCUIScreenshot
    }

    let name: String
    private(set) var shots: [Shot] = []
    private var running = false
    private let lock = NSLock()
    private let ended = DispatchSemaphore(value: 0)

    init(_ name: String) { self.name = name }

    func takeOne() {
        let asked = CACurrentMediaTime()
        let picture = XCUIScreen.main.screenshot()
        shots.append(Shot(asked: asked, there: CACurrentMediaTime(), picture: picture))
    }

    func start() {
        running = true
        Thread.detachNewThread { [self] in
            while lock.withLock({ running }) { autoreleasepool { takeOne() } }
            ended.signal()
        }
    }

    /// Returns when the thread has ended: `shots` is the caller's then.
    func stop() {
        lock.withLock { running = false }
        ended.wait()
    }
}
