#if os(iOS)
import FramebindHostFFI
import Foundation
import UIKit

/// Gives each touch that is down the lowest free number. The host takes 32 touches, and a 33rd is
/// not sent.
struct TouchIds {
    static let count = 32

    private var held: [ObjectIdentifier: Int32] = [:]

    var isEmpty: Bool { held.isEmpty }

    mutating func assign(to touch: UITouch) -> Int32? {
        let key = ObjectIdentifier(touch)
        if let id = held[key] { return id }
        let taken = Set(held.values)
        guard let id = (0..<Int32(Self.count)).first(where: { !taken.contains($0) }) else { return nil }
        held[key] = id
        return id
    }

    func id(of touch: UITouch) -> Int32? { held[ObjectIdentifier(touch)] }

    mutating func release(_ touch: UITouch) { held[ObjectIdentifier(touch)] = nil }

    mutating func releaseAll() { held.removeAll() }
}

extension HostView {
    /// The first touch of a gesture is marked as such.
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        var first = touchIds.isEmpty
        for touch in touches {
            guard let id = touchIds.assign(to: touch) else { continue }
            send(touch, phase: Int32(FRAMEBIND_TOUCH_BEGAN), id: id, first: first)
            first = false
        }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            guard let id = touchIds.id(of: touch) else { continue }
            // The last coalesced touch is the current one, so the touch itself is not sent again.
            for sample in event?.coalescedTouches(for: touch) ?? [touch] {
                send(sample, phase: Int32(FRAMEBIND_TOUCH_MOVED), id: id, first: false)
            }
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            guard let id = touchIds.id(of: touch) else { continue }
            send(touch, phase: Int32(FRAMEBIND_TOUCH_ENDED), id: id, first: false)
            touchIds.release(touch)
        }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        cancelAllTouches(at: touches.first?.timestamp ?? ProcessInfo.processInfo.systemUptime)
    }

    /// The system took the touches, or the scene stopped being active.
    func cancelAllTouches(at seconds: TimeInterval) {
        touchIds.releaseAll()
        onCancelTouches?(Self.nanoseconds(ofSeconds: seconds) ?? 0)
    }

    private func send(_ touch: UITouch, phase: Int32, id: Int32, first: Bool) {
        let nanoseconds = Self.nanoseconds(ofSeconds: touch.timestamp) ?? 0
        let point = touch.location(in: self)
        let scale = pixelsPerPoint
        onTouch?(
            TouchSample(
                phase: phase, id: id, kind: Self.kind(of: touch),
                xPixels: Float(point.x * scale), yPixels: Float(point.y * scale),
                timeNanoseconds: nanoseconds, first: first))
    }

    private static func kind(of touch: UITouch) -> Int32 {
        switch touch.type {
        case .pencil: Int32(FRAMEBIND_POINTER_PEN)
        case .indirectPointer: Int32(FRAMEBIND_POINTER_MOUSE)
        default: Int32(FRAMEBIND_POINTER_TOUCH)
        }
    }

    /// Nil for a time the host does not take. A touch is then sent with 0, which the host reads as
    /// no time.
    static func nanoseconds(ofSeconds seconds: TimeInterval) -> Int64? {
        let value = seconds * 1_000_000_000
        guard value.isFinite, value >= 0, value < Double(Int64.max) else { return nil }
        return Int64(value)
    }
}
#endif
