// Copyright 2025 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.
// Modified by the Framebind authors; PATCHES.md lists the changes.

// Derived from the Flutter engine.
// Copyright 2013 The Flutter Authors. All rights reserved.
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE.chromium file.

use accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Live, Node, NodeId,
    Orientation, Point, Role, ScrollUnit, TextSelection, TreeId, TreeInfo, TreeUpdate,
};
use accesskit_consumer::{
    FilterResult, FullNodeId, NodeRef, TextPosition, Tree, TreeChangeHandler,
};
use jni::{
    Env,
    errors::Result,
    jni_sig, jni_str,
    objects::JObject,
    sys::{jfloat, jint},
};

use crate::{
    action::{PlatformAction, PlatformActionInner},
    event::{QueuedEvent, QueuedEvents, ScrollDimension},
    filters::filter,
    node::{NodeWrapper, add_action},
    util::*,
};

fn enqueue_window_content_changed(events: &mut Vec<QueuedEvent>) {
    events.push(QueuedEvent::WindowContentChanged {
        virtual_view_id: HOST_VIEW_ID,
    });
}

fn enqueue_focus_event_if_applicable(
    events: &mut Vec<QueuedEvent>,
    node_id_map: &mut NodeIdMap,
    node: &NodeRef,
) {
    if node.is_root() && node.role() == Role::Window {
        return;
    }
    let id = node_id_map.get_or_create_java_id(node);
    events.push(QueuedEvent::Simple {
        virtual_view_id: id,
        event_type: EVENT_VIEW_FOCUSED,
    });
}

struct AdapterChangeHandler<'a> {
    events: &'a mut Vec<QueuedEvent>,
    node_id_map: &'a mut NodeIdMap,
    accessibility_focus: Option<jint>,
    enqueued_window_content_changed: bool,
}

impl<'a> AdapterChangeHandler<'a> {
    fn new(
        events: &'a mut Vec<QueuedEvent>,
        node_id_map: &'a mut NodeIdMap,
        accessibility_focus: Option<jint>,
    ) -> Self {
        Self {
            events,
            node_id_map,
            accessibility_focus,
            enqueued_window_content_changed: false,
        }
    }
}

impl AdapterChangeHandler<'_> {
    fn enqueue_window_content_changed_if_needed(&mut self) {
        if self.enqueued_window_content_changed {
            return;
        }
        enqueue_window_content_changed(self.events);
        self.enqueued_window_content_changed = true;
    }

    fn enqueue_live_region_changed(&mut self, node: &NodeRef) {
        let id = self.node_id_map.get_or_create_java_id(node);
        self.events.push(QueuedEvent::WindowContentChanged {
            virtual_view_id: id,
        });
    }
}

impl TreeChangeHandler for AdapterChangeHandler<'_> {
    fn node_added(&mut self, node: &NodeRef) {
        self.enqueue_window_content_changed_if_needed();
        if filter(node) != FilterResult::Include {
            return;
        }
        if node.live() != Live::Off && NodeWrapper(node).live_text().is_some() {
            self.enqueue_live_region_changed(node);
        }
    }

    fn node_updated(&mut self, old_node: &NodeRef, new_node: &NodeRef) {
        self.enqueue_window_content_changed_if_needed();
        if filter(new_node) != FilterResult::Include {
            return;
        }
        let old_wrapper = NodeWrapper(old_node);
        let new_wrapper = NodeWrapper(new_node);
        // Framebind patch: a node with a range reads its value as its state
        // description, so the live text holds that value too.
        if let Some(new_desc) = new_wrapper.live_text() {
            if new_node.live() != Live::Off
                && (Some(&new_desc) != old_wrapper.live_text().as_ref()
                    || new_node.live() != old_node.live()
                    || filter(old_node) != FilterResult::Include)
            {
                self.enqueue_live_region_changed(new_node);
            }
        }
        let old_text = old_wrapper.text();
        let new_text = new_wrapper.text();
        if old_text != new_text {
            let id = self.node_id_map.get_or_create_java_id(new_node);
            self.events.push(QueuedEvent::TextChanged {
                virtual_view_id: id,
                old: old_text.unwrap_or_else(String::new),
                new: new_text.clone().unwrap_or_else(String::new),
            });
        }
        if old_node.raw_text_selection() != new_node.raw_text_selection()
            || (new_node.raw_text_selection().is_some()
                && old_node.is_focused() != new_node.is_focused())
        {
            if let Some((start, end)) = new_wrapper.text_selection() {
                if let Some(text) = new_text {
                    let id = self.node_id_map.get_or_create_java_id(new_node);
                    self.events.push(QueuedEvent::TextSelectionChanged {
                        virtual_view_id: id,
                        text,
                        start: start as jint,
                        end: end as jint,
                    });
                }
            }
        }
        let scroll_x = old_wrapper
            .scroll_x()
            .zip(new_wrapper.scroll_x())
            .and_then(|(old, new)| {
                (new != old).then(|| ScrollDimension {
                    current: new,
                    delta: new - old,
                    max: new_wrapper.max_scroll_x(),
                })
            });
        let scroll_y = old_wrapper
            .scroll_y()
            .zip(new_wrapper.scroll_y())
            .and_then(|(old, new)| {
                (new != old).then(|| ScrollDimension {
                    current: new,
                    delta: new - old,
                    max: new_wrapper.max_scroll_y(),
                })
            });
        if scroll_x.is_some() || scroll_y.is_some() {
            let id = self.node_id_map.get_or_create_java_id(new_node);
            self.events.push(QueuedEvent::Scrolled {
                virtual_view_id: id,
                x: scroll_x,
                y: scroll_y,
            });
        }
        if let Some(range) = new_wrapper.range() {
            if old_node.numeric_value() != Some(range.current) {
                let id = self.node_id_map.get_or_create_java_id(new_node);
                let event_type = if self.accessibility_focus == Some(id) {
                    EVENT_VIEW_SELECTED
                } else {
                    EVENT_VIEW_SCROLLED
                };
                self.events.push(QueuedEvent::RangeValueChanged {
                    virtual_view_id: id,
                    event_type,
                    range,
                });
            }
        }
        // TODO: other events
    }

    fn focus_moved(&mut self, _old_node: Option<&NodeRef>, new_node: Option<&NodeRef>) {
        if let Some(new_node) = new_node {
            enqueue_focus_event_if_applicable(self.events, self.node_id_map, new_node);
        }
    }

    fn node_removed(&mut self, node: &NodeRef) {
        self.enqueue_window_content_changed_if_needed();
        // Framebind patch: the node's Java id goes with it, so the map stays the size of the
        // tree. A later query for that id finds nothing, as for any unknown id.
        self.node_id_map.remove(node.id());
        // TODO: other events?
    }
}

