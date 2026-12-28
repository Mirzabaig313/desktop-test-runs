import ActivityKit
import FramebindLiveActivity
import UIKit

/// Steps separated by `;`, each `verb:argument:...`, on a thread of its own, one after the other.
/// The texts are made up. Every step's start and answer is a line of the report.
///
/// | Step | What it does |
/// | --- | --- |
/// | `show:<slot>:first\|later:<form>:<value>` | the plugin's show; `<form>` as in `LabForm` |
/// | `end:<slot>`, `end_all` | the plugin's ends |
/// | `wait` | until every call before it was answered |
/// | `sleep:<ms>` | |
/// | `stale:<ms>` | the stale time of the shows after it |
/// | `list` | what ActivityKit lists, with each state |
/// | `watch:<ms>` | from now on, beside the next steps: each change of that list and each state that ActivityKit reports |
/// | `burst:<count>` | shows and ends in turn, each answered before the next |
/// | `race:<count>` | a first show with `end_all` right behind it, `<count>` times |
/// | `end_all_in_background` | the plugin's `end_all` once the app has left the screen |
/// | `end_all_late` | the plugin's `end_all` with under a second of background time left |
/// | `keep:<script>` | leaves a script, with `\|` for `;`, to a start from the home screen |
/// | `raw_request:<slot>` | an activity past the plugin, in the plugin's own type |
/// | `raw_end:default\|immediate` | ends all past the plugin, and reads the states without their stream |
/// | `raw_held:update\|end` | how long that call holds its thread |
enum LabScript {
  nonisolated(unsafe) private static var staleMs: UInt32 = 3_600_000
  nonisolated(unsafe) private static var endsInBackground = false

  static func run(_ script: String, name: String) {
    Thread.detachNewThread {
      for step in script.split(separator: ";") {
        if step.hasPrefix("keep:") {
          LabKept.keep(step.dropFirst(5).replacingOccurrences(of: "|", with: ";"))
          continue
        }
        take(step.split(separator: ":").map(String.init))
      }
      LabReport.shared.add("script \(name) over")
    }
  }

  static func enteredBackground() {
    guard endsInBackground else { return }
    endsInBackground = false
    Thread.detachNewThread { LabCalls.endAll() }
  }

  private static func take(_ words: [String]) {
    let number = { (place: Int) in words.count > place ? Int(words[place]) ?? 0 : 0 }
    let word = words.count > 1 ? words[1] : ""
    switch words[0] {
    case "show" where words.count == 5:
      LabCalls.show(
        slot: number(1), isFirst: words[2] == "first", form: LabForm(rawValue: words[3])!,
        value: UInt32(number(4)), staleMs: staleMs)
    case "end": LabCalls.end(slot: number(1))
    case "end_all": LabCalls.endAll()
    case "wait": LabCalls.wait()
    case "sleep": Thread.sleep(forTimeInterval: Double(number(1)) / 1_000)
    case "stale": staleMs = UInt32(number(1))
    case "list": LabReport.shared.add("list \(LabActivities.listed())")
    case "watch": LabActivities.watch(seconds: Double(number(1)) / 1_000)
    case "burst": LabCalls.burst(number(1))
    case "race": LabCalls.race(number(1))
    case "end_all_in_background": endsInBackground = true
    case "end_all_late": endAllLate()
    case "raw_request": LabActivities.request(slot: number(1))
    case "raw_end": LabActivities.end(isImmediate: word == "immediate")
    case "raw_held": LabActivities.held(isUpdate: word == "update")
    default: LabReport.shared.add("unknown step \(words)")
    }
  }

  private static func endAllLate() {
    var left = Double.infinity
    var turn = 0
    while left > 1 {
      if turn % 100 == 0 { LabReport.shared.add("background time left \(left)") }
      turn += 1
      Thread.sleep(forTimeInterval: 0.05)
      left = DispatchQueue.main.sync { UIApplication.shared.backgroundTimeRemaining }
    }
    LabReport.shared.add(String(format: "background time left %.2f", left))
    LabCalls.endAll()
  }
}

/// What a show carries: what the plugin's Rust half hands over for each lock screen choice
/// (`ActivityContent::of` in src/activity.rs).
enum LabForm: String {
  /// The title and the progress.
  case hidden
  /// Everything, and a public title for the Lock Screen.
  case publicTitle
  /// Everything, and the app's name for the Lock Screen.
  case publicName
  /// Everything.
  case shown
  /// The title, the text and a countdown.
  case countdown
  /// The title, the text and a journey's bar.
  case journey
}

/// The plugin's C functions, called as Rust calls them.
enum LabCalls {
  private static let lock = NSCondition()
  nonisolated(unsafe) private static var open: [UInt64: (name: String, since: Date)] = [:]
  nonisolated(unsafe) private static var last: UInt64 = 0
  nonisolated(unsafe) private static var answers: [Int32: Int] = [:]
  nonisolated(unsafe) private static var isQuiet = false

