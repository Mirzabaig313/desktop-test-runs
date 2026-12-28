#if os(iOS)
import UIKit

/// A UTF-16 offset into the focused field's text.
final class FramebindTextPosition: UITextPosition {
    let offset: Int

    init(_ offset: Int) {
        self.offset = offset
        super.init()
    }
}

/// A range of UTF-16 offsets into the focused field's text, in order.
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

enum TextOffsets {
    /// Nil when the result is outside `0...length`.
    static func moved(_ offset: Int, by delta: Int, length: Int) -> Int? {
        let (sum, overflow) = offset.addingReportingOverflow(delta)
        guard !overflow, sum >= 0, sum <= length else { return nil }
        return sum
    }

    static func compare(_ first: Int, _ second: Int) -> ComparisonResult {
        first < second ? .orderedAscending : (first > second ? .orderedDescending : .orderedSame)
    }

    /// Left and up go back, right and down go forward.
    static func delta(_ offset: Int, direction: UITextLayoutDirection) -> Int {
        switch direction {
        case .left, .up: return -offset
        default: return offset
        }
    }
}
#endif
