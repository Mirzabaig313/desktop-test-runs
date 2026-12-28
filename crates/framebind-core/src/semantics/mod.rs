//! What an element means to accessibility services: its [`Semantics`], or the defaults from its
//! content and handlers, and the actions a service may take on it.

use std::fmt;

use crate::element::{ActivateHandler, Element, ElementId, TextContent, Tree, wipe};

pub use range::RangeValue;

mod range;

/// What kind of thing an element is to an accessibility service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[non_exhaustive]
pub enum Role {
    /// No meaning of its own: its children are read in its place. An element with a name that
    /// merges its children (`BuildCx::set_merge_semantics`) is read as one group.
    #[default]
    Group,
    /// Text that names or describes something.
    Label,
    /// A heading. Screen readers can jump between headings.
    Heading,
    /// Something that acts when activated.
    Button,
    /// An on/off control. Its state is [`Semantics::toggled`].
    Switch,
    /// A picture or an icon. [`Semantics::label`] says what it shows.
    Image,
    /// A scrolling container.
    ScrollView,
    /// A list. [`Semantics::set_size`] is its number of items.
    List,
    /// An item of a [`Role::List`]. [`Semantics::position`] is its index.
    ListItem,
    /// A dialog over the rest of the screen.
    Dialog,
    /// A spinner, or a progress bar whose [`Semantics::value`] says how far it is.
    ProgressIndicator,
    /// A checkbox. Its state is [`Semantics::toggled`], or [`Semantics::mixed`] when it stands for
    /// a set of which only some items are checked.
    Checkbox,
    /// A set of [`Role::Radio`]s of which at most one is chosen. [`Semantics::set_size`] is their
    /// number.
    RadioGroup,
    /// One choice of a [`Role::RadioGroup`]. [`Semantics::toggled`] says whether it is chosen, and
    /// [`Semantics::position`] is its index.
    Radio,
    /// A value picked from a range. [`Semantics::range`] has the numbers and [`Semantics::value`]
    /// the value as it is read out. A user changes it through
    /// [`BuildCx::on_adjust`](crate::BuildCx::on_adjust).
    Slider,
    /// A horizontal row of [`Role::Tab`]s, of which one is shown.
    TabList,
    /// One tab of a [`Role::TabList`]. [`Semantics::selected`] says whether it is shown.
    Tab,
    /// A list of commands, made of [`Role::MenuItem`]s.
    Menu,
    /// One command of a [`Role::Menu`].
    MenuItem,
    /// A list to choose from, made of [`Role::ListBoxOption`]s.
    ListBox,
    /// One option of a [`Role::ListBox`]. [`Semantics::selected`] says whether it is chosen.
    ListBoxOption,
}

/// Whether a screen reader announces changes of an element that the user is not on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[non_exhaustive]
pub enum LiveRegion {
    /// Changes are read only when the user reaches the element.
    #[default]
    Off,
    /// Announced when the user is idle. For a status line or an error under a field.
    Polite,
}

/// How soon a change of the accessibility tree must reach a service (see
/// [`App::accessibility_urgency`](crate::App::accessibility_urgency)).
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessibilityChange {
    /// Nothing changed, or the change waits for the frame that paints it.
    None,
    /// A change of layout, scroll position, structure or semantics. It may wait for the platform's
    /// own interval, so that a scroll does not rebuild the tree on every frame.
    Routine,
    /// A change a screen reader follows as it happens: the focus, a text input's text, kind or
    /// selection, a live region, an [announcement](crate::announce), or the result of an
    /// accessibility action.
    Urgent,
}

