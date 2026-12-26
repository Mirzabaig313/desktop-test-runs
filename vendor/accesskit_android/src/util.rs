// Copyright 2025 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.
// Modified by the Framebind authors; PATCHES.md lists the changes.

use accesskit_consumer::{FullNodeId, NodeRef};
use jni::{
    Env,
    errors::Result,
    jni_sig, jni_str,
    objects::JObject,
    refs::Global,
    sys::{jfloat, jint},
};
use std::{collections::HashMap, sync::OnceLock};

pub(crate) const ACTION_FOCUS: jint = 1 << 0;
pub(crate) const ACTION_CLICK: jint = 1 << 4;
pub(crate) const ACTION_ACCESSIBILITY_FOCUS: jint = 1 << 6;
pub(crate) const ACTION_CLEAR_ACCESSIBILITY_FOCUS: jint = 1 << 7;
pub(crate) const ACTION_NEXT_AT_MOVEMENT_GRANULARITY: jint = 1 << 8;
pub(crate) const ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY: jint = 1 << 9;
pub(crate) const ACTION_SCROLL_FORWARD: jint = 1 << 12;
pub(crate) const ACTION_SCROLL_BACKWARD: jint = 1 << 13;
pub(crate) const ACTION_SET_SELECTION: jint = 1 << 17;
pub(crate) const ACTION_SET_PROGRESS: jint = 0x0102003d;

pub(crate) const ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT: &str =
    "ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT";
pub(crate) const ACTION_ARGUMENT_EXTEND_SELECTION_BOOLEAN: &str =
    "ACTION_ARGUMENT_EXTEND_SELECTION_BOOLEAN";
pub(crate) const ACTION_ARGUMENT_SELECTION_START_INT: &str = "ACTION_ARGUMENT_SELECTION_START_INT";
pub(crate) const ACTION_ARGUMENT_SELECTION_END_INT: &str = "ACTION_ARGUMENT_SELECTION_END_INT";
pub(crate) const ACTION_ARGUMENT_PROGRESS_VALUE: &str =
    "android.view.accessibility.action.ARGUMENT_PROGRESS_VALUE";

pub(crate) const CONTENT_CHANGE_TYPE_SUBTREE: jint = 1 << 0;

pub(crate) const EVENT_VIEW_CLICKED: jint = 1;
pub(crate) const EVENT_VIEW_SELECTED: jint = 1 << 2;
pub(crate) const EVENT_VIEW_FOCUSED: jint = 1 << 3;
pub(crate) const EVENT_VIEW_TEXT_CHANGED: jint = 1 << 4;
pub(crate) const EVENT_VIEW_HOVER_ENTER: jint = 1 << 7;
pub(crate) const EVENT_VIEW_HOVER_EXIT: jint = 1 << 8;
pub(crate) const EVENT_VIEW_SCROLLED: jint = 1 << 12;
pub(crate) const EVENT_VIEW_TEXT_SELECTION_CHANGED: jint = 1 << 13;
pub(crate) const EVENT_VIEW_ACCESSIBILITY_FOCUSED: jint = 1 << 15;
pub(crate) const EVENT_VIEW_ACCESSIBILITY_FOCUS_CLEARED: jint = 1 << 16;
pub(crate) const EVENT_VIEW_TEXT_TRAVERSED_AT_MOVEMENT_GRANULARITY: jint = 1 << 17;
pub(crate) const EVENT_WINDOW_CONTENT_CHANGED: jint = 1 << 11;

pub(crate) const FOCUS_INPUT: jint = 1;
pub(crate) const FOCUS_ACCESSIBILITY: jint = 2;

pub(crate) const HOST_VIEW_ID: jint = -1;

pub(crate) const LIVE_REGION_NONE: jint = 0;
pub(crate) const LIVE_REGION_POLITE: jint = 1;
pub(crate) const LIVE_REGION_ASSERTIVE: jint = 2;

pub(crate) const MOTION_ACTION_HOVER_MOVE: jint = 7;
pub(crate) const MOTION_ACTION_HOVER_ENTER: jint = 9;
pub(crate) const MOTION_ACTION_HOVER_EXIT: jint = 10;

pub(crate) const MOVEMENT_GRANULARITY_CHARACTER: jint = 1 << 0;
pub(crate) const MOVEMENT_GRANULARITY_WORD: jint = 1 << 1;
pub(crate) const MOVEMENT_GRANULARITY_LINE: jint = 1 << 2;
pub(crate) const MOVEMENT_GRANULARITY_PARAGRAPH: jint = 1 << 3;

pub(crate) const RANGE_TYPE_INT: jint = 0;
pub(crate) const RANGE_TYPE_FLOAT: jint = 1;

