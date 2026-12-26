import XCTest

/// The plugin's Swift side on a phone, through the lab app `plugin/`. A test fails when a text is on
/// screen that must not be there, or when one that must be there is not: the same query finds the text
/// of a `shown` live update and has to miss it after an end and at `hidden`.
final class PluginActivityLab: LabCase {
  private let app = XCUIApplication(bundleIdentifier: "dev.framebind.lab.liveupdate")
  private let probe = XCUIApplication(bundleIdentifier: "dev.framebind.lab.liveactivity")
  private let texts = ["Kiln title", "Kiln words", "Kchip", "Kiln public"]

  @MainActor
  override func tearDown() async throws {
    // Past the plugin, so that what it left is recorded and does not reach the next test.
    start(script: "sleep:1500;list;raw_end:immediate", fresh: true)
    pause(7.5)
    report("cleanup")
  }

  // MARK: 1. The end

  @MainActor
  func test01EndInNotificationCenter() {
    for turn in 1...3 {
      start(script: "show:0:first:shown:40;wait", signals: ["watch:7000;end_all;wait"], fresh: true)
      pause(1.5)
      goHome()
      if turn == 1 { findings("shown-home", words: texts) }
      openNotificationCenter()
      for word in ["Kiln title 0", "Kiln words 0", "Kchip 40"] { expect("center", word, shown: true) }
      if turn == 1 { findings("shown-center", words: texts) }
      signal("end")
      XCTAssertTrue(waitFor("end_\(turn)_gone", words: texts, shown: false, limit: 10))
      if turn == 1 { findings("center-after-end", words: texts) }
      goHome()
      for word in texts { expect("home after end", word, shown: false) }
      pause(5)
      report("end \(turn)")
    }
  }

  /// ActivityKit alone: the state with nobody on its stream, and an activity that ended by default.
  @MainActor
  func test02StatesWithoutTheStream() {
    start(script: "show:0:first:shown:40;wait;raw_end:immediate", fresh: true)
    pause(8)
    report("immediate")
    start(
      script: "show:0:first:shown:40;wait;raw_end:default;watch:8000;end_all;wait;sleep:2000;list",
      fresh: true)
    pause(13)
    report("default, then end_all")
    absentInNotificationCenter("after default and end_all")
  }

  // MARK: 2. The lock screen choices

  @MainActor
  func test03Hidden() {
    lockChoice("hidden", center: ["Kiln title 0"], absent: ["Kiln words", "Kchip", "Kiln public"], bar: true)
  }

  @MainActor
  func test04PublicTitle() {
    lockChoice("publicTitle", center: ["Kiln public 0"], absent: ["Kiln title", "Kiln words", "Kchip"], bar: false)
  }

  @MainActor
  func test05PublicName() {
    lockChoice("publicName", center: ["Kiln Lab"], absent: texts, bar: false)
  }

  @MainActor
  func test06Shown() {
    XCUIDevice.shared.appearance = .dark
    lockChoice("shown", center: ["Kiln title 0", "Kiln words 0", "Kchip 40"], absent: ["Kiln public"], bar: true)
    XCUIDevice.shared.appearance = .light
  }

  @MainActor
  func test07CountdownAndJourney() {
    for form in ["countdown", "journey"] {
      start(script: "show:0:first:\(form):40;wait", fresh: true)
      pause(1.5)
      goHome()
      look("\(form)-home", in: home)
      if hasIsland {
        openIsland()
        look("\(form)-expanded", in: home)
        goHome()
      }
      openNotificationCenter()
      findings("\(form)-center", words: ["Kiln", "2:1", "2 hours"])
      goHome()
    }
  }

  // MARK: 3. The first call of a run

  @MainActor
  func test08EndAllFirstAfterAKill() {
    let runs: [(name: String, script: String, atMain: Bool)] = [
      ("at launch, watched", "watch:8000;end_all;wait;sleep:3000;list", false),
      ("at launch", "end_all;wait;list;sleep:3000;list", false),
      ("before UIApplicationMain", "end_all;wait;list;sleep:3000;list", true),
      ("before UIApplicationMain, watched", "watch:8000;end_all;wait;sleep:3000;list", true),
      ("5 s later", "sleep:5000;end_all;wait;list", false),
    ]
    for run in runs {
      start(script: "show:0:first:shown:40;show:1:first:hidden:20;wait", fresh: true)
      pause(2)
      goHome()
      app.terminate()
      pause(1)
      openNotificationCenter()
      expect("center after the kill, \(run.name)", "Kiln words 0", shown: true)
      goHome()
      start(script: run.script, atMain: run.atMain)
      pause(run.name == "5 s later" ? 9 : 5.5)
      absentInNotificationCenter("end_all \(run.name)")
      report("end_all \(run.name)")
    }
  }

