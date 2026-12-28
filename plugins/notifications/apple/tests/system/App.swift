// An app for the Mac and for an iPhone simulator that calls the notifications half (`lib.rs`) and
// checks what the system's own lists have after each step. `run.sh` starts it with one word, the case,
// and reads the file it writes. Its permission is the quiet one, which needs nobody.
import UserNotifications

#if os(iOS)
import AVFoundation
import ActivityKit
import UIKit
#else
import AppKit
#endif

@_silgen_name("notes_start") func notesStart()
@_silgen_name("notes_show")
func notesShow(_ id: UInt32, _ title: UnsafePointer<CChar>, _ silent: Bool, _ hidden: Bool) -> Int32
@_silgen_name("notes_post") func notesPost(_ id: UInt32, _ title: UnsafePointer<CChar>)
@_silgen_name("notes_schedule")
func notesSchedule(_ id: UInt32, _ title: UnsafePointer<CChar>, _ afterMs: UInt32) -> Int32
@_silgen_name("notes_remove") func notesRemove(_ id: UInt32) -> Int32
@_silgen_name("notes_clear") func notesClear() -> Int32
@_silgen_name("notes_begin_clear") func notesBeginClear()
@_silgen_name("notes_tells_taps") func notesTellsTaps() -> Bool
@_silgen_name("notes_close") func notesClose()
@_silgen_name("live_show") func liveShow(_ id: UInt32, _ title: UnsafePointer<CChar>) -> Int32
@_silgen_name("live_end_all") func liveEndAll() -> Int32
@_silgen_name("live_close") func liveClose()
@_silgen_name("live_begin_close") func liveBeginClose()
@_silgen_name("live_access") func liveAccess() -> Int32

let center = UNUserNotificationCenter.current()

/// The lines that `run.sh` reads.
final class Report: @unchecked Sendable {
    #if os(iOS)
    private let file = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("report.txt")
    #else
    private let file = Bundle.main.bundleURL.deletingLastPathComponent()
        .appendingPathComponent("report.txt")
    #endif
    private var failed = 0

    init() { try? Data().write(to: file) }

    func say(_ line: String) {
        guard let handle = try? FileHandle(forWritingTo: file) else { return }
        handle.seekToEndOfFile()
        handle.write((line + "\n").data(using: .utf8)!)
        try? handle.close()
    }

    func check(_ what: String, _ isRight: Bool, _ detail: String = "") {
        failed += isRight ? 0 : 1
        say("\(isRight ? "ok   " : "WRONG") \(what)\(isRight ? "" : ": \(detail)")")
    }

    func end() { say("DONE \(failed == 0 ? "passed" : "FAILED")") }
}

/// Waits for `work`, whose answer the system gives on a queue of its own.
private func wait<T>(_ work: (@escaping (T) -> Void) -> Void) -> T {
    let done = DispatchSemaphore(value: 0)
    var result: T?
    work { result = $0; done.signal() }
    done.wait()
    return result!
}

/// What is on screen, by name: the titles, and the text where there is one.
private func shown() -> [String: String] {
    let listed = wait(center.getDeliveredNotifications)
    return Dictionary(listed.map { ($0.request.identifier, said($0.request.content)) }) { $0 + "+" + $1 }
}

private func pending() -> [String] {
    wait(center.getPendingNotificationRequests).map(\.identifier).sorted()
}

private func said(_ content: UNNotificationContent) -> String {
    content.body.isEmpty ? content.title : "\(content.title): \(content.body)"
}

private func name(_ id: UInt32) -> String { "dev.framebind.notifications.\(id)" }
private func sleep(ms: Int) { usleep(useconds_t(max(ms, 0)) * 1_000) }

final class Cases: @unchecked Sendable {
    let report = Report()
    /// How many times the show at the due time is tried at each distance.
    private let tries = words.contains("--short") ? 8 : 20

