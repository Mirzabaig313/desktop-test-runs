import Foundation
import XCTest
import os

@testable import LiveActivityParts

/// Shows: their order, what they answer, and an end that comes before, during and after one.
final class ShowTests: XCTestCase {
    func testAFirstShowStartsAndALaterOneUpdates() {
        let calls = Calls()
        let first = calls.show("one", slot: 2)
        let later = calls.show("two", slot: 2, isFirst: false)
        arrives(first.first, later.first)
        XCTAssertEqual([first.all, later.all], [[.done], [.done]])
        XCTAssertEqual(calls.system.started.map(\.titles), [["one", "two"]])
        XCTAssertEqual(calls.system.holdCount, 0)
    }

    func testAFirstShowEndsWhatTheSlotHolds() {
        let leftover = FakeActivity("old", slot: 1)
        let other = FakeActivity("other", slot: 2)
        let calls = Calls([leftover, other])
        let show = calls.show("new", slot: 1)
        arrives(show.first)
        XCTAssertEqual(show.all, [.done])
        XCTAssertEqual([leftover.state, other.state], [.dismissed, .running])
        XCTAssertEqual(calls.system.onScreen, ["new"])
    }

    func testALeftoverThatStaysFailsTheShow() {
        let leftover = FakeActivity("old", slot: 0, end: .ended)
        let calls = Calls([leftover])
        let show = calls.show("new")
        arrives(leftover.endAsked)
        calls.system.advance(.seconds(5))
        arrives(show.first)
        XCTAssertEqual(show.all, [.failed])
        XCTAssertEqual(calls.system.started.count, 0)
    }

    func testALaterShowOfNoActivityIsRemoved() {
        // One of an earlier run is not this run's to update.
        let calls = Calls([FakeActivity("old", slot: 0)])
        let show = calls.show("T", isFirst: false)
        arrives(show.first)
        XCTAssertEqual(show.all, [.removed])
        XCTAssertEqual(calls.system.started.count, 0)
    }

    func testALaterShowOfOneThatIsOverIsRemoved() {
        for state in [LiveActivityState.ended, .dismissed] {
            let calls = Calls()
            arrives(calls.show("one").first)
            let activity = calls.system.started[0]
            activity.becomes(state)
            let later = calls.show("two", isFirst: false)
            arrives(later.first)
            XCTAssertEqual(later.all, [.removed])
            XCTAssertEqual(activity.titles, ["one"])
        }
    }

    func testARefusedRequestFails() {
        let calls = Calls()
        calls.system.refuseRequests()
        let show = calls.show("T")
        arrives(show.first)
        XCTAssertEqual(show.all, [.failed])
    }

    func testAnAppWithNoActivitiesIsTold() {
        let calls = Calls()
        calls.system.refuseRequests(with: LiveUnavailable())
        let show = calls.show("T")
        arrives(show.first)
        XCTAssertEqual(show.all, [.unavailable])
    }

    func testAStateOver4KBFailsAtOnce() {
        let calls = Calls()
        let answers = Answers()
        let long = String(repeating: "a", count: FramebindLiveUpdateAttributesV1.maxEncodedBytes)
        calls.activities.show(isFirst: true, post("T", text: long), answers.answer())
        XCTAssertEqual(answers.all, [.failed])
        XCTAssertEqual(calls.system.started.count, 0)
    }

    func testShowsRunOneAfterTheOther() {
        let calls = Calls()
        arrives(calls.show("0").first)
        let activity = calls.system.started[0]
        let gate = Gate()
        activity.holdUpdates(gate)
        let shows = (1...8).map { calls.show("\($0)", isFirst: false) }
        let other = calls.show("other", slot: 1)
        arrives(activity.updateAsked)
        XCTAssertEqual(calls.system.started.count, 1, "the other slot's show waits too")
        gate.open()
        for show in shows + [other] { arrives(show.first) }
        XCTAssertEqual(activity.titles, (0...8).map(String.init))
        XCTAssertEqual(other.all, [.done])
    }

    // MARK: An end beside a show

    func testAnEndWaitsForNoShow() {
        let calls = Calls()
        arrives(calls.show("one").first)
        let activity = calls.system.started[0]
        let gate = Gate()
        activity.holdUpdates(gate)
        let stuck = calls.show("two", isFirst: false)
        arrives(activity.updateAsked)
        let (queued, elsewhere) = (calls.show("three"), calls.show("four", slot: 1))
        let end = calls.end([0])
        XCTAssertEqual(queued.all, [.removed], "it is over before its turn")
        arrives(end.first)
        XCTAssertEqual(end.all, [.done])
        XCTAssertEqual(calls.system.onScreen, [])
        XCTAssertEqual([stuck.all, elsewhere.all], [[], []])
        gate.open()
        arrives(stuck.first, elsewhere.first)
        XCTAssertEqual([stuck.all, elsewhere.all], [[.done], [.done]])
        XCTAssertEqual(calls.system.onScreen, ["four"])
    }

