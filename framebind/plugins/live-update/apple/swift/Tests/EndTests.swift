import Foundation
import XCTest
import os

@testable import LiveActivityParts

/// An end: when it is done, what it does not wait for, and its background task.
final class EndTests: XCTestCase {
    func testAnEndWithNoActivityIsDone() {
        let calls = Calls()
        let end = calls.end(nil)
        arrives(end.first)
        XCTAssertEqual(end.all, [.done])
    }

    func testAnEndOfASlotFindsAnEarlierRuns() {
        let own = FakeActivity("a", slot: 1)
        let other = FakeActivity("b", slot: 2)
        let calls = Calls([own, other])
        let end = calls.end([1])
        arrives(end.first)
        XCTAssertEqual(end.all, [.done])
        XCTAssertEqual([own.endCalls, other.endCalls], [1, 0])
        XCTAssertEqual(other.state, .running)
    }

    func testAnEndAllEndsEverySlotAndMore() {
        let found = [0, 1, 2, 3, 9].map { FakeActivity("\($0)", slot: $0) }
        let end = Calls(found).end(nil)
        arrives(end.first)
        XCTAssertEqual(end.all, [.done])
        XCTAssertEqual(found.map(\.state), Array(repeating: .dismissed, count: 5))
    }

    func testAnEndedActivityIsEndedAgain() {
        let ended = FakeActivity("a", slot: 0, state: .ended)
        let end = Calls([ended]).end([0])
        arrives(end.first)
        XCTAssertEqual(end.all, [.done])
        XCTAssertEqual(ended.endCalls, 1)
    }

    func testEndedAloneIsNotDone() {
        let activity = FakeActivity("a", slot: 0, end: .ended)
        let calls = Calls([activity])
        let end = calls.end([0])
        arrives(activity.endAsked)
        calls.system.advance(.milliseconds(4_900))
        XCTAssertEqual(end.all, [], "it can still be on the Lock Screen")
        calls.system.advance(.milliseconds(100))
        XCTAssertEqual(end.all, [.failed])
        activity.becomes(.dismissed)
        activity.reports(.dismissed)
        calls.system.advance(.seconds(10))
        XCTAssertEqual(end.all, [.failed], "answered once")
    }

    func testAStateReadLaterIsEnough() {
        let activity = FakeActivity("a", slot: 0, end: .hangs)
        let calls = Calls([activity])
        let end = calls.end([0])
        arrives(activity.endAsked)
        activity.becomes(.dismissed)
        XCTAssertEqual(end.all, [])
        calls.system.advance(.milliseconds(100))
        XCTAssertEqual(end.all, [.done], "no stream, and the call has not returned")
    }

    func testAChangeDuringALookIsLookedAt() {
        let activity = FakeActivity("a", slot: 0, end: .hangs)
        let calls = Calls([activity])
        let system = calls.system
        let end = calls.end([0])
        arrives(activity.endAsked)
        activity.duringTheNextRead {
            activity.becomes(.dismissed)
            system.advance(.milliseconds(100))
        }
        system.advance(.milliseconds(100))
        XCTAssertEqual(end.all, [.done])
    }

    func testAStateReportedIsEnough() {
        let activity = FakeActivity("a", slot: 0, end: .hangs)
        let calls = Calls([activity])
        let end = calls.end([0])
        arrives(activity.followed)
        activity.reports(.ended)
        XCTAssertEqual(end.all, [])
        activity.reports(.dismissed)
        XCTAssertEqual(end.all, [.done])
    }

    func testOneThatHangsHoldsUpNoOther() {
        let stuck = FakeActivity("a", slot: 0, end: .hangs)
        let others = (1...3).map { FakeActivity("\($0)", slot: $0) }
        let calls = Calls([stuck] + others)
        let end = calls.end(nil)
        for other in others { arrives(other.endAsked) }
        XCTAssertEqual(others.map(\.state), Array(repeating: .dismissed, count: 3))
        XCTAssertEqual(end.all, [])
        calls.system.advance(.seconds(5))
        XCTAssertEqual(end.all, [.failed])
    }

    func testAListThatHangsFailsTheEnd() {
        let calls = Calls()
        let show = calls.show("T")
        arrives(show.first)
        let hang = calls.system.hangTheList()
        let end = calls.end(nil)
        arrives(calls.system.started[0].endAsked)
        calls.system.advance(.milliseconds(4_900))
        XCTAssertEqual(end.all, [], "there may be more")
        calls.system.advance(.milliseconds(100))
        XCTAssertEqual(end.all, [.failed])
        hang.signal()
    }

