import XCTest

/// Drives the release gallery on a phone nobody holds and records what it shows
/// (`scripts/lab-iphone.sh`). It judges only that the app started and, after the flings, that it
/// still runs: each finding is an activity named `LAB key=value`, which xcodebuild prints, and
/// screenshots and element trees are kept as attachments. Elements are found by their accessibility labels; one that is not found is
/// recorded as `missing`. The app's own lines (`metal=`, `lab at_ms=`) come out on its standard
/// error, since every start passes `--lab`.
final class GalleryLab: XCTestCase {
  private let app = XCUIApplication()
  private let home = XCUIApplication(bundleIdentifier: "com.apple.springboard")

  override func setUp() { continueAfterFailure = true }

  // MARK: The tests, in the order of their names

  /// The phone, and the font files CoreText gives this process, asked with the shell's own code.
  @MainActor
  func test1Phone() {
    let info = ProcessInfo.processInfo
    record("os", info.operatingSystemVersionString)
    record("max_fps", UIScreen.main.maximumFramesPerSecond)
    record("low_power", info.isLowPowerModeEnabled)
    record("thermal", info.thermalState.rawValue)
    record("reduce_transparency", UIAccessibility.isReduceTransparencyEnabled)
    guard let chain = FontDiscovery.chain() else { return record("fonts", "none") }
    for font in chain {
      let path = String(decoding: font.path, as: UTF8.self)
      let name = String(decoding: font.postscriptName, as: UTF8.self)
      record("font", "\(font.kind) \(name) \(path)")
    }
  }

  /// The glass on Home, in dark and in light: each material, the slider's two ends, a pressed
  /// button, and a dialog over text.
  @MainActor
  func test2Glass() {
    start("report=0")
    look("home-start", tree: true)
    for theme in ["Dark", "Light"] {
      tap(theme)
      let name = theme.lowercased()
      if theme == "Dark" {
        pressed("Count one more", name: "pressed-\(name)")
        stripUnderTabBar()
      }
      look("home-\(name)-regular")
      for material in ["Clear", "Blur", "Regular"] {
        tap(material)
        if material != "Regular" { look("home-\(name)-\(material.lowercased())") }
      }
      slide(to: 1)
      look("home-\(name)-regular-100")
      slide(to: 0)
      look("home-\(name)-regular-0")
      tap("Default")
    }
    // Light is on now; the dialog in both, over the page's text.
    dialog("light")
    tab("Home")
    tap("Dark")
    dialog("dark")
  }

  /// Touch, scroll, Back from the left edge, the keyboard, rotation, and the background.
  @MainActor
  func test3Input() {
    start("report=0")
    tap("Add one")
    tap("Add one")
    record("count_2", element("2").exists)
    look("count")
    tab("Pages")
    tap("List", prefix: true)
    look("list-top", tree: true)
    app.swipeUp()
    app.swipeUp()
    pause(1.5)
    look("list-scrolled")
    record("back_button_before", element("Back").exists)
    edgeBack()
    record("back_button_after_edge", element("Back").exists)
    look("after-edge-back")

    tab("Fields")
    keyboard()
    background()
    rotation()
  }

  /// The host's ten scripted flings, then rest. Nothing is asked of the app meanwhile.
  @MainActor
  func test4Flings() {
    start("report=0,open=list_flings")
    pause(60)
    look("flings-end")
    XCTAssertEqual(app.state, .runningForeground, "the app is gone after the flings")
  }

  /// A finger's flings on the same page, then rest.
  @MainActor
  func test5Fingers() {
    start("report=0,open=list")
    for _ in 0..<12 {
      drag(from: CGVector(dx: 0.5, dy: 0.75), to: CGVector(dx: 0.5, dy: 0.25), hold: 0, speed: 3000)
    }
    record("rest", "from now")
    pause(14)
    XCTAssertEqual(app.state, .runningForeground, "the app is gone after the flings")
  }

  // MARK: Steps

  @MainActor
  private func start(_ lab: String) {
    app.launchArguments = ["--lab", lab]
    app.launch()
    let running = app.wait(for: .runningForeground, timeout: 20)
    record("start '\(lab)'", running)
    XCTAssertTrue(running, "the app did not start")
    pause(3)
  }

  /// Moves the page until the coloured strip lies half under the tab bar, as on the reference's
  /// pictures.
  @MainActor
  private func stripUnderTabBar() {
    let bar = element("A glass bar")
    let button = tabButton("Home")
    guard bar.exists, let button else { return record("strip", "missing") }
    let want = button.frame.minY - 34
    let step = (want - bar.frame.midY) / app.frame.height
    record("strip_moves", step)
    guard abs(step) > 0.01 else { return }
    let from = CGVector(dx: Self.gutter, dy: step < 0 ? 0.8 : 0.3)
    drag(from: from, to: CGVector(dx: Self.gutter, dy: from.dy + step), hold: 0.4, speed: 200)
    pause(1)
  }