    func testAnEndAllEmptiesTheQueue() {
        let calls = Calls()
        arrives(calls.show("one").first)
        let gate = Gate()
        calls.system.started[0].holdUpdates(gate)
        let stuck = calls.show("two", isFirst: false)
        arrives(calls.system.started[0].updateAsked)
        let queued = [calls.show("a", slot: 1), calls.show("b", slot: 2)]
        let end = calls.end(nil)
        XCTAssertEqual(queued.map(\.all), [[.removed], [.removed]])
        gate.open()
        arrives(end.first, stuck.first)
        XCTAssertEqual(calls.system.onScreen, [])
        XCTAssertEqual(calls.system.started.count, 1)
    }

    func testAnEndWhileTheSlotIsClearedPostsNothing() {
        let leftover = FakeActivity("old", slot: 0, end: .hangs)
        let calls = Calls([leftover])
        let show = calls.show("new")
        arrives(leftover.endAsked)
        let end = calls.end([0])
        leftover.becomes(.dismissed)
        calls.system.advance(.milliseconds(100))
        arrives(show.first, end.first)
        XCTAssertEqual([show.all, end.all], [[.removed], [.done]])
        XCTAssertEqual(calls.system.started.count, 0)
    }

    func testAnActivityThatLandsAfterItsEndIsEnded() {
        let calls = Calls()
        let ended = Answers()
        let activities = calls.activities
        calls.system.beforeRequest { activities.end([0], holdsApp: true, ended.answer()) }
        let show = calls.show("late")
        arrives(show.first, ended.first)
        XCTAssertEqual([show.all, ended.all], [[.done], [.done]])
        arrives(calls.system.started[0].endAsked)
        XCTAssertEqual(calls.system.onScreen, [])
        XCTAssertEqual(calls.system.holdCount, 2, "a suspended app would leave it there")
    }

    func testAnEndFindsAnActivityTheSystemDoesNotList() {
        let calls = Calls()
        calls.system.hideNewActivities()
        arrives(calls.show("T").first)
        let end = calls.end(nil)
        arrives(end.first)
        XCTAssertEqual(end.all, [.done])
        XCTAssertEqual(calls.system.onScreen, [])
    }

    func testAnActivityThatIsGoneIsLetGo() {
        let calls = Calls()
        calls.system.hideNewActivities()
        arrives(calls.show("T").first)
        arrives(calls.end([0]).first)
        let later = calls.show("U", isFirst: false)
        arrives(later.first, calls.end([0]).first)
        XCTAssertEqual(later.all, [.removed])
        XCTAssertEqual(calls.system.started[0].endCalls, 1, "a second end does not know it")
    }

    func testAnActivityThatStaysIsEndedAgain() {
        let calls = Calls()
        calls.system.hideNewActivities()
        calls.system.newActivities(end: .ended)
        arrives(calls.show("T").first)
        for _ in 1...2 {
            let end = calls.end([0])
            calls.system.advance(.seconds(5))
            XCTAssertEqual(end.all, [.failed])
        }
        let activity = calls.system.started[0]
        activity.becomes(.dismissed)
        let end = calls.end([0])
        calls.system.advance(.milliseconds(100))
        arrives(end.first)
        XCTAssertEqual(end.all, [.done])
    }

    /// Shows and ends from several threads: no order of them loses an answer or gives a second.
    func testManyAtOnceAreEachAnsweredOnce() {
        let calls = Calls()
        let given = OSAllocatedUnfairLock(initialState: [Answers]())
        DispatchQueue.concurrentPerform(iterations: 400) { round in
            let answers =
                round % 5 == 0
                ? calls.end(round % 10 == 0 ? nil : [round % 4])
                : calls.show("\(round)", slot: round % 4, isFirst: round % 3 != 0)
            given.withLock { $0.append(answers) }
            calls.system.advance(.milliseconds(10))
        }
        for answers in given.withLock({ $0 }) {
            eventually {
                calls.system.advance(.milliseconds(10))
                return !answers.all.isEmpty
            }
        }
        // Ends that nobody waits for run out of time here, and give their threads back.
        calls.system.advance(.seconds(5))
        let last = calls.end(nil)
        arrives(last.first)
        XCTAssertEqual(last.all, [.done])
        XCTAssertEqual(calls.system.onScreen, [])
        XCTAssertEqual(given.withLock { $0.map(\.all.count) }, Array(repeating: 1, count: 400))
        eventually { Set(calls.system.releaseCounts) == [1] }
    }
}
