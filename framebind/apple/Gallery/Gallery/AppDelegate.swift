import UIKit

/// The gallery app's entry. The scene manifest in `Info.plist` names the scene delegate, so the
/// application delegate has nothing to configure.
@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        true
    }
}