const PLACEHOLDER_ROOT_ID: NodeId = NodeId(0);

#[derive(Debug, Default)]
enum State {
    #[default]
    Inactive,
    Placeholder(Tree),
    Active(Tree),
}

impl State {
    fn get_or_init_tree<H: ActivationHandler + ?Sized>(
        &mut self,
        activation_handler: &mut H,
    ) -> &Tree {
        match self {
            Self::Inactive => {
                *self = match activation_handler.request_initial_tree() {
                    Some(initial_state) => Self::Active(Tree::new(initial_state, true)),
                    None => {
                        let placeholder_update = TreeUpdate {
                            nodes: vec![(PLACEHOLDER_ROOT_ID, Node::new(Role::Window))],
                            tree: Some(TreeInfo::new(PLACEHOLDER_ROOT_ID)),
                            tree_id: TreeId::ROOT,
                            focus: PLACEHOLDER_ROOT_ID,
                        };
                        Self::Placeholder(Tree::new(placeholder_update, true))
                    }
                };
                self.get_or_init_tree(activation_handler)
            }
            Self::Placeholder(tree) => tree,
            Self::Active(tree) => tree,
        }
    }

    fn get_full_tree(&mut self) -> Option<&mut Tree> {
        match self {
            Self::Inactive => None,
            Self::Placeholder(_) => None,
            Self::Active(tree) => Some(tree),
        }
    }
}

fn update_tree(
    events: &mut Vec<QueuedEvent>,
    node_id_map: &mut NodeIdMap,
    accessibility_focus: Option<jint>,
    tree: &mut Tree,
    update: TreeUpdate,
) {
    let mut handler = AdapterChangeHandler::new(events, node_id_map, accessibility_focus);
    tree.update_and_process_changes(update, &mut handler);
}

/// A text input as it was before a text selection action changed it
/// in the adapter's tree, ahead of the app.
#[derive(Debug)]
struct PendingTextSelection {
    id: FullNodeId,
    node: Node,
}

/// Low-level AccessKit adapter for Android.
///
/// This layer provides maximum flexibility in the application threading
/// model, the interface between Java and native code, and the implementation
/// of action callbacks, at the expense of requiring its caller to provide
/// glue code. For a higher-level implementation built on this type, see
/// [`InjectingAdapter`].
///
/// [`InjectingAdapter`]: crate::InjectingAdapter
#[derive(Debug, Default)]
pub struct Adapter {
    node_id_map: NodeIdMap,
    state: State,
    accessibility_focus: Option<jint>,
    hover_target: Option<jint>,
    pending_text_selection: Option<PendingTextSelection>,
    data_sensitive: bool,
}

impl Adapter {
    /// Mark every `AccessibilityNodeInfo` this adapter creates, and every
    /// event it raises from now on, as data-sensitive (on API 34 and later;
    /// earlier versions have no such flag). Android then shows them only to
    /// accessibility services that declare themselves tools for people with
    /// disabilities, such as screen readers.
    ///
    /// Use this when the host view is marked
    /// `ACCESSIBILITY_DATA_SENSITIVE_YES`: the framework would mark the
    /// events a view sends itself, but this adapter sends its events
    /// through the view's parent.
    pub fn set_data_sensitive(&mut self, data_sensitive: bool) {
        self.data_sensitive = data_sensitive;
    }

    /// Whether this adapter marks what it creates and raises as
    /// data-sensitive (see [`Adapter::set_data_sensitive`]).
    pub fn data_sensitive(&self) -> bool {
        self.data_sensitive
    }

    fn finish_events(&self, events: Option<QueuedEvents>) -> Option<QueuedEvents> {
        events.map(|mut events| {
            events.data_sensitive = self.data_sensitive;
            events
        })
    }

