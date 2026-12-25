//! The document picker of an iPhone and Mac Catalyst, `UIDocumentPickerViewController`.

use std::ffi::c_void;

use block2::DynBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, ffi, msg_send};
use objc2_foundation::{NSArray, NSURL};
use objc2_ui_kit::{
    UIApplication, UIDocumentPickerDelegate, UIDocumentPickerViewController, UIViewController,
    UIWindowScene,
};

use super::content_type::{UTType, offered};
use super::{ShownAnswer, after, guarded};
use crate::outcome::PickAnswer;
use crate::presenter::{Place, Stage};

/// What this system shows for a pick.
type Picker = UIDocumentPickerViewController;

/// `UISceneActivationStateForegroundActive`, of an `NSInteger` enum (`UISceneDefinitions.h:12-17`).
const FOREGROUND_ACTIVE: isize = 0;
/// `UISceneActivationStateForegroundInactive`.
const FOREGROUND_INACTIVE: isize = 1;

/// The key of the delegate a picker owns: its address.
static DELEGATE_KEY: u8 = 0;

/// The block of a view controller's presentation and dismissal.
type Completion = DynBlock<dyn Fn()>;

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass. `Delegate` does not implement `Drop`; its
    // ivar drops in `dealloc`, before the superclass's, and no method runs then.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FramebindFilePickerDelegate"]
    #[ivars = ShownAnswer]
    /// Tells the end of one picker, which owns it: the picker holds its delegate weakly
    /// (`UIDocumentPickerViewController.h:65`), so it is tied to the picker as an associated
    /// object. The system may call more than one method for one end; the first counts.
    pub(super) struct Delegate;

    // SAFETY: `NSObjectProtocol` asks nothing more of a subclass of `NSObject`.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: both methods are optional, and each selector's arguments are the ones
    // `UIDocumentPickerViewController.h:22-25` declares for it.
    unsafe impl UIDocumentPickerDelegate for Delegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _picker: &AnyObject, urls: &NSArray<NSURL>) {
            guarded(|| self.ivars().picked(urls));
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _picker: &AnyObject) {
            guarded(|| self.ivars().closed());
        }
    }

    /// `UIAdaptivePresentationControllerDelegate`, whose methods are all optional.
    impl Delegate {
        /// The user swiped the sheet away (`UIPresentationController.h:54-56`).
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn dismissed(&self, _presentation: &AnyObject) {
            guarded(|| self.ivars().closed());
        }
    }
);

impl Delegate {
    pub(super) fn new(mtm: MainThreadMarker, answer: ShownAnswer) -> Retained<Delegate> {
        let this = Delegate::alloc(mtm).set_ivars(answer);
        // SAFETY: `init` is `NSObject`'s designated initializer, which takes nothing.
        unsafe { msg_send![super(this), init] }
    }
}

/// UIKit's document pickers.
#[derive(Clone, Copy)]
pub(super) struct SystemStage;

impl Stage for SystemStage {
    type Picker = Retained<Picker>;
    type Weak = Weak<Picker>;

    /// UIKit shows nothing from a controller that is on its way in or out.
    fn place(&self) -> Place {
        match MainThreadMarker::new().and_then(top_controller) {
            None => Place::None,
            Some(top) if top.isBeingPresented() || top.isBeingDismissed() => Place::Busy,
            Some(_) => Place::Free,
        }
    }

    fn make(&self, types: &[String]) -> Option<Retained<Picker>> {
        Some(picker_of(MainThreadMarker::new()?, types))
    }

    fn show(&self, picker: &Retained<Picker>, pick: u64, answer: PickAnswer) {
        let mtm = picker.mtm();
        attach(picker, &Delegate::new(mtm, ShownAnswer { pick, answer }));
        let Some(top) = top_controller(mtm) else {
            return;
        };
        let completion: Option<&Completion> = None;
        // SAFETY: `UIViewController.h:264`: a controller that shows nowhere yet, a `BOOL` and a nil
        // completion, on the main thread, where the picker lives.
        unsafe {
            msg_send![&top, presentViewController: &**picker, animated: true, completion: completion]
        }
    }

    /// UIKit refuses a presentation with a line in its log and no call: the picker then has no
    /// presenter. One whose end was told may have none either, and its pick has ended.
    fn is_refused(&self, picker: &Retained<Picker>) -> bool {
        picker.presentingViewController().is_none()
    }

