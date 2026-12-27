import ObjectiveC
import QuartzCore
import UIKit

/// The gallery's scene delegate in a cover lab build (`scripts/lab-cover.sh`), in place of
/// `Gallery/SceneDelegate.swift`; never shipped. The app behaves as the shipped one does. It writes to
/// standard error when each scene call began and ended, whether an opaque window is over the page then,
/// and when each drawable was asked for and shown, in seconds of `CACurrentMediaTime`, the clock the UI
/// test writes too. One launch argument changes it: `--lab-uncovered` turns the cover off as an app may.
final class SceneDelegate: HostSceneDelegate {
    override var coversWhenInactive: Bool { !CommandLine.arguments.contains("--lab-uncovered") } // cover only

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

/// The lab lines, `LABT <seconds> <what>`: fixed words and numbers.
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

    /// Writes a line for each drawable a Metal layer hands out and, on a phone, for the time it was on
    /// the screen (0 when it never was). The Simulator's SDK declares no presented handler.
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