    func run(_ word: String) {
        report.say("case \(word)")
        // The second half of a pair looks at what the first one left.
        if !["--clean", "--sweep", "--live-clean", "--live-sweep"].contains(word) {
            center.removeAllPendingNotificationRequests()
            center.removeAllDeliveredNotifications()
            sleep(ms: 1_500)
        }
        switch word {
        case "--calls": calls()
        case "--due": showsAtTheDueTime()
        case "--both": bothPlugins()
        case "--delegate": ownDelegate()
        case "--leave": return leave()
        case "--clean": clean()
        case "--quit": return quit()
        case "--sweep": nothingIsLeft("after the quit")
        case "--live": liveCalls()
        case "--live-leave": return liveLeave()
        case "--live-clean": liveClean()
        case "--live-quit": return liveQuit()
        case "--live-sweep": liveSweep()
        #if os(iOS)
        case "--lock": clearsAsItLeaves()
        case "--time": timeLeft()
        case "--activity": activity()
        case "--expiry": expiries { notesPost(1, "Must not stay"); _ = notesClear() }
        case "--expiry-stops":
            expiries(stops: true) { notesPost(1, "Must not stay"); _ = notesClear() }
        case "--expiry-own": expiries(stops: true) { Cases.ownTask() }
        case "--activity-expiry": expiries { _ = liveEndAll() }
        #endif
        default: report.check("a known case", false, word)
        }
        report.end()
        notesClose()
        exit(0)
    }

    /// Makes a step again that the half said failed, as an app would: a busy simulator can take longer
    /// to answer than the half waits.
    fileprivate func insist(_ what: String, _ step: () -> Int32) {
        var tries = 1
        while step() != 0 && tries < 6 { tries += 1; sleep(ms: 1_500) }
        report.check(what, tries < 6)
        if tries > 1 { report.say("       at try \(tries)") }
    }

    fileprivate func nothingIsLeft(_ when: String) {
        let (shown, pending) = (shown(), pending())
        report.check("nothing is left \(when)", shown.isEmpty && pending.isEmpty, "\(shown) \(pending)")
    }

    private func calls() {
        report.check("cleared", notesClear() == 0)
        sleep(ms: 2_500)
        nothingIsLeft("at the start")
        report.check("the app is told of taps", notesTellsTaps())
        _ = notesShow(1, "Step 1", false, false)
        _ = notesShow(1, "Step 2", false, false)
        _ = notesShow(2, "Silent", true, false)
        _ = notesShow(3, "Hidden", false, true)
        sleep(ms: 1_500)
        var all = shown()
        report.check(
            "a show replaces its own, a hidden one has no text",
            all == [name(1): "Step 2: Some text", name(2): "Silent: Some text", name(3): "Hidden"],
            "\(all)")
        report.check("removed", notesRemove(1) == 0)
        sleep(ms: 1_500)
        all = shown()
        report.check("a remove takes its own only", all.keys.sorted() == [name(2), name(3)], "\(all)")
        report.check("cleared", notesClear() == 0)
        nothingIsLeft("as the clear is answered")
        notesPost(4, "Must not stay")
        report.check("cleared right behind a show", notesClear() == 0)
        sleep(ms: 2_500)
        nothingIsLeft("after a show and a clear")
        notesPost(5, "Old text")
        notesBeginClear()
        report.check("shown right behind a clear", notesShow(5, "Locked", false, false) == 0)
        sleep(ms: 3_000)
        all = shown()
        report.check("the show behind a clear stays", all == [name(5): "Locked: Some text"], "\(all)")
        insist("scheduled") { notesSchedule(6, "Later", 3_000) }
        report.check("it waits", pending() == [name(6)], "\(pending())")
        sleep(ms: 4_500)
        report.check("it came", shown()[name(6)] == "Later: Some text", "\(shown())")
        for early in stride(from: 90, through: -90, by: -30) {
            for id in UInt32(0)..<4 { _ = notesSchedule(id, "Must not stay", 2_000) }
            sleep(ms: 2_000 - early)
            _ = notesClear()
            sleep(ms: 2_500)
            nothingIsLeft("after a clear \(early) ms before the due time")
        }
    }