  @MainActor
  private func slide(to end: Double) {
    // The words beside it have the same label; the slider is the one with a value.
    let slider = app.descendants(matching: .any)
      .matching(NSPredicate(format: "label == 'Transparency' AND value CONTAINS '%'")).firstMatch
    guard slider.exists else { return record("slider", "missing") }
    slider.coordinate(withNormalizedOffset: CGVector(dx: end == 0 ? 0.03 : 0.97, dy: 0.5)).tap()
    let edge = slider.coordinate(withNormalizedOffset: CGVector(dx: end == 0 ? 0.03 : 0.97, dy: 0.5))
    let past = slider.coordinate(withNormalizedOffset: CGVector(dx: end == 0 ? -0.05 : 1.05, dy: 0.5))
    edge.press(forDuration: 0.1, thenDragTo: past)
    pause(0.7)
    record("slider_\(end)", slider.value ?? "none")
  }

  /// A picture taken while a finger holds the button: the press blocks this thread, so another
  /// one takes it.
  @MainActor
  private func pressed(_ label: String, name: String) {
    let button = element(label)
    guard button.exists else { return record(label, "missing") }
    bring(button)
    let taken = expectation(description: "picture")
    var picture: XCUIScreenshot?
    DispatchQueue.global().asyncAfter(deadline: .now() + 1.2) {
      picture = XCUIScreen.main.screenshot()
      taken.fulfill()
    }
    button.press(forDuration: 2.5)
    wait(for: [taken], timeout: 10)
    if let picture { keep(XCTAttachment(screenshot: picture), "screen-\(name)") }
    pause(0.7)
  }

  @MainActor
  private func dialog(_ name: String) {
    tab("Pages")
    tap("Widgets", prefix: true)
    bring(element("Open dialog"))
    look("widgets-\(name)")
    tap("Open dialog")
    look("dialog-\(name)", tree: true)
    tap("Cancel")
  }

