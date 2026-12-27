#if os(iOS)
import QuartzCore
import UIKit

/// The privacy cover: an opaque window of its own over everything the scene shows, the host's view, a
/// share sheet and an alert among it, in the page's colour and with nothing on it but the app's `text`
/// while the screen is captured. The picture iOS
/// takes of the app for the app switcher, and the app's live card there, show it in place of the page.
///
/// It decides nothing: Rust says when it is up (`HostSession.cover`). It is never the key window, so
/// the keyboard's field and the first responder stay as they are, and while it is up it takes the
/// touches, since what lies under it cannot be seen.
@MainActor
final class PrivacyCover {
    private let window: UIWindow
    private let color: UIColor
    private let label = UILabel()

    /// What the cover says, in its middle; nil for an empty one.
    var text: String? {
        get { label.text }
        set { if newValue != label.text { label.text = newValue } }
    }

    /// A cover for `scene`, not shown. `pageColor` gives the packed page colour for the dark or the
    /// light theme; it is asked again for each, so the picture iOS takes for the other setting has that
    /// one's colour.
    init(scene: UIWindowScene, pageColor: @escaping (_ dark: Bool) -> UInt32) {
        color = UIColor { traits in
            // Opaque whatever comes: 0, a host that is gone, is black.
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

    /// Shows the cover or takes it off. Shown, it is handed to the system before this returns, as the
    /// caller may keep the main thread busy after it; within a transaction the caller has open, it goes
    /// when that one ends (`CATransaction.flush`). The picture for the app switcher is taken after the
    /// scene's method has returned, so it has the cover either way.
    func set(up: Bool) {
        guard up == window.isHidden else { return }
        // Set at each show: the page's colour may be another one by now.
        if up { window.rootViewController?.view.backgroundColor = color }
        window.isHidden = !up
        if up { CATransaction.flush() }
    }
}
#endif