    /// The newer text always wins: a show of an id whose scheduled one comes due at that moment.
    private func showsAtTheDueTime() {
        // Fine around the moment itself: a Mac brings one on screen within milliseconds.
        let distances: [Int] = [
            -300, -200, -100, -50, -20, -15, -10, -5, 0, 5, 10, 15, 20, 25, 30, 40, 50, 100, 200, 300,
        ]
        let wins = "new: Some text"
        var ends: [Int: [String: Int]] = [:]
        var slowest: [Int: Int] = [:]
        var trials = distances.flatMap { Array(repeating: $0, count: tries) }
        trials.shuffle()
        while !trials.isEmpty {
            let batch = Array(trials.prefix(10))
            trials.removeFirst(batch.count)
            _ = notesClear()
            sleep(ms: 1_500)
            let gap = 2_600
            var due: [Date] = []
            var answers: [Int32] = []
            // Every other one has an older one on screen too.
            for at in batch.indices where at % 2 == 1 {
                _ = notesShow(UInt32(at), "before", false, false)
            }
            for at in batch.indices {
                let after = 1_500 + at * gap
                _ = notesSchedule(UInt32(at), "old", UInt32(after - at * 5))
                due.append(Date().addingTimeInterval(Double(after - at * 5) / 1_000))
            }
            for (at, distance) in batch.enumerated() {
                let time = due[at].addingTimeInterval(Double(distance) / 1_000)
                sleep(ms: Int(time.timeIntervalSinceNow * 1_000))
                let asked = Date()
                let answer = notesShow(UInt32(at), "new", false, false)
                let took = Int(Date().timeIntervalSince(asked) * 1_000)
                slowest[distance] = max(slowest[distance] ?? 0, took)
                answers.append(answer)
            }
            sleep(ms: 3_000)
            let all = shown()
            let waiting = pending()
            for (at, distance) in batch.enumerated() {
                let end = (all[name(UInt32(at))] ?? "none") + (waiting.contains(name(UInt32(at))) ? ", one waits" : "")
                // A busy system answers too late, and then the app was told that the show failed.
                let seen = answers[at] == 0 ? end : "told of a failure"
                ends[distance, default: [:]][seen, default: 0] += 1
                if end != wins { report.say("       at \(distance) ms, answered \(answers[at]): \(end)") }
            }
        }
        for distance in distances {
            let end = ends[distance] ?? [:]
            let (won, failed) = (end[wins] ?? 0, end["told of a failure"] ?? 0)
            report.check(
                "a show \(distance) ms after the due time: \(won) of \(tries) won, \(failed) said that they failed, "
                    + "slowest \(slowest[distance] ?? 0) ms",
                won + failed == tries && won > tries / 2, "\(end)")
        }
    }

    private func bothPlugins() {
        _ = notesClear()
        _ = liveEndAll()
        sleep(ms: 2_500)
        insist("a live update is shown") { liveShow(1, "Live") }
        insist("a notice is shown") { notesShow(1, "Notice", false, false) }
        sleep(ms: 1_500)
        report.check("both are there", Set(shown().values) == ["Live", "Notice: Some text"], "\(shown())")
        _ = notesClear()
        sleep(ms: 2_500)
        report.check("a clear leaves the live update", Array(shown().values) == ["Live"], "\(shown())")
        insist("a notice is shown again") { notesShow(1, "Notice", false, false) }
        _ = liveEndAll()
        sleep(ms: 2_500)
        report.check("an end leaves the notice", Array(shown().values) == ["Notice: Some text"], "\(shown())")
        _ = notesClear()
        sleep(ms: 1_500)
        nothingIsLeft("after both")
    }

    private func ownDelegate() {
        report.check("the app's own delegate turns the ability off", !notesTellsTaps())
        notesPost(1, "Must not stay")
        report.check("cleared", notesClear() == 0)
        sleep(ms: 3_000)
        nothingIsLeft("with a delegate that lets everything through")
        report.check("it stays the app's", center.delegate is OwnDelegate)
    }

    private func leave() {
        _ = notesClear()
        sleep(ms: 2_000)
        insist("one is shown") { notesShow(1, "Left on screen", false, false) }
        insist("one comes late") { notesSchedule(3, "Must never come", 90_000) }
        insist("one comes soon") { notesSchedule(2, "Comes while closed", 6_000) }
        report.end()
        exit(0)
    }

    private func clean() {
        let all = shown()
        report.check(
            "an earlier run left one, and one came while the app was closed",
            all == [name(1): "Left on screen: Some text", name(2): "Comes while closed: Some text"], "\(all)")
        report.check("one waits", pending() == [name(3)], "\(pending())")
        report.check("cleared", notesClear() == 0)
        sleep(ms: 2_500)
        nothingIsLeft("after the clear of a new run")
    }

