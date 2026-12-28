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

    // MARK: What the list says

    func testTheFirstEmptyListIsReadAgain() {
        let leftover = FakeActivity("a", slot: 1)
        let calls = Calls([leftover], isFresh: true)
        calls.system.failReads(1)
        let end = calls.end(nil)
        XCTAssertEqual(end.all, [], "the list may not be ready")
        calls.system.advance(.milliseconds(100))
        arrives(leftover.endAsked, end.first)
        XCTAssertEqual(end.all, [.done])
        XCTAssertEqual(leftover.state, .dismissed)
    }

    func testAListThatStaysEmptyIsBelieved() {
        let calls = Calls(isFresh: true)
        let end = calls.end(nil)
        calls.system.advance(.milliseconds(900))
        XCTAssertEqual(end.all, [])
        calls.system.advance(.milliseconds(300))
        XCTAssertEqual(end.all, [.done])
        XCTAssertEqual(calls.end([2]).all, [.done], "once in a run")
    }

    func testAnEmptyListDoesNotHideOneThatWasListed() {
        let leftover = FakeActivity("a", slot: 0, end: .ended)
        let calls = Calls([leftover])
        let first = calls.end(nil)
        calls.system.advance(.seconds(5))
        XCTAssertEqual(first.all, [.failed])
        calls.system.failReads(.max)
        let second = calls.end([0])
        calls.system.advance(.seconds(5))
        XCTAssertEqual(second.all, [.failed], "it is still on screen")
        leftover.becomes(.dismissed)
        let third = calls.end(nil)
        calls.system.advance(.milliseconds(100))
        XCTAssertEqual(third.all, [.done])
    }

    func testAnActivityListedTooLateIsEndedStill() {
        let leftover = FakeActivity("a", slot: 0)
        let calls = Calls([leftover])
        let hang = calls.system.hangTheList()
        let end = calls.end([0])
        calls.system.advance(.seconds(5))
        XCTAssertEqual(end.all, [.failed])
        XCTAssertEqual(leftover.endCalls, 0)
        hang.signal()
        arrives(leftover.endAsked)
        XCTAssertEqual(leftover.state, .dismissed)
        XCTAssertEqual(end.all, [.failed])
    }

    func testALateListDoesNotEndANewLiveUpdate() {
        let calls = Calls()
        let hang = calls.system.hangTheList()
        let end = calls.end([0])
        calls.system.advance(.seconds(5))
        XCTAssertEqual(end.all, [.failed])
        calls.system.stopHanging()
        arrives(calls.show("new").first)
        hang.signal()
        eventually { calls.system.openThreads == 0 }
        XCTAssertEqual(calls.system.onScreen, ["new"])
        XCTAssertEqual(calls.system.started[0].endCalls, 0)
    }

    func testAStateReadThatHangsHoldsUpNoOther() {
        let (stuck, other) = (FakeActivity("a", slot: 0), FakeActivity("b", slot: 1))
        let calls = Calls([stuck, other])
        let hang = DispatchSemaphore(value: 0)
        stuck.duringTheNextRead { hang.wait() }
        calls.system.useThreads()
        _ = calls.end(nil)
        arrives(stuck.endAsked, other.endAsked)
        hang.signal()
        eventually { calls.system.openThreads == 0 }
    }

    func testHangingListsHaveABound() {
        let calls = Calls()
        let before = calls.system.listCount
        let hang = calls.system.hangTheList()
        for _ in 0..<(LiveActivities.maxOpenLists + 3) {
            let end = calls.end(nil)
            calls.system.advance(.seconds(5))
            XCTAssertEqual(end.all, [.failed])
        }
        eventually { calls.system.listCount - before == LiveActivities.maxOpenLists }
        XCTAssertEqual(calls.system.openThreads, LiveActivities.maxOpenLists)
        calls.system.stopHanging()
        for _ in 0..<LiveActivities.maxOpenLists { hang.signal() }
        eventually { calls.system.openThreads == 0 }
        XCTAssertEqual(calls.end(nil).all, [.done], "each gives its place back")
    }

    // MARK: Calls that block

    func testAStuckEndTakesOneThreadHoweverOftenItIsAsked() {
        let hang = DispatchSemaphore(value: 0)
        let stuck = FakeActivity("a", slot: 0, end: .blocks(hang))
        let other = FakeActivity("b", slot: 1)
        let calls = Calls([stuck, other])
        let cores = ProcessInfo.processInfo.activeProcessorCount
        for _ in 0..<(cores + 2) {
            let end = calls.end([0])
            calls.system.advance(.seconds(5))
            XCTAssertEqual(end.all, [.failed])
        }
        arrives(stuck.endAsked)
        XCTAssertEqual(stuck.endCalls, 1)
        let end = calls.end([1])
        arrives(other.endAsked, end.first)
        XCTAssertEqual(end.all, [.done])
        for _ in 0...(cores + 2) { hang.signal() }
    }

    func testAnEndAskedDuringACallIsAskedAfterIt() {
        let hang = DispatchSemaphore(value: 0)
        let activity = FakeActivity("a", slot: 0, end: .blocks(hang))
        let calls = Calls([activity])
        _ = calls.end([0])
        arrives(activity.endAsked)
        _ = calls.end([0])
        XCTAssertEqual(activity.endCalls, 1)
        hang.signal()
        eventually { activity.endCalls == 2 }
        hang.signal()
    }

    func testStuckEndsPastTheBoundWaitForAPlace() {
        let hang = DispatchSemaphore(value: 0)
        let stuck = (0...2).map { FakeActivity("\($0)", slot: $0, end: .blocks(hang)) }
        let calls = Calls(stuck, maxBlockedCalls: 2)
        let asked = { stuck.map(\.endCalls).reduce(0, +) }
        let end = calls.end(nil)
        eventually { asked() == 2 }
        calls.system.advance(.seconds(5))
        XCTAssertEqual(end.all, [.failed])
        XCTAssertEqual(asked(), 2)
        hang.signal()
        eventually { asked() == 3 }
        XCTAssertEqual(stuck.map(\.endCalls), [1, 1, 1], "asked after the answer")
        for _ in 0...2 { hang.signal() }
    }

    func testTheExecutorLeavesSwiftsOwnThreadsFree() throws {
        guard #available(macOS 15.0, *) else { throw XCTSkip("macOS 15") }
        let hang = DispatchSemaphore(value: 0)
        let executor = LiveExecutor(DispatchQueue(label: "test", attributes: .concurrent))
        let blocked = XCTestExpectation(description: "all blocked")
        blocked.expectedFulfillmentCount = ProcessInfo.processInfo.activeProcessorCount + 2
        for _ in 0..<blocked.expectedFulfillmentCount {
            Task.detached(executorPreference: executor) {
                await blockLikeActivityKit(on: hang) { blocked.fulfill() }
            }
        }
        arrives(blocked)
        let ran = XCTestExpectation(description: "a task of the app's")
        Task.detached { ran.fulfill() }
        arrives(ran)
        for _ in 0..<blocked.expectedFulfillmentCount { hang.signal() }
    }

    func testManyEndsInOneRunAreAllDone() {
        for round in 0..<40 {
            let calls = Calls([FakeActivity("\(round)", slot: 0)])
            for _ in 0..<40 {
                let end = calls.end(nil)
                arrives(end.first)
                XCTAssertEqual(end.all, [.done])
            }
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
        calls.activities.end([0], holdsApp: true, answer)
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
        XCTAssertEqual(end.all, [.outOfTime])
        XCTAssertEqual(calls.system.releaseCounts, [1])
        activity.becomes(.dismissed)
        calls.system.advance(.seconds(10))
        XCTAssertEqual(end.all, [.outOfTime])
        XCTAssertEqual(calls.system.releaseCounts, [1])
    }

    func testAnExpiryWhileItIsAskedForEndsTheTask() {
        let activity = FakeActivity("a", slot: 0, end: .hangs)
        let calls = Calls([activity])
        calls.system.expireAtOnce()
        let end = calls.end([0])
        XCTAssertEqual(end.all, [.outOfTime])
        XCTAssertEqual(calls.system.releaseCounts, [1])
        arrives(activity.endAsked)
        XCTAssertEqual(activity.endCalls, 1, "the app is suspended next")
    }

    func testAnEndThatMayNotHoldTheAppAsksForNoTask() {
        let activity = FakeActivity("a", slot: 0)
        let calls = Calls([activity])
        let end = calls.end([0], holdsApp: false)
        arrives(end.first)
        XCTAssertEqual(end.all, [.done])
        XCTAssertEqual(calls.system.holdCount, 0)
    }

    /// An end that came during a show has the late activity end by itself, a moment later.
    func testAnExpiryStopsTheTaskOfALateActivityToo() {
        let calls = Calls()
        calls.system.expireAtOnce()
        let (activities, ended) = (calls.activities, Answers())
        calls.system.beforeRequest {
            activities.end([0], holdsApp: true, ended.answer())
        }
        arrives(calls.show("T").first)
        XCTAssertEqual(calls.system.holdCount, 1, "the end's own")
    }

    /// Rust sent the end before it heard of the expiry.
    func testAnEndRightAfterAnExpiryAsksForNoTask() {
        let calls = Calls([FakeActivity("a", slot: 0, end: .hangs)])
        _ = calls.end([0])
        calls.system.expireBackgroundTasks()
        _ = calls.end([0], holdsApp: true)
        XCTAssertEqual(calls.system.holdCount, 1)
        calls.system.advance(.seconds(10))
        _ = calls.end([0], holdsApp: true)
        XCTAssertEqual(calls.system.holdCount, 2)
    }

    /// The app's own task ran out, and nobody told of it.
    func testNoTaskIsKeptWhenTheAppsTimeIsAlmostOver() {
        for (seconds, released) in [(4.0, 1), (9.9, 1), (10.0, 0)] {
            let calls = Calls([FakeActivity("a", slot: 0, end: .hangs)])
            calls.system.setTimeRemaining(seconds)
            _ = calls.end([0])
            XCTAssertEqual(calls.system.releaseCounts, [released], "\(seconds)")
        }
    }

    /// The end before it was long ago, when a task could still begin.
    func testALateActivityKeepsNoTaskWhenTheAppsTimeIsAlmostOver() {
        let calls = Calls()
        let (activities, system, ended) = (calls.activities, calls.system, Answers())
        system.beforeRequest {
            activities.end([0], holdsApp: true, ended.answer())
            system.setTimeRemaining(4)
        }
        arrives(calls.show("T").first)
        XCTAssertEqual(system.releaseCounts.last, 1)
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

/// An async function bound to no actor that blocks its thread, as ActivityKit's `end` does.
private func blockLikeActivityKit(on hang: DispatchSemaphore, _ begun: () -> Void) async {
    begun()
    wait(for: hang)
}

private func wait(for hang: DispatchSemaphore) { hang.wait() }
