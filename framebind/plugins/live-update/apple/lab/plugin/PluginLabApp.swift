import ActivityKit
import FramebindLiveActivity
import UIKit

/// The lab app over the plugin's own Swift files: it calls the C functions of
/// framebind_live_activity.h as the plugin's Rust half does, from threads of its own, and runs what
/// the UI test passes at its start (`LabScript`):
///
/// - `--script <script>`: at launch, or before `UIApplicationMain` with `--at-main`.
/// - `--signal <script>`, repeated: the next one runs at each Darwin notification `signalName`, so
///   that the test starts it while Notification Center is on screen.
/// - `--no-hold`: the app takes no background task of its own. Without it a signal can still reach
///   the app for about 30 s after it left the screen.
/// - `--fresh`: forgets the report of the runs before.
///
/// Started from the home screen, with no argument, it takes the arguments that a `keep` step left.
@main
enum PluginLab {
  static let signalName = "dev.framebind.lab.signal"
  static let arguments = LabArguments(LabKept.take() ?? CommandLine.arguments)

  static func main() {
    LabReport.shared.open(fresh: arguments.isFresh)
    LabReport.shared.add("process started")
    if arguments.isAtMain { runScript() }
    UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, "\(LabDelegate.self)")
  }

  static func runScript() {
    if let script = arguments.script { LabScript.run(script, name: "launch") }
  }
}

/// The arguments of the next start that has none of its own.
enum LabKept {
  private static let key = "kept"

  static func keep(_ script: String) {
    let holds = PluginLab.arguments.holds ? [] : ["--no-hold"]
    UserDefaults.standard.set(["", "--script", script] + holds, forKey: key)
    UserDefaults.standard.synchronize()
  }

  static func take() -> [String]? {
    guard !CommandLine.arguments.contains("--script") else { return nil }
    defer { UserDefaults.standard.removeObject(forKey: key) }
    return UserDefaults.standard.stringArray(forKey: key)
  }
}

struct LabArguments {
  var script: String?
  var signals: [String] = []
  var isAtMain = false
  var isFresh = false
  var holds = true

  init(_ words: [String]) {
    var words = words.dropFirst()
    while let word = words.popFirst() {
      switch word {
      case "--script": script = words.popFirst()
      case "--signal": if let script = words.popFirst() { signals.append(script) }
      case "--at-main": isAtMain = true
      case "--fresh": isFresh = true
      case "--no-hold": holds = false
      default: break
      }
    }
  }
}

@objc(LabDelegate)
final class LabDelegate: UIResponder, UIApplicationDelegate {
  func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    LabReport.shared.add("did finish launching")
    if !PluginLab.arguments.isAtMain { PluginLab.runScript() }
    LabSignals.listen()
    return true
  }

  func application(
    _ application: UIApplication, configurationForConnecting session: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
    configuration.delegateClass = LabSceneDelegate.self
    return configuration
  }
}

/// Runs the next `--signal` script at each notification of the UI test.
enum LabSignals {
  nonisolated(unsafe) private static var next = 0

  static func listen() {
    CFNotificationCenterAddObserver(
      CFNotificationCenterGetDarwinNotifyCenter(), nil,
      { _, _, _, _, _ in LabSignals.arrived() },
      PluginLab.signalName as CFString, nil, .deliverImmediately)
  }

  /// On the main thread, where the observer was added.
  private static func arrived() {
    LabReport.shared.add("signal \(next)")
    guard next < PluginLab.arguments.signals.count else { return }
    LabScript.run(PluginLab.arguments.signals[next], name: "signal\(next)")
    next += 1
  }
}

final class LabSceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  private var hold = UIBackgroundTaskIdentifier.invalid

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions
  ) {
    guard let scene = scene as? UIWindowScene else { return }
    let window = UIWindow(windowScene: scene)
    window.rootViewController = LabViewController()
    window.makeKeyAndVisible()
    self.window = window
  }

  func sceneDidEnterBackground(_ scene: UIScene) {
    LabReport.shared.add("in background")
    LabScript.enteredBackground()
    guard PluginLab.arguments.holds, hold == .invalid else { return }
    hold = UIApplication.shared.beginBackgroundTask { [weak self] in
      LabReport.shared.add("the lab's own background task expired")
      self?.letGo()
    }
  }

  func sceneWillEnterForeground(_ scene: UIScene) {
    LabReport.shared.add("in foreground")
    letGo()
  }

  private func letGo() {
    UIApplication.shared.endBackgroundTask(hold)
    hold = .invalid
  }
}

/// The report, which the UI test reads as one label.
final class LabViewController: UIViewController {
  private let report = UILabel()

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = .systemBackground
    report.numberOfLines = 0
    report.font = .monospacedSystemFont(ofSize: 6, weight: .regular)
    report.accessibilityIdentifier = "report"
    report.translatesAutoresizingMaskIntoConstraints = false
    view.addSubview(report)
    let area = view.safeAreaLayoutGuide
    NSLayoutConstraint.activate([
      report.topAnchor.constraint(equalTo: area.topAnchor, constant: 4),
      report.leadingAnchor.constraint(equalTo: area.leadingAnchor, constant: 4),
      report.trailingAnchor.constraint(equalTo: area.trailingAnchor, constant: -4),
      report.bottomAnchor.constraint(lessThanOrEqualTo: area.bottomAnchor),
    ])
    Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
      MainActor.assumeIsolated {
        let text = LabReport.shared.text
        if self?.report.text != text { self?.report.text = text }
      }
    }
  }
}

/// Lines with the time of the phone's clock, in a file too: a run that is killed keeps its lines.
final class LabReport: @unchecked Sendable {
  static let shared = LabReport()

  private let lock = NSLock()
  private var lines: [String] = []
  private var file: FileHandle?

  func open(fresh: Bool) {
    let path = NSTemporaryDirectory() + "report.txt"
    if fresh { try? FileManager.default.removeItem(atPath: path) }
    lines = ((try? String(contentsOfFile: path, encoding: .utf8)) ?? "")
      .split(separator: "\n").map(String.init)
    if !FileManager.default.fileExists(atPath: path) {
      FileManager.default.createFile(atPath: path, contents: nil)
    }
    file = FileHandle(forWritingAtPath: path)
    _ = try? file?.seekToEnd()
  }

  func add(_ words: String) {
    let line = String(format: "%.3f ", Date().timeIntervalSince1970) + words
    lock.withLock {
      lines.append(line)
      try? file?.write(contentsOf: Data((line + "\n").utf8))
    }
  }

  var text: String { lock.withLock { lines.joined(separator: "\n") } }
}