/// What an element tells accessibility services. A text input takes its role from its
/// [`InputConfig`](crate::InputConfig) and its value from its buffer.
#[derive(Clone, PartialEq)]
pub struct Semantics {
    /// What kind of thing the element is.
    pub role: Role,
    /// The name that is read out. On a text input it is also the placeholder, so some services read
    /// it twice while the input is empty.
    pub label: Option<String>,
    /// A value read with the label, such as a status or a count.
    pub value: Option<String>,
    /// Leaves out this element and its subtree.
    pub hidden: bool,
    /// Shown but not usable now. Services say so, the keyboard focus skips it, and it takes no
    /// accessibility actions. Touch handlers still run, so a disabled widget must ignore taps
    /// itself.
    pub disabled: bool,
    /// On or off, for a [`Role::Switch`] or a [`Role::Checkbox`], and whether a [`Role::Radio`] is
    /// chosen.
    pub toggled: Option<bool>,
    /// Partly on, for a [`Role::Checkbox`] over a set of which only some items are checked. It
    /// replaces the on or off of [`Semantics::toggled`], which must be `Some`. Android reads it as
    /// "Partially checked" from API 30 on. Below API 36 the node itself counts as not checked.
    pub mixed: bool,
    /// Whether the element is the selected one of a set, such as a [`Role::Tab`] or a
    /// [`Role::ListBoxOption`].
    pub selected: Option<bool>,
    /// Whether changes are announced while the user is elsewhere.
    pub live: LiveRegion,
    /// The number of items of a [`Role::List`], built or not, or of the radios or tabs of a group.
    pub set_size: Option<usize>,
    /// The zero-based index of a [`Role::ListItem`], a [`Role::Radio`] or a [`Role::Tab`].
    pub position: Option<usize>,
    /// The numbers of a [`Role::Slider`] or a [`Role::ProgressIndicator`]. [`Semantics::value`] is
    /// what is read out. On an [adjustable](crate::BuildCx::on_adjust) element, values set by a
    /// service are clamped to this range, and the adjusting keys use it.
    pub range: Option<RangeValue>,
    /// Whether the element shows a focus ring while it has the [focus](crate::Env::focus) and the
    /// last input was a key. True by default. Turn it off for an element that shows its focus
    /// itself, such as a text field with a border. A [disabled](Semantics::disabled) element shows
    /// no ring.
    ///
    /// [`Visual::focus_ring`](crate::Visual::focus_ring) and the fields after it set how the ring
    /// looks.
    pub focus_ring: bool,
    /// While this element is shown, everything outside its subtree leaves the accessibility tree
    /// and the focus order, as behind a modal dialog. When several are shown, the one painted last
    /// counts. Touch is not affected: cover what is behind with a scrim to keep touches off it.
    pub modal: bool,
    /// The error message a widget shows for this element, such as a field's validation error. Never
    /// put the element's own text in it.
    pub error: Option<String>,
    /// Whether the part that the element opens is shown, for an expander, a tree row or a button
    /// that opens a menu. `None` for an element that opens nothing. A service's expand or collapse
    /// action runs as a click ([`App::accessibility_action`](crate::App::accessibility_action)), so
    /// the click handler has to toggle it. No host passes the state or the actions on yet.
    pub expanded: Option<bool>,
}

impl Default for Semantics {
    fn default() -> Self {
        Semantics {
            role: Role::Group,
            label: None,
            value: None,
            hidden: false,
            disabled: false,
            toggled: None,
            mixed: false,
            selected: None,
            live: LiveRegion::Off,
            set_size: None,
            position: None,
            range: None,
            focus_ring: true,
            modal: false,
            error: None,
            expanded: None,
        }
    }
}

impl fmt::Debug for Semantics {
    /// Prints the length of each text instead of the text. Destructured, so that a new field cannot
    /// be forgotten.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Semantics {
            role,
            label,
            value,
            hidden,
            disabled,
            toggled,
            mixed,
            selected,
            live,
            set_size,
            position,
            range,
            focus_ring,
            modal,
            error,
            expanded,
        } = self;
        let len = |text: &Option<String>| text.as_ref().map(String::len);
        f.debug_struct("Semantics")
            .field("role", role)
            .field("label_len", &len(label))
            .field("value_len", &len(value))
            .field("hidden", hidden)
            .field("disabled", disabled)
            .field("toggled", toggled)
            .field("mixed", mixed)
            .field("selected", selected)
            .field("live", live)
            .field("set_size", set_size)
            .field("position", position)
            .field("range", range)
            .field("focus_ring", focus_ring)
            .field("modal", modal)
            .field("error_len", &len(error))
            .field("expanded", expanded)
            .finish()
    }
}

/// The direction of an accessibility scroll. See
/// [`BuildCx::on_scroll_page`](crate::BuildCx::on_scroll_page).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScrollStep {
    /// One page up or left.
    Back,
    /// One page down or right.
    Forward,
}

