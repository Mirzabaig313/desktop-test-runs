// Copyright 2025 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.
// Modified by the Framebind authors; PATCHES.md lists the changes.

// Derived from Chromium's accessibility abstraction.
// Copyright 2018 The Chromium Authors. All rights reserved.
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE.chromium file.

use accesskit::{Action, Live, Orientation, Role, Toggled};
use accesskit_consumer::NodeRef;
use jni::{Env, errors::Result, jni_sig, jni_str, objects::JObject, sys::jint};

use crate::{filters::filter, util::*};

pub(crate) fn add_action(env: &mut Env, node_info: &JObject, action: jint) -> Result<()> {
    // Note: We're using the deprecated addAction signature.
    // But this one is much easier to call from JNI since it uses
    // a simple integer constant. Revisit if Android ever gets strict
    // about prohibiting deprecated methods for applications targeting
    // newer SDKs.
    env.call_method(
        node_info,
        jni_str!("addAction"),
        jni_sig!("(I)V"),
        &[action.into()],
    )?;
    Ok(())
}

/// The state description of a mixed checkbox below API 36, where Android has
/// no partial checked state: the English text of Compose's own
/// (`R.string.indeterminate`). This adapter has no texts in the app's language.
pub(crate) const PARTIALLY_CHECKED: &str = "Partially checked";

/// The role description of a tab, which no Android class gives a node: the
/// English text of Compose's `Role.Tab` (`R.string.tab`). This adapter has no
/// texts in the app's language.
pub(crate) const TAB_ROLE_DESCRIPTION: &str = "Tab";

/// The extras `Bundle` of a node info.
fn extras<'local>(env: &mut Env<'local>, node_info: &JObject) -> Result<JObject<'local>> {
    env.call_method(
        node_info,
        jni_str!("getExtras"),
        jni_sig!("()Landroid/os/Bundle;"),
        &[],
    )?
    .l()
}

/// Android counts with `int`s; a larger count reads as the largest one.
fn saturating_jint(value: usize) -> jint {
    jint::try_from(value).unwrap_or(jint::MAX)
}

/// How a checkable node's state reaches Android.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CheckedCall {
    /// From API 36: `setChecked(int)` with a `CHECKED_STATE_*`, as `setChecked(boolean)` is
    /// deprecated there.
    State(jint),
    /// Below API 36: `setChecked(boolean)` (`false` for a mixed box), and the `CHECKED_STATE_*`
    /// in the extras key, for every state, as androidx's
    /// `AccessibilityNodeInfoCompat.setChecked(int)` writes it below 36.
    Boolean { checked: bool, state: jint },
}

pub(crate) struct NodeWrapper<'a>(pub(crate) &'a NodeRef<'a>);

impl<'a> NodeWrapper<'a> {
    fn is_editable(&self) -> bool {
        self.0.is_text_input() && !self.0.is_read_only()
    }

    fn is_enabled(&self) -> bool {
        !self.0.is_disabled()
    }

    fn is_focusable(&self) -> bool {
        self.0.is_focusable(&filter) && self.0.role() != Role::ScrollView
    }

    fn is_focused(&self) -> bool {
        self.0.is_focused()
    }

    fn is_password(&self) -> bool {
        self.0.is_password_input()
    }

    fn is_checkable(&self) -> bool {
        self.0.toggled().is_some()
    }

    /// `setChecked(boolean)`, below API 36. A mixed box is not checked, as
    /// Compose leaves a `ToggleableState.Indeterminate` node and androidx's
    /// `AccessibilityNodeInfoCompat.setChecked(CHECKED_STATE_PARTIAL)` sets it.
    fn is_checked(&self) -> bool {
        match self.0.toggled().unwrap() {
            Toggled::False => false,
            Toggled::True => true,
            Toggled::Mixed => false,
        }
    }

    /// `setChecked(int)`, from API 36, which has a partial state.
    pub(crate) fn checked_state(&self) -> jint {
        match self.0.toggled() {
            Some(Toggled::True) => CHECKED_STATE_TRUE,
            Some(Toggled::Mixed) => CHECKED_STATE_PARTIAL,
            Some(Toggled::False) | None => CHECKED_STATE_FALSE,
        }
    }

    fn is_scrollable(&self) -> bool {
        self.0.supports_action(Action::ScrollDown, &filter)
            || self.0.supports_action(Action::ScrollLeft, &filter)
            || self.0.supports_action(Action::ScrollRight, &filter)
            || self.0.supports_action(Action::ScrollUp, &filter)
    }

    fn is_selected(&self) -> bool {
        self.0.is_selected().unwrap_or(false)
    }

    pub(crate) fn range(&self) -> Option<Range> {
        // An edit text's value is what was typed, so it keeps 0.9.1's rule:
        // no range beside a value.
        if self.is_edit_text() && self.0.has_value() {
            return None;
        }
        Range::from_node(self.0)
    }

    fn supports_set_progress(&self) -> bool {
        self.range().is_some() && self.0.supports_action(Action::SetValue, &filter)
    }

    fn is_range_control(&self) -> bool {
        self.0.supports_increment(&filter) || self.0.supports_decrement(&filter)
    }

    /// Whether Android sees this node as an `EditText` (see `class_name`).
    fn is_edit_text(&self) -> bool {
        matches!(
            self.0.role(),
            Role::TextInput
                | Role::MultilineTextInput
                | Role::SearchInput
                | Role::EmailInput
                | Role::NumberInput
                | Role::PasswordInput
                | Role::PhoneNumberInput
                | Role::UrlInput
        )
    }

    /// The content description from API 30: a node with a range reads its
    /// value as its state description instead (see `state_description`).
    pub(crate) fn content_description(&self) -> Option<String> {
        let value = match self.range_value() {
            Some(_) => None,
            None => self.value_in_description(),
        };
        self.description_with(value)
    }

    /// The content description on API level `sdk_int`. Below API 30, which
    /// has no state description, a node with a range keeps its value here.
    pub(crate) fn content_description_at(&self, sdk_int: jint) -> Option<String> {
        if supports_state_description(sdk_int) {
            self.content_description()
        } else {
            self.description_with(self.value_in_description())
        }
    }

