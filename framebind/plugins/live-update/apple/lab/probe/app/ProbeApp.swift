import ActivityKit
import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
  func application(
    _ application: UIApplication, configurationForConnecting session: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
    configuration.delegateClass = SceneDelegate.self
    return configuration
  }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions
  ) {
    guard let scene = scene as? UIWindowScene else { return }
    let window = UIWindow(windowScene: scene)
    window.rootViewController = ProbeViewController()
    window.makeKeyAndVisible()
    self.window = window
  }
}

/// One label of `key=value` lines, which the UI test reads, and one button per step.
final class ProbeViewController: UIViewController {
  /// How long an update or an end waits after its tap, so the test has left the app by then.
  private static let delay: Duration = .seconds(12)

  private let report = UILabel()
  private var lines: [String] = []
  private var activity: Activity<ProbeAttributes>?
  private var step = 1

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = .systemBackground
    report.numberOfLines = 0
    report.font = .monospacedSystemFont(ofSize: 9, weight: .regular)
    report.accessibilityIdentifier = "report"
    let stack = UIStackView(arrangedSubviews: [
      button("start") { $0.start() },
      button("update") { $0.later { await $0.update() } },
      button("end") { $0.later { await $0.end() } },
      report,
    ])
    stack.axis = .vertical
    stack.spacing = 8
    stack.translatesAutoresizingMaskIntoConstraints = false
    view.addSubview(stack)
    let area = view.safeAreaLayoutGuide
    NSLayoutConstraint.activate([
      stack.topAnchor.constraint(equalTo: area.topAnchor, constant: 8),
      stack.leadingAnchor.constraint(equalTo: area.leadingAnchor, constant: 8),
      stack.trailingAnchor.constraint(equalTo: area.trailingAnchor, constant: -8),
    ])
    lines = signingReport()
    add("activities_enabled", ActivityAuthorizationInfo().areActivitiesEnabled)
    add("activities_at_launch", Activity<ProbeAttributes>.activities.count)
  }

  private func button(
    _ name: String, _ action: @escaping (ProbeViewController) -> Void
  ) -> UIButton {
    let button = UIButton(
      configuration: .bordered(),
      primaryAction: UIAction(title: name) { [weak self] _ in
        if let self { action(self) }
      })
    button.accessibilityIdentifier = name
    return button
  }

  private func add(_ key: String, _ value: Any) {
    lines.append("\(key)=\(value)")
    report.text = lines.joined(separator: "\n")
  }

  private func start() {
    do {
      activity = try Activity.request(
        attributes: ProbeAttributes(name: "probe"), content: content(), pushType: nil)
      add("request", "ok")
    } catch {
      add("request", "error \(error)")
    }
    add("state_after_request", activity.map { "\($0.activityState)" } ?? "none")
  }

  /// Runs `action` after the delay, inside a background task so iOS keeps the app running.
  private func later(_ action: @escaping (ProbeViewController) async -> Void) {
    let task = UIApplication.shared.beginBackgroundTask()
    Task {
      try? await Task.sleep(for: Self.delay)
      await action(self)
      UIApplication.shared.endBackgroundTask(task)
    }
  }

  private func update() async {
    step += 1
    let called = Date().timeIntervalSince1970
    await activity?.update(
      content(),
      alertConfiguration: AlertConfiguration(
        title: "Alert step", body: "Alert body", sound: .default))
    add("update\(step)_called", called)
    add("update\(step)_returned", Date().timeIntervalSince1970)
    add("update\(step)_state", activity.map { "\($0.activityState)" } ?? "none")
  }

  private func end() async {
    let called = Date().timeIntervalSince1970
    await activity?.end(nil, dismissalPolicy: .immediate)
    add("end_called", called)
    add("end_returned", Date().timeIntervalSince1970)
    add("end_state", activity.map { "\($0.activityState)" } ?? "none")
    add("activities_after_end", Activity<ProbeAttributes>.activities.count)
  }

  private func content() -> ActivityContent<ProbeAttributes.ContentState> {
    ActivityContent(state: ProbeAttributes.ContentState(step: step), staleDate: nil)
  }
}
