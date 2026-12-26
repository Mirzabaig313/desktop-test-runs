import XCTest

/// What the lab's UI tests share: the home screen's element tree, Notification Center, the Dynamic
/// Island, and the records. A record is an activity named `PROBE key=value`, which xcodebuild prints
/// with its time; screenshots and element trees are kept as attachments.
class LabCase: XCTestCase {
  let home = XCUIApplication(bundleIdentifier: "com.apple.springboard")

  override func setUp() { continueAfterFailure = true }

  // MARK: Places

  /// The lab's phones are an iPhone 16 Pro (874 points high) and an iPhone SE (667). On a phone
  /// with no island the long press would open the home screen's edit mode.
  @MainActor
  var hasIsland: Bool { home.frame.height > 800 }

  @MainActor
  func goHome() {
    XCUIDevice.shared.press(.home)
    pause(1)
  }

  @MainActor
  func openIsland() {
    home.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.03)).press(forDuration: 1.5)
    pause(1)
  }

  /// Starts left of the Dynamic Island: a press on it would open the activity.
  @MainActor
  func openNotificationCenter() {
    let top = home.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.0))
    let low = home.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.85))
    top.press(forDuration: 0.05, thenDragTo: low)
    pause(1)
  }

  // MARK: Reading

  @MainActor
  func matches(_ words: [String]) -> XCUIElementQuery {
    let parts = words.map { NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", $0, $0) }
    return home.descendants(matching: .any)
      .matching(NSCompoundPredicate(orPredicateWithSubpredicates: parts))
  }

  @MainActor
  func isShown(_ words: [String]) -> Bool { matches(words).firstMatch.exists }

  @MainActor
  func findings(_ place: String, words: [String]) {
    for word in words {
      let found = matches([word]).allElementsBoundByIndex
      record("\(place) '\(word)'", "\(found.count) in tree")
      for element in found.prefix(3) where element.exists {
        record(
          "\(place) '\(word)' element",
          "type \(element.elementType.rawValue) frame \(element.frame) label '\(element.label)'"
            + " value '\(element.value ?? "")'")
      }
    }
    look(place, in: home)
  }

  /// Polls the tree for up to `limit` seconds and records the clock when it changed; the app
  /// records the clock of its call, on the same phone.
  @MainActor
  @discardableResult
  func waitFor(_ name: String, words: [String], shown: Bool, limit: TimeInterval = 25) -> Bool {
    let end = Date().addingTimeInterval(limit)
    while Date() < end {
      if isShown(words) == shown {
        record("\(name)_seen", String(format: "%.3f", Date().timeIntervalSince1970))
        return true
      }
      pause(0.1)
    }
    record("\(name)_seen", "never")
    return false
  }

  /// Says whether `word` is where it has to be, and fails the test when it is not.
  @MainActor
  func expect(_ place: String, _ word: String, shown: Bool) {
    let isThere = isShown([word])
    record("check \(place) '\(word)' \(shown ? "shows" : "is absent")", isThere == shown ? "ok" : "WRONG")
    XCTAssertEqual(isThere, shown, "\(place): '\(word)'")
  }

  @MainActor
  func look(_ name: String, in application: XCUIApplication) {
    picture(name)
    keep(XCTAttachment(string: application.debugDescription), "tree-\(name)")
  }

  @MainActor
  func picture(_ name: String) {
    keep(XCTAttachment(screenshot: XCUIScreen.main.screenshot()), "screen-\(name)")
  }

  func keep(_ attachment: XCTAttachment, _ name: String) {
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
  }

  @MainActor
  func record(_ key: String, _ value: Any) {
    XCTContext.runActivity(named: "PROBE \(key)=\(value)") { _ in }
  }

  func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
  }
}