// `AccessibilityNodeInfo.CHECKED_STATE_*`, the argument of `setChecked(int)` (API 36).
pub(crate) const CHECKED_STATE_FALSE: jint = 0;
pub(crate) const CHECKED_STATE_TRUE: jint = 1;
pub(crate) const CHECKED_STATE_PARTIAL: jint = 2;

/// The extras key under which androidx's `AccessibilityNodeInfoCompat` keeps
/// a role description, which TalkBack reads in place of the class's role.
pub(crate) const ROLE_DESCRIPTION_KEY: &str = "AccessibilityNodeInfo.roleDescription";

/// The extras key under which androidx's `AccessibilityNodeInfoCompat` keeps
/// a checked state below API 36, where `setChecked(int)` does not exist.
pub(crate) const CHECKED_STATE_KEY: &str =
    "androidx.view.accessibility.AccessibilityNodeInfoCompat.CHECKED_KEY";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Range {
    pub(crate) current: f64,
    pub(crate) min: f64,
    pub(crate) max: f64,
    step: Option<f64>,
}

impl Range {
    /// Framebind patch: a node keeps its range beside a value, which it reads
    /// as its state description (see `NodeWrapper::state_description`), as
    /// Android's `ProgressBar` keeps its `RangeInfo` beside a state description
    /// set on it. 0.9.1 dropped the range of any node with a value.
    pub(crate) fn from_node(node: &NodeRef) -> Option<Self> {
        Some(Self {
            current: node.numeric_value()?,
            min: node.min_numeric_value()?,
            max: node.max_numeric_value()?,
            step: node.numeric_value_step(),
        })
    }

    fn range_type(&self) -> jint {
        let is_integral = |value: f64| value.fract() == 0.0;
        if is_integral(self.current)
            && is_integral(self.min)
            && is_integral(self.max)
            && self.step.is_none_or(is_integral)
        {
            RANGE_TYPE_INT
        } else {
            RANGE_TYPE_FLOAT
        }
    }

    pub(crate) fn current_item_index(&self) -> jint {
        if self.max > self.min && self.current >= self.min && self.current <= self.max {
            ((self.current - self.min) * 100.0 / (self.max - self.min)) as jint
        } else {
            0
        }
    }

    pub(crate) fn to_java<'local>(self, env: &mut Env<'local>) -> Result<JObject<'local>> {
        let range_info_class = env.find_class(jni_str!(
            "android/view/accessibility/AccessibilityNodeInfo$RangeInfo"
        ))?;
        env.call_static_method(
            &range_info_class,
            jni_str!("obtain"),
            jni_sig!("(IFFF)Landroid/view/accessibility/AccessibilityNodeInfo$RangeInfo;"),
            &[
                self.range_type().into(),
                (self.min as f32).into(),
                (self.max as f32).into(),
                (self.current as f32).into(),
            ],
        )?
        .l()
    }
}

#[derive(Debug, Default)]
pub(crate) struct NodeIdMap {
    java_to_accesskit: HashMap<jint, FullNodeId>,
    accesskit_to_java: HashMap<FullNodeId, jint>,
    next_java_id: jint,
}

impl NodeIdMap {
    pub(crate) fn get_accesskit_id(&self, java_id: jint) -> Option<FullNodeId> {
        self.java_to_accesskit.get(&java_id).copied()
    }

    pub(crate) fn get_or_create_java_id(&mut self, node: &NodeRef) -> jint {
        if node.is_root() {
            return HOST_VIEW_ID;
        }
        let accesskit_id = node.id();
        if let Some(id) = self.accesskit_to_java.get(&accesskit_id) {
            return *id;
        }
        let java_id = self.next_java_id;
        self.next_java_id += 1;
        self.accesskit_to_java.insert(accesskit_id, java_id);
        self.java_to_accesskit.insert(java_id, accesskit_id);
        java_id
    }

    /// Forgets the node `accesskit_id` (Framebind patch: the map is pruned as nodes leave
    /// the tree, so it does not grow for as long as accessibility stays on).
    pub(crate) fn remove(&mut self, accesskit_id: FullNodeId) {
        if let Some(java_id) = self.accesskit_to_java.remove(&accesskit_id) {
            self.java_to_accesskit.remove(&java_id);
        }
    }

    /// How many nodes have an id (Framebind patch, for tests).
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.accesskit_to_java.len()
    }
}

pub(crate) fn bundle_contains_key(env: &mut Env, bundle: &JObject, key: &str) -> Result<bool> {
    let key = env.new_string(key)?;
    env.call_method(
        bundle,
        jni_str!("containsKey"),
        jni_sig!("(Ljava/lang/String;)Z"),
        &[(&key).into()],
    )?
    .z()
}

pub(crate) fn bundle_get_int(env: &mut Env, bundle: &JObject, key: &str) -> Result<jint> {
    let key = env.new_string(key)?;
    env.call_method(
        bundle,
        jni_str!("getInt"),
        jni_sig!("(Ljava/lang/String;)I"),
        &[(&key).into()],
    )?
    .i()
}

