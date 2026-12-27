//! What a test looks for in the accessibility tree, and what it finds.

use accesskit::{Node, NodeId, Rect, Role};

/// What to look for in the accessibility tree: a label, a role, or both. A finder matches a node
/// whose label equals the given one exactly and whose role is the given one.
///
/// The role is the one the tree carries, an [`accesskit::Role`] (the harness re-exports
/// `accesskit`).
///
/// ```
/// use framebind_test::Finder;
/// use framebind_test::accesskit::Role;
///
/// let save = Finder::label("Save");
/// let save_button = Finder::label("Save").and_role(Role::Button);
/// let any_dialog = Finder::role(Role::Dialog);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finder {
    label: Option<String>,
    role: Option<Role>,
}

impl Finder {
    /// Nodes with exactly this label.
    pub fn label(label: &str) -> Finder {
        Finder {
            label: Some(label.to_owned()),
            role: None,
        }
    }

    /// Nodes with this role, whatever their label.
    pub fn role(role: Role) -> Finder {
        Finder {
            label: None,
            role: Some(role),
        }
    }

    /// Also requires this role: `Finder::label("Save").and_role(Role::Button)`.
    #[must_use]
    pub fn and_role(mut self, role: Role) -> Finder {
        self.role = Some(role);
        self
    }

    /// Whether `node` has this finder's label and role.
    pub(crate) fn matches(&self, node: &Node) -> bool {
        self.label
            .as_deref()
            .is_none_or(|l| node.label() == Some(l))
            && self.role.is_none_or(|r| node.role() == r)
    }

    /// The finder's label, if it has one.
    pub(crate) fn wanted_label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// The finder's role, if it has one.
    pub(crate) fn wanted_role(&self) -> Option<Role> {
        self.role
    }

    /// How a failure names the finder: `label "Save" and role Button`.
    pub(crate) fn describe(&self) -> String {
        match (&self.label, self.role) {
            (Some(label), Some(role)) => format!("label {label:?} and role {role:?}"),
            (Some(label), None) => format!("label {label:?}"),
            (None, Some(role)) => format!("role {role:?}"),
            (None, None) => "no condition".to_owned(),
        }
    }
}

/// A node a [`Finder`] found.
///
/// It holds what a test needs to act on the node, and not its value: read that with
/// `TestApp::value_of`, so a failure message never has to print it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FoundNode {
    /// The node's id in the tree it was found in.
    pub id: NodeId,
    /// The node's role.
    pub role: Role,
    /// The node's label.
    pub label: Option<String>,
    /// The node's painted box in absolute dp, or an empty rectangle for a node with no size (an
    /// announcement).
    pub bounds_dp: Rect,
    /// The node is shown but not usable.
    pub disabled: bool,
}

impl FoundNode {
    pub(crate) fn of(id: NodeId, node: &Node) -> FoundNode {
        FoundNode {
            id,
            role: node.role(),
            label: node.label().map(str::to_owned),
            bounds_dp: node.bounds().unwrap_or(Rect::ZERO),
            disabled: node.is_disabled(),
        }
    }

    /// The middle of the node's box, in dp: where a tap lands.
    pub fn middle_dp(&self) -> (f32, f32) {
        let b = self.bounds_dp;
        (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    }
}
