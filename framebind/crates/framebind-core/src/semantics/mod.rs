//! What an element means to accessibility services: its [`Semantics`], bound with
//! [`BuildCx::bind_semantics`](crate::BuildCx::bind_semantics), or the defaults its content and handlers
//! give it, plus the actions a service may take on it besides a tap
//! ([`BuildCx::on_activate`](crate::BuildCx::on_activate),
//! [`BuildCx::on_scroll_page`](crate::BuildCx::on_scroll_page),
//! [`BuildCx::accessibility_action`](crate::BuildCx::accessibility_action)).
//!
//! These types name no platform: the accessibility tree is built from them elsewhere.

use std::fmt;

use crate::element::{ActivateHandler, Element, ElementId, TextContent, Tree, wipe};

pub use range::RangeValue;

mod range;

/// What kind of thing an element is, to an accessibility service. More roles may come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[non_exhaustive]
pub enum Role {
    /// No meaning of its own: its children are read in its place. A merged element with a name
    /// (`BuildCx::set_merge_semantics`) is read as one group.
    #[default]
    Group,
    /// Text that names or describes something.
    Label,
    /// A heading: a screen reader can move from heading to heading.
    Heading,
    /// Something that acts when activated.
    Button,
    /// An on/off control; its state is [`Semantics::toggled`].
    Switch,
    /// A picture or icon; its [`Semantics::label`] says what it shows.
    Image,
    /// A scrolling container.
    ScrollView,
    /// A list; [`Semantics::set_size`] gives the number of items.
    List,
    /// An item of a [`Role::List`]; [`Semantics::position`] gives its index.
    ListItem,
    /// A dialog over the rest of the screen.
    Dialog,
    /// Shows that something is under way: a spinner, or a bar whose
    /// [`Semantics::value`] says how far it has got.
    ProgressIndicator,
    /// A box that is checked or not; its state is [`Semantics::toggled`], and
    /// [`Semantics::mixed`] when it stands for a set of which only some are checked.
    Checkbox,
    /// A set of [`Role::Radio`]s of which at most one is chosen; [`Semantics::set_size`] gives
    /// the number of radios.
    RadioGroup,
    /// One choice of a [`Role::RadioGroup`]: [`Semantics::toggled`] says whether it is the
    /// chosen one, [`Semantics::position`] gives its index.
    Radio,
    /// A value picked from a range: [`Semantics::range`] gives the numbers, and
    /// [`Semantics::value`] the value as it is read out. A user changes it through
    /// [`BuildCx::on_adjust`](crate::BuildCx::on_adjust).
    Slider,
    /// A row of [`Role::Tab`]s, of which one is shown. Services take it as horizontal.
    TabList,
    /// One tab of a [`Role::TabList`]; [`Semantics::selected`] says whether it is the shown one.
    Tab,
    /// A list of commands, such as a pop-up menu, made of [`Role::MenuItem`]s.
    Menu,
    /// One command of a [`Role::Menu`].
    MenuItem,
    /// A list to choose from, made of [`Role::ListBoxOption`]s.
    ListBox,
    /// One option of a [`Role::ListBox`]; [`Semantics::selected`] says whether it is chosen.
    ListBoxOption,
}

/// Whether a service announces changes to an element without the user moving to it. More
/// levels may come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[non_exhaustive]
pub enum LiveRegion {
    /// Changes are read only when the user reaches the element.
    #[default]
    Off,
    /// Announced when the user is idle (a status line, an error under a field).
    Polite,
}

/// How soon a change of the accessibility tree must reach a service (see
/// [`App::accessibility_urgency`](crate::App::accessibility_urgency)). Platforms send continuous
/// changes (a scroll, an animation, a list filling in) at most once per their own interval, as
/// Android's views do, and the rest at once.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessibilityChange {
    /// Nothing changed, or the change waits for the frame that paints it.
    None,
    /// Layout, scroll positions, structure or semantics: it may wait for the platform's
    /// interval, so a scroll or an animation is not rebuilt on every frame.
    Routine,
    /// The focus, a text input's text, kind or selection, a live region, an
    /// [announcement](crate::announce), or what an accessibility action did: a screen reader
    /// follows these as they happen.
    Urgent,
}

