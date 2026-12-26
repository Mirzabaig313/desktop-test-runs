import XCTest

/// The release gallery's Live update card on a phone: the whole way from a tap through the plugin's
/// Rust half to the Lock Screen's view. A test fails when a text is on screen that must not be there,
/// or when one that must be there is not.
final class GalleryActivityLab: LabCase {
  private let app = XCUIApplication(bundleIdentifier: "dev.framebind.gallery")
  private let title = "Sample progress"
  private let words = "Fixed sample text"
  private let publicTitle = "Sample public title"

  @MainActor
  override func tearDown() async throws {
    app.activate()
    app.terminate()
  }

  @MainActor
  func test1Hidden() {
    openCard()
    tap("Start")
    allowNotifications()
    recordState("hidden start")
    places("hidden", shown: [title], absent: [words, "Sample public"], bar: "0", chip: nil)
    app.activate()
    tap("Advance")
    goHome()
    openNotificationCenter()
    expectPercent("hidden advanced", "10", bar: true, chip: false)
    picture("hidden-advanced-center")
    goHome()
    endWith("End")
  }

  @MainActor
  func test2PublicTitle() {
    openCard()
    tap("Lock: public title")
    tap("Start")
    recordState("public start")
    places("public", shown: [publicTitle], absent: [title, words], bar: nil, chip: nil)
    app.activate()
    endWith("End")
  }

  @MainActor
  func test3ShownAndEndAll() {
    openCard()
    tap("Lock: shown")
    tap("Start")
    recordState("shown start")
    places("shown", shown: [title, words], absent: ["Sample public"], bar: "0", chip: "0")
    app.activate()
    endWith("End all")
  }

  /// The text on screen was left by a run that was killed. The plugin takes it away at its first call,
  /// and a run that makes none leaves it: both are recorded.
  @MainActor
  func test4KilledThenFirstCall() {
    openCard()
    tap("Lock: shown")
    tap("Start")
    recordState("before the kill")
    goHome()
    app.terminate()
    pause(1)
    openNotificationCenter()
    expect("center after the kill", words, shown: true)
    goHome()
    openCard()
    pause(3)
    openNotificationCenter()
    record("a new run with no call yet still shows the text", isShown([words]))
    record("a new run with no call yet still shows the title", isShown([title]))
    app.activate()
    tap("Check access")
    pause(5)
    recordState("after the first call")
    goHome()
    openNotificationCenter()
    for word in [title, words] { expect("center after the first call", word, shown: false) }
    look("after-the-first-call", in: home)
    goHome()
  }

  @MainActor
  func test5JourneyAndLeavingThePage() {
    openCard()
    tap("Lock: shown")
    tap("Start journey")
    goHome()
    openNotificationCenter()
    findings("journey-center", words: ["Sample journey", words])
    app.activate()
    tap("Start countdown")
    goHome()
    if hasIsland {
      openIsland()
      look("countdown-expanded", in: home)
      goHome()
    }
    openNotificationCenter()
    findings("countdown-center", words: ["Sample", "9:", "minutes"])
    app.activate()
    tap("Back")
    goHome()
    openNotificationCenter()
    XCTAssertTrue(waitFor("page_left_gone", words: ["Sample countdown", words], shown: false, limit: 10))
    goHome()
  }

  // MARK: Steps

  @MainActor
  private func places(_ name: String, shown: [String], absent: [String], bar: String?, chip: String?) {
    let percent = bar ?? "0"
    goHome()
    findings("\(name)-home", words: ["Sample", words, "0%"])
    if hasIsland {
      openIsland()
      findings("\(name)-expanded", words: ["Sample", words, "0%"])
      if name == "hidden" { for word in absent { expect("hidden expanded", word, shown: false) } }
      goHome()
    }
    openNotificationCenter()
    for word in shown { expect("\(name) center", word, shown: true) }
    for word in absent { expect("\(name) center", word, shown: false) }
    expectPercent("\(name) center", percent, bar: bar != nil, chip: chip != nil)
    findings("\(name)-center", words: ["Sample", words, "0%", "Framebind"])
    goHome()
  }

