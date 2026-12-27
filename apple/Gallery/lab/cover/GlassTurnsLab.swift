import XCTest

/// Pictures of Apple's own tab bar and glass over pages of known brightness (`GlassTurnsApp.swift`), on
/// iOS 26: does the glass turn between light and dark by what lies under it? `read-turns.py` reads them.
final class GlassTurnsLab: LabCase {
    @MainActor
    func testGlassTurns() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("iOS 26 has the glass") }
        for theme in ["light", "dark"] {
            app = XCUIApplication(bundleIdentifier: "dev.framebind.lab.glassturns")
            app.launchArguments = [theme]
            app.launch()
            pause(2)
            for button in app.tabBars.buttons.allElementsBoundByIndex {
                record("place tab.\(button.label)", "\(button.frame)")
            }
            for name in Self.marks where app.descendants(matching: .any)[name].firstMatch.exists {
                record("place \(name)", "\(app.descendants(matching: .any)[name].firstMatch.frame)")
            }
            for _ in 0..<80 {
                let scene = app.staticTexts["scene"].firstMatch.label
                pause(0.6)
                look("turns.\(theme).\(scene)")
                let sides = Self.marks.map { name in
                    "\(name):\(app.descendants(matching: .any)[name].firstMatch.value ?? "none")"
                }
                record("sides \(theme).\(scene)", sides.joined(separator: ","))
                if scene == "end" { break }
                app.buttons["next"].firstMatch.tap()
            }
            // The bands: a real scroll under the bar.
            for index in 0..<6 {
                film("turns.\(theme).scroll\(index)", after: 0.8) { app.swipeUp(velocity: 300) }
            }
        }
    }

    /// White and black in turn, each change in pictures 9 ms later than the last one's: how long after the
    /// page the glass follows.
    @MainActor
    func testTurnTime() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("iOS 26 has the glass") }
        for theme in ["light", "dark"] {
            app = XCUIApplication(bundleIdentifier: "dev.framebind.lab.glassturns")
            app.launchArguments = [theme, "swaps"]
            app.launch()
            pause(2)
            let next = app.buttons["next"].firstMatch.frame
            let place = app.coordinate(withNormalizedOffset: .zero)
                .withOffset(CGVector(dx: next.midX, dy: next.midY))
            for index in 0..<24 {
                film("time.\(theme).\(index)", after: 1.2, shift: Double(index % 12) * 0.009) { place.tap() }
            }
        }
    }

    static let marks = ["regular", "clear", "button", "toolbar"]
}