/// A change that a user asks of an adjustable element (see
/// [`BuildCx::on_adjust`](crate::BuildCx::on_adjust)). The element decides how far a step goes.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Adjust {
    /// One step up, from an accessibility service or the Right or Up key.
    Increment,
    /// One step down, from an accessibility service or the Left or Down key.
    Decrement,
    /// This value, clamped to the element's [range](Semantics::range). It comes from a service, or
    /// from a key that asks for an end or a page step.
    Set(f32),
}

/// An extra action of an element (see
/// [`BuildCx::accessibility_action`](crate::BuildCx::accessibility_action)).
pub(crate) struct A11yAction {
    pub label: String,
    /// `None` while it runs. It is taken out so that the tree is not borrowed.
    pub run: Option<ActivateHandler>,
}

/// The semantics of an element without bound ones.
fn defaults(e: &Element) -> Semantics {
    if let Some(text) = &e.text {
        return Semantics {
            role: Role::Label,
            // An editor can hold a revealed secret. Its text input gives the value, masked as
            // needed.
            value: text.edit.is_none().then(|| text.content.clone()),
            ..Semantics::default()
        };
    }
    if e.rare.on_tap.is_some() || e.rare.on_tap_at.is_some() || e.rare.on_press.is_some() {
        return Semantics {
            role: Role::Button,
            ..Semantics::default()
        };
    }
    Semantics::default()
}

impl Semantics {
    fn wipe_words(&mut self) {
        for words in [&mut self.label, &mut self.value, &mut self.error]
            .into_iter()
            .flatten()
        {
            wipe(words);
        }
    }
}

impl Element {
    fn shows_secret_text(&self) -> bool {
        self.text.as_ref().is_some_and(TextContent::holds_secret)
    }
}

impl Drop for Element {
    /// The label beside a secret text can be a copy of that text.
    fn drop(&mut self) {
        if self.shows_secret_text()
            && let Some(semantics) = self.semantics.as_mut()
        {
            semantics.wipe_words();
        }
    }
}

impl Tree {
    /// The bound semantics or the defaults. `None` once `id` is removed.
    pub(crate) fn semantics_of(&self, id: ElementId) -> Option<Semantics> {
        let e = self.elements.get(id)?;
        Some(
            e.semantics
                .as_deref()
                .cloned()
                .unwrap_or_else(|| defaults(e)),
        )
    }

    /// When the element's text holds a secret, the texts of the value that is not kept are wiped,
    /// because they can be copies of it.
    pub(crate) fn set_semantics(&mut self, id: ElementId, mut semantics: Semantics) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        if e.semantics.as_deref() != Some(&semantics) {
            // A live region is announced at once.
            let live = |s: &Semantics| s.live != LiveRegion::Off;
            self.a11y_urgent |= e.semantics.as_deref().is_some_and(live) || live(&semantics);
            let old = match e.semantics.as_deref_mut() {
                Some(kept) => Some(std::mem::replace(kept, semantics)),
                None => {
                    e.semantics = Some(Box::new(semantics));
                    None
                }
            };
            if let Some(mut old) = old.filter(|_| e.shows_secret_text()) {
                old.wipe_words();
            }
            self.a11y_dirty = true;
        } else if e.shows_secret_text() {
            semantics.wipe_words();
        }
    }

    pub(crate) fn set_scroll_position(&mut self, id: ElementId, position: (f32, f32)) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        // By bits, so that a NaN written twice is no change.
        let bits = |(a, b): (f32, f32)| (a.to_bits(), b.to_bits());
        if e.rare.scroll_position.map(bits) != Some(bits(position)) {
            e.rare.scroll_position = Some(position);
            self.a11y_dirty = true;
        }
    }

    pub(crate) fn set_a11y_action_label(&mut self, id: ElementId, index: usize, label: String) {
        let Some(action) = self
            .elements
            .get_mut(id)
            .and_then(|e| e.rare.made()?.a11y_actions.get_mut(index))
        else {
            return;
        };
        if action.label != label {
            action.label = label;
            self.a11y_dirty = true;
        }
    }
}

#[cfg(test)]
mod tests;