    /// Undo the text selection change that the last text selection action
    /// made to this adapter's tree, without raising any events.
    ///
    /// A text selection action changes the adapter's tree before the
    /// [`ActionHandler`] gets the request, as TalkBack expects the change to
    /// take effect immediately. Call this right after
    /// [`Adapter::perform_action`] when the handler refused that request,
    /// instead of raising the events that call returned, so that the
    /// adapter's tree matches the app's again and the app's next update
    /// raises no events for a move that never happened.
    ///
    /// Does nothing if there is no such change, if
    /// [`Adapter::update_if_active`] has applied an update since, or if
    /// another action has been performed since.
    pub fn revert_text_selection(&mut self) {
        let Some(pending) = self.pending_text_selection.take() else {
            return;
        };
        let Some(tree) = self.state.get_full_tree() else {
            return;
        };
        let tree_state = tree.state();
        let Some((node_id, tree_id)) = tree_state.locate_node(pending.id) else {
            return;
        };
        let Some((focus_id, _)) = tree_state.locate_node(tree_state.focus_id_in_tree()) else {
            return;
        };
        let update = TreeUpdate {
            nodes: vec![(node_id, pending.node)],
            tree: None,
            tree_id,
            focus: focus_id,
        };
        // The screen reader never heard of the change, so it hears nothing
        // of its undoing either.
        let mut events = Vec::new();
        update_tree(
            &mut events,
            &mut self.node_id_map,
            self.accessibility_focus,
            tree,
            update,
        );
    }

    /// If and only if the tree has been initialized, call the provided function
    /// and apply the resulting update. Note: If the caller's implementation of
    /// [`ActivationHandler::request_initial_tree`] initially returned `None`,
    /// the [`TreeUpdate`] returned by the provided function must contain
    /// a full tree.
    ///
    /// If a [`QueuedEvents`] instance is returned, the caller must call
    /// [`QueuedEvents::raise`] on it.
    ///
    /// This method may be safely called on any thread, but refer to
    /// [`QueuedEvents::raise`] for restrictions on the context in which
    /// it should be called.
    pub fn update_if_active(
        &mut self,
        update_factory: impl FnOnce() -> TreeUpdate,
    ) -> Option<QueuedEvents> {
        let mut events = Vec::new();
        // The app's update is the truth now, whatever it says.
        self.pending_text_selection = None;
        match &mut self.state {
            State::Inactive => return None,
            State::Placeholder(_) => {
                let tree = Tree::new(update_factory(), true);
                enqueue_window_content_changed(&mut events);
                let state = tree.state();
                if let Some(focus) = state.focus() {
                    enqueue_focus_event_if_applicable(&mut events, &mut self.node_id_map, &focus);
                }
                self.state = State::Active(tree);
            }
            State::Active(tree) => {
                update_tree(
                    &mut events,
                    &mut self.node_id_map,
                    self.accessibility_focus,
                    tree,
                    update_factory(),
                );
            }
        }
        self.finish_events((!events.is_empty()).then_some(QueuedEvents::new(events)))
    }

