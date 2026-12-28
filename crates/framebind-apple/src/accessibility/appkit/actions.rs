//! One extra action of an element, for `accessibilityCustomActions`. It holds its node's id, since
//! two actions may have the same name. AppKit keeps the target weakly. The target is the element
//! that owns the action, which the element map keeps alive.

use accesskit::NodeId;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::NSString;

use super::element::Element;
use super::system::NSAccessibilityCustomAction;

/// The node its click goes to.
pub(crate) struct ActionIvars {
    node: NodeId,
}

define_class!(
    // SAFETY: `NSAccessibilityCustomAction` asks of a subclass only that one of its initializers
    // runs, which `CustomAction::new` does. There is no `Drop`, and the ivar is a plain id.
    #[unsafe(super(NSAccessibilityCustomAction, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FramebindAccessibilityCustomAction"]
    #[ivars = ActionIvars]
    pub(crate) struct CustomAction;

    // SAFETY: `NSObjectProtocol` asks nothing more of a subclass of `NSObject`.
    unsafe impl NSObjectProtocol for CustomAction {}
);

impl CustomAction {
    /// `None` when the initializer answers nil.
    pub(super) fn new(
        mtm: MainThreadMarker,
        node: NodeId,
        name: &NSString,
        owner: &Element,
    ) -> Option<Retained<CustomAction>> {
        let this = CustomAction::alloc(mtm).set_ivars(ActionIvars { node });
        let target: &AnyObject = owner.as_ref();
        let selector = sel!(performCustomAction:);
        // SAFETY: the superclass's initializer, with the argument types of its header. The target
        // is an `Element`, whose `performCustomAction:` takes the action and returns a `BOOL`, one
        // of the two forms the header allows.
        unsafe { msg_send![super(this), initWithName: name, target: target, selector: selector] }
    }

    pub(super) fn node(&self) -> NodeId {
        self.ivars().node
    }
}