    /// A post, a clear and the end of the app, with no wait between them.
    private func quit() {
        _ = notesSchedule(2, "Must not come", 8_000)
        notesPost(1, "Must not stay")
        notesBeginClear()
        report.end()
        notesClose()
        exit(0)
    }

    private func liveCalls() {
        _ = liveEndAll()
        sleep(ms: 2_000)
        insist("a first show") { liveShow(1, "First") }
        insist("a second show") { liveShow(1, "Second") }
        sleep(ms: 1_500)
        report.check("a live update replaces its own", Array(shown().values) == ["Second"], "\(shown())")
        report.check("ended", liveEndAll() == 0)
        sleep(ms: 1_500)
        nothingIsLeft("after the end")
        _ = liveShow(2, "Must not stay")
        report.check("ended right behind a show", liveEndAll() == 0)
        sleep(ms: 2_500)
        nothingIsLeft("after a show and an end")
    }

    private func liveLeave() {
        insist("one is left") { liveShow(1, "Left by the old run") }
        sleep(ms: 1_000)
        report.end()
        exit(0)
    }

    private func liveQuit() {
        insist("one is shown") { liveShow(1, "Left by a quit") }
        sleep(ms: 1_000)
        report.end()
        liveBeginClose()
        exit(0)
    }

    /// What the quit left can stay or go. The first call of the next run takes it.
    private func liveSweep() {
        report.say("       the quit left \(shown())")
        report.check("a first call is answered", liveAccess() == 0)
        sleep(ms: 2_500)
        nothingIsLeft("after the first call of a new run")
        liveClose()
    }

    private func liveClean() {
        let left = shown().values
        // The old build of another commit says "Left by the old version".
        report.check(
            "an earlier run left one", left.count == 1 && left.first?.hasPrefix("Left by the old") == true, "\(left)")
        report.check("ended", liveEndAll() == 0)
        sleep(ms: 2_500)
        nothingIsLeft("after the end of a new run")
        liveClose()
    }
}

#if os(iOS)
/// What `run.sh` does with the app in a case with the word `--away`: another app in front for half a
/// minute, and this one again.
final class Away: Sendable {
    static let shared = Away()
    private let left = DispatchSemaphore(value: 0)
    private let returned = DispatchSemaphore(value: 0)

    /// Runs `work` as the app leaves the screen, on the main thread as an app's own code would.
    func follow(_ work: @escaping @Sendable @MainActor () -> Void) {
        let hears = NotificationCenter.default
        hears.addObserver(
            forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil
        ) { _ in
            MainActor.assumeIsolated { work() }
            self.left.signal()
        }
        hears.addObserver(
            forName: UIApplication.willEnterForegroundNotification, object: nil, queue: nil
        ) { _ in self.returned.signal() }
    }

    /// False when nobody took the app away within two minutes, or brought it back.
    func waitUntilItLeft() -> Bool { left.wait(timeout: .now() + 120) == .success }
    func waitUntilItIsBack() -> Bool { returned.wait(timeout: .now() + 180) == .success }
}

extension Cases {
    /// `run.sh` takes the app away once the report says that it is ready.
    private func waitUntilItLeft() {
        report.say("       ready")
        if !Away.shared.waitUntilItLeft() { report.check("the app was taken away", false) }
    }

    private func waitUntilItIsBack() {
        if !Away.shared.waitUntilItIsBack() { report.check("the app came back", false) }
    }

    /// What an app that locks relies on: it is suspended soon after, with no sound to keep it awake.
    private func clearsAsItLeaves() {
        insist("one is shown") { notesShow(1, "Must not stay", false, false) }
        insist("one comes as the app leaves") { notesSchedule(2, "Must not stay", 6_000) }
        Away.shared.follow {
            notesPost(3, "Must not stay")
            notesBeginClear()
        }
        waitUntilItLeft()
        waitUntilItIsBack()
        // The half made what it owed before the app slept, and not now.
        nothingIsLeft("when the app is back")
    }

