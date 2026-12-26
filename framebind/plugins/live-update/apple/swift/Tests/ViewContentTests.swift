import Foundation
import XCTest

@testable import LiveActivityParts

private let everything = FramebindLiveUpdateAttributesV1.ContentState(
    title: "Title", text: "Text", chipText: "Chip",
    progress: LiveProgress(kind: .determinate, value: 1, max: 4),
    countdownEnd: Date(timeIntervalSinceReferenceDate: 60))

private func content(
    _ place: LivePlace, _ state: FramebindLiveUpdateAttributesV1.ContentState, isStale: Bool = false
) -> LiveViewContent {
    LiveViewContent(place, state, appName: "Vault", isStale: isStale)
}

/// What each view has to draw.
final class ViewContentTests: XCTestCase {
    private let quarter = LiveBar(LiveProgress(kind: .determinate, value: 1, max: 4))

    func testAShownOneIsWholeInTheLargeViews() {
        for place in [LivePlace.lockScreen, .expanded] {
            XCTAssertEqual(
                content(place, everything),
                LiveViewContent(
                    title: "Title", text: "Text", chipText: "Chip", bar: quarter,
                    countdownEnd: everything.countdownEnd), "\(place)")
        }
    }

    /// At `hidden` only the title and the progress arrive.
    func testAHiddenOneHasItsTitleAndProgress() {
        let hidden = FramebindLiveUpdateAttributesV1.ContentState(title: "Title", progress: everything.progress)
        for place in [LivePlace.lockScreen, .expanded] {
            XCTAssertEqual(content(place, hidden), LiveViewContent(title: "Title", bar: quarter))
        }
        for place in [LivePlace.compact, .minimal] {
            XCTAssertEqual(content(place, hidden), LiveViewContent(bar: quarter))
        }
    }

    func testThePublicFormBindsWhatALockedPhoneShows() {
        var state = everything
        state.lockScreenTitle = "Public"
        XCTAssertEqual(content(.lockScreen, state), LiveViewContent(title: "Public"))
        XCTAssertEqual(content(.minimal, state), LiveViewContent())
        XCTAssertEqual(content(.expanded, state), content(.expanded, everything))
        XCTAssertEqual(content(.compact, state), content(.compact, everything))
    }

    func testACompactViewHasRoomForOneThing() {
        var state = everything
        XCTAssertEqual(content(.compact, state), LiveViewContent(chipText: "Chip"))
        state.chipText = nil
        XCTAssertEqual(
            content(.compact, state), LiveViewContent(countdownEnd: everything.countdownEnd))
        state.countdownEnd = nil
        XCTAssertEqual(content(.compact, state), LiveViewContent(bar: quarter))
        state.progress = nil
        XCTAssertEqual(content(.compact, state), LiveViewContent())
    }

    func testAStaleOneShowsTheAppsNameOnly() {
        var state = everything
        for title in [nil, "Public"] {
            state.lockScreenTitle = title
            for place in [LivePlace.lockScreen, .expanded] {
                XCTAssertEqual(
                    content(place, state, isStale: true), LiveViewContent(title: "Vault"))
            }
            for place in [LivePlace.compact, .minimal] {
                XCTAssertEqual(content(place, state, isStale: true), LiveViewContent())
            }
        }
    }

    /// What a screen reader says of a view that draws no title.
    func testAPublicFormsMinimalViewIsNamedAfterTheApp() {
        var state = everything
        let name = { (place: LivePlace, isStale: Bool) in
            LiveViewContent.name(of: place, state, appName: "Vault", isStale: isStale)
        }
        XCTAssertEqual([name(.minimal, false), name(.compact, false)], ["Title", "Title"])
        XCTAssertEqual([name(.minimal, true), name(.compact, true)], ["Vault", "Vault"])
        state.lockScreenTitle = "Public"
        XCTAssertEqual([name(.minimal, false), name(.compact, false)], ["Vault", "Title"])
    }

    // MARK: The bar

    func testABarIsFilledToItsValue() {
        XCTAssertEqual(quarter?.fraction, 0.25)
        XCTAssertEqual(quarter?.parts, [LiveBar.Part(start: 0, end: 1, color: nil)])
        let past = LiveBar(LiveProgress(kind: .determinate, value: 9, max: 4))
        XCTAssertEqual(past?.fraction, 1)
        XCTAssertNil(LiveBar(LiveProgress(kind: .determinate, value: 1, max: 0)), "no maximum")
        XCTAssertNil(LiveBar(nil))
    }

    func testAnUnknownEndHasNoFraction() {
        let bar = LiveBar(LiveProgress(kind: .indeterminate))
        XCTAssertNotNil(bar)
        XCTAssertNil(bar?.fraction)
    }

    func testAJourneysSegmentsFillTheBarInOrder() {
        let bar = LiveBar(
            LiveProgress(
                kind: .journey, value: 5, max: 10,
                segments: [LiveMark(at: 2, color: 1), LiveMark(at: 8, color: 2)],
                points: [LiveMark(at: 5, color: 3), LiveMark(at: 11, color: 4)]))
        XCTAssertEqual(bar?.fraction, 0.5)
        XCTAssertEqual(
            bar?.parts,
            [LiveBar.Part(start: 0, end: 0.2, color: 1), LiveBar.Part(start: 0.2, end: 1, color: 2)])
        XCTAssertEqual(
            bar?.points, [LiveBar.Point(at: 0.5, color: 3), LiveBar.Point(at: 1, color: 4)])
    }

    func testTheLargestNumbersDoNotTrap() {
        let long = LiveMark(at: .max, color: .max)
        let bar = LiveBar(
            LiveProgress(
                kind: .journey, value: .max, max: 1, segments: Array(repeating: long, count: 10),
                points: [long]))
        XCTAssertEqual(bar?.parts, [LiveBar.Part(start: 0, end: 1, color: .max)], "past the end")
        XCTAssertEqual(bar?.points, [LiveBar.Point(at: 1, color: .max)])
    }
}