  /// The chip's text and the bar's value are both a percentage: the chip has it as its label.
  @MainActor
  private func expectPercent(_ place: String, _ number: String, bar: Bool, chip: Bool) {
    // Notification Center's scroll bars have a percentage and a name; the plugin's bar has no name.
    for (part, test, want) in [("bar", "value == %@ AND label == ''", bar), ("chip", "label == %@", chip)] {
      let found = home.descendants(matching: .any)
        .matching(NSPredicate(format: test, number + "%"))
        .firstMatch.exists
      record("check \(place) \(part) \(number)% \(want ? "shows" : "is absent")", found == want ? "ok" : "WRONG")
      XCTAssertEqual(found, want, "\(place): the \(part) at \(number)%")
    }
  }

  /// Ends it and leaves the app at once, as an app that locks does.
  @MainActor
  private func endWith(_ button: String) {
    tap(button, thenWait: 0)
    XCUIDevice.shared.press(.home)
    openNotificationCenter()
    XCTAssertTrue(waitFor("gone after \(button)", words: ["Sample", words], shown: false, limit: 10))
    look("center after \(button)", in: home)
    goHome()
    for word in ["Sample", words] { expect("home after \(button)", word, shown: false) }
    app.activate()
    pause(5)
    recordState("after \(button)")
  }

  /// The system's question for notifications, which the first start asks for.
  @MainActor
  private func allowNotifications() {
    let allow = home.alerts.buttons["Allow"].firstMatch
    if allow.waitForExistence(timeout: 5) {
      allow.tap()
      record("notifications", "allowed")
    } else {
      record("notifications", "no question")
    }
    pause(2)
  }

  // MARK: The gallery

  @MainActor
  private func openCard() {
    app.launchArguments = ["--lab", "report=0"]
    app.launch()
    pause(3)
    tab("Pages")
    tap("Plugins", prefix: true)
    reveal(element("Check access"))
    record("card", element("Start countdown").exists)
  }

  /// The words on the page: the card's state, the lock choice and the access among them.
  @MainActor
  private func recordState(_ name: String) {
    record("card \(name)", app.staticTexts.allElementsBoundByIndex.map(\.label))
    picture("app-\(name)")
  }

  @MainActor
  private func element(_ label: String, prefix: Bool = false) -> XCUIElement {
    let test = prefix ? "label BEGINSWITH %@" : "label == %@"
    return app.descendants(matching: .any).matching(NSPredicate(format: test, label)).firstMatch
  }

  @MainActor
  private func tap(_ label: String, prefix: Bool = false, thenWait: TimeInterval = 1.5) {
    let found = element(label, prefix: prefix)
    reveal(found)
    guard found.exists else {
      look("missing-\(label)", in: app)
      return XCTFail("no element '\(label)'")
    }
    bring(found)
    found.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    pause(thenWait)
  }

  /// The gallery's tree holds what is on the screen: looks down the page, then up.
  @MainActor
  private func reveal(_ found: XCUIElement) {
    if found.waitForExistence(timeout: 3) { return }
    for step in [-0.3, -0.3, -0.3, -0.3, 0.3, 0.3, 0.3, 0.3, 0.3, 0.3] {
      scroll(by: step)
      if found.exists { return }
    }
  }

  @MainActor
  private func scroll(by step: Double) {
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.06, dy: 0.5)).press(
      forDuration: 0.02,
      thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.06, dy: 0.5 + step)),
      withVelocity: 500, thenHoldForDuration: 0.2)
    pause(0.3)
  }

  /// Scrolls until the element lies between the bars. The page's left margin holds no control.
  @MainActor
  private func bring(_ found: XCUIElement) {
    for _ in 0..<20 {
      let middle = found.exists ? found.frame.midY / app.frame.height : 1
      if middle > 0.15 && middle < 0.78 { return }
      scroll(by: middle < 0.15 ? 0.25 : -0.25)
    }
    record("bring", "not reached")
  }

  @MainActor
  private func tab(_ label: String) {
    let height = app.frame.height
    let button = app.buttons.matching(NSPredicate(format: "label == %@", label))
      .allElementsBoundByIndex.last { $0.frame.midY > height * 0.85 }
    guard let button else { return XCTFail("no tab '\(label)'") }
    button.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    pause(1)
  }
}