    /// Prints what the system says of the time that is left, with and without a background task.
    private func timeLeft() {
        let report = self.report
        let app = DispatchQueue.main.sync { UIApplication.shared }
        let left = { @Sendable () -> String in
            let seconds = app.backgroundTimeRemaining
            return seconds > 1e6 ? "no limit" : String(format: "%.1f s", seconds)
        }
        report.say("       in front: \(left())")
        Away.shared.follow {
            report.say("       as it left, no task: \(left())")
            let task = app.beginBackgroundTask {}
            report.say("       with a task: \(left())")
            app.endBackgroundTask(task)
            report.say("       and without it again: \(left())")
            let expiry = Expiry()
            expiry.task = app.beginBackgroundTask {
                report.say("       as the time ran out: \(left())")
                app.endBackgroundTask(expiry.task)
                let late = app.beginBackgroundTask {}
                report.say("       with a task that began then: \(left())")
                app.endBackgroundTask(late)
            }
        }
        waitUntilItLeft()
        for _ in 0..<6 {
            report.say("       a little later: \(left())")
            sleep(ms: 5_000)
        }
        waitUntilItIsBack()
        report.say("       back in front: \(left())")
    }

    private final class Expiry: @unchecked Sendable {
        /// Set and read on the main thread.
        var task = UIBackgroundTaskIdentifier.invalid
    }

    private func activities() -> Int {
        guard #available(iOS 16.2, *) else { return 0 }
        let all = Activity<FramebindLiveUpdateAttributesV1>.activities
        return all.filter { $0.activityState == .active }.count
    }

    /// In an app with the plugin's widget extension a live update is a Live Activity and nothing
    /// else.
    private func activity() {
        Away.shared.follow {}
        insist("a first show") { liveShow(1, "First") }
        insist("a second show") { liveShow(1, "Second") }
        sleep(ms: 1_000)
        report.check("it is one activity", activities() == 1, "\(activities())")
        report.check("and no notification", shown().isEmpty, "\(shown())")
        waitUntilItLeft()
        waitUntilItIsBack()
        report.check("it is there after a while", activities() == 1, "\(activities())")
        report.check("ended", liveEndAll() == 0)
        report.check("it is gone", activities() == 0, "\(activities())")
    }

    /// Makes `call` again and again while the app is behind another one, with no sound to keep it
    /// awake, so the system takes the time back. It kills an app that holds a task which began too
    /// soon after that, and then this report has no end. `stops`: with the last seconds of the time
    /// the calls stop too.
    private func expiries(stops: Bool = false, _ call: @escaping @Sendable () -> Void) {
        let isAway = Flag()
        Away.shared.follow {
            isAway.set(true)
            self.note("left")
        }
        let app = DispatchQueue.main.sync { UIApplication.shared }
        for _ in 1...2 {
            waitUntilItLeft()
            let calls = Flag()
            DispatchQueue.global().async {
                var count = 0
                var last = Date()
                while isAway.isSet && !(stops && app.backgroundTimeRemaining < 10) {
                    let (began, awake) = (Date(), DispatchTime.now().uptimeNanoseconds)
                    call()
                    let took = Int(Date().timeIntervalSince(began) * 1_000)
                    let ran = Int(DispatchTime.now().uptimeNanoseconds - awake) / 1_000_000
                    count += 1
                    if took > 1_500 { self.note("call \(count) took \(took) ms, \(ran) awake") }
                    if Date().timeIntervalSince(last) > 3 {
                        last = Date()
                        self.note("\(count) calls, left \(min(app.backgroundTimeRemaining, 999))")
                    }
                    sleep(ms: 10)
                }
                self.note("\(count) calls, no more")
                calls.set(true)
            }
            waitUntilItIsBack()
            isAway.set(false)
            note("back")
            while !calls.isSet { sleep(ms: 50) }
        }
        sleep(ms: 2_500)
        nothingIsLeft("after two times behind")
        report.check("no activity is left", activities() == 0, "\(activities())")
    }

    /// A line with the time and the number of the process: the same one before and after a sleep.
    private func note(_ text: String) {
        let time = Date().formatted(.iso8601.time(includingFractionalSeconds: true))
        report.say("       \(time) \(getpid()) \(text)")
    }

    /// As an app does without the halves: one task after the other, each ended as the time runs out.
    private static func ownTask() {
        let done = DispatchSemaphore(value: 0)
        let app = DispatchQueue.main.sync { UIApplication.shared }
        let task = Expiry()
        task.task = app.beginBackgroundTask(withName: "own") {
            app.endBackgroundTask(task.task)
            done.signal()
        }
        if done.wait(timeout: .now() + 1) == .timedOut { app.endBackgroundTask(task.task) }
    }

