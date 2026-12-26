import FramebindLiveActivity
import Foundation

extension FramebindLiveUpdateAttributesV1.ContentState {
    /// Copies every field of `content`, whose pointers live only until the C function returns. `now`
    /// is the time of the call, which the countdown counts from.
    init(copying content: FramebindLiveContent, appName: String, now: Date) {
        title = content.title.copied ?? ""
        text = content.text.copied
        chipText = content.chip_text.copied
        if content.lock_screen_is_public_form {
            lockScreenTitle = content.public_title.copied ?? appName
        }
        progress = LiveProgress(copying: content)
        if content.countdown_ms > 0 {
            countdownEnd = now.addingTimeInterval(TimeInterval(content.countdown_ms) / 1_000)
        }
    }
}

extension LiveProgress {
    fileprivate init?(copying content: FramebindLiveContent) {
        switch content.progress_kind {
        case FRAMEBIND_LIVE_PROGRESS_INDETERMINATE: self.init(kind: .indeterminate)
        case FRAMEBIND_LIVE_PROGRESS_DETERMINATE: self.init(kind: .determinate)
        case FRAMEBIND_LIVE_PROGRESS_JOURNEY:
            self.init(kind: .journey)
            segments = LiveMark.copies(of: content.segments, count: content.segment_count)
            points = LiveMark.copies(of: content.points, count: content.point_count)
        default: return nil
        }
        value = content.progress_value
        max = content.progress_max
    }
}

extension LiveMark {
    fileprivate static func copies(
        of marks: UnsafePointer<FramebindLiveMark>, count: Int
    ) -> [LiveMark] {
        UnsafeBufferPointer(start: marks, count: count)
            .map { LiveMark(at: $0.at, color: $0.color) }
    }
}

extension FramebindLiveText {
    fileprivate var copied: String? {
        guard let bytes else { return nil }
        return String(decoding: UnsafeBufferPointer(start: bytes, count: len), as: UTF8.self)
    }
}
