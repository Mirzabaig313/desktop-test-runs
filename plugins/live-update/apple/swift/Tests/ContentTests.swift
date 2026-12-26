import FramebindLiveActivity
import Foundation
import XCTest

@testable import LiveActivityParts

private let now = Date(timeIntervalSinceReferenceDate: 800_000_000)

/// A content of the header's, with pointers into memory that is written over once `use` returns.
private func withContent<Value>(
    texts: [String?] = ["Title", "Text", "Chip", nil], segments: [FramebindLiveMark] = [],
    points: [FramebindLiveMark] = [], change: (inout FramebindLiveContent) -> Void = { _ in },
    _ use: (FramebindLiveContent) -> Value
) -> Value {
    var buffers: [UnsafeMutableBufferPointer<UInt8>] = []
    let borrowed = texts.map { text -> FramebindLiveText in
        guard let text else { return FramebindLiveText(bytes: nil, len: 0) }
        // An empty text has a pointer that must not be read: one past a byte of its own.
        let buffer = UnsafeMutableBufferPointer<UInt8>.allocate(capacity: text.utf8.count + 1)
        _ = buffer.initialize(from: Array(text.utf8) + [0xFF])
        buffers.append(buffer)
        return FramebindLiveText(bytes: UnsafePointer(buffer.baseAddress), len: text.utf8.count)
    }
    defer {
        for buffer in buffers {
            buffer.update(repeating: 0)
            buffer.deallocate()
        }
    }
    return segments.withUnsafeBufferPointer { segments in
        points.withUnsafeBufferPointer { points in
            let none = UnsafePointer<FramebindLiveMark>(bitPattern: 8)!
            var content = FramebindLiveContent(
                title: borrowed[0], text: borrowed[1], chip_text: borrowed[2],
                public_title: borrowed[3], segments: segments.baseAddress ?? none,
                segment_count: segments.count, points: points.baseAddress ?? none,
                point_count: points.count, progress_kind: FRAMEBIND_LIVE_PROGRESS_NONE,
                progress_value: 0, progress_max: 0, countdown_ms: 0, stale_after_ms: 60_000,
                lock_screen_is_public_form: false)
            change(&content)
            return use(content)
        }
    }
}

private func copied(_ content: FramebindLiveContent) -> FramebindLiveUpdateAttributesV1.ContentState {
    FramebindLiveUpdateAttributesV1.ContentState(copying: content, appName: "Vault", now: now)
}

/// What the C content becomes, and how much of it ActivityKit takes.
final class ContentTests: XCTestCase {
    func testEveryFieldIsCopied() {
        let marks = [FramebindLiveMark(at: 3, color: 0xFF00_00FF), FramebindLiveMark(at: 7, color: 1)]
        let state = withContent(
            texts: ["Tïtle", "", "Chip", nil], segments: marks,
            points: [FramebindLiveMark(at: 5, color: 2)],
            change: {
                $0.progress_kind = FRAMEBIND_LIVE_PROGRESS_JOURNEY
                $0.progress_value = 4
                $0.progress_max = 10
                $0.countdown_ms = 90_500
            }, copied)
        let journey = LiveProgress(
            kind: .journey, value: 4, max: 10,
            segments: [LiveMark(at: 3, color: 0xFF00_00FF), LiveMark(at: 7, color: 1)],
            points: [LiveMark(at: 5, color: 2)])
        XCTAssertEqual(
            state,
            FramebindLiveUpdateAttributesV1.ContentState(
                title: "Tïtle", text: "", chipText: "Chip", lockScreenTitle: nil,
                progress: journey, countdownEnd: now.addingTimeInterval(90.5)))
    }

    func testNoTextIsNotAnEmptyOne() {
        let state = withContent(texts: ["T", nil, nil, nil], copied)
        XCTAssertNil(state.text)
        XCTAssertNil(state.chipText)
        XCTAssertNil(state.countdownEnd)
    }

    func testThePublicFormHasItsTitleOrTheAppsName() {
        let publicForm = { (content: inout FramebindLiveContent) in
            content.lock_screen_is_public_form = true
        }
        XCTAssertNil(withContent(copied).lockScreenTitle)
        XCTAssertEqual(withContent(change: publicForm, copied).lockScreenTitle, "Vault")
        let titled = withContent(texts: ["T", nil, nil, "Public"], change: publicForm, copied)
        XCTAssertEqual(titled.lockScreenTitle, "Public")
    }

