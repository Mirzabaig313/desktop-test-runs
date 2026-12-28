use accesskit::{Node, NodeId, Rect, Role};

/// What to look for in the accessibility tree: an exact label, a role, or both.
///
/// The role is an [`accesskit::Role`], which this crate re-exports.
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

    /// Also requires this role.
    #[must_use]
    pub fn and_role(mut self, role: Role) -> Finder {
        self.role = Some(role);
        self
    }

    pub(crate) fn matches(&self, node: &Node) -> bool {
        self.label
            .as_deref()
            .is_none_or(|l| node.label() == Some(l))
            && self.role.is_none_or(|r| node.role() == r)
    }

    pub(crate) fn wanted_label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub(crate) fn wanted_role(&self) -> Option<Role> {
        self.role
    }

    /// Names the finder in a failure message: `label "Save" and role Button`.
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
/// It leaves out the node's value, so a failure message cannot print it. Read the value with
/// [`TestApp::value_of`](crate::TestApp::value_of).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FoundNode {
    /// The node's id in the tree it was found in.
    pub id: NodeId,
    /// The node's role.
    pub role: Role,
    /// The node's label.
    pub label: Option<String>,
    /// The node's painted box in absolute dp. Empty for a node with no size, such as an
    /// announcement.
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
