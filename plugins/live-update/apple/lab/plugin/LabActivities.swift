import ActivityKit
import Foundation

/// ActivityKit read and called past the plugin, on the plugin's own activity type.
enum LabActivities {
  private typealias Live = Activity<FramebindLiveUpdateAttributesV1>

  /// ActivityKit marks no `Activity` as Sendable; the lab only reads it and calls `end` and `update`.
  private struct Held: @unchecked Sendable { let activity: Live }

  private static func name(_ activity: Live) -> String { String(activity.id.prefix(4)) }

  static func listed() -> String {
    let all = Live.activities
    return "\(all.count) " + all.map { "\(name($0)):\($0.activityState)" }.sorted().joined(separator: " ")
  }

  static func watch(seconds: Double) {
    Thread.detachNewThread {
      let start = Date()
      var before = ""
      var followed: Set<String> = []
      var reads = 0
      while Date().timeIntervalSince(start) < seconds {
        let all = Live.activities
        reads += 1
        let now = "\(all.count) " + all.map { "\(name($0)):\($0.activityState)" }.sorted().joined(separator: " ")
        if now != before { LabReport.shared.add("watch read \(reads) list \(now)") }
        before = now
        for activity in all where followed.insert(activity.id).inserted { follow(activity) }
        Thread.sleep(forTimeInterval: 0.02)
      }
      LabReport.shared.add("watch over, \(reads) reads, list \(before)")
    }
  }

  private static func follow(_ activity: Live) {
    let held = Held(activity: activity)
    Task.detached {
      for await state in held.activity.activityStateUpdates {
        LabReport.shared.add("stream \(name(held.activity)) \(state)")
      }
    }
  }

  static func request(slot: Int) {
    let state = FramebindLiveUpdateAttributesV1.ContentState(title: "Kiln title raw", text: "Kiln words raw")
    do {
      let activity = try Live.request(
        attributes: FramebindLiveUpdateAttributesV1(slot: slot, appName: "Kiln Lab"),
        content: ActivityContent(state: state, staleDate: nil), pushType: nil)
      LabReport.shared.add("raw_request \(name(activity)) \(activity.activityState)")
    } catch {
      LabReport.shared.add("raw_request error \(error)")
    }
  }

  /// The states are read, and nobody here follows their stream.
  static func end(isImmediate: Bool) {
    let all = Live.activities.map(Held.init)
    let start = Date()
    let since = { Int(Date().timeIntervalSince(start) * 1_000) }
    for held in all {
      Task.detached {
        await held.activity.end(nil, dismissalPolicy: isImmediate ? .immediate : .default)
        LabReport.shared.add("raw_end \(name(held.activity)) returned after_ms=\(since())")
      }
    }
    var before = all.map { _ in "" }
    while Date().timeIntervalSince(start) < 5 {
      for (place, held) in all.enumerated() {
        let state = "\(held.activity.activityState)"
        if state != before[place] {
          LabReport.shared.add("raw_end \(name(held.activity)) reads \(state) after_ms=\(since())")
        }
        before[place] = state
      }
      Thread.sleep(forTimeInterval: 0.01)
    }
    LabReport.shared.add("raw_end list \(listed())")
  }

  /// Makes the call on a queue that runs one thing at a time: what is queued behind it runs as soon
  /// as the call leaves the thread, by suspending or by returning.
  static func held(isUpdate: Bool) {
    guard #available(iOS 18.0, *), let activity = Live.activities.first else {
      return LabReport.shared.add("raw_held: nothing to call")
    }
    let queue = DispatchQueue(label: "dev.framebind.lab.held")
    let executor = LiveExecutor(queue)
    let held = Held(activity: activity)
    let over = DispatchSemaphore(value: 0)
    let what = isUpdate ? "update" : "end"
    Task.detached(executorPreference: executor) {
      let start = Date()
      let since = { Int(Date().timeIntervalSince(start) * 1_000_000) }
      queue.async { LabReport.shared.add("raw_held \(what) left its thread after_us=\(since())") }
      if isUpdate {
        var state = held.activity.content.state
        state.title = "Kiln title at \(start.timeIntervalSince1970)"
        await held.activity.update(ActivityContent(state: state, staleDate: nil))
        let isNew = held.activity.content.state.title == state.title
        LabReport.shared.add("raw_held update returned after_us=\(since()) content_is_new=\(isNew)")
        try? await Task.sleep(for: .milliseconds(100))
        let isNewLater = held.activity.content.state.title == state.title
        LabReport.shared.add("raw_held 100 ms later content_is_new=\(isNewLater)")
      } else {
        await held.activity.end(nil, dismissalPolicy: .immediate)
        LabReport.shared.add(
          "raw_held end returned after_us=\(since()) state=\(held.activity.activityState)")
      }
      over.signal()
    }
    if over.wait(timeout: .now() + 10) == .timedOut { LabReport.shared.add("raw_held \(what) hangs") }
  }
}