  private static func begin(_ name: String) -> UInt64 {
    lock.withLock {
      last += 1
      open[last] = (name, Date())
      if !isQuiet { LabReport.shared.add("\(name) called") }
      return last
    }
  }

  /// 0 failed, 1 done, 2 removed.
  private static let completion: @Sendable @convention(c) (UInt64, Int32) -> Void = { call, answer in
    lock.withLock {
      guard let (name, since) = open.removeValue(forKey: call) else {
        return LabReport.shared.add("a second answer")
      }
      answers[answer, default: 0] += 1
      if !isQuiet || answer == 0 {
        LabReport.shared.add(
          "\(name) answer=\(answer) after_ms=\(Int(Date().timeIntervalSince(since) * 1_000))")
      }
      lock.broadcast()
    }
  }

  static func wait() {
    lock.lock()
    defer { lock.unlock() }
    let limit = Date().addingTimeInterval(15)
    while !open.isEmpty {
      guard lock.wait(until: limit) else {
        return LabReport.shared.add("no answer: \(open.values.map(\.name))")
      }
    }
  }

  static func end(slot: Int) { framebind_live_activity_end_slot(UInt32(slot), true, begin("end \(slot)"), completion) }

  static func endAll() { framebind_live_activity_end_every(true, begin("end_all"), completion) }

  static func show(slot: Int, isFirst: Bool, form: LabForm, value: UInt32, staleMs: UInt32) {
    let isHidden = form == .hidden
    let hasChip = [.shown, .publicTitle, .publicName].contains(form)
    let marks = [FramebindLiveMark(at: 25, color: 0x1E88_E5FF), .init(at: 75, color: 0x43A0_47FF)]
    let call = begin("show \(slot) \(isFirst ? "first" : "later") \(form) \(value)")
    text("Kiln title \(slot)") { title in
      text(isHidden ? nil : "Kiln words \(slot)") { words in
        text(hasChip ? "Kchip \(value)" : nil) { chip in
          text(form == .publicTitle ? "Kiln public \(slot)" : nil) { publicTitle in
            marks.withUnsafeBufferPointer { marks in
              var content = FramebindLiveContent(
                title: title, text: words, chip_text: chip, public_title: publicTitle,
                segments: marks.baseAddress!, segment_count: form == .journey ? 2 : 0,
                points: marks.baseAddress!, point_count: form == .journey ? 1 : 0,
                progress_kind: FRAMEBIND_LIVE_PROGRESS_DETERMINATE, progress_value: value,
                progress_max: 100, countdown_ms: 0, stale_after_ms: staleMs,
                lock_screen_is_public_form: form == .publicTitle || form == .publicName)
              if form == .journey { content.progress_kind = FRAMEBIND_LIVE_PROGRESS_JOURNEY }
              if form == .countdown {
                content.progress_kind = FRAMEBIND_LIVE_PROGRESS_NONE
                (content.progress_value, content.progress_max) = (0, 0)
                content.countdown_ms = 8_400_000
              }
              framebind_live_activity_show(UInt32(slot), isFirst, &content, call, completion)
            }
          }
        }
      }
    }
  }

  private static func text(_ words: String?, _ use: (FramebindLiveText) -> Void) {
    guard let words else { return use(FramebindLiveText(bytes: nil, len: 0)) }
    var bytes = Array(words.utf8)
    bytes.withUnsafeMutableBufferPointer { place in
      use(FramebindLiveText(bytes: UnsafePointer(place.baseAddress), len: place.count))
      // As the Rust half does once the function has returned.
      for index in place.indices { place[index] = 0 }
    }
  }

  static func burst(_ count: Int) {
    quietly("burst") {
      for turn in 0..<count {
        show(slot: turn % 4, isFirst: true, form: .shown, value: UInt32(turn), staleMs: 3_600_000)
        wait()
        end(slot: turn % 4)
        wait()
      }
    }
  }

  static func race(_ count: Int) {
    quietly("race") {
      for turn in 0..<count {
        show(slot: 0, isFirst: true, form: .shown, value: UInt32(turn), staleMs: 3_600_000)
        // From none to 45 ms, so that an end comes before, in and after the request.
        Thread.sleep(forTimeInterval: Double(turn) * 0.005)
        endAll()
        wait()
      }
    }
  }

  private static func quietly(_ name: String, _ work: () -> Void) {
    lock.withLock { (isQuiet, answers) = (true, [:]) }
    let start = Date()
    work()
    let given = lock.withLock {
      isQuiet = false
      return answers.sorted { $0.key < $1.key }.map { "\($0.key):\($0.value)" }
    }
    LabReport.shared.add(
      "\(name) answers \(given) after_ms=\(Int(Date().timeIntervalSince(start) * 1_000))")
  }
}
