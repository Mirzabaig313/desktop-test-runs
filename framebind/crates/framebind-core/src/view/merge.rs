//! One accessibility node for an element and what it holds: [`BuildCx::set_merge_semantics`].

use super::BuildCx;
use crate::element::ElementId;

impl BuildCx<'_> {
    /// Makes `e` one accessibility node with what it holds (`on`), or a node with its
    /// descendants' nodes below it again (`!on`), as Compose's `mergeDescendants` and Flutter's
    /// `MergeSemantics`: a card, a list row or a tappable row is read and focused as one thing.
    ///
    /// - **Its name.** Without a bound [label](crate::Semantics::label), `e`'s label is what its
    ///   merged descendants say, joined with ", " in reading order (depth first through the
    ///   element tree, each element's [on-top](Self::set_on_top) children after its others):
    ///   each one's label, then the value of a [`Role::Label`](crate::Role::Label) (a text's
    ///   text). Empty texts add nothing; with nothing to read, `e` has no label. A bound label
    ///   wins. Whether a descendant is painted, culled or scrolled out of its box does not
    ///   change the name; a [hidden](crate::Semantics::hidden) or faded-out one, and all it
    ///   holds, add nothing.
    /// - **Its own semantics stay**: role, value, states and actions. A merged element with a
    ///   name and no role of its own ([`Role::Group`](crate::Role::Group)) is a group node that
    ///   services read, not a container they pass through; with no name it stays such a
    ///   container.
    /// - **Its descendants leave the tree**, except those that stand on their own, which stay
    ///   below it with their own nodes and add nothing to its name: an element with a tap or
    ///   [activate](Self::on_activate) handler (disabled or not), an
    ///   [adjustable](Self::on_adjust) or [paging](Self::on_scroll_page) one, a
    ///   [text input](Self::text_input), one with [extra actions](Self::accessibility_action),
    ///   a [live](crate::Semantics::live) or [modal](crate::Semantics::modal) one, a container
    ///   of a set (a [list](crate::Role::List), [radio group](crate::Role::RadioGroup),
    ///   [tab list](crate::Role::TabList), [menu](crate::Role::Menu) or
    ///   [list box](crate::Role::ListBox), which keeps its set size and its items), another
    ///   merged element (it is one node of its own, as Compose keeps a clickable child out of
    ///   its parent's merge), and a text that may be a secret
    ///   ([`TextStyle::sensitive`](framebind_text::TextStyle::sensitive), or the editor of a
    ///   secret field or buffer). A secret's text and a text input's text and label never join
    ///   a name; what such an element holds stays below it as it would without the merge.
    ///
    /// The flag changes only the accessibility tree: no relayout or repaint follows it, and the
    /// next accessibility update carries the change, as a routine one, with no frame. The name
    /// is made when the tree is built, which happens on a change only, never on a steady frame.
    ///
    /// A merged element that gets no node of its own in a build (clipped to nothing, say)
    /// merges nothing then: what is painted inside it is placed as without the merge.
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