    /// The state description on API level `sdk_int` (none below API 30):
    /// `PARTIALLY_CHECKED` for a mixed box, as Compose gives
    /// `ToggleableState.Indeterminate` on every level, API 36 included, where
    /// the partial checked state goes beside it (a screen reader that does not
    /// read `getChecked()` still hears it); else the value of a node with a range,
    /// as a `SeekBar` or `ProgressBar` reads a state description set on it in
    /// place of its percentage.
    pub(crate) fn state_description(&self, sdk_int: jint) -> Option<String> {
        if !supports_state_description(sdk_int) {
            return None;
        }
        if self.0.toggled() == Some(Toggled::Mixed) {
            return Some(PARTIALLY_CHECKED.to_string());
        }
        self.range_value()
    }

    /// The value of a node with a range, which is its state description.
    fn range_value(&self) -> Option<String> {
        self.range()?;
        self.value_in_description()
    }

    /// What a live region's change is told by: its content description and
    /// the value of a node with a range. `None` when it has neither.
    pub(crate) fn live_text(&self) -> Option<(Option<String>, Option<String>)> {
        let spoken = (self.content_description(), self.range_value());
        (spoken.0.is_some() || spoken.1.is_some()).then_some(spoken)
    }

    /// The role description, for a role that no Android class names.
    pub(crate) fn role_description(&self) -> Option<&'static str> {
        (self.0.role() == Role::Tab).then_some(TAB_ROLE_DESCRIPTION)
    }

    /// The content description with `value` as the node's value.
    fn description_with(&self, value: Option<String>) -> Option<String> {
        // TalkBack reads an `EditText`'s content description in place of
        // its text, so the label of an edit text goes in its hint instead.
        if self.is_edit_text() {
            return None;
        }
        if self.0.label_comes_from_value() {
            // A label is named by its value; a name set on it is spoken first.
            return match (self.0.label(), self.0.value()) {
                (Some(label), Some(value)) if !value.is_empty() => {
                    Some(format!("{label}, {value}"))
                }
                (Some(label), _) => Some(label),
                (None, value) => value,
            };
        }
        // TalkBack speaks a non-text node's content description and not its
        // text, so its value is read only from here: "label, value".
        match (self.0.label(), value) {
            (Some(label), Some(value)) => Some(format!("{label}, {value}")),
            (label, value) => label.or(value),
        }
    }

    /// The value a non-text node (neither an edit text nor a node named by
    /// its value) shows, which goes into its content description instead of
    /// its text. `None` when empty. A `Document` or `Terminal` (or `Label`)
    /// node with text runs keeps its document's text as text (see `text`);
    /// when it is single-line its value falls back to that text too, so it
    /// is read in both. `framebind-core` gives no such node text runs.
    fn value_in_description(&self) -> Option<String> {
        if self.is_edit_text() || self.0.label_comes_from_value() {
            return None;
        }
        self.0.value().filter(|value| !value.is_empty())
    }

    /// The hint of an edit text, as Material's `TextInputLayout` builds it:
    /// the label, then the placeholder while it is shown (the consumer
    /// exposes a placeholder only while the input is empty), joined by a
    /// comma. A placeholder that repeats the label is read once. A password
    /// input's hint holds no more than this, never its value.
    pub(crate) fn hint_text(&self) -> Option<String> {
        if !self.is_edit_text() {
            return None;
        }
        let label = self.0.label().filter(|label| !label.is_empty());
        let placeholder = self.0.placeholder().filter(|placeholder| {
            !placeholder.is_empty() && label.as_deref() != Some(*placeholder)
        });
        match (label, placeholder) {
            (Some(label), Some(placeholder)) => Some(format!("{label}, {placeholder}")),
            (label, placeholder) => label.or_else(|| placeholder.map(str::to_string)),
        }
    }

    /// The error of an invalid node: its description, which `framebind-core`
    /// sets to a field's error message. Read from the description only, never
    /// from the value, so a password input's value never becomes an error.
    pub(crate) fn error_text(&self) -> Option<String> {
        self.0.data().invalid()?;
        self.0.description()
    }

    /// The nearest ancestor that holds the size of the set this node is in.
    fn set_container(&self) -> Option<NodeRef<'a>> {
        let mut parent = self.0.filtered_parent(&filter);
        while let Some(node) = parent {
            if node.size_of_set().is_some() {
                return Some(node);
            }
            parent = node.filtered_parent(&filter);
        }
        None
    }

    /// The rows and columns of the collection that this node holds the size
    /// of: one column of `size_of_set` rows, or one row when it is
    /// horizontal.
    pub(crate) fn collection_info(&self) -> Option<(jint, jint)> {
        let size = saturating_jint(self.0.size_of_set()?);
        if self.0.orientation() == Some(Orientation::Horizontal) {
            Some((1, size))
        } else {
            Some((size, 1))
        }
    }

    /// The row and column of this item in its collection. Both AccessKit's
    /// `position_in_set` and Android's indices are zero-based.
    pub(crate) fn collection_item_info(&self) -> Option<(jint, jint)> {
        let position = saturating_jint(self.0.position_in_set()?);
        let horizontal = self
            .set_container()
            .is_some_and(|container| container.orientation() == Some(Orientation::Horizontal));
        if horizontal {
            Some((0, position))
        } else {
            Some((position, 0))
        }
    }

    fn url(&self) -> Option<&str> {
        if self.0.supports_url() || self.0.role() == Role::Image {
            self.0.url()
        } else {
            None
        }
    }

    pub(crate) fn text(&self) -> Option<String> {
        // Only an edit text keeps its value as text: other nodes read theirs
        // in the content description, and it is not repeated here. A
        // `Document` or `Terminal` (or `Label`) node with text runs keeps its
        // document's text below; when it is single-line its value falls back
        // to that text too, so it is read in both. `framebind-core` gives no such
        // node text runs.
        if !self.0.label_comes_from_value() && self.is_edit_text() {
            if let Some(value) = self.0.value() {
                return Some(value);
            }
        }
        self.0
            .supports_text_ranges()
            .then(|| self.0.document_range().text())
    }

    pub(crate) fn text_selection(&self) -> Option<(usize, usize)> {
        if !self.is_focused() {
            return None;
        }
        self.0.text_selection().map(|range| {
            (
                range.start().to_global_utf16_index(),
                range.end().to_global_utf16_index(),
            )
        })
    }

    fn class_name(&self) -> &str {
        if self.is_edit_text() {
            return "android.widget.EditText";
        }
        match self.0.role() {
            Role::Slider => "android.widget.SeekBar",
            Role::ColorWell
            | Role::ComboBox
            | Role::EditableComboBox
            | Role::DateInput
            | Role::DateTimeInput
            | Role::WeekInput
            | Role::MonthInput
            | Role::TimeInput => "android.widget.Spinner",
            Role::Button => {
                if self.0.supports_toggle() {
                    "android.widget.ToggleButton"
                } else {
                    "android.widget.Button"
                }
            }
            Role::PdfActionableHighlight => "android.widget.Button",
            Role::CheckBox => "android.widget.CheckBox",
            Role::RadioButton => "android.widget.RadioButton",
            Role::RadioGroup => "android.widget.RadioGroup",
            Role::Switch => "android.widget.ToggleButton",
            Role::Canvas | Role::Image | Role::SvgRoot => "android.widget.ImageView",
            Role::Meter | Role::ProgressIndicator => "android.widget.ProgressBar",
            Role::TabList => "android.widget.TabWidget",
            Role::Grid | Role::Table | Role::TreeGrid => "android.widget.GridView",
            Role::DescriptionList | Role::List | Role::ListBox | Role::ScrollView => {
                "android.widget.ListView"
            }
            Role::Dialog => "android.app.Dialog",
            Role::RootWebArea => "android.webkit.WebView",
            Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio => {
                "android.view.MenuItem"
            }
            Role::Label => "android.widget.TextView",
            // Android's own choice rows (`simple_list_item_single_choice`,
            // `simple_spinner_dropdown_item`) are `CheckedTextView`s, and its
            // pop-up menu's list (`MenuPopupWindow`) is a `ListView`.
            Role::ListBoxOption => "android.widget.CheckedTextView",
            Role::Menu => "android.widget.ListView",
            _ => "android.view.View",
        }
    }

    pub(crate) fn scroll_x(&self) -> Option<jint> {
        self.0
            .scroll_x()
            .map(|value| (value - self.0.scroll_x_min().unwrap_or(0.0)) as jint)
    }

    pub(crate) fn max_scroll_x(&self) -> Option<jint> {
        self.0
            .scroll_x_max()
            .map(|value| (value - self.0.scroll_x_min().unwrap_or(0.0)) as jint)
    }

    pub(crate) fn scroll_y(&self) -> Option<jint> {
        self.0
            .scroll_y()
            .map(|value| (value - self.0.scroll_y_min().unwrap_or(0.0)) as jint)
    }

    pub(crate) fn max_scroll_y(&self) -> Option<jint> {
        self.0
            .scroll_y_max()
            .map(|value| (value - self.0.scroll_y_min().unwrap_or(0.0)) as jint)
    }

    /// The checked state to send on API level `sdk_int` (see `CheckedCall`).
    pub(crate) fn checked_call(&self, sdk_int: jint) -> CheckedCall {
        let state = self.checked_state();
        if supports_partial_checked(sdk_int) {
            CheckedCall::State(state)
        } else {
            CheckedCall::Boolean {
                checked: self.is_checked(),
                state,
            }
        }
    }

    fn set_checked(&self, env: &mut Env, node_info: &JObject, sdk_int: jint) -> Result<()> {
        match self.checked_call(sdk_int) {
            CheckedCall::State(state) => {
                env.call_method(
                    node_info,
                    jni_str!("setChecked"),
                    jni_sig!("(I)V"),
                    &[state.into()],
                )?;
            }
            CheckedCall::Boolean { checked, state } => {
                env.call_method(
                    node_info,
                    jni_str!("setChecked"),
                    jni_sig!("(Z)V"),
                    &[checked.into()],
                )?;
                let extras = extras(env, node_info)?;
                let key = env.new_string(CHECKED_STATE_KEY)?;
                env.call_method(
                    &extras,
                    jni_str!("putInt"),
                    jni_sig!("(Ljava/lang/String;I)V"),
                    &[(&key).into(), state.into()],
                )?;
            }
        }
        Ok(())
    }

    pub(crate) fn populate_node_info(
        &self,
        env: &mut Env,
        host: &JObject,
        id_map: &mut NodeIdMap,
        node_info: &JObject,
    ) -> Result<()> {
        for child in self.0.filtered_children(&filter) {
            env.call_method(
                node_info,
                jni_str!("addChild"),
                jni_sig!("(Landroid/view/View;I)V"),
                &[host.into(), id_map.get_or_create_java_id(&child).into()],
            )?;
        }
        if let Some(parent) = self.0.filtered_parent(&filter) {
            if parent.is_root() {
                env.call_method(
                    node_info,
                    jni_str!("setParent"),
                    jni_sig!("(Landroid/view/View;)V"),
                    &[host.into()],
                )?;
            } else {
                env.call_method(
                    node_info,
                    jni_str!("setParent"),
                    jni_sig!("(Landroid/view/View;I)V"),
                    &[host.into(), id_map.get_or_create_java_id(&parent).into()],
                )?;
            }
        }

        if let Some(rect) = self.0.bounding_box() {
            let location = env.new_int_array(2)?;
            env.call_method(
                host,
                jni_str!("getLocationOnScreen"),
                jni_sig!("([I)V"),
                &[(&location).into()],
            )?;
            let mut location_buf = [0; 2];
            location.get_region(env, 0, &mut location_buf)?;
            let host_screen_x = location_buf[0];
            let host_screen_y = location_buf[1];
            let android_rect_class = env.find_class(jni_str!("android/graphics/Rect"))?;
            let android_rect = env.new_object(
                &android_rect_class,
                jni_sig!("(IIII)V"),
                &[
                    ((rect.x0 as jint) + host_screen_x).into(),
                    ((rect.y0 as jint) + host_screen_y).into(),
                    ((rect.x1 as jint) + host_screen_x).into(),
                    ((rect.y1 as jint) + host_screen_y).into(),
                ],
            )?;
            env.call_method(
                node_info,
                jni_str!("setBoundsInScreen"),
                jni_sig!("(Landroid/graphics/Rect;)V"),
                &[(&android_rect).into()],
            )?;
        }

        let sdk_int = sdk_int(env)?;
        if self.is_checkable() {
            env.call_method(
                node_info,
                jni_str!("setCheckable"),
                jni_sig!("(Z)V"),
                &[true.into()],
            )?;
            self.set_checked(env, node_info, sdk_int)?;
        }
        env.call_method(
            node_info,
            jni_str!("setEditable"),
            jni_sig!("(Z)V"),
            &[self.is_editable().into()],
        )?;
        env.call_method(
            node_info,
            jni_str!("setEnabled"),
            jni_sig!("(Z)V"),
            &[self.is_enabled().into()],
        )?;
        env.call_method(
            node_info,
            jni_str!("setFocusable"),
            jni_sig!("(Z)V"),
            &[self.is_focusable().into()],
        )?;
        env.call_method(
            node_info,
            jni_str!("setFocused"),
            jni_sig!("(Z)V"),
            &[self.is_focused().into()],
        )?;
        env.call_method(
            node_info,
            jni_str!("setPassword"),
            jni_sig!("(Z)V"),
            &[self.is_password().into()],
        )?;
        env.call_method(
            node_info,
            jni_str!("setScrollable"),
            jni_sig!("(Z)V"),
            &[self.is_scrollable().into()],
        )?;
        env.call_method(
            node_info,
            jni_str!("setSelected"),
            jni_sig!("(Z)V"),
            &[self.is_selected().into()],
        )?;
        // TBD: When, if ever, should the visible-to-user property be false?
        env.call_method(
            node_info,
            jni_str!("setVisibleToUser"),
            jni_sig!("(Z)V"),
            &[true.into()],
        )?;
        if let Some(desc) = self.content_description_at(sdk_int) {
            let desc = env.new_string(desc)?;
            env.call_method(
                node_info,
                jni_str!("setContentDescription"),
                jni_sig!("(Ljava/lang/CharSequence;)V"),
                &[(&desc).into()],
            )?;
        }
        if let Some(state) = self.state_description(sdk_int) {
            let state = env.new_string(state)?;
            env.call_method(
                node_info,
                jni_str!("setStateDescription"),
                jni_sig!("(Ljava/lang/CharSequence;)V"),
                &[(&state).into()],
            )?;
        }
        if let Some(role) = self.role_description() {
            let extras = extras(env, node_info)?;
            let key = env.new_string(ROLE_DESCRIPTION_KEY)?;
            let role = env.new_string(role)?;
            env.call_method(
                &extras,
                jni_str!("putCharSequence"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/CharSequence;)V"),
                &[(&key).into(), (&role).into()],
            )?;
        }

        if let Some(hint) = self.hint_text() {
            let hint = env.new_string(hint)?;
            env.call_method(
                node_info,
                jni_str!("setHintText"),
                jni_sig!("(Ljava/lang/CharSequence;)V"),
                &[(&hint).into()],
            )?;
        }

        if let Some(error) = self.error_text() {
            env.call_method(
                node_info,
                jni_str!("setContentInvalid"),
                jni_sig!("(Z)V"),
                &[true.into()],
            )?;
            let error = env.new_string(error)?;
            env.call_method(
                node_info,
                jni_str!("setError"),
                jni_sig!("(Ljava/lang/CharSequence;)V"),
                &[(&error).into()],
            )?;
        }

        if let Some(text) = self.text() {
            let text = env.new_string(text)?;
            env.call_method(
                node_info,
                jni_str!("setText"),
                jni_sig!("(Ljava/lang/CharSequence;)V"),
                &[(&text).into()],
            )?;
        }
        if let Some((start, end)) = self.text_selection() {
            env.call_method(
                node_info,
                jni_str!("setTextSelection"),
                jni_sig!("(II)V"),
                &[(start as jint).into(), (end as jint).into()],
            )?;
        }

        if let Some(url) = self.url() {
            let extras = env
                .call_method(
                    node_info,
                    jni_str!("getExtras"),
                    jni_sig!("()Landroid/os/Bundle;"),
                    &[],
                )?
                .l()?;
            let key = env.new_string("AccessibilityNodeInfo.targetUrl")?;
            let value = env.new_string(url)?;
            env.call_method(
                &extras,
                jni_str!("putString"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                &[(&key).into(), (&value).into()],
            )?;
        }

        let class_name = env.new_string(self.class_name())?;
        env.call_method(
            node_info,
            jni_str!("setClassName"),
            jni_sig!("(Ljava/lang/CharSequence;)V"),
            &[(&class_name).into()],
        )?;

        let can_focus = self.is_focusable() && !self.0.is_focused();
        // Without a click action, TalkBack handles a double-tap on a range
        // control by tapping its center which can be useful to quickly
        // set a slider value in the middle.
        if self.0.is_clickable(&filter) || (can_focus && !self.is_range_control()) {
            add_action(env, node_info, ACTION_CLICK)?;
        }
        if can_focus {
            add_action(env, node_info, ACTION_FOCUS)?;
        }
        if self.0.supports_text_ranges() {
            add_action(env, node_info, ACTION_SET_SELECTION)?;
            add_action(env, node_info, ACTION_NEXT_AT_MOVEMENT_GRANULARITY)?;
            add_action(env, node_info, ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY)?;
            env.call_method(
                node_info,
                jni_str!("setMovementGranularities"),
                jni_sig!("(I)V"),
                &[(MOVEMENT_GRANULARITY_CHARACTER
                    | MOVEMENT_GRANULARITY_WORD
                    | MOVEMENT_GRANULARITY_LINE
                    | MOVEMENT_GRANULARITY_PARAGRAPH)
                    .into()],
            )?;
        }
        if self.0.supports_action(Action::ScrollLeft, &filter)
            || self.0.supports_action(Action::ScrollUp, &filter)
            || self.0.supports_decrement(&filter)
        {
            add_action(env, node_info, ACTION_SCROLL_BACKWARD)?;
        }
        if self.0.supports_action(Action::ScrollRight, &filter)
            || self.0.supports_action(Action::ScrollDown, &filter)
            || self.0.supports_increment(&filter)
        {
            add_action(env, node_info, ACTION_SCROLL_FORWARD)?;
        }

        if let Some(range) = self.range() {
            let range_info = range.to_java(env)?;
            env.call_method(
                node_info,
                jni_str!("setRangeInfo"),
                jni_sig!("(Landroid/view/accessibility/AccessibilityNodeInfo$RangeInfo;)V"),
                &[(&range_info).into()],
            )?;
        }
        if self.supports_set_progress() {
            let action_class = env.find_class(jni_str!(
                "android/view/accessibility/AccessibilityNodeInfo$AccessibilityAction"
            ))?;
            let action = env
                .get_static_field(
                    &action_class,
                    jni_str!("ACTION_SET_PROGRESS"),
                    jni_sig!(
                        "Landroid/view/accessibility/AccessibilityNodeInfo$AccessibilityAction;"
                    ),
                )?
                .l()?;
            env.call_method(
                node_info,
                jni_str!("addAction"),
                jni_sig!(
                    "(Landroid/view/accessibility/AccessibilityNodeInfo$AccessibilityAction;)V"
                ),
                &[(&action).into()],
            )?;
        }

        // `obtain` is deprecated in API 33 in favour of constructors that
        // older versions lack.
        if let Some((rows, columns)) = self.collection_info() {
            let collection_info_class = env.find_class(jni_str!(
                "android/view/accessibility/AccessibilityNodeInfo$CollectionInfo"
            ))?;
            let collection_info = env
                .call_static_method(
                    &collection_info_class,
                    jni_str!("obtain"),
                    jni_sig!(
                        "(IIZ)Landroid/view/accessibility/AccessibilityNodeInfo$CollectionInfo;"
                    ),
                    &[rows.into(), columns.into(), false.into()],
                )?
                .l()?;
            env.call_method(
                node_info,
                jni_str!("setCollectionInfo"),
                jni_sig!("(Landroid/view/accessibility/AccessibilityNodeInfo$CollectionInfo;)V"),
                &[(&collection_info).into()],
            )?;
        }
        if let Some((row, column)) = self.collection_item_info() {
            let item_info_class = env.find_class(jni_str!(
                "android/view/accessibility/AccessibilityNodeInfo$CollectionItemInfo"
            ))?;
            let item_info = env
                .call_static_method(
                    &item_info_class,
                    jni_str!("obtain"),
                    jni_sig!("(IIIIZ)Landroid/view/accessibility/AccessibilityNodeInfo$CollectionItemInfo;"),
                    &[
                        row.into(),
                        1i32.into(),
                        column.into(),
                        1i32.into(),
                        false.into(),
                    ],
                )?
                .l()?;
            env.call_method(
                node_info,
                jni_str!("setCollectionItemInfo"),
                jni_sig!(
                    "(Landroid/view/accessibility/AccessibilityNodeInfo$CollectionItemInfo;)V"
                ),
                &[(&item_info).into()],
            )?;
        }

        let live = match self.0.live() {
            Live::Off => LIVE_REGION_NONE,
            Live::Polite => LIVE_REGION_POLITE,
            Live::Assertive => LIVE_REGION_ASSERTIVE,
        };
        env.call_method(
            node_info,
            jni_str!("setLiveRegion"),
            jni_sig!("(I)V"),
            &[live.into()],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{Action, Invalid, Node, NodeId, Role, Toggled, TreeId, TreeInfo, TreeUpdate};
    use accesskit_consumer::Tree;
    use jni::sys::jint;

    use super::{NodeWrapper, PARTIALLY_CHECKED, TAB_ROLE_DESCRIPTION};
    use crate::util::{CHECKED_STATE_FALSE, CHECKED_STATE_PARTIAL, CHECKED_STATE_TRUE};

    const ROOT: NodeId = NodeId(0);
    const SUBJECT: NodeId = NodeId(1);
    const CHILD: NodeId = NodeId(2);

    /// A window holding `subject`, which holds `child` when there is one.
    fn tree(subject: Node, child: Option<Node>) -> Tree {
        let mut root = Node::new(Role::Window);
        root.set_children(vec![SUBJECT]);
        let mut subject = subject;
        let mut nodes = vec![(ROOT, root)];
        if let Some(child) = child {
            subject.set_children(vec![CHILD]);
            nodes.push((CHILD, child));
        }
        nodes.push((SUBJECT, subject));
        Tree::new(
            TreeUpdate {
                nodes,
                tree: Some(TreeInfo::new(ROOT)),
                tree_id: TreeId::ROOT,
                focus: ROOT,
            },
            true,
        )
    }

    fn with_node<T>(tree: &Tree, id: NodeId, f: impl FnOnce(&NodeWrapper) -> T) -> T {
        let state = tree.state();
        let node = state.node_by_tree_local_id(id, TreeId::ROOT).unwrap();
        f(&NodeWrapper(&node))
    }

    /// A text input of `role` whose one text run holds `text`.
    fn input(role: Role, text: &str, label: Option<&str>, placeholder: Option<&str>) -> Tree {
        let mut node = Node::new(role);
        if let Some(label) = label {
            node.set_label(label);
        }
        if let Some(placeholder) = placeholder {
            node.set_placeholder(placeholder);
        }
        node.set_value(text);
        let mut run = Node::new(Role::TextRun);
        run.set_value(text);
        run.set_character_lengths(vec![1; text.len()]);
        tree(node, Some(run))
    }

    fn hint_and_description(tree: &Tree) -> (Option<String>, Option<String>) {
        with_node(tree, SUBJECT, |node| {
            (node.hint_text(), node.content_description())
        })
    }

    #[test]
    fn list_and_items_are_a_collection_of_rows() {
        let mut list = Node::new(Role::List);
        list.set_size_of_set(10_000);
        let mut item = Node::new(Role::ListItem);
        item.set_position_in_set(4);
        let tree = tree(list, Some(item));
        with_node(&tree, SUBJECT, |list| {
            assert_eq!(list.collection_info(), Some((10_000, 1)));
            assert_eq!(list.collection_item_info(), None);
        });
        // AccessKit's `position_in_set` is zero-based, as Android's row index.
        with_node(&tree, CHILD, |item| {
            assert_eq!(item.collection_item_info(), Some((4, 0)));
            assert_eq!(item.collection_info(), None);
        });
    }

    #[test]
    fn any_container_with_a_set_size_is_a_collection() {
        let mut list_box = Node::new(Role::ListBox);
        list_box.set_size_of_set(3);
        let mut option = Node::new(Role::ListBoxOption);
        option.set_position_in_set(0);
        let tree = tree(list_box, Some(option));
        with_node(&tree, SUBJECT, |n| {
            assert_eq!(n.collection_info(), Some((3, 1)))
        });
        with_node(&tree, CHILD, |n| {
            assert_eq!(n.collection_item_info(), Some((0, 0)))
        });
    }

    #[test]
    fn horizontal_sets_count_columns() {
        // A tab list is horizontal unless it says otherwise.
        let mut tabs = Node::new(Role::TabList);
        tabs.set_size_of_set(3);
        let mut tab = Node::new(Role::Tab);
        tab.set_position_in_set(1);
        let tree = tree(tabs, Some(tab));
        with_node(&tree, SUBJECT, |n| {
            assert_eq!(n.collection_info(), Some((1, 3)))
        });
        with_node(&tree, CHILD, |n| {
            assert_eq!(n.collection_item_info(), Some((0, 1)))
        });
    }

    #[test]
    fn nodes_without_a_set_are_no_collection() {
        let tree = tree(Node::new(Role::Button), Some(Node::new(Role::Label)));
        for id in [SUBJECT, CHILD] {
            with_node(&tree, id, |n| {
                assert_eq!(n.collection_info(), None);
                assert_eq!(n.collection_item_info(), None);
            });
        }
    }

    #[test]
    fn huge_sets_saturate() {
        let mut list = Node::new(Role::List);
        list.set_size_of_set(usize::MAX);
        let mut item = Node::new(Role::ListItem);
        item.set_position_in_set(usize::MAX - 1);
        let tree = tree(list, Some(item));
        with_node(&tree, SUBJECT, |n| {
            assert_eq!(n.collection_info(), Some((jint::MAX, 1)))
        });
        with_node(&tree, CHILD, |n| {
            assert_eq!(n.collection_item_info(), Some((jint::MAX, 0)))
        });
    }

    #[test]
    fn text_input_label_is_its_hint_not_its_description() {
        for text in ["", "alice@example.com"] {
            let tree = input(Role::EmailInput, text, Some("Email"), None);
            assert_eq!(
                hint_and_description(&tree),
                (Some("Email".into()), None),
                "{text:?}"
            );
        }
    }

    #[test]
    fn empty_text_input_hint_adds_its_placeholder() {
        let tree = input(Role::TextInput, "", Some("Name"), Some("Jane Doe"));
        assert_eq!(
            hint_and_description(&tree),
            (Some("Name, Jane Doe".into()), None)
        );
        // The placeholder is only shown, and only read, while the input is empty.
        let tree = input(Role::TextInput, "Alice", Some("Name"), Some("Jane Doe"));
        assert_eq!(hint_and_description(&tree), (Some("Name".into()), None));
    }

    #[test]
    fn placeholder_alone_is_the_hint() {
        let tree = input(Role::SearchInput, "", None, Some("Search"));
        assert_eq!(hint_and_description(&tree), (Some("Search".into()), None));
        let tree = input(Role::SearchInput, "cats", None, Some("Search"));
        assert_eq!(hint_and_description(&tree), (None, None));
    }

    #[test]
    fn placeholder_equal_to_the_label_is_read_once() {
        let tree = input(Role::TextInput, "", Some("Email"), Some("Email"));
        assert_eq!(hint_and_description(&tree), (Some("Email".into()), None));
    }

    #[test]
    fn password_hint_never_holds_the_value() {
        for text in ["", "hunter2"] {
            let tree = input(
                Role::PasswordInput,
                text,
                Some("Password"),
                Some("8+ chars"),
            );
            let (hint, description) = hint_and_description(&tree);
            let expected = if text.is_empty() {
                "Password, 8+ chars"
            } else {
                "Password"
            };
            assert_eq!(hint.as_deref(), Some(expected));
            assert_eq!(description, None);
        }
    }

    #[test]
    fn other_nodes_keep_their_content_description() {
        let mut button = Node::new(Role::Button);
        button.set_label("OK");
        button.set_placeholder("ignored");
        assert_eq!(
            hint_and_description(&tree(button, None)),
            (None, Some("OK".into()))
        );
        let mut label = Node::new(Role::Label);
        label.set_value("Hello");
        assert_eq!(
            hint_and_description(&tree(label, None)),
            (None, Some("Hello".into()))
        );
        // A date input is a spinner on Android, not an `EditText`.
        let mut date = Node::new(Role::DateInput);
        date.set_label("Birthday");
        assert_eq!(
            hint_and_description(&tree(date, None)),
            (None, Some("Birthday".into()))
        );
    }

    /// The content description and text of the node, as `populate_node_info`
    /// sets them.
    fn description_and_text(tree: &Tree) -> (Option<String>, Option<String>) {
        with_node(tree, SUBJECT, |node| {
            (node.content_description(), node.text())
        })
    }

    fn labelled(role: Role, label: Option<&str>, value: Option<&str>) -> Tree {
        let mut node = Node::new(role);
        if let Some(label) = label {
            node.set_label(label);
        }
        if let Some(value) = value {
            node.set_value(value);
        }
        tree(node, None)
    }

    #[test]
    fn a_value_on_a_non_text_node_is_read_with_its_label() {
        // TalkBack speaks a non-text node's content description and not its
        // text, so the value goes into the description, and only there.
        for (role, label, value, spoken) in [
            (
                Role::Image,
                "Password strength",
                "Weak, 1 of 4",
                "Password strength, Weak, 1 of 4",
            ),
            (Role::ProgressIndicator, "Upload", "40%", "Upload, 40%"),
        ] {
            assert_eq!(
                description_and_text(&labelled(role, Some(label), Some(value))),
                (Some(spoken.into()), None),
                "{role:?}"
            );
        }
        // A value alone is the description.
        assert_eq!(
            description_and_text(&labelled(Role::Image, None, Some("40%"))),
            (Some("40%".into()), None)
        );
        // An empty value adds nothing.
        assert_eq!(
            description_and_text(&labelled(Role::Image, Some("Chart"), Some(""))),
            (Some("Chart".into()), None)
        );
    }

    #[test]
    fn the_description_follows_a_changing_value() {
        for (value, spoken) in [("0%", "Upload, 0%"), ("75%", "Upload, 75%")] {
            let tree = labelled(Role::ProgressIndicator, Some("Upload"), Some(value));
            assert_eq!(description_and_text(&tree).0.as_deref(), Some(spoken));
        }
    }

    #[test]
    fn labels_text_inputs_and_label_only_nodes_keep_their_description_and_text() {
        // Only a label: unchanged.
        assert_eq!(
            description_and_text(&labelled(Role::Image, Some("Star"), None)),
            (Some("Star".into()), None)
        );
        // A text label with no name is named by its value, which is its
        // content description; it has no text.
        assert_eq!(
            description_and_text(&labelled(Role::Label, None, Some("Device: Pixel"))),
            (Some("Device: Pixel".into()), None)
        );
        // An edit field: no description, its value as its text.
        let field = input(Role::TextInput, "hello", Some("Name"), None);
        assert_eq!(description_and_text(&field), (None, Some("hello".into())));
        // A password input: a secret's value never becomes a content
        // description.
        let password = labelled(Role::PasswordInput, Some("Password"), Some("hunter2"));
        assert_eq!(description_and_text(&password).0, None);
        assert_eq!(
            with_node(&password, SUBJECT, |node| node.value_in_description()),
            None
        );
    }

    #[test]
    fn a_label_with_a_name_is_read_as_name_then_value() {
        // A name is spoken with the words, and the words are not the text.
        assert_eq!(
            description_and_text(&labelled(Role::Label, Some("Unread notes"), Some("3"))),
            (Some("Unread notes, 3".into()), None)
        );
        // An empty value leaves the name alone, and a name with no value is
        // the name.
        assert_eq!(
            description_and_text(&labelled(Role::Label, Some("Status"), Some(""))),
            (Some("Status".into()), None)
        );
        assert_eq!(
            description_and_text(&labelled(Role::Label, Some("Status"), None)),
            (Some("Status".into()), None)
        );
        // No name and no value: nothing.
        assert_eq!(
            description_and_text(&labelled(Role::Label, None, None)),
            (None, None)
        );
    }

    /// A labelled text input of `role` holding `text`, with `description`
    /// and, when `invalid`, the invalid state, as `framebind-core` sets a
    /// field's error.
    fn errored_input(role: Role, text: &str, description: &str, invalid: bool) -> Tree {
        let mut node = Node::new(role);
        node.set_label("Field");
        node.set_value(text);
        node.set_description(description);
        if invalid {
            node.set_invalid(Invalid::True);
        }
        let mut run = Node::new(Role::TextRun);
        run.set_value(text);
        run.set_character_lengths(vec![1; text.len()]);
        tree(node, Some(run))
    }

    fn error_text(tree: &Tree) -> Option<String> {
        with_node(tree, SUBJECT, |node| node.error_text())
    }

    #[test]
    fn an_invalid_input_has_its_error_text() {
        let tree = errored_input(Role::EmailInput, "alice", "Enter an email address", true);
        assert_eq!(error_text(&tree).as_deref(), Some("Enter an email address"));
    }

    #[test]
    fn a_valid_input_has_none() {
        // A description without the invalid state is no error.
        let tree = errored_input(Role::EmailInput, "alice", "Enter an email address", false);
        assert_eq!(error_text(&tree), None);
        // Nor is a node with neither.
        assert_eq!(
            error_text(&labelled(Role::TextInput, Some("Name"), None)),
            None
        );
    }

    #[test]
    fn an_error_never_reaches_the_content_description_of_an_edit_text() {
        let tree = errored_input(Role::TextInput, "alice", "Too short", true);
        assert_eq!(error_text(&tree).as_deref(), Some("Too short"));
        assert_eq!(hint_and_description(&tree), (Some("Field".into()), None));
    }

    #[test]
    fn a_password_input_error_never_holds_its_value() {
        let tree = errored_input(
            Role::PasswordInput,
            "hunter2",
            "Use 8 or more characters",
            true,
        );
        let error = error_text(&tree);
        assert_eq!(error.as_deref(), Some("Use 8 or more characters"));
        assert!(!error.unwrap().contains("hunter2"));
        let (hint, description) = hint_and_description(&tree);
        assert_eq!(hint.as_deref(), Some("Field"));
        assert_eq!(description, None);
    }

    /// A slider named "Volume" at 0.4 of 0 to 1 that takes `SetValue`, with
    /// `value` as its spoken value.
    fn slider(value: Option<&str>) -> Tree {
        let mut node = Node::new(Role::Slider);
        node.set_label("Volume");
        node.set_numeric_value(0.4);
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(1.0);
        node.add_action(Action::SetValue);
        if let Some(value) = value {
            node.set_value(value);
        }
        tree(node, None)
    }

    #[test]
    fn a_slider_with_a_value_keeps_its_range() {
        for value in [None, Some("40 percent")] {
            let tree = slider(value);
            with_node(&tree, SUBJECT, |node| {
                let range = node.range().expect("a range beside the value");
                assert_eq!((range.current, range.min, range.max), (0.4, 0.0, 1.0));
                assert!(node.supports_set_progress(), "{value:?}");
            });
        }
    }

    #[test]
    fn an_edit_text_keeps_no_range() {
        let mut node = Node::new(Role::NumberInput);
        node.set_value("4");
        node.set_numeric_value(4.0);
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(10.0);
        let tree = tree(node, None);
        with_node(&tree, SUBJECT, |node| assert_eq!(node.range(), None));
    }

    fn toggled(role: Role, state: Toggled) -> Tree {
        let mut node = Node::new(role);
        node.set_toggled(state);
        tree(node, None)
    }

    #[test]
    fn a_mixed_checkbox_is_not_checked() {
        for (state, checked) in [
            (Toggled::True, true),
            (Toggled::False, false),
            (Toggled::Mixed, false),
        ] {
            let tree = toggled(Role::CheckBox, state);
            with_node(&tree, SUBJECT, |node| {
                assert!(node.is_checkable());
                assert_eq!(node.is_checked(), checked, "{state:?}");
            });
        }
    }

    fn class_of(role: Role) -> String {
        let tree = tree(Node::new(role), None);
        with_node(&tree, SUBJECT, |node| node.class_name().to_string())
    }

    /// A merged element of `framebind-core` (`BuildCx::set_merge_semantics`)
    /// with a name and no role of its own is a `Group` node: a plain view,
    /// read by its name, with no text.
    #[test]
    fn a_named_group_is_a_view_read_by_its_name() {
        assert_eq!(class_of(Role::Group), "android.view.View");
        assert_eq!(
            description_and_text(&labelled(Role::Group, Some("Title, Subtitle"), None)),
            (Some("Title, Subtitle".into()), None)
        );
    }

    #[test]
    fn list_box_options_and_menus_have_their_classes() {
        assert_eq!(
            class_of(Role::ListBoxOption),
            "android.widget.CheckedTextView"
        );
        assert_eq!(class_of(Role::Menu), "android.widget.ListView");
    }

    /// The content description and state description of the node on API
    /// level `sdk_int`.
    fn descriptions_at(tree: &Tree, sdk_int: jint) -> (Option<String>, Option<String>) {
        with_node(tree, SUBJECT, |node| {
            (
                node.content_description_at(sdk_int),
                node.state_description(sdk_int),
            )
        })
    }

    #[test]
    fn a_ranged_value_is_the_state_description() {
        let tree = slider(Some("40 percent"));
        assert_eq!(
            descriptions_at(&tree, 30),
            (Some("Volume".into()), Some("40 percent".into()))
        );
        // Before API 30 the value stays in the content description.
        assert_eq!(
            descriptions_at(&tree, 29),
            (Some("Volume, 40 percent".into()), None)
        );
        // Without a value, the range's own reading is left to the service.
        assert_eq!(
            descriptions_at(&slider(None), 30),
            (Some("Volume".into()), None)
        );
    }

    #[test]
    fn a_value_without_a_range_is_unchanged() {
        let tree = labelled(Role::ProgressIndicator, Some("Upload"), Some("40%"));
        for sdk_int in [29, 30, 36] {
            assert_eq!(
                descriptions_at(&tree, sdk_int),
                (Some("Upload, 40%".into()), None)
            );
        }
    }

    #[test]
    fn a_live_slider_is_announced_by_its_value() {
        let spoken = |value| with_node(&slider(Some(value)), SUBJECT, |node| node.live_text());
        assert_ne!(spoken("40 percent"), spoken("50 percent"));
        assert_eq!(
            spoken("40 percent"),
            Some((Some("Volume".into()), Some("40 percent".into())))
        );
    }

    #[test]
    fn mixed_reads_partially_checked_from_api_30() {
        for (state, expected) in [
            (Toggled::False, CHECKED_STATE_FALSE),
            (Toggled::True, CHECKED_STATE_TRUE),
            (Toggled::Mixed, CHECKED_STATE_PARTIAL),
        ] {
            let tree = toggled(Role::CheckBox, state);
            with_node(&tree, SUBJECT, |node| {
                assert_eq!(node.checked_state(), expected, "{state:?}")
            });
        }
        // Compose's state description from API 30, on 36 too, beside the
        // partial checked state there.
        let mixed = toggled(Role::CheckBox, Toggled::Mixed);
        for sdk_int in [30, 35, 36] {
            assert_eq!(
                descriptions_at(&mixed, sdk_int),
                (None, Some(PARTIALLY_CHECKED.into())),
                "{sdk_int}"
            );
        }
        assert_eq!(descriptions_at(&mixed, 29), (None, None));
        // On and off have none at any level.
        for state in [Toggled::True, Toggled::False] {
            let tree = toggled(Role::CheckBox, state);
            for sdk_int in [35, 36] {
                assert_eq!(descriptions_at(&tree, sdk_int), (None, None), "{state:?}");
            }
        }
    }

    #[test]
    fn mixed_uses_set_checked_int_from_api_36() {
        use super::CheckedCall::{Boolean, State};
        for (state, at_36, at_35) in [
            (
                Toggled::False,
                State(CHECKED_STATE_FALSE),
                Boolean {
                    checked: false,
                    state: CHECKED_STATE_FALSE,
                },
            ),
            (
                Toggled::True,
                State(CHECKED_STATE_TRUE),
                Boolean {
                    checked: true,
                    state: CHECKED_STATE_TRUE,
                },
            ),
            (
                Toggled::Mixed,
                State(CHECKED_STATE_PARTIAL),
                Boolean {
                    checked: false,
                    state: CHECKED_STATE_PARTIAL,
                },
            ),
        ] {
            let tree = toggled(Role::CheckBox, state);
            with_node(&tree, SUBJECT, |node| {
                assert_eq!(node.checked_call(36), at_36, "{state:?}");
                assert_eq!(node.checked_call(35), at_35, "{state:?}");
            });
        }
    }

    #[test]
    fn a_tab_has_its_role_description() {
        let role_description = |role| {
            let tree = tree(Node::new(role), None);
            with_node(&tree, SUBJECT, |node| node.role_description())
        };
        assert_eq!(role_description(Role::Tab), Some(TAB_ROLE_DESCRIPTION));
        assert_eq!(class_of(Role::Tab), "android.view.View");
        for role in [Role::TabList, Role::Button, Role::ListBoxOption, Role::Menu] {
            assert_eq!(role_description(role), None, "{role:?}");
        }
    }
}