  // MARK: 4. The rest

  @MainActor
  func test09EndAllAsTheAppLeaves() {
    startFromTheHomeScreen("show:0:first:shown:40;wait;end_all_in_background", holds: false)
    pause(3)
    goHome()
    pause(4)
    absentInNotificationCenter("end_all in the background")
    report("end_all in the background")
  }

  @MainActor
  func test10EndAllLateInTheBackground() {
    startFromTheHomeScreen("show:0:first:shown:40;wait;sleep:5000;end_all_late;wait", holds: true)
    pause(3)
    goHome()
    pause(45)
    absentInNotificationCenter("a late end_all")
    report("late end_all")
  }

  @MainActor
  func test11EndedAndKilled() {
    start(script: "show:0:first:shown:40;wait;raw_end:default", fresh: true)
    pause(7)
    app.terminate()
    pause(1)
    openNotificationCenter()
    findings("ended-and-killed", words: texts)
    goHome()
    start(script: "watch:7000;end_all;wait;sleep:2000;list")
    pause(8.5)
    absentInNotificationCenter("end_all of an ended one")
    report("ended, killed, end_all")
  }

  @MainActor
  func test12RacesAndTwoInASlot() {
    start(
      script: "show:0:first:shown:40;end:0;wait;sleep:1500;list;race:10;sleep:1500;list", fresh: true)
    pause(16)
    absentInNotificationCenter("races")
    report("races")
    start(
      script: "raw_request:0;raw_request:0;sleep:500;list;end:0;wait;sleep:1000;list", fresh: true)
    pause(8)
    absentInNotificationCenter("two in a slot")
    report("two in a slot")
  }

  @MainActor
  func test13Burst() {
    start(script: "burst:40;sleep:1500;list", fresh: true)
    pause(4)
    let limit = Date().addingTimeInterval(60)
    let label = app.staticTexts["report"]
    while Date() < limit, !label.label.contains("script launch over") { pause(1) }
    absentInNotificationCenter("the burst")
    report("burst")
  }

  @MainActor
  func test14HeldThreads() {
    start(
      script: "show:0:first:shown:40;wait;sleep:500;raw_held:update;sleep:500;raw_held:update;"
        + "sleep:500;raw_held:end;sleep:1000;list", fresh: true)
    pause(6)
    report("held")
  }

  /// The system marks an activity stale no sooner than two minutes after its show, whatever the date
  /// says (iOS 18.3: "Marking activities stale" of `liveactivitiesd` in the log).
  @MainActor
  func test15Stale() {
    start(script: "stale:15000;show:0:first:shown:40;wait", fresh: true)
    pause(1.5)
    app.terminate()
    pause(1)
    openNotificationCenter()
    expect("center before it is stale", "Kiln words 0", shown: true)
    XCTAssertTrue(waitFor("stale", words: texts, shown: false, limit: 170))
    findings("stale-center", words: ["Kiln"])
    goHome()
    findings("stale-home", words: ["Kiln"])
  }

  /// The system draws the minimal view only beside another app's activity: the probe's.
  @MainActor
  func test16Minimal() {
    guard hasIsland else { return record("minimal", "this phone has no Dynamic Island") }
    probe.launch()
    guard probe.buttons["start"].waitForExistence(timeout: 10) else { return record("probe", "missing") }
    probe.buttons["start"].tap()
    pause(1)
    goHome()
    for form in ["publicTitle", "hidden"] {
      start(script: "show:0:first:\(form):40;wait", fresh: true)
      pause(1.5)
      goHome()
      pause(1)
      findings("minimal-\(form)", words: ["Kiln", "40", "chip"])
    }
    probe.activate()
    probe.buttons["end"].tap()
    pause(13)
  }

  /// Last: it answers the system's question under the first activity.
  @MainActor
  func test17SwipedAway() {
    start(
      script: "show:0:first:shown:40;wait", signals: ["list;show:0:later:shown:50;wait;list"], fresh: true)
    pause(1.5)
    goHome()
    openNotificationCenter()
    // "Allow" is the second button of the question, in every language.
    tapSystemButton(1)
    goHome()
    openNotificationCenter()
    let title = matches(["Kiln title 0"]).firstMatch
    guard title.exists else { return XCTFail("the activity is not in Notification Center") }
    let place = home.coordinate(withNormalizedOffset: .zero)
      .withOffset(CGVector(dx: home.frame.width * 0.8, dy: title.frame.midY))
    place.press(forDuration: 0.05, thenDragTo: place.withOffset(CGVector(dx: -150, dy: 0)))
    pause(1)
    look("swiped", in: home)
    if isShown(texts) { tapSystemButton(nil) }
    waitFor("swiped_away", words: texts, shown: false, limit: 5)
    signal("show after the swipe")
    pause(2)
    findings("after-the-swipe", words: texts)
    goHome()
    report("swiped")
  }

