//! One accessibility node for an element and its content: [`BuildCx::set_merge_semantics`].

use super::BuildCx;
use crate::element::ElementId;

impl BuildCx<'_> {
    /// Merges `e` and its content into one accessibility node, or undoes that with `false`. A card
    /// or a list row is then read and focused as one thing. Like Compose's `mergeDescendants` and
    /// Flutter's `MergeSemantics`.
    ///
    /// - **Its name** is its own [label](crate::Semantics::label), or else what its descendants
    ///   say, joined with ", " in reading order: their labels and the texts of
    ///   [`Role::Label`](crate::Role::Label) elements. [Hidden](crate::Semantics::hidden) and
    ///   faded-out descendants add nothing. Being scrolled out of view does not matter.
    /// - **Its own semantics stay**: role, value, states and actions.
    /// - **Its descendants leave the tree**, except those that stand on their own. These keep their
    ///   nodes below it and add nothing to its name: elements with a tap or
    ///   [activate](Self::on_activate) handler or [extra actions](Self::accessibility_action),
    ///   [adjustable](Self::on_adjust) and [paging](Self::on_scroll_page) elements, [text
    ///   inputs](Self::text_input), [live](crate::Semantics::live) and
    ///   [modal](crate::Semantics::modal) elements, containers of a set
    ///   ([`List`](crate::Role::List), [`RadioGroup`](crate::Role::RadioGroup),
    ///   [`TabList`](crate::Role::TabList), [`Menu`](crate::Role::Menu),
    ///   [`ListBox`](crate::Role::ListBox)), other merged elements, and texts that may be a secret
    ///   ([`TextStyle::sensitive`](framebind_text::TextStyle::sensitive)). A secret therefore never
    ///   joins a name.
    ///
    /// Changes only the accessibility tree, with no relayout or repaint.
    pub fn set_merge_semantics(&mut self, e: ElementId, on: bool) {
        let mut tree = self.tree.borrow_mut();
        let tree = &mut *tree;
        if let Some(element) = tree.elements.get_mut(e)
            && element.merge_semantics != on
        {
            element.merge_semantics = on;
            tree.a11y_dirty = true;
        }
    }
}
