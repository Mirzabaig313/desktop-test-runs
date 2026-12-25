#if os(iOS)
import UIKit

/// A place in the focused field: a UTF-16 offset into its text. `UITextPosition` is a UIKit class,
/// so this file is in `iOS/` and not in `Common/`.
final class FramebindTextPosition: UITextPosition {
    let offset: Int

    init(_ offset: Int) {
        self.offset = offset
        super.init()
    }
}

/// A range of the focused field, from `startOffset` to `endOffset` (UTF-16 offsets, in order).
final class FramebindTextRange: UITextRange {
    let startOffset: Int
    let endOffset: Int

    init(start: Int, end: Int) {
        startOffset = min(start, end)
        endOffset = max(start, end)
        super.init()
    }

    override var start: UITextPosition { FramebindTextPosition(startOffset) }
    override var end: UITextPosition { FramebindTextPosition(endOffset) }
    override var isEmpty: Bool { startOffset == endOffset }
}

/// The arithmetic of positions, on offsets alone.
enum TextOffsets {
    /// `offset` moved by `delta`, nil when the result is not inside `0...length`.
    static func moved(_ offset: Int, by delta: Int, length: Int) -> Int? {
        let (sum, overflow) = offset.addingReportingOverflow(delta)
        guard !overflow, sum >= 0, sum <= length else { return nil }
        return sum
    }

    static func compare(_ first: Int, _ second: Int) -> ComparisonResult {
        first < second ? .orderedAscending : (first > second ? .orderedDescending : .orderedSame)
    }

    /// `delta` for a move of `offset` units in a layout direction: left and up go back, right and
    /// down go forward (the framework has one line of text to the keyboard).
    static func delta(_ offset: Int, direction: UITextLayoutDirection) -> Int {
        switch direction {
        case .left, .up: return -offset
        default: return offset
        }
    }
}
#endif