    /// Create an `AccessibilityNodeInfo` for the AccessKit node
    /// corresponding to the given virtual view ID. Returns null if
    /// there is no such node.
    ///
    /// The `host` parameter is the Android view for this adapter.
    /// It must be an instance of `android.view.View` or a subclass.
    pub fn create_accessibility_node_info<'local, H: ActivationHandler + ?Sized>(
        &mut self,
        activation_handler: &mut H,
        env: &mut Env<'local>,
        host: &JObject,
        virtual_view_id: jint,
    ) -> Result<JObject<'local>> {
        let tree = self.state.get_or_init_tree(activation_handler);
        let tree_state = tree.state();
        let node = if virtual_view_id == HOST_VIEW_ID {
            tree_state.root()
        } else {
            let Some(accesskit_id) = self.node_id_map.get_accesskit_id(virtual_view_id) else {
                return Ok(JObject::null());
            };
            let Some(node) = tree_state.node_by_id(accesskit_id) else {
                return Ok(JObject::null());
            };
            node
        };

        let node_info_class =
            env.find_class(jni_str!("android/view/accessibility/AccessibilityNodeInfo"))?;
        let node_info = env
            .call_static_method(
                &node_info_class,
                jni_str!("obtain"),
                jni_sig!(
                    "(Landroid/view/View;I)Landroid/view/accessibility/AccessibilityNodeInfo;"
                ),
                &[host.into(), virtual_view_id.into()],
            )?
            .l()?;

        let package_name = get_package_name(env, host)?;
        env.call_method(
            &node_info,
            jni_str!("setPackageName"),
            jni_sig!("(Ljava/lang/CharSequence;)V"),
            &[(&package_name).into()],
        )?;

        let wrapper = NodeWrapper(&node);
        wrapper.populate_node_info(env, host, &mut self.node_id_map, &node_info)?;
        if self.data_sensitive && can_mark_data_sensitive(env)? {
            mark_data_sensitive(env, &node_info)?;
        }

        let is_accessibility_focus = self.accessibility_focus == Some(virtual_view_id);
        env.call_method(
            &node_info,
            jni_str!("setAccessibilityFocused"),
            jni_sig!("(Z)V"),
            &[is_accessibility_focus.into()],
        )?;
        add_action(
            env,
            &node_info,
            if is_accessibility_focus {
                ACTION_CLEAR_ACCESSIBILITY_FOCUS
            } else {
                ACTION_ACCESSIBILITY_FOCUS
            },
        )?;

        Ok(node_info)
    }

    /// Create an `AccessibilityNodeInfo` for the AccessKit node
    /// with the given focus type. Returns null if there is no such node.
    ///
    /// The `host` parameter is the Android view for this adapter.
    /// It must be an instance of `android.view.View` or a subclass.
    pub fn find_focus<'local, H: ActivationHandler + ?Sized>(
        &mut self,
        activation_handler: &mut H,
        env: &mut Env<'local>,
        host: &JObject,
        focus_type: jint,
    ) -> Result<JObject<'local>> {
        let virtual_view_id = match focus_type {
            FOCUS_INPUT => {
                let tree = self.state.get_or_init_tree(activation_handler);
                let tree_state = tree.state();
                let node = tree_state.focus_in_tree();
                self.node_id_map.get_or_create_java_id(&node)
            }
            FOCUS_ACCESSIBILITY => {
                let Some(id) = self.accessibility_focus else {
                    return Ok(JObject::null());
                };
                id
            }
            _ => return Ok(JObject::null()),
        };
        self.create_accessibility_node_info(activation_handler, env, host, virtual_view_id)
    }

    fn perform_simple_action<H: ActionHandler + ?Sized>(
        &mut self,
        action_handler: &mut H,
        virtual_view_id: jint,
        action: jint,
    ) -> Option<QueuedEvents> {
        let tree = self.state.get_full_tree()?;
        let tree_state = tree.state();
        let target = if virtual_view_id == HOST_VIEW_ID {
            tree_state.root_id()
        } else {
            self.node_id_map.get_accesskit_id(virtual_view_id)?
        };
        let (target_node, target_tree) = tree_state.locate_node(target)?;
        let mut events = Vec::new();
        let request = match action {
            ACTION_CLICK => ActionRequest {
                action: {
                    let node = tree_state.node_by_id(target).unwrap();
                    if node.is_focusable(&filter)
                        && !node.is_focused()
                        && !node.is_clickable(&filter)
                    {
                        Action::Focus
                    } else {
                        Action::Click
                    }
                },
                target_tree,
                target_node,
                data: None,
            },
            ACTION_FOCUS => ActionRequest {
                action: Action::Focus,
                target_tree,
                target_node,
                data: None,
            },
            ACTION_SCROLL_BACKWARD | ACTION_SCROLL_FORWARD => {
                let node = tree_state.node_by_id(target).unwrap();
                let backward = action == ACTION_SCROLL_BACKWARD;
                let is_range_control =
                    node.supports_increment(&filter) || node.supports_decrement(&filter);
                let action = if is_range_control {
                    if backward {
                        Action::Decrement
                    } else {
                        Action::Increment
                    }
                } else if let Some(orientation) = node.orientation() {
                    match orientation {
                        Orientation::Horizontal => {
                            if backward {
                                Action::ScrollLeft
                            } else {
                                Action::ScrollRight
                            }
                        }
                        Orientation::Vertical => {
                            if backward {
                                Action::ScrollUp
                            } else {
                                Action::ScrollDown
                            }
                        }
                    }
                } else if backward {
                    if node.supports_action(Action::ScrollUp, &filter) {
                        Action::ScrollUp
                    } else {
                        Action::ScrollLeft
                    }
                } else if node.supports_action(Action::ScrollDown, &filter) {
                    Action::ScrollDown
                } else {
                    Action::ScrollRight
                };
                ActionRequest {
                    action,
                    target_tree,
                    target_node,
                    data: (!is_range_control).then_some(ActionData::ScrollUnit(ScrollUnit::Page)),
                }
            }
            ACTION_ACCESSIBILITY_FOCUS => {
                self.accessibility_focus = Some(virtual_view_id);
                events.push(QueuedEvent::InvalidateHost);
                events.push(QueuedEvent::Simple {
                    virtual_view_id,
                    event_type: EVENT_VIEW_ACCESSIBILITY_FOCUSED,
                });
                return Some(QueuedEvents::new(events));
            }
            ACTION_CLEAR_ACCESSIBILITY_FOCUS => {
                if self.accessibility_focus == Some(virtual_view_id) {
                    self.accessibility_focus = None;
                }
                events.push(QueuedEvent::InvalidateHost);
                events.push(QueuedEvent::Simple {
                    virtual_view_id,
                    event_type: EVENT_VIEW_ACCESSIBILITY_FOCUS_CLEARED,
                });
                return Some(QueuedEvents::new(events));
            }
            _ => {
                return None;
            }
        };
        action_handler.do_action(request);
        if action == ACTION_CLICK {
            events.push(QueuedEvent::Simple {
                virtual_view_id,
                event_type: EVENT_VIEW_CLICKED,
            });
        }
        Some(QueuedEvents::new(events))
    }

    fn set_progress<H: ActionHandler + ?Sized>(
        &mut self,
        action_handler: &mut H,
        virtual_view_id: jint,
        value: jfloat,
    ) -> Option<QueuedEvents> {
        let tree = self.state.get_full_tree()?;
        let tree_state = tree.state();
        let target = self.node_id_map.get_accesskit_id(virtual_view_id)?;
        let (target_node, target_tree) = tree_state.locate_node(target)?;
        let node = tree_state.node_by_id(target)?;
        if !node.supports_action(Action::SetValue, &filter) || node.numeric_value().is_none() {
            return None;
        }
        action_handler.do_action(ActionRequest {
            action: Action::SetValue,
            target_tree,
            target_node,
            data: Some(ActionData::NumericValue(value.into())),
        });
        Some(QueuedEvents::new(Vec::new()))
    }

    fn set_text_selection_common<H: ActionHandler + ?Sized, F, Extra>(
        &mut self,
        action_handler: &mut H,
        events: &mut Vec<QueuedEvent>,
        virtual_view_id: jint,
        selection_factory: F,
    ) -> Option<Extra>
    where
        for<'a> F: FnOnce(&'a NodeRef<'a>) -> Option<(TextPosition<'a>, TextPosition<'a>, Extra)>,
    {
        let tree = self.state.get_full_tree()?;
        let tree_state = tree.state();
        let node = if virtual_view_id == HOST_VIEW_ID {
            tree_state.root()
        } else {
            let id = self.node_id_map.get_accesskit_id(virtual_view_id)?;
            tree_state.node_by_id(id)?
        };
        let (node_id, tree_id) = tree_state.locate_node(node.id())?;
        let (focus_id, _) = tree_state.locate_node(tree_state.focus_id_in_tree())?;
        // TalkBack expects the text selection change to take effect
        // immediately, so we optimistically update the node.
        // But don't be *too* optimistic.
        if !node.supports_action(Action::SetTextSelection, &filter) {
            return None;
        }
        let (anchor, focus, extra) = selection_factory(&node)?;
        let selection = TextSelection {
            anchor: anchor.to_raw(),
            focus: focus.to_raw(),
        };
        let old_node = node.data().clone();
        let full_id = node.id();
        let mut new_node = old_node.clone();
        new_node.set_text_selection(selection);
        let update = TreeUpdate {
            nodes: vec![(node_id, new_node)],
            tree: None,
            tree_id,
            focus: focus_id,
        };
        update_tree(
            events,
            &mut self.node_id_map,
            self.accessibility_focus,
            tree,
            update,
        );
        self.pending_text_selection = Some(PendingTextSelection {
            id: full_id,
            node: old_node,
        });
        let request = ActionRequest {
            action: Action::SetTextSelection,
            target_tree: tree_id,
            target_node: node_id,
            data: Some(ActionData::SetTextSelection(selection)),
        };
        action_handler.do_action(request);
        Some(extra)
    }

    fn set_text_selection<H: ActionHandler + ?Sized>(
        &mut self,
        action_handler: &mut H,
        virtual_view_id: jint,
        anchor: jint,
        focus: jint,
    ) -> Option<QueuedEvents> {
        let mut events = Vec::new();
        self.set_text_selection_common(action_handler, &mut events, virtual_view_id, |node| {
            let anchor = usize::try_from(anchor).ok()?;
            let anchor = node.text_position_from_global_utf16_index(anchor)?;
            let focus = usize::try_from(focus).ok()?;
            let focus = node.text_position_from_global_utf16_index(focus)?;
            Some((anchor, focus, ()))
        })?;
        Some(QueuedEvents::new(events))
    }

    fn collapse_text_selection<H: ActionHandler + ?Sized>(
        &mut self,
        action_handler: &mut H,
        virtual_view_id: jint,
    ) -> Option<QueuedEvents> {
        let mut events = Vec::new();
        self.set_text_selection_common(action_handler, &mut events, virtual_view_id, |node| {
            node.text_selection_focus().map(|pos| (pos, pos, ()))
        })?;
        Some(QueuedEvents::new(events))
    }

    fn traverse_text<H: ActionHandler + ?Sized>(
        &mut self,
        action_handler: &mut H,
        virtual_view_id: jint,
        granularity: jint,
        forward: bool,
        extend_selection: bool,
    ) -> Option<QueuedEvents> {
        let mut events = Vec::new();
        let (segment_start, segment_end) =
            self.set_text_selection_common(action_handler, &mut events, virtual_view_id, |node| {
                let current = node.text_selection_focus().unwrap_or_else(|| {
                    let range = node.document_range();
                    if forward { range.start() } else { range.end() }
                });
                if (forward && current.is_document_end())
                    || (!forward && current.is_document_start())
                {
                    return None;
                }
                let current = if forward {
                    current.biased_to_start()
                } else {
                    current.biased_to_end()
                };
                let (segment_start, segment_end) = match granularity {
                    MOVEMENT_GRANULARITY_CHARACTER => {
                        if forward {
                            (current, current.forward_to_character_end())
                        } else {
                            (current.backward_to_character_start(), current)
                        }
                    }
                    MOVEMENT_GRANULARITY_WORD => {
                        if forward {
                            let start = if current.is_word_start() {
                                current
                            } else {
                                let start = current.forward_to_word_start();
                                if start.is_document_end() {
                                    return None;
                                }
                                start
                            };
                            (start, start.forward_to_word_end())
                        } else {
                            let end = if current.is_line_end() || current.is_word_start() {
                                current
                            } else {
                                let end = current.backward_to_word_start().biased_to_end();
                                if end.is_document_start() {
                                    return None;
                                }
                                end
                            };
                            (end.backward_to_word_start(), end)
                        }
                    }
                    MOVEMENT_GRANULARITY_LINE => {
                        if forward {
                            let start = if current.is_line_start() {
                                current
                            } else {
                                let start = current.forward_to_line_start();
                                if start.is_document_end() {
                                    return None;
                                }
                                start
                            };
                            (start, start.forward_to_line_end())
                        } else {
                            let end = if current.is_line_end() {
                                current
                            } else {
                                let end = current.backward_to_line_start().biased_to_end();
                                if end.is_document_start() {
                                    return None;
                                }
                                end
                            };
                            (end.backward_to_line_start(), end)
                        }
                    }
                    MOVEMENT_GRANULARITY_PARAGRAPH => {
                        if forward {
                            let mut start = current;
                            while start.is_paragraph_separator() {
                                start = start.forward_to_paragraph_start();
                            }
                            if start.is_document_end() {
                                return None;
                            }
                            let mut end = start.forward_to_paragraph_end();
                            let prev = end.backward_to_character_start();
                            if prev.is_paragraph_separator() {
                                end = prev;
                            }
                            (start, end)
                        } else {
                            let mut end = current;
                            while !end.is_document_start()
                                && end.backward_to_character_start().is_paragraph_separator()
                            {
                                end = end.backward_to_character_start();
                            }
                            if end.is_document_start() {
                                return None;
                            }
                            (end.backward_to_paragraph_start(), end)
                        }
                    }
                    _ => {
                        return None;
                    }
                };
                if segment_start == segment_end {
                    return None;
                }
                let focus = if forward { segment_end } else { segment_start };
                let anchor = if extend_selection {
                    node.text_selection_anchor().unwrap_or(if forward {
                        segment_start
                    } else {
                        segment_end
                    })
                } else {
                    focus
                };
                Some((
                    anchor,
                    focus,
                    (
                        segment_start.to_global_utf16_index(),
                        segment_end.to_global_utf16_index(),
                    ),
                ))
            })?;
        events.push(QueuedEvent::TextTraversed {
            virtual_view_id,
            granularity,
            forward,
            segment_start: segment_start as jint,
            segment_end: segment_end as jint,
        });
        Some(QueuedEvents::new(events))
    }

    /// Perform the specified accessibility action.
    ///
    /// If a [`QueuedEvents`] instance is returned, the caller must call
    /// [`QueuedEvents::raise`] on it, and the Java `performAction` method
    /// must return `true`. Otherwise, the Java `performAction` method
    /// must either handle the action some other way or return `false`.
    ///
    /// This method may be safely called on any thread, but refer to
    /// [`QueuedEvents::raise`] for restrictions on the context in which
    /// it should be called.
    pub fn perform_action<H: ActionHandler + ?Sized>(
        &mut self,
        action_handler: &mut H,
        virtual_view_id: jint,
        action: &PlatformAction,
    ) -> Option<QueuedEvents> {
        // A revert only ever refers to the action performed last.
        self.pending_text_selection = None;
        let events = match action.0 {
            PlatformActionInner::Simple { action } => {
                self.perform_simple_action(action_handler, virtual_view_id, action)
            }
            PlatformActionInner::SetTextSelection { anchor, focus } => {
                self.set_text_selection(action_handler, virtual_view_id, anchor, focus)
            }
            PlatformActionInner::CollapseTextSelection => {
                self.collapse_text_selection(action_handler, virtual_view_id)
            }
            PlatformActionInner::TraverseText {
                granularity,
                forward,
                extend_selection,
            } => self.traverse_text(
                action_handler,
                virtual_view_id,
                granularity,
                forward,
                extend_selection,
            ),
            PlatformActionInner::SetProgress { value } => {
                self.set_progress(action_handler, virtual_view_id, value)
            }
        };
        self.finish_events(events)
    }

    fn virtual_view_at_point<H: ActivationHandler + ?Sized>(
        &mut self,
        activation_handler: &mut H,
        x: jfloat,
        y: jfloat,
    ) -> Option<jint> {
        let tree = self.state.get_or_init_tree(activation_handler);
        let tree_state = tree.state();
        let root = tree_state.root();
        let point = Point::new(x.into(), y.into());
        let point = root.transform().inverse() * point;
        let node = root.node_at_point(point, &filter)?;
        Some(self.node_id_map.get_or_create_java_id(&node))
    }

    /// Handle the provided hover event.
    ///
    /// The `action`, `x`, and `y` parameters must be retrieved from
    /// the corresponding properties on an Android motion event. These
    /// parameters are passed individually so you can use either a Java
    /// or NDK event.
    ///
    /// If a [`QueuedEvents`] instance is returned, the caller must call
    /// [`QueuedEvents::raise`] on it, and if using Java, the event handler
    /// must return `true`. Otherwise, if using Java, the event handler
    /// must either handle the event some other way or return `false`.
    ///
    /// This method may be safely called on any thread, but refer to
    /// [`QueuedEvents::raise`] for restrictions on the context in which
    /// it should be called.
    pub fn on_hover_event<H: ActivationHandler + ?Sized>(
        &mut self,
        activation_handler: &mut H,
        action: jint,
        x: jfloat,
        y: jfloat,
    ) -> Option<QueuedEvents> {
        let mut events = Vec::new();
        match action {
            MOTION_ACTION_HOVER_ENTER | MOTION_ACTION_HOVER_MOVE => {
                let new_id = self.virtual_view_at_point(activation_handler, x, y);
                if self.hover_target != new_id {
                    if let Some(virtual_view_id) = new_id {
                        events.push(QueuedEvent::Simple {
                            virtual_view_id,
                            event_type: EVENT_VIEW_HOVER_ENTER,
                        });
                    }
                    if let Some(virtual_view_id) = self.hover_target {
                        events.push(QueuedEvent::Simple {
                            virtual_view_id,
                            event_type: EVENT_VIEW_HOVER_EXIT,
                        });
                    }
                    self.hover_target = new_id;
                }
            }
            MOTION_ACTION_HOVER_EXIT => {
                if let Some(virtual_view_id) = self.hover_target.take() {
                    events.push(QueuedEvent::Simple {
                        virtual_view_id,
                        event_type: EVENT_VIEW_HOVER_EXIT,
                    });
                }
            }
            _ => return None,
        }
        self.finish_events(Some(QueuedEvents::new(events)))
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{
        Action, ActionHandler, ActionRequest, ActivationHandler, Live, Node, NodeId, Role,
        TextPosition, TextSelection, TreeId, TreeInfo, TreeUpdate,
    };
    use accesskit_consumer::Tree;
    use jni::sys::jint;

    use super::{Adapter, State};
    use crate::{
        action::{PlatformAction, PlatformActionInner},
        event::QueuedEvent,
        util::{ACTION_CLICK, HOST_VIEW_ID, MOTION_ACTION_HOVER_EXIT},
    };

    const ROOT: NodeId = NodeId(0);
    const INPUT: NodeId = NodeId(1);
    const RUN: NodeId = NodeId(2);

    #[derive(Default)]
    struct Requests(Vec<ActionRequest>);

    impl ActionHandler for Requests {
        fn do_action(&mut self, request: ActionRequest) {
            self.0.push(request);
        }
    }

    impl ActivationHandler for Requests {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            None
        }
    }

    /// A focused text input holding "hello", its caret at `caret`.
    fn update(caret: usize) -> TreeUpdate {
        let mut root = Node::new(Role::Window);
        root.set_children(vec![INPUT]);
        let mut input = Node::new(Role::TextInput);
        input.set_children(vec![RUN]);
        input.add_action(Action::Focus);
        input.add_action(Action::SetTextSelection);
        let at = TextPosition {
            node: RUN,
            character_index: caret,
        };
        input.set_text_selection(TextSelection {
            anchor: at,
            focus: at,
        });
        let mut run = Node::new(Role::TextRun);
        run.set_value("hello");
        run.set_character_lengths(vec![1; 5]);
        TreeUpdate {
            nodes: vec![(ROOT, root), (INPUT, input), (RUN, run)],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: INPUT,
        }
    }

    /// An adapter whose tree is `update(0)`, and the input's Java id.
    fn active() -> (Adapter, jint) {
        let mut adapter = Adapter {
            state: State::Active(Tree::new(update(0), true)),
            ..Adapter::default()
        };
        let State::Active(tree) = &adapter.state else {
            unreachable!()
        };
        let state = tree.state();
        let input = state.node_by_tree_local_id(INPUT, TreeId::ROOT).unwrap();
        let id = adapter.node_id_map.get_or_create_java_id(&input);
        (adapter, id)
    }

    fn caret(adapter: &Adapter) -> Option<usize> {
        let State::Active(tree) = &adapter.state else {
            return None;
        };
        let state = tree.state();
        let input = state.node_by_tree_local_id(INPUT, TreeId::ROOT)?;
        Some(input.data().text_selection()?.focus.character_index)
    }

    fn move_caret(adapter: &mut Adapter, id: jint, to: jint) -> Vec<ActionRequest> {
        let mut requests = Requests::default();
        let action = PlatformAction(PlatformActionInner::SetTextSelection {
            anchor: to,
            focus: to,
        });
        let events = adapter.perform_action(&mut requests, id, &action);
        assert!(events.is_some_and(|events| {
            events
                .events
                .iter()
                .any(|e| matches!(e, QueuedEvent::TextSelectionChanged { .. }))
        }));
        requests.0
    }

    /// The app's tree without the input: the root alone.
    fn without_input() -> TreeUpdate {
        TreeUpdate {
            nodes: vec![(ROOT, Node::new(Role::Window))],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: ROOT,
        }
    }

    #[test]
    fn a_removed_node_leaves_the_id_map() {
        let (mut adapter, id) = active();
        assert_eq!(adapter.node_id_map.len(), 1);
        assert!(adapter.update_if_active(without_input).is_some());
        assert_eq!(adapter.node_id_map.get_accesskit_id(id), None);
        assert_eq!(adapter.node_id_map.len(), 0, "nothing kept for it");
        // Back again, it gets a new id.
        assert!(adapter.update_if_active(|| update(0)).is_some());
        let State::Active(tree) = &adapter.state else {
            unreachable!()
        };
        let state = tree.state();
        let input = state.node_by_tree_local_id(INPUT, TreeId::ROOT).unwrap();
        assert_ne!(adapter.node_id_map.get_or_create_java_id(&input), id);
    }

    #[test]
    fn revert_text_selection_restores_the_node_without_events() {
        let (mut adapter, id) = active();
        let requests = move_caret(&mut adapter, id, 3);
        assert_eq!(requests.len(), 1);
        // Applied before the app answered.
        assert_eq!(caret(&adapter), Some(3));

        adapter.revert_text_selection();
        assert_eq!(caret(&adapter), Some(0));
        // The adapter's tree is the app's again: the app's unchanged tree
        // raises nothing, not even a selection change.
        assert!(adapter.update_if_active(|| update(0)).is_none());

        // Without the revert, the app's tree reads as a selection change.
        let (mut adapter, id) = active();
        move_caret(&mut adapter, id, 3);
        let events = adapter.update_if_active(|| update(0)).unwrap();
        assert!(
            events
                .events
                .iter()
                .any(|e| matches!(e, QueuedEvent::TextSelectionChanged { .. }))
        );
    }

    #[test]
    fn revert_without_a_pending_move_does_nothing() {
        let (mut adapter, _) = active();
        adapter.revert_text_selection();
        assert_eq!(caret(&adapter), Some(0));
        // Inactive: nothing to revert, and no panic.
        let mut adapter = Adapter::default();
        adapter.revert_text_selection();
        assert!(caret(&adapter).is_none());
    }

    #[test]
    fn revert_refers_only_to_the_last_action() {
        // A move the app took, then an action of another kind: a revert
        // after it must not undo the move.
        let (mut adapter, id) = active();
        move_caret(&mut adapter, id, 3);
        let click = PlatformAction(PlatformActionInner::Simple {
            action: ACTION_CLICK,
        });
        let _ = adapter.perform_action(&mut Requests::default(), id, &click);
        adapter.revert_text_selection();
        assert_eq!(caret(&adapter), Some(3));
    }

    #[test]
    fn revert_undoes_only_the_last_move() {
        let (mut adapter, id) = active();
        move_caret(&mut adapter, id, 3);
        move_caret(&mut adapter, id, 4);
        adapter.revert_text_selection();
        assert_eq!(caret(&adapter), Some(3));
    }

    #[test]
    fn accepted_move_survives_a_late_revert() {
        let (mut adapter, id) = active();
        move_caret(&mut adapter, id, 3);
        adapter.revert_text_selection();
        move_caret(&mut adapter, id, 4);
        // The app took the move to 4 and says so; a late revert keeps it.
        assert!(adapter.update_if_active(|| update(4)).is_none());
        adapter.revert_text_selection();
        assert_eq!(caret(&adapter), Some(4));
    }

    #[test]
    fn app_update_drops_the_pending_revert() {
        let (mut adapter, id) = active();
        move_caret(&mut adapter, id, 3);
        // The app answers with a tree of its own: that is the truth now.
        let _ = adapter.update_if_active(|| update(5));
        adapter.revert_text_selection();
        assert_eq!(caret(&adapter), Some(5));
    }

    /// A window holding a slider at `value` of 0 to 1, read as `spoken`.
    fn slider(value: f64, spoken: &str) -> TreeUpdate {
        let mut root = Node::new(Role::Window);
        root.set_children(vec![INPUT]);
        let mut slider = Node::new(Role::Slider);
        slider.set_label("Volume");
        slider.set_value(spoken);
        slider.set_numeric_value(value);
        slider.set_min_numeric_value(0.0);
        slider.set_max_numeric_value(1.0);
        slider.add_action(Action::SetValue);
        TreeUpdate {
            nodes: vec![(ROOT, root), (INPUT, slider)],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        }
    }

    #[test]
    fn a_slider_value_change_raises_a_range_event() {
        let mut adapter = Adapter {
            state: State::Active(Tree::new(slider(0.4, "40 percent"), true)),
            ..Adapter::default()
        };
        let events = adapter
            .update_if_active(|| slider(0.5, "50 percent"))
            .expect("events for the change");
        let range = events.events.iter().find_map(|event| match event {
            QueuedEvent::RangeValueChanged { range, .. } => Some(range.current),
            _ => None,
        });
        assert_eq!(range, Some(0.5));
    }

    #[test]
    fn a_live_slider_announces_its_new_value() {
        let live = |value, spoken| {
            let mut update = slider(value, spoken);
            update.nodes[1].1.set_live(Live::Polite);
            update
        };
        let mut adapter = Adapter {
            state: State::Active(Tree::new(live(0.4, "40 percent"), true)),
            ..Adapter::default()
        };
        let events = adapter
            .update_if_active(|| live(0.5, "50 percent"))
            .expect("events for the change");
        // The window's own change has the host's id; the live region's has
        // the slider's.
        let announced = events.events.iter().any(|event| {
            matches!(event, QueuedEvent::WindowContentChanged { virtual_view_id }
                if *virtual_view_id != HOST_VIEW_ID)
        });
        assert!(announced);
    }

    #[test]
    fn data_sensitive_reads_back() {
        let mut adapter = Adapter::default();
        assert!(!adapter.data_sensitive());
        adapter.set_data_sensitive(true);
        assert!(adapter.data_sensitive());
        adapter.set_data_sensitive(false);
        assert!(!adapter.data_sensitive());
    }

    #[test]
    fn events_are_data_sensitive_once_asked() {
        let (mut adapter, id) = active();
        let events = adapter.update_if_active(|| update(1)).unwrap();
        assert!(!events.data_sensitive);
        let hover = adapter
            .on_hover_event(&mut Requests::default(), MOTION_ACTION_HOVER_EXIT, 0.0, 0.0)
            .unwrap();
        assert!(!hover.data_sensitive);

        adapter.set_data_sensitive(true);
        let events = adapter.update_if_active(|| update(2)).unwrap();
        assert!(events.data_sensitive);
        let mut requests = Requests::default();
        let action = PlatformAction(PlatformActionInner::SetTextSelection {
            anchor: 4,
            focus: 4,
        });
        assert!(
            adapter
                .perform_action(&mut requests, id, &action)
                .unwrap()
                .data_sensitive
        );
        let hover = adapter
            .on_hover_event(&mut Requests::default(), MOTION_ACTION_HOVER_EXIT, 0.0, 0.0)
            .unwrap();
        assert!(hover.data_sensitive);

        adapter.set_data_sensitive(false);
        assert!(
            !adapter
                .update_if_active(|| update(3))
                .unwrap()
                .data_sensitive
        );
    }
}
