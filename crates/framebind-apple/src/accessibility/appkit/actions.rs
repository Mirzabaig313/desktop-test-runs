//! `CustomAction`: one extra action of an element, as AppKit lists it in
//! `accessibilityCustomActions`.
//!
//! The action holds its node's id in an ivar, so the element that performs it never finds the node
//! by the action's name (two actions may share one). AppKit keeps the target weakly
//! (`NSAccessibilityCustomAction.h`); the target is the owning element, which the element map keeps
//! alive. The target form is used, since the block form needs a crate for blocks.

use accesskit::NodeId;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::NSString;

use super::element::Element;
use super::system::NSAccessibilityCustomAction;

/// A custom action's state: the node its `Click` goes to.
pub(crate) struct ActionIvars {
    node: NodeId,
}

define_class!(
    // SAFETY: `NSAccessibilityCustomAction` asks of a subclass only that one of its initializers
    // runs, which `CustomAction::new` does. `CustomAction` does not implement `Drop`, and its
    // ivar is a plain id.
    #[unsafe(super(NSAccessibilityCustomAction, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FramebindAccessibilityCustomAction"]
    #[ivars = ActionIvars]
    pub(crate) struct CustomAction;

    // SAFETY: `NSObjectProtocol` asks nothing more of a subclass of `NSObject`.
    unsafe impl NSObjectProtocol for CustomAction {}
);

impl CustomAction {
    /// The action named `name` that clicks `node`, performed through `owner`'s
    /// `performCustomAction:`; `None` when the initializer answers nil.
    pub(super) fn new(
        mtm: MainThreadMarker,
        node: NodeId,
        name: &NSString,
        owner: &Element,
    ) -> Option<Retained<CustomAction>> {
        let this = CustomAction::alloc(mtm).set_ivars(ActionIvars { node });
        let target: &AnyObject = owner.as_ref();
        let selector = sel!(performCustomAction:);
        // SAFETY: `initWithName:target:selector:` is an initializer of the superclass, given a
        // string, an object and a selector, as its header declares. The target is an `Element`,
        // which defines `performCustomAction:` in the second form the header takes: the action as
        // its one argument and a `BOOL` result (`element.rs`).
        unsafe { msg_send![super(this), initWithName: name, target: target, selector: selector] }
    }

    /// The node this action clicks.
    pub(super) fn node(&self) -> NodeId {
        self.ivars().node
    }
}