    private final class Flag: @unchecked Sendable {
        private let lock = NSLock()
        private var value = false
        var isSet: Bool { lock.withLock { value } }
        func set(_ value: Bool) { lock.withLock { self.value = value } }
    }
}
#endif

/// An app's own delegate, which lets every notification through.
final class OwnDelegate: NSObject, UNUserNotificationCenterDelegate {
    func userNotificationCenter(
        _: UNUserNotificationCenter, willPresent _: UNNotification,
        withCompletionHandler present: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        present([.list, .banner])
    }
}

private let words = CommandLine.arguments
private let word = words.count > 1 ? words[1] : ""
private let isBehind = words.contains("--behind")

/// The app that is in front of this one, for the report.
private func inFront() -> String {
    #if os(iOS)
    ""
    #else
    NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "nobody"
    #endif
}

/// Runs the case once the app is where it belongs, off the main thread. `isThere` says where it is.
private func start(_ isThere: @escaping @MainActor () -> Bool) {
    center.requestAuthorization(options: [.alert, .sound, .provisional]) { _, _ in
        DispatchQueue.global().async {
            let cases = Cases()
            // `run.sh` starts another app meanwhile.
            sleep(ms: isBehind ? 9_000 : 2_000)
            var place = false
            // A busy machine brings it there later.
            for _ in 0..<10 where !place {
                place = DispatchQueue.main.sync { MainActor.assumeIsolated { isThere() } }
                if !place { sleep(ms: 500) }
            }
            if !place, inFront() == "com.apple.loginwindow" {
                cases.report.say("       the screen is locked, so no app is in front")
            } else {
                cases.report.check("the app is \(isBehind ? "behind" : "in front")", place, inFront())
            }
            cases.run(word)
        }
    }
}

#if os(iOS)
/// An empty window.
final class Scene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(
        _ scene: UIScene, willConnectTo _: UISceneSession, options _: UIScene.ConnectionOptions
    ) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        self.window = window
    }
}

@main
final class App: UIResponder, UIApplicationDelegate {
    private let own = OwnDelegate()
    private let engine = AVAudioEngine()

    func application(
        _: UIApplication, didFinishLaunchingWithOptions _: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        // The system started it, and not `run.sh`: that comes next.
        if word.isEmpty { exit(0) }
        if word == "--delegate" { center.delegate = own }
        notesStart()
        if word == "--activity-expiry" {
            // An activity starts only while the app is in front.
            DispatchQueue.global().async { for id in 1...3 { _ = liveShow(UInt32(id), "To end") } }
        }
        // An app that plays a silence is not suspended behind another one.
        if isBehind { playSilence() }
        start { UIApplication.shared.applicationState == (isBehind ? .background : .active) }
        return true
    }

    // An app that is built with the iOS 27 SDK does not start without scenes.
    func application(
        _: UIApplication, configurationForConnecting session: UISceneSession,
        options _: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = Scene.self
        return configuration
    }

    private func playSilence() {
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, options: .mixWithOthers)
        try? session.setActive(true)
        let player = AVAudioPlayerNode()
        engine.attach(player)
        let format = AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 1)!
        engine.connect(player, to: engine.mainMixerNode, format: format)
        let silence = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44_100)!
        silence.frameLength = 44_100
        guard (try? engine.start()) != nil else { return }
        player.scheduleBuffer(silence, at: nil, options: .loops)
        player.play()
    }
}
#else
@main
final class App: NSObject, NSApplicationDelegate {
    private let own = OwnDelegate()

    static func main() {
        let app = NSApplication.shared
        let delegate = App()
        app.delegate = delegate
        app.setActivationPolicy(.regular)
        app.run()
        withExtendedLifetime(delegate) {}
    }

    func applicationDidFinishLaunching(_: Notification) {
        // The system started it, and not `run.sh`: that comes next.
        if word.isEmpty { exit(0) }
        if word == "--delegate" { center.delegate = own }
        notesStart()
        if !isBehind { NSApplication.shared.activate(ignoringOtherApps: true) }
        start {
            if !isBehind { NSApplication.shared.activate(ignoringOtherApps: true) }
            return NSApplication.shared.isActive != isBehind
        }
    }
}
#endif