    func testTwoEndsAtOnceAreBothAnswered() {
        let activity = FakeActivity("a", slot: 0, end: .hangs)
        let calls = Calls([activity])
        let (first, second) = (calls.end([0]), calls.end(nil))
        arrives(activity.endAsked)
        activity.becomes(.dismissed)
        calls.system.advance(.milliseconds(100))
        XCTAssertEqual([first.all, second.all], [[.done], [.done]])
        XCTAssertEqual(calls.system.releaseCounts, [1, 1])
    }

    func testOpenEndsHaveABound() {
        let activity = FakeActivity("a", slot: 0, end: .hangs)
        let calls = Calls([activity])
        for _ in 0..<LiveActivities.maxOpenEnds {
            let end = calls.end(nil)
            calls.system.advance(.seconds(5))
            XCTAssertEqual(end.all, [.failed])
        }
        XCTAssertEqual(calls.system.holdCount, LiveActivities.maxOpenEnds)
        XCTAssertEqual(calls.end(nil).all, [.failed])
        XCTAssertEqual(calls.system.holdCount, LiveActivities.maxOpenEnds, "nothing is asked")
    }

    func testAnEndThatIsOverGivesItsPlaceBack() {
        let calls = Calls()
        for _ in 0...LiveActivities.maxOpenEnds {
            let end = calls.end(nil)
            arrives(end.first)
            XCTAssertEqual(end.all, [.done])
            calls.system.advance(.milliseconds(100))
        }
    }

    // MARK: The background task

    func testTheBackgroundTaskOutlivesTheAnswer() {
        let activity = FakeActivity("a", slot: 0, end: .hangs)
        let calls = Calls([activity])
        let answers = Answers()
        let system = calls.system
        let atTheAnswer = OSAllocatedUnfairLock(initialState: [Int]())
        let answer = answers.answer { atTheAnswer.withLock { $0 = system.releaseCounts } }
        calls.activities.end([0], answer)
        XCTAssertEqual(system.releaseCounts, [0], "held when the call returns")
        arrives(activity.endAsked)
        activity.becomes(.dismissed)
        system.advance(.milliseconds(100))
        XCTAssertEqual(answers.all, [.done])
        XCTAssertEqual(atTheAnswer.withLock { $0 }, [0], "held when it is answered")
        XCTAssertEqual(system.releaseCounts, [1])
        system.advance(.seconds(10))
        XCTAssertEqual(system.releaseCounts, [1], "once")
    }

    func testAnExpiredBackgroundTaskFailsTheEnd() {
        let activity = FakeActivity("a", slot: 0, end: .hangs)
        let calls = Calls([activity])
        let end = calls.end([0])
        calls.system.expireBackgroundTasks()
        XCTAssertEqual(end.all, [.failed])
        XCTAssertEqual(calls.system.releaseCounts, [1])
        activity.becomes(.dismissed)
        calls.system.advance(.seconds(10))
        XCTAssertEqual(end.all, [.failed])
        XCTAssertEqual(calls.system.releaseCounts, [1])
    }

    func testAnExpiryWhileItIsAskedForEndsTheTask() {
        let calls = Calls([FakeActivity("a", slot: 0)])
        calls.system.expireAtOnce()
        let end = calls.end([0])
        XCTAssertEqual(end.all, [.failed])
        XCTAssertEqual(calls.system.releaseCounts, [1])
    }

    func testAHoldIsLetGoOnce() {
        for comesLate in [false, true] {
            let released = OSAllocatedUnfairLock(initialState: 0)
            let hold = LiveHold()
            if comesLate { hold.release() }
            hold.set { released.withLock { $0 += 1 } }
            hold.release()
            hold.release()
            XCTAssertEqual(released.withLock { $0 }, 1)
        }
    }

    // MARK: The answer

    func testAnAnswerIsGivenOnce() {
        let answers = Answers()
        let answer = answers.answer()
        answer.give(.done)
        answer.give(.failed)
        XCTAssertEqual(answers.all, [.done])
    }

    func testADroppedAnswerIsAFailure() {
        let answers = Answers()
        do { _ = answers.answer() }
        XCTAssertEqual(answers.all, [.failed])
    }
}