    /// Makes the delegate the sheet's too, for the swipe. Only now: a probe on macOS 27.3 found
    /// pickers that UIKit never let go of once their `presentationController` was read before they
    /// showed. This crate's test does not show it, and the later read costs nothing.
    fn settle(&self, picker: &Retained<Picker>) {
        // SAFETY: the getters of `UIDocumentPickerViewController.h:65` and
        // `UIViewController.h:618`, both nullable, and the setter of the sheet's weak delegate
        // (`UIPresentationController.h:76`), whose protocol has only optional methods; `Delegate`
        // has one of them.
        unsafe {
            let delegate: Option<Retained<AnyObject>> = msg_send![picker, delegate];
            let sheet: Option<Retained<AnyObject>> = msg_send![picker, presentationController];
            if let (Some(delegate), Some(sheet)) = (delegate, sheet) {
                let () = msg_send![&sheet, setDelegate: &*delegate];
            }
        }
    }

    fn is_opening(&self, picker: &Retained<Picker>) -> bool {
        picker.isBeingPresented()
    }

    fn is_gone(&self, picker: &Retained<Picker>) -> bool {
        picker.presentingViewController().is_none() && !picker.isBeingDismissed()
    }

    fn close(&self, picker: &Retained<Picker>) {
        // From the presenter: sent to the picker it would close only what the picker shows.
        let Some(presenter) = picker.presentingViewController() else {
            return;
        };
        let completion: Option<&Completion> = None;
        // SAFETY: `UIViewController.h:266`: a `BOOL` and a nil completion, on the main thread,
        // where every view controller lives.
        unsafe {
            msg_send![&presenter, dismissViewControllerAnimated: true, completion: completion]
        }
    }

    fn weak(picker: &Retained<Picker>) -> Weak<Picker> {
        Weak::from_retained(picker)
    }

    fn load(weak: &Weak<Picker>) -> Option<Retained<Picker>> {
        weak.load()
    }

    fn later(&self, millis: u32, work: Box<dyn FnOnce()>) {
        if let Some(mtm) = MainThreadMarker::new() {
            after(mtm, millis, work);
        }
    }
}

/// A picker for one file of `types`, read in place.
pub(super) fn picker_of(mtm: MainThreadMarker, types: &[String]) -> Retained<Picker> {
    let mut types = offered(types);
    if types.is_empty() {
        types.push(UTType::item());
    }
    let types = NSArray::from_retained_slice(&types);
    // SAFETY: the initializer of `UIDocumentPickerViewController.h:45`: an array of `UTType`s and
    // a `BOOL`. `NO`: the original is read, and no copy is left in the app's folder.
    let picker: Retained<Picker> = unsafe {
        msg_send![Picker::alloc(mtm), initForOpeningContentTypes: &*types, asCopy: false]
    };
    picker.setAllowsMultipleSelection(false);
    picker
}

/// Makes `delegate` the picker's, owned by the picker.
pub(super) fn attach(picker: &Retained<Picker>, delegate: &Retained<Delegate>) {
    picker.setDelegate(Some(ProtocolObject::from_ref(&**delegate)));
    // SAFETY: two live objects, and a key that is the address of a static. The picker retains the
    // delegate until it is itself let go.
    unsafe {
        ffi::objc_setAssociatedObject(
            Retained::as_ptr(picker).cast_mut().cast::<AnyObject>(),
            (&raw const DELEGATE_KEY).cast::<c_void>(),
            Retained::as_ptr(delegate).cast_mut().cast::<AnyObject>(),
            ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }
}

/// The view controller that shows over every other one in the window in use.
fn top_controller(mtm: MainThreadMarker) -> Option<Retained<UIViewController>> {
    let mut top = foreground_scene(mtm)?.keyWindow()?.rootViewController()?;
    while let Some(next) = top.presentedViewController() {
        top = next;
    }
    Some(top)
}

/// The scene the user works in, else one that is in the foreground.
fn foreground_scene(mtm: MainThreadMarker) -> Option<Retained<UIWindowScene>> {
    let scenes = UIApplication::sharedApplication(mtm)
        .connectedScenes()
        .allObjects();
    let in_state = |state: isize| {
        scenes
            .iter()
            .filter(|scene| {
                // SAFETY: the getter of `UIScene.h:38`, on the main thread, where the scene lives.
                let current: isize = unsafe { msg_send![&**scene, activationState] };
                current == state
            })
            .find_map(|scene| scene.downcast::<UIWindowScene>().ok())
    };
    in_state(FOREGROUND_ACTIVE).or_else(|| in_state(FOREGROUND_INACTIVE))
}