/// What an element tells accessibility services. Text inputs get their roles from their
/// [`InputConfig`](crate::InputConfig), not from [`Role`], and their values from their buffers.
#[derive(Clone, PartialEq)]
pub struct Semantics {
    /// What kind of thing the element is.
    pub role: Role,
    /// The name read out. On a text input it is also the placeholder (the text the input
    /// shows while it is empty), as a text input has no other name: platforms read it as a
    /// hint (Android) and drop the placeholder once there is text, and the name stays.
    /// Adapters that expose both may read a text input's name twice while it is empty.
    pub label: Option<String>,
    /// A value read with the label, such as a status or a count.
    pub value: Option<String>,
    /// This element and its subtree are left out.
    pub hidden: bool,
    /// Shown but not usable now: services say so, it leaves the keyboard's focus order, and it
    /// takes no accessibility actions (a screen reader cannot click it). Touch handlers still
    /// run: a pointer tap still reaches `on_tap`, so a disabled widget removes or ignores its own
    /// tap handler.
    pub disabled: bool,
    /// On or off, for an element that toggles (a [`Role::Switch`] or a [`Role::Checkbox`]), or
    /// whether a [`Role::Radio`] is the chosen one.
    pub toggled: Option<bool>,
    /// Partly on: a [`Role::Checkbox`] over a set of which only some items are checked. While
    /// it is true and [`Semantics::toggled`] is `Some`, the node carries AccessKit's
    /// `Toggled::Mixed` in place of on or off. The Android adapter gives it the state
    /// description "Partially checked" from API 30, and from API 36 the partial checked state
    /// beside it; below API 36 the node is not checked. The Apple mapping gives it the value
    /// "2", a mixed checkbox's. False by default.
    pub mixed: bool,
    /// Whether the element is the selected one of a set (a [`Role::Tab`], a
    /// [`Role::ListBoxOption`], a navigation item).
    pub selected: Option<bool>,
    /// Whether changes are announced without the user moving to the element.
    pub live: LiveRegion,
    /// On a [`Role::List`]: the number of items, built or not. On a [`Role::RadioGroup`] or a
    /// [`Role::TabList`]: the number of radios or tabs.
    pub set_size: Option<usize>,
    /// On a [`Role::ListItem`], a [`Role::Radio`] or a [`Role::Tab`]: its zero-based index.
    pub position: Option<usize>,
    /// On a [`Role::Slider`] (or a [`Role::ProgressIndicator`]): its value between its ends and
    /// its step, as numbers; [`Semantics::value`] stays what is read out. See [`RangeValue`]
    /// for when the numbers reach the tree. The Android adapter keeps the range beside a
    /// [`Semantics::value`] and gives that value as the state description (from API 30). On an
    /// [adjustable](crate::BuildCx::on_adjust) element it is also the range that a service's
    /// set value is clamped into and that the adjustable keys read.
    pub range: Option<RangeValue>,
    /// Whether the app paints a focus ring around the element while it has the
    /// [focus](crate::Env::focus) and the last input was a key, as Android shows keyboard
    /// focus (touch and accessibility clicks hide it again). True by default; an element that
    /// shows its focus itself (a text field's border) turns it off. A
    /// [disabled](Semantics::disabled) element shows no ring, even while it keeps the focus.
    /// The ring is 2 dp wide and 2 dp outside the element's box unless its
    /// [`Visual::focus_ring_width`](crate::Visual::focus_ring_width) and
    /// [`Visual::focus_ring_offset`](crate::Visual::focus_ring_offset) say otherwise, in its
    /// [`Visual::focus_ring`](crate::Visual::focus_ring) colour.
    pub focus_ring: bool,
    /// While this element is shown (painted, and neither it nor an ancestor hidden or faded
    /// out), everything outside its subtree is left out of the accessibility tree and of the
    /// focus order, as a modal dialog makes what is behind it unreachable: a service can
    /// neither read nor act on it, and Tab and the arrows stay inside. When several are shown,
    /// the one painted last counts. It changes nothing on screen and nothing for touch: cover
    /// what is behind (a scrim) to keep touches off it. False by default.
    pub modal: bool,
    /// Shown but not accepted: the message a widget shows for this element (a field's
    /// validation error). Services read it as an error of the element, not as its name. Never
    /// put the element's own text in it.
    pub error: Option<String>,
    /// Whether the element shows the part it opens and closes, for a disclosure (an expander's
    /// row, a tree row, a button that opens a menu): `Some(true)` open, `Some(false)` closed,
    /// `None` for an element that opens nothing. The node carries AccessKit's expanded state and
    /// offers its expand action on a closed one and its collapse action on an open one, which
    /// [`App::accessibility_action`](crate::App::accessibility_action) runs as a click, so the
    /// element's click handler toggles it; a disabled element offers neither. No host exposes
    /// the state or the actions; the element works through Click. `None` by default.
    pub expanded: Option<bool>,
}