pub(crate) fn bundle_get_float(env: &mut Env, bundle: &JObject, key: &str) -> Result<jfloat> {
    let key = env.new_string(key)?;
    env.call_method(
        bundle,
        jni_str!("getFloat"),
        jni_sig!("(Ljava/lang/String;)F"),
        &[(&key).into()],
    )?
    .f()
}

pub(crate) fn bundle_get_bool(env: &mut Env, bundle: &JObject, key: &str) -> Result<bool> {
    let key = env.new_string(key)?;
    env.call_method(
        bundle,
        jni_str!("getBoolean"),
        jni_sig!("(Ljava/lang/String;)Z"),
        &[(&key).into()],
    )?
    .z()
}

fn get_context<'local>(env: &mut Env<'local>, view: &JObject) -> Result<JObject<'local>> {
    env.call_method(
        view,
        jni_str!("getContext"),
        jni_sig!("()Landroid/content/Context;"),
        &[],
    )?
    .l()
}

pub(crate) fn get_package_name<'local>(
    env: &mut Env<'local>,
    view: &JObject,
) -> Result<JObject<'local>> {
    let context = get_context(env, view)?;
    env.call_method(
        &context,
        jni_str!("getPackageName"),
        jni_sig!("()Ljava/lang/String;"),
        &[],
    )?
    .l()
}

fn accessibility_manager(
    env: &mut Env,
    view: &JObject,
) -> Result<&'static Global<JObject<'static>>> {
    static MANAGER: OnceLock<Global<JObject<'static>>> = OnceLock::new();
    if let Some(manager) = MANAGER.get() {
        return Ok(manager);
    }
    let context = get_context(env, view)?;
    let service_name = env.new_string("accessibility")?;
    let manager = env
        .call_method(
            &context,
            jni_str!("getSystemService"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
            &[(&service_name).into()],
        )?
        .l()?;
    let manager = env.new_global_ref(manager)?;
    Ok(MANAGER.get_or_init(|| manager))
}

pub(crate) fn sdk_int(env: &mut Env) -> Result<jint> {
    static SDK_INT: OnceLock<jint> = OnceLock::new();
    if let Some(sdk_int) = SDK_INT.get() {
        return Ok(*sdk_int);
    }
    let version_class = env.find_class(jni_str!("android/os/Build$VERSION"))?;
    let sdk_int = env
        .get_static_field(&version_class, jni_str!("SDK_INT"), jni_sig!("I"))?
        .i()?;
    Ok(*SDK_INT.get_or_init(|| sdk_int))
}

/// `setAccessibilityDataSensitive` came in API 34.
pub(crate) fn supports_data_sensitive(sdk_int: jint) -> bool {
    sdk_int >= 34
}

/// `setStateDescription` came in API 30.
pub(crate) fn supports_state_description(sdk_int: jint) -> bool {
    sdk_int >= 30
}

/// `setChecked(int)`, with its partial state, came in API 36.
pub(crate) fn supports_partial_checked(sdk_int: jint) -> bool {
    sdk_int >= 36
}

/// Whether events and node infos can be marked data-sensitive here.
pub(crate) fn can_mark_data_sensitive(env: &mut Env) -> Result<bool> {
    Ok(supports_data_sensitive(sdk_int(env)?))
}

/// Marks an `AccessibilityEvent` or `AccessibilityNodeInfo` data-sensitive,
/// so that only accessibility services that declare themselves tools for
/// people with disabilities receive it. Needs API 34
/// (see `can_mark_data_sensitive`).
pub(crate) fn mark_data_sensitive(env: &mut Env, object: &JObject) -> Result<()> {
    env.call_method(
        object,
        jni_str!("setAccessibilityDataSensitive"),
        jni_sig!("(Z)V"),
        &[true.into()],
    )?;
    Ok(())
}

pub(crate) fn is_accessibility_enabled(env: &mut Env, view: &JObject) -> Result<bool> {
    let manager = accessibility_manager(env, view)?;
    env.call_method(manager, jni_str!("isEnabled"), jni_sig!("()Z"), &[])?
        .z()
}

#[cfg(test)]
mod tests {
    use super::{supports_data_sensitive, supports_partial_checked, supports_state_description};

    #[test]
    fn data_sensitive_needs_api_34() {
        assert!(!supports_data_sensitive(30));
        assert!(!supports_data_sensitive(33));
        assert!(supports_data_sensitive(34));
        assert!(supports_data_sensitive(36));
    }

    #[test]
    fn state_description_needs_api_30() {
        assert!(!supports_state_description(29));
        assert!(supports_state_description(30));
    }

    #[test]
    fn partial_checked_needs_api_36() {
        assert!(!supports_partial_checked(35));
        assert!(supports_partial_checked(36));
    }
}