  @MainActor
  private func edgeBack() {
    let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5))
      .withOffset(CGVector(dx: 1, dy: 0))
    let to = app.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.5))
    from.press(forDuration: 0.05, thenDragTo: to)
    pause(1)
  }

  @MainActor
  private func keyboard() {
    let name = element("Name")
    guard name.exists else { return record("field Name", "missing") }
    name.tap()
    record("keyboard_shown", app.keyboards.firstMatch.waitForExistence(timeout: 5))
    pause(1)
    look("keyboard", tree: true)
    type("Ada")
    record("name_value", name.value ?? "none")
    look("typed")
    let secret = element("Password")
    guard secret.exists else { return record("field Password", "missing") }
    secret.tap()
    pause(1)
    type("abc")
    record("password_value", secret.value ?? "none")
    look("password")
    for name in ["Done", "done", "Return", "return"] where app.keyboards.buttons[name].exists {
      app.keyboards.buttons[name].tap()
      break
    }
    pause(1)
    record("keyboard_closed", !app.keyboards.firstMatch.exists)
  }

  /// Taps the keys of the keyboard on the screen, in the case it shows them.
  @MainActor
  private func type(_ text: String) {
    for letter in text.map(String.init) {
      let keys = [letter, letter.lowercased(), letter.uppercased()].map { app.keys[$0] }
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
  private func rotation() {
    turn(.landscapeLeft, name: "landscape") { $0.width > $0.height }
    turn(.portrait, name: "portrait-again") { $0.width < $0.height }
  }

  /// Turns the phone and waits for the app to follow: the turn can take seconds.
  @MainActor
  private func turn(_ to: UIDeviceOrientation, name: String, until: (CGRect) -> Bool) {
    let asked = Date()
    // The first order is not always followed (both runs of 2026-12-25), so it is given again.
    for _ in 0..<3 where !until(app.frame) {
      XCUIDevice.shared.orientation = to
      let limit = Date().addingTimeInterval(4)
      while !until(app.frame) && Date() < limit { pause(0.3) }
    }
    record("\(name)_after_s", Date().timeIntervalSince(asked))
    pause(1.5)
    record("\(name)_frame", app.frame)
    look(name)
  }

  @MainActor
  private func reveal() {
    // The password is shown in clear, so the app switcher's picture says whether one would show.
    // The eye is the field's custom action, no element of its own (the accessibility design's
    // rule), so the touch goes to its place at the field's end.
    let secret = element("Password")
    guard secret.exists else { return record("field Password", "missing") }
    secret.coordinate(withNormalizedOffset: CGVector(dx: 0.91, dy: 0.5)).tap()
    pause(1)
    record("password_shown", secret.value ?? "none")
    look("revealed")
  }

  @MainActor
  private func background() {
    reveal()
    XCUIDevice.shared.press(.home)
    pause(3)
    look("home-screen")
    app.activate()
    pause(2)
    record("foreground_again", app.state.rawValue)
    look("foreground-again")
    openSwitcher()
    look("switcher")
    app.activate()
    pause(2)
    look("after-switcher")
    let secret = element("Password")
    record("password_after_switcher", secret.exists ? secret.value ?? "none" : "missing")
    tab("Home")
    tap("Add one")
    record("count_3", element("3").exists)
  }

  /// A swipe up from the bottom edge that stops half way; a phone with a Home button takes two
  /// presses of it instead.
  @MainActor
  private func openSwitcher() {
    if home.frame.height < 700 {
      XCUIDevice.shared.press(.home)
      XCUIDevice.shared.press(.home)
    } else {
      let low = home.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.999))
      let middle = home.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.55))
      low.press(forDuration: 0.05, thenDragTo: middle, withVelocity: 500, thenHoldForDuration: 1.0)
    }
    pause(2)
  }

  // MARK: Reading and touching

  /// The first element with this label, or whose label begins with it (a row reads its value too).
  @MainActor
  private func element(_ label: String, prefix: Bool = false) -> XCUIElement {
    let test = prefix ? "label BEGINSWITH %@" : "label == %@"
    return app.descendants(matching: .any).matching(NSPredicate(format: test, label)).firstMatch
  }

  @MainActor
  private func tap(_ label: String, prefix: Bool = false) {
    let found = element(label, prefix: prefix)
    guard found.waitForExistence(timeout: 3) else { return record("tap '\(label)'", "missing") }
    bring(found)
    found.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    pause(1)
  }

  /// Scrolls until the element lies between the bars.
  @MainActor
  private func bring(_ found: XCUIElement) {
    for _ in 0..<10 {
      let height = app.frame.height
      let middle = found.exists ? found.frame.midY / height : 1
      if middle > 0.12 && middle < 0.8 { return }
      let step = middle < 0.12 ? 0.25 : -0.25
      drag(
        from: CGVector(dx: Self.gutter, dy: 0.5), to: CGVector(dx: Self.gutter, dy: 0.5 + step),
        hold: 0.2, speed: 500)
      pause(0.3)
    }
    record("bring", "not reached")
  }

  /// The tab bar's button: a row or a heading may have the same label, and lies higher.
  @MainActor
  private func tabButton(_ label: String) -> XCUIElement? {
    let height = app.frame.height
    return app.buttons.matching(NSPredicate(format: "label == %@", label))
      .allElementsBoundByIndex
      .filter { $0.frame.midY > height * 0.85 && $0.frame.maxY <= height }
      .max { $0.frame.midY < $1.frame.midY }
  }

  @MainActor
  private func tab(_ label: String) {
    if let button = tabButton(label) {
      button.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    } else {
      // Where the bar draws it, so one label not found does not end the run.
      record("tab '\(label)'", "missing")
      let place = ["Home", "Pages", "Fields", "Lab"].firstIndex(of: label) ?? 0
      app.coordinate(withNormalizedOffset: CGVector(dx: 0.165 + 0.223 * Double(place), dy: 0.923))
        .tap()
    }
    pause(1)
  }

  /// The page's left margin inside a card, where no control lies, clear of the Back edge.
  private static let gutter = 0.06

  @MainActor
  private func drag(from: CGVector, to: CGVector, hold: TimeInterval, speed: CGFloat) {
    app.coordinate(withNormalizedOffset: from).press(
      forDuration: 0.02, thenDragTo: app.coordinate(withNormalizedOffset: to),
      withVelocity: XCUIGestureVelocity(speed), thenHoldForDuration: hold)
  }

  @MainActor
  private func look(_ name: String, tree: Bool = false) {
    keep(XCTAttachment(screenshot: XCUIScreen.main.screenshot()), "screen-\(name)")
    if tree { keep(XCTAttachment(string: app.debugDescription), "tree-\(name)") }
  }

  private func keep(_ attachment: XCTAttachment, _ name: String) {
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
  }

  @MainActor
  private func record(_ key: String, _ value: Any) {
    XCTContext.runActivity(named: "LAB \(key)=\(value)") { _ in }
  }

  private func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
  }
}
