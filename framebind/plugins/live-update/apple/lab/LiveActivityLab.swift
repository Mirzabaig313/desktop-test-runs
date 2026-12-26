import XCTest

/// Drives the probe app and records what the home screen shows of its Live Activity. It judges
/// nothing beyond "the app started": each finding is an activity named `PROBE key=value`, which
/// xcodebuild prints with its time, and screenshots and element trees are kept as attachments.
final class LiveActivityLab: LabCase {
  private let app = XCUIApplication(bundleIdentifier: "dev.framebind.lab.liveactivity")

  @MainActor
  func testLiveActivity() {
    continueAfterFailure = true
    app.launch()
    XCTAssertTrue(report.waitForExistence(timeout: 20), "the probe app shows its report")
    app.buttons["start"].tap()
    _ = app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'request='")).firstMatch
      .waitForExistence(timeout: 5)
    recordReport(from: 0)
    look("app", in: app)

    XCUIDevice.shared.press(.home)
    pause(3)
    findings("home", words: ["chip 1", "Lock step 1", "Island step 1"])
    if hasIsland {
      openIsland()
      findings("expanded", words: ["Island step 1"])
      goHome()
    }

    openNotificationCenter()
    findings("center", words: ["Lock step 1"])

    updateOnTheHomeScreen()
    updateInNotificationCenter()
    endInNotificationCenter()

    app.activate()
    _ = report.waitForExistence(timeout: 10)
    recordReport(from: reported)
  }

  // MARK: Steps

  @MainActor
  private func updateOnTheHomeScreen() {
    tapInApp("update")
    XCUIDevice.shared.press(.home)
    waitFor("home_update2", words: ["Lock step 2", "Island step 2", "chip 2"], shown: true)
    findings("home_after_update", words: ["Lock step 2", "Island step 2", "chip 2"])
  }

  @MainActor
  private func updateInNotificationCenter() {
    tapInApp("update")
    XCUIDevice.shared.press(.home)
    openNotificationCenter()
    waitFor("center_update3", words: ["Lock step 3"], shown: true)
    findings("center_after_update", words: ["Lock step 3"])
  }

  @MainActor
  private func endInNotificationCenter() {
    tapInApp("end")
    XCUIDevice.shared.press(.home)
    openNotificationCenter()
    record("center_before_end", isShown(["Lock step"]))
    waitFor("center_end", words: ["Lock step"], shown: false)
    findings("center_after_end", words: ["Lock step"])
    XCUIDevice.shared.press(.home)
    pause(1)
    findings("home_after_end", words: ["chip", "Lock step", "Island step"])
  }

  @MainActor
  private func tapInApp(_ button: String) {
    XCUIDevice.shared.press(.home)
    app.activate()
    _ = app.buttons[button].waitForExistence(timeout: 5)
    app.buttons[button].tap()
  }

  // MARK: Reading

  private var report: XCUIElement { app.staticTexts["report"] }
  private var reported = 0

  @MainActor
  private func recordReport(from first: Int) {
    let lines = report.label.split(separator: "\n")
    for line in lines.dropFirst(first) { record("app", line) }
    reported = lines.count
  }
}
