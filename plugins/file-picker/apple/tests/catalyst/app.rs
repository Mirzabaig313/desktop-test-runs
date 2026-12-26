//! The app: one window with a column of buttons, declared by hand from UIKit's headers where
//! `objc2-ui-kit`'s features of this crate do not reach.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel,
};
use objc2_foundation::{NSBundle, NSString};
use objc2_ui_kit::{
    UIApplication, UIApplicationDelegate, UIResponder, UISceneDelegate, UIViewController, UIWindow,
    UIWindowSceneDelegate,
};

use crate::picks::{BUTTONS, press};
use crate::rect::Rect;

/// `UIButtonTypeSystem` (`UIKit/UIButton.h:23`).
const BUTTON_SYSTEM: isize = 1;
/// `UIControlEventTouchUpInside` (`UIKit/UIControl.h:23`).
const TOUCH_UP_INSIDE: usize = 1 << 6;

define_class!(
    // SAFETY: `UIResponder` asks nothing of a subclass that overrides nothing, and the class does
    // not implement `Drop`.
    #[unsafe(super(UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FramebindCheckApp"]
    struct AppDelegate;

    // SAFETY: nothing more is asked of a subclass of `NSObject`.
    unsafe impl NSObjectProtocol for AppDelegate {}

    // SAFETY: every method of the protocol is optional.
    unsafe impl UIApplicationDelegate for AppDelegate {}
);

define_class!(
    // SAFETY: as for `AppDelegate`.
    #[unsafe(super(UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FramebindCheckScene"]
    #[ivars = RefCell<Option<Retained<UIWindow>>>]
    struct SceneDelegate;

    impl SceneDelegate {
        #[unsafe(method_id(init))]
        fn init(this: objc2::rc::Allocated<Self>) -> Retained<Self> {
            let this = this.set_ivars(RefCell::new(None));
            // SAFETY: `UIResponder`'s `init` takes nothing.
            unsafe { msg_send![super(this), init] }
        }

        #[unsafe(method(press:))]
        fn press(&self, button: &AnyObject) {
            // SAFETY: the getter of `UIKit/UIView.h`'s `NSInteger` `tag`, set below.
            let index: isize = unsafe { msg_send![button, tag] };
            press(usize::try_from(index).unwrap_or(usize::MAX));
        }
    }

    // SAFETY: nothing more is asked of a subclass of `NSObject`.
    unsafe impl NSObjectProtocol for SceneDelegate {}

    // SAFETY: the method's arguments are those of `UIKit/UIScene.h:67`.
    unsafe impl UISceneDelegate for SceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn connect(&self, scene: &AnyObject, _session: &AnyObject, _options: &AnyObject) {
            let window = window_on(scene, self);
            window.makeKeyAndVisible();
            self.ivars().replace(Some(window));
        }
    }

    // SAFETY: every method of the protocol is optional.
    unsafe impl UIWindowSceneDelegate for SceneDelegate {}
);

/// Whether this program runs from its app bundle.
pub fn has_bundle() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// Runs the app until the person quits it.
pub fn run() {
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    // `Info.plist` names the class, so it is registered before UIKit looks for it.
    let _ = SceneDelegate::class();
    println!("Press the buttons from 1 to 6. A pick prints its answer here.");
    let delegate = NSString::from_class(AppDelegate::class());
    UIApplication::main(None, Some(&delegate), mtm);
}

/// A window with the buttons, whose taps go to `target`.
fn window_on(scene: &AnyObject, target: &SceneDelegate) -> Retained<UIWindow> {
    let mtm = target.mtm();
    let page = UIViewController::new(mtm);
    let view = page.view().expect("a controller loads its view");
    // SAFETY: on the main thread, as the marker shows, with the arguments of `UIButton.h:57,119`,
    // `UIControl.h:103`, `UIView.h`'s `tag`, `frame`, `addSubview:` and `backgroundColor`,
    // `UIColor.h`'s `systemBackgroundColor` and `UIWindow.h:25`. The target lives as long as the
    // scene, whose window holds the buttons.
    unsafe {
        let color: Retained<AnyObject> = msg_send![class!(UIColor), systemBackgroundColor];
        let () = msg_send![&view, setBackgroundColor: &*color];
        let mut top = 60.0;
        for (index, (title, _)) in BUTTONS.iter().enumerate() {
            let button: Retained<AnyObject> =
                msg_send![class!(UIButton), buttonWithType: BUTTON_SYSTEM];
            let title = NSString::from_str(title);
            let () = msg_send![&button, setTitle: &*title, forState: 0_usize];
            let () = msg_send![&button, setFrame: Rect([40.0, top], [420.0, 40.0])];
            let () = msg_send![&button, setTag: index.cast_signed()];
            let () = msg_send![
                &button,
                addTarget: target,
                action: sel!(press:),
                forControlEvents: TOUCH_UP_INSIDE,
            ];
            let () = msg_send![&view, addSubview: &*button];
            top += 50.0;
        }
        let window: Retained<UIWindow> =
            msg_send![UIWindow::alloc(mtm), initWithWindowScene: scene];
        window.setRootViewController(Some(&page));
        window
    }
}