impl Default for Semantics {
    /// A [`Role::Group`] with nothing set but the [focus ring](Semantics::focus_ring).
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
    /// Every field as a derive prints it, but each text as its length. Destructured, so a new
    /// field cannot be left out.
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

/// Which way an accessibility scroll goes: one page back (up or left) or forward (down or
/// right). See [`BuildCx::on_scroll_page`](crate::BuildCx::on_scroll_page).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScrollStep {
    /// One page back (up or left).
    Back,
    /// One page forward (down or right).
    Forward,
}

/// What a user asks of an adjustable element (see
/// [`BuildCx::on_adjust`](crate::BuildCx::on_adjust)): a step up, a step down, or a value.
/// How far a step goes is the element's own choice: core reports only the request.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Adjust {
    /// One step up: an accessibility service's increment, or Right or Up.
    Increment,
    /// One step down: an accessibility service's decrement, or Left or Down.
    Decrement,
    /// This value, inside the element's [range](Semantics::range): a service's value, clamped
    /// into the range, or the end or the page step a key asks for.
    Set(f32),
}

/// An extra action on an element (see
/// [`BuildCx::accessibility_action`](crate::BuildCx::accessibility_action)).
pub(crate) struct A11yAction {
    /// The label's binding writes it.
    pub label: String,
    /// `None` only while it runs, so it runs with no tree borrow held.
    pub run: Option<ActivateHandler>,
}

/// The semantics an element has when none were bound.
fn defaults(e: &Element) -> Semantics {
    if let Some(text) = &e.text {
        return Semantics {
            role: Role::Label,
            // An editor's content may be a revealed secret: its value comes from its text
            // input, masked as needed, never from here.
            value: text.edit.is_none().then(|| text.content.clone()),
            ..Semantics::default()
        };
    }
    if e.on_tap.is_some() || e.on_tap_at.is_some() || e.on_press.is_some() {
        return Semantics {
            role: Role::Button,
            ..Semantics::default()
        };
    }
    Semantics::default()
}

impl Semantics {
    /// Wipes every text in it.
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
    /// Whether the element's own text holds a secret ([`TextContent::holds_secret`]).
    fn shows_secret_text(&self) -> bool {
        self.text.as_ref().is_some_and(TextContent::holds_secret)
    }
}

impl Drop for Element {
    /// The words bound beside a secret text may be that text (`Text::sensitive` in a heading's
    /// style): wiped, as the text's own copy is.
    fn drop(&mut self) {
        if self.shows_secret_text()
            && let Some(semantics) = self.semantics.as_mut()
        {
            semantics.wipe_words();
        }
    }
}

impl Tree {
    /// `id`'s semantics: the bound ones, or else its defaults. `None` once `id` is removed.
    pub(crate) fn semantics_of(&self, id: ElementId) -> Option<Semantics> {
        let e = self.elements.get(id)?;
        Some(e.semantics.clone().unwrap_or_else(|| defaults(e)))
    }

    /// Binds `id`'s semantics; a change marks the tree for accessibility only. The words of a
    /// replaced value, and of one equal to the bound one, are wiped when the element's text holds a
    /// secret, since they may be that text.
    pub(crate) fn set_semantics(&mut self, id: ElementId, mut semantics: Semantics) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        if e.semantics.as_ref() != Some(&semantics) {
            // A live element's change is announced: it goes out at once.
            let live = |s: &Semantics| s.live != LiveRegion::Off;
            self.a11y_urgent |= e.semantics.as_ref().is_some_and(live) || live(&semantics);
            let old = e.semantics.replace(semantics);
            if let Some(mut old) = old.filter(|_| e.shows_secret_text()) {
                old.wipe_words();
            }
            self.a11y_dirty = true;
        } else if e.shows_secret_text() {
            semantics.wipe_words();
        }
    }

    /// Sets `id`'s scroll position; a change marks the tree for accessibility only.
    pub(crate) fn set_scroll_position(&mut self, id: ElementId, position: (f32, f32)) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        // Compared by bits, so a NaN written twice is no change.
        let bits = |(a, b): (f32, f32)| (a.to_bits(), b.to_bits());
        if e.scroll_position.map(bits) != Some(bits(position)) {
            e.scroll_position = Some(position);
            self.a11y_dirty = true;
        }
    }

    /// Sets the label of `id`'s action number `index`.
    pub(crate) fn set_a11y_action_label(&mut self, id: ElementId, index: usize, label: String) {
        let Some(action) = self
            .elements
            .get_mut(id)
            .and_then(|e| e.a11y_actions.get_mut(index))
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
