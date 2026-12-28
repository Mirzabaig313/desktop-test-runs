#if os(iOS)
import QuartzCore
import UIKit

/// An opaque window in the page's colour over everything the scene shows, share sheets and alerts
/// too. The app switcher shows it in place of the page.
///
/// Rust decides when it is up. It never becomes the key window, so the focused field keeps the
/// focus, and it takes the touches while it is up.
@MainActor
final class PrivacyCover {
    private let window: UIWindow
    private let color: UIColor
    private let label = UILabel()

    /// What the cover says in its middle.
    var text: String? {
        get { label.text }
        set { if newValue != label.text { label.text = newValue } }
    }

    /// `pageColor` is asked for light and for dark, since iOS takes a picture of the app in both.
    init(scene: UIWindowScene, pageColor: @escaping (_ dark: Bool) -> UInt32) {
        color = UIColor { traits in
            // Opaque in any case: Rust answers 0 when the host is gone.
            UIColor(cgColor: HostView.color(packed: pageColor(traits.userInterfaceStyle == .dark) | 0xFF))
        }
        window = UIWindow(windowScene: scene)
        window.windowLevel = UIWindow.Level(rawValue: UIWindow.Level.alert.rawValue + 1)
        window.accessibilityElementsHidden = true
        let controller = UIViewController()
        label.font = .preferredFont(forTextStyle: .body)
        label.adjustsFontForContentSizeCategory = true
        label.textAlignment = .center
        label.numberOfLines = 0
        label.frame = controller.view.bounds.insetBy(dx: 24, dy: 0)
        label.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        controller.view.addSubview(label)
        window.rootViewController = controller
        window.isHidden = true
    }

    /// Hands the cover to the system before it returns, since the caller can keep the main thread
    /// busy after it.
    func set(up: Bool) {
        guard up == window.isHidden else { return }
        // The app may have changed its page's colour since the last time.
        if up { window.rootViewController?.view.backgroundColor = color }
        window.isHidden = !up
        if up { CATransaction.flush() }
    }
}
#endif