  // MARK: Steps

  /// One lock screen choice: each place, an update in place, and each place again.
  @MainActor
  private func lockChoice(_ form: String, center: [String], absent: [String], bar: Bool) {
    start(
      script: "show:0:first:\(form):40;wait", signals: ["show:0:later:\(form):70;wait"], fresh: true)
    pause(1.5)
    goHome()
    findings("\(form)-home", words: texts + ["40"])
    if form == "hidden" { for word in absent { expect("\(form) home", word, shown: false) } }
    if hasIsland {
      openIsland()
      findings("\(form)-expanded", words: texts + ["40"])
      if form == "hidden" { for word in absent { expect("\(form) expanded", word, shown: false) } }
      goHome()
    }
    openNotificationCenter()
    for word in center { expect("\(form) center", word, shown: true) }
    for word in absent { expect("\(form) center", word, shown: false) }
    checkBar("\(form) center", "40", shown: bar)
    findings("\(form)-center", words: texts + ["40", "Kiln Lab"])
    signal("update")
    pause(2)
    checkBar("\(form) center updated", "70", shown: bar)
    for word in absent { expect("\(form) center updated", word, shown: false) }
    picture("\(form)-center-updated")
    goHome()
    report(form)
  }

  /// The bar has its percentage as its value.
  @MainActor
  private func checkBar(_ place: String, _ percent: String, shown: Bool) {
    let bar = home.descendants(matching: .any)
      .matching(NSPredicate(format: "value == %@", percent + "%")).firstMatch
    record("check \(place) bar \(percent) \(shown ? "shows" : "is absent")", bar.exists == shown ? "ok" : "WRONG")
    XCTAssertEqual(bar.exists, shown, "\(place): the bar at \(percent)")
  }

  @MainActor
  private func absentInNotificationCenter(_ name: String) {
    openNotificationCenter()
    for word in texts { expect("center after \(name)", word, shown: false) }
    look("center after \(name)", in: home)
    goHome()
  }

  /// Taps a button of Notification Center's own at an activity: the one at `place`, or the last.
  @MainActor
  private func tapSystemButton(_ place: Int?) {
    let buttons = home.buttons.matching(identifier: "swipe-action-button-identifier").allElementsBoundByIndex
    record("system buttons", buttons.map(\.label))
    guard let button = place.map({ $0 < buttons.count ? buttons[$0] : nil }) ?? buttons.last else { return }
    button.tap()
    pause(1)
  }

  // MARK: The app

  @MainActor
  private func start(
    script: String, signals: [String] = [], atMain: Bool = false, holds: Bool = true, fresh: Bool = false
  ) {
    var arguments = ["--script", script]
    for signal in signals { arguments += ["--signal", signal] }
    if atMain { arguments.append("--at-main") }
    if !holds { arguments.append("--no-hold") }
    if fresh { arguments.append("--fresh") }
    app.launchArguments = arguments
    app.launch()
  }

  /// Starts it as a user does. A process that the test starts, or that the test's tools hold, may stay
  /// awake in the background longer than one of a user.
  @MainActor
  private func startFromTheHomeScreen(_ script: String, holds: Bool) {
    start(script: "keep:\(script.replacingOccurrences(of: ";", with: "|"))", holds: holds, fresh: true)
    pause(1.5)
    app.terminate()
    goHome()
    let icon = home.icons["Kiln Lab"].firstMatch
    // The icon may be on a later page of the home screen.
    for _ in 0..<5 where !icon.isHittable {
      home.swipeLeft()
      pause(1)
    }
    guard icon.isHittable else { return XCTFail("no icon of the lab app on the home screen") }
    icon.tap()
  }

  @MainActor
  private func signal(_ name: String) {
    record("signal \(name)", String(format: "%.3f", Date().timeIntervalSince1970))
    CFNotificationCenterPostNotification(
      CFNotificationCenterGetDarwinNotifyCenter(),
      CFNotificationName("dev.framebind.lab.signal" as CFString), nil, nil, true)
  }

  @MainActor
  private func report(_ name: String) {
    app.activate()
    let label = app.staticTexts["report"]
    guard label.waitForExistence(timeout: 10) else { return record("app \(name)", "no report") }
    pause(0.5)
    for line in label.label.split(separator: "\n") { record("app \(name)", line) }
  }
}