    func testAnUnknownKindIsNoProgress() {
        for (kind, expected) in [
            (FRAMEBIND_LIVE_PROGRESS_NONE, nil), (FRAMEBIND_LIVE_PROGRESS_INDETERMINATE, .indeterminate),
            (FRAMEBIND_LIVE_PROGRESS_DETERMINATE, .determinate),
            (FRAMEBIND_LIVE_PROGRESS_JOURNEY, .journey), (4, nil), (-1, nil), (.max, nil),
        ] as [(Int32, LiveProgress.Kind?)] {
            let state = withContent(change: { $0.progress_kind = kind }, copied)
            XCTAssertEqual(state.progress?.kind, expected, "kind \(kind)")
        }
    }

    /// The channel's limits: 96, 192, 28 and 96 bytes of text, 10 segments and 4 points. A control
    /// character is the longest in JSON, six bytes for one.
    func testTheLargestContentFits() throws {
        let mark = FramebindLiveMark(at: 2_147_483_647, color: .max)
        for character in ["a", "\"", "\u{1}", "\u{1F512}"] {
            let texts = [96, 192, 28, 96].map {
                String(repeating: character, count: $0 / character.utf8.count)
            }
            let state = withContent(
                texts: texts, segments: Array(repeating: mark, count: 10),
                points: Array(repeating: mark, count: 4),
                change: {
                    $0.progress_kind = FRAMEBIND_LIVE_PROGRESS_JOURNEY
                    $0.progress_value = 2_147_483_647
                    $0.progress_max = 2_147_483_647
                    $0.countdown_ms = 86_400_000
                    $0.lock_screen_is_public_form = true
                }, copied)
            let attributes = FramebindLiveUpdateAttributesV1(slot: 3, appName: String(repeating: "n", count: 64))
            XCTAssertTrue(attributes.fits(state))
            let encoded = try JSONEncoder().encode(state)
            let decoded = try JSONDecoder().decode(FramebindLiveUpdateAttributesV1.ContentState.self, from: encoded)
            XCTAssertEqual(decoded, state)
        }
    }

    func testTheLimitCountsBothParts() throws {
        let attributes = FramebindLiveUpdateAttributesV1(slot: 0, appName: "")
        var state = FramebindLiveUpdateAttributesV1.ContentState(title: "")
        let used = try JSONEncoder().encode(attributes).count + JSONEncoder().encode(state).count
        state.title = String(repeating: "a", count: 4_096 - used)
        XCTAssertTrue(attributes.fits(state))
        state.title += "a"
        XCTAssertFalse(attributes.fits(state))
    }

    /// What an activity of the first release holds. If this fails, an app update cannot end what the
    /// version before it left on screen: undo the change, do not correct the test.
    func testAnEarlierReleasesActivityIsStillRead() throws {
        XCTAssertEqual(
            String(describing: FramebindLiveUpdateAttributesV1.self),
            "FramebindLiveUpdateAttributesV1")
        let decoder = JSONDecoder()
        let attributes = Data(#"{"appName":"Vault","slot":3}"#.utf8)
        XCTAssertEqual(
            try decoder.decode(FramebindLiveUpdateAttributesV1.self, from: attributes),
            FramebindLiveUpdateAttributesV1(slot: 3, appName: "Vault"))
        typealias State = FramebindLiveUpdateAttributesV1.ContentState
        let least = try decoder.decode(State.self, from: Data(#"{"title":"T"}"#.utf8))
        XCTAssertEqual(least, State(title: "T"))
        let whole = #"""
            {"title":"T","text":"X","chipText":"C","lockScreenTitle":"P","countdownEnd":60,
            "progress":{"kind":2,"value":4,"max":10,"segments":[{"at":3,"color":1}],
            "points":[{"at":5,"color":2}]}}
            """#
        let progress = LiveProgress(
            kind: .journey, value: 4, max: 10, segments: [LiveMark(at: 3, color: 1)],
            points: [LiveMark(at: 5, color: 2)])
        XCTAssertEqual(
            try decoder.decode(State.self, from: Data(whole.utf8)),
            State(
                title: "T", text: "X", chipText: "C", lockScreenTitle: "P", progress: progress,
                countdownEnd: Date(timeIntervalSinceReferenceDate: 60)))
    }

    func testADescriptionHasNoText() {
        let state = FramebindLiveUpdateAttributesV1.ContentState(
            title: "secret", text: "secret", chipText: "secret", lockScreenTitle: "secret")
        var dumped = ""
        dump(state, to: &dumped)
        for text in ["\(state)", String(reflecting: state), dumped] {
            XCTAssertFalse(text.contains("secret"), "a text in a description")
            XCTAssertTrue(text.contains("titleBytes: 6"))
        }
    }
}
