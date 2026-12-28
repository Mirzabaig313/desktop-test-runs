import ObjectiveC
import QuartzCore
import UIKit

/// Stands in for `Gallery/SceneDelegate.swift` in the build of `scripts/lab-cover.sh`. It writes to
/// standard error when each scene call began and ended, whether the cover was up, and when each
/// drawable was shown. `--lab-uncovered` opts out of the cover, as an app can.
final class SceneDelegate: HostSceneDelegate {
    override var coversWhenInactive: Bool { !CommandLine.arguments.contains("--lab-uncovered") }

    override func scene(
        _ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions
    ) {
        LabClock.watchLayers()
        LabClock.timed("connect", scene) { super.scene(scene, willConnectTo: session, options: options) }
    }

    override func sceneDidBecomeActive(_ scene: UIScene) {
        LabClock.timed("active", scene) { super.sceneDidBecomeActive(scene) }
    }

    override func sceneWillResignActive(_ scene: UIScene) {
        LabClock.timed("inactive", scene) { super.sceneWillResignActive(scene) }
    }

    override func sceneWillEnterForeground(_ scene: UIScene) {
        LabClock.timed("foreground", scene) { super.sceneWillEnterForeground(scene) }
    }

    override func sceneDidEnterBackground(_ scene: UIScene) {
        LabClock.timed("background", scene) { super.sceneDidEnterBackground(scene) }
    }
}

/// Writes `LABT <seconds> <what>`, in the seconds of `CACurrentMediaTime`, which the UI test uses
/// too.
private enum LabClock {
    static func line(_ text: String) {
        fputs("LABT " + String(format: "%.4f", CACurrentMediaTime()) + " " + text + "\n", stderr)
    }

    static func timed(_ name: String, _ scene: UIScene, _ body: () -> Void) {
        line("\(name) begin")
        body()
        let covers = (scene as? UIWindowScene)?.windows.filter { !$0.isHidden && $0.windowLevel > .alert }
        line("\(name) end cover=\(covers?.count ?? 0)")
    }

    /// Logs each drawable of a Metal layer and, on a phone, when it was on the screen, or 0 when it
    /// never was. The Simulator's SDK has no presented handler.
    static func watchLayers() {
        let selector = #selector(CAMetalLayer.nextDrawable)
        guard let method = class_getInstanceMethod(CAMetalLayer.self, selector) else { return }
        typealias Next = @convention(c) (AnyObject, Selector) -> Unmanaged<AnyObject>?
        let next = unsafeBitCast(method_getImplementation(method), to: Next.self)
        let watched: @convention(block) (AnyObject) -> Unmanaged<AnyObject>? = { layer in
            let asked = CACurrentMediaTime()
            let given = next(layer, selector)
            let name = String(UInt(bitPattern: ObjectIdentifier(layer)) >> 4 & 0xFFFFF, radix: 16)
            line("drawable layer=\(name) given=\(given != nil) waited_ms=\(Int((CACurrentMediaTime() - asked) * 1000))")
            #if !targetEnvironment(simulator)
                (given?.takeUnretainedValue() as? CAMetalDrawable)?.addPresentedHandler { shown in
                    line("shown layer=\(name) at=" + String(format: "%.4f", shown.presentedTime))
                }
            #endif
            return given
        }
        method_setImplementation(method, imp_implementationWithBlock(watched))
    }
}
