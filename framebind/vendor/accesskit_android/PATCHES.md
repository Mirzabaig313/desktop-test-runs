# The changes of this fork against accesskit_android 0.10.0

The package `framebind-accesskit-android` is a copy of
[`accesskit_android` 0.10.0](https://crates.io/crates/accesskit_android/0.10.0) (AccessKit commit
`6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8`, `adapters/android`) with the changes below. Until
2026-12-26 it was a copy of 0.9.1. The one change of 0.10.0 is upstream's move to `jni` 0.22
([`93c9a5d`](https://github.com/AccessKit/accesskit/commit/93c9a5dc7d3c168a296ecafc01e4d00abaad9535));
it was taken as upstream wrote it, and the JNI calls of our own changes were moved in the same way
("The move to jni 0.22" below). Notes below that name 0.9.1 hold for 0.10.0 too. It has a
name and a version of its own, so it is published on crates.io and reaches every app that uses
`framebind-android`. The library's name stays `accesskit_android`. In the Framebind repository it
is in `vendor/accesskit_android`, a workspace member, so the workspace's clippy and tests cover it.

**Drop this fork once upstream releases these changes:** make `framebind-android` depend on the
upstream release that has them, and remove `vendor/accesskit_android` and its member line. Release
that `framebind-android` first, as a patch of every minor version in use, and yank the versions of
this crate only then: a new project can no longer resolve a `framebind-android` that depends on a
yanked version, and has to find a newer one.

## What was copied, and what was left out

- Kept: `src/` and `CHANGELOG.md` (upstream's).
- Written for the fork: `Cargo.toml` (the dependencies are upstream's, `jni` at the workspace's
  version, which is upstream's 0.22.4; `accesskit_consumer` at 0.39.2, where 0.10.0 asks for 0.39.3)
  and `README.md`.
- Added: `LICENSE-APACHE`, `LICENSE-MIT` and `LICENSE.chromium` from the root of the AccessKit
  repository. The published upstream crate has no licence files, and the sources name these files
  (`node.rs`, `adapter.rs` and `event.rs` are derived from Chromium and Flutter code).
- Added: `tests/public_api.rs`, which records the crate's public API with the other published crates'
  (`docs/public-api/framebind-accesskit-android.txt`). The package leaves it out.
- Left out: `classes.dex`, `java/` and `build-dex.sh`, which only `InjectingAdapter` uses
  (Framebind uses the low-level `Adapter`), and with them the `embedded-dex` feature, which could
  not build without `classes.dex` (see the table). Also left out: `examples/`,
  `Cargo.toml.orig`, `Cargo.lock`, `.cargo_vcs_info.json`.

## Changes against 0.10.0

Upstream code is otherwise untouched and unformatted by us; only the lines below differ, and one
line under the header of each changed file that says so.

| File | Function | Change | Why |
| --- | --- | --- | --- |
| `src/node.rs` | `NodeWrapper::collection_info` (new), `populate_node_info` | A node with `size_of_set` gets `setCollectionInfo(CollectionInfo.obtain(rows, columns, false))`: `size_of_set` rows in one column, or one row when the node is horizontal (`orientation()`, so a tab list too). | 0.9.1 never maps `size_of_set`, so TalkBack never says "in list, 10,000 items". |
| `src/node.rs` | `NodeWrapper::collection_item_info`, `set_container` (new), `populate_node_info` | A node with `position_in_set` gets `setCollectionItemInfo(CollectionItemInfo.obtain(row, 1, column, 1, false))`, along the orientation of the nearest ancestor with `size_of_set`. | TalkBack says "item 5 of 10,000". AccessKit's `position_in_set` is zero-based (its docs; the AT-SPI adapter adds 1), as Android's indices are, so it goes over as is. |
| `src/node.rs` | `saturating_jint` (new) | Counts and positions above `i32::MAX` become `i32::MAX`. | Android takes `int`s. |
| `src/node.rs` | `NodeWrapper::is_edit_text` (new), `class_name` | The `EditText` roles moved into `is_edit_text`; `class_name` uses it. Same mapping. | Shared with the hint. |
| `src/node.rs` | `NodeWrapper::content_description` | `None` for an edit text. | TalkBack reads an `EditText`'s content description in place of its text, so some versions never read what was typed. Other nodes keep their description. |
| `src/node.rs` | `NodeWrapper::content_description`, `value_in_description` (new), `text` | A node that is neither an edit text nor named by its value (a `Label`) and has a non-empty value gets the content description "label, value" (the value alone without a label), and no text: only an edit text keeps its value as text. Exception: a `Document` or `Terminal` (or `Label`) node with text runs keeps its document's text as text; when it is single-line its value falls back to that text too, so it is read in both. `framebind-core` gives no such node text runs. | TalkBack speaks a non-text node's content description and not its text, so an image's or a progress bar's value ("Weak, 1 of 4", "40%") was never read. Kept out of the text so it is not read twice. |
| `src/node.rs` | `NodeWrapper::content_description` | A `Label` node (named by its value) that has a name of its own gets the content description "name, value". Without a name it stays the value alone; with an empty value it is the name. | A text with a name (`Text::name` in `framebind-widgets`) was read by its words alone and its name dropped. Test: `a_label_with_a_name_is_read_as_name_then_value`; the label case of `labels_text_inputs_and_label_only_nodes_keep_their_description_and_text` has no name. |
| `src/node.rs` | `NodeWrapper::hint_text` (new), `populate_node_info` | An edit text gets `setHintText`: its label, then its placeholder while the consumer exposes it (only while the input is empty), joined by ", ", as Material's `TextInputLayout` builds its hint. A placeholder equal to the label is read once. | 0.9.1 has no placeholder mapping, and puts the label where TalkBack hides the text. A password input's hint holds only label and placeholder, never its value. |
| `src/node.rs` | `NodeWrapper::error_text` (new), `populate_node_info` | A node with `invalid` set gets `setContentInvalid(true)` and `setError(description)`. Its content description is unchanged (an edit text still has none). | 0.9.1 maps no invalid state, so a screen reader never learns of a field's error; `framebind-core` sets an element's `Semantics::error` as the description with `Invalid::True`. The error is read from the description only, never from the value. |
| `src/adapter.rs` | `Adapter::revert_text_selection` (new), `PendingTextSelection` (new), `set_text_selection_common`, `update_if_active`, `perform_action` | `set_text_selection_common` keeps the node as it was before its optimistic move. `revert_text_selection` puts it back through `update_tree` into an events `Vec` it drops, so nothing is raised. `update_if_active` forgets the pending node (the app's tree is the truth after it), and so does `perform_action` before it runs (a revert only ever refers to the action performed last, so it can't undo a move the app took before a later, refused action). | When the app refuses a selection move, the host can undo it without a full rebuild that raises `TextSelectionChanged` and `WindowContentChanged` for a move TalkBack never heard of. |
| `src/adapter.rs` | `Adapter::set_data_sensitive` and `Adapter::data_sensitive` (new), `finish_events` (new), `update_if_active`, `perform_action`, `on_hover_event`, `create_accessibility_node_info` | An opt-in flag (off by default), with a getter so a host can check it. While on, every `QueuedEvents` the adapter returns carries it, and every node info it creates is marked with `setAccessibilityDataSensitive(true)` on API 34+. | AccessKit sends events through `parent.requestSendAccessibilityEvent`, so `View.sendAccessibilityEvent` never runs and the host view's `ACCESSIBILITY_DATA_SENSITIVE_YES` may not reach them. Marking node infos here means the host needs no extra call. |
| `src/util.rs`, `src/adapter.rs` | `NodeIdMap::remove` and `NodeIdMap::len` (new, `len` for tests only), `AdapterChangeHandler::node_removed` | A node that leaves the tree loses its Java id: both maps drop it. A later query for that id finds nothing, as for any unknown id, and the node gets a new id if it comes back. Test: `a_removed_node_leaves_the_id_map`. | 0.9.1 never prunes the map, so it grew by a few entries per announcement until accessibility was turned off. |
| `src/event.rs` | `QueuedEvents`, `QueuedEvents::new` (new), `raise`, `new_event`, every `send_*` | `QueuedEvents` is now a struct of the events and the flag. `raise` reads `SDK_INT` once and passes the flag down; `new_event` marks each event with `setAccessibilityDataSensitive(true)` when set. `send_text_traversed` has `#[allow(clippy::too_many_arguments)]` (8 arguments with the flag), as upstream allows lints item by item. | As above. |
| `src/util.rs` | `sdk_int`, `supports_data_sensitive`, `can_mark_data_sensitive`, `mark_data_sensitive` (new) | `Build.VERSION.SDK_INT` read once and cached in a `OnceLock`, as the accessibility manager is. | `setAccessibilityDataSensitive` came in API 34. |
| `Cargo.toml`, `src/inject.rs` | the `embedded-dex` feature, `delegate_class`, the documentation of `InjectingAdapter` | The feature is gone, with the branch of `delegate_class` it switched on; the branch without it, upstream's default, is unchanged. The documentation says where the Java class's source is. | The feature embeds `classes.dex`, which is not in this package, so turning it on failed to build. |
| `Cargo.toml` | `[lints]` (new, empty) | An empty `[lints]` table at the end. | Cargo 1.100's `cargo::missing_lints_inheritance` warns on a workspace member without `[lints]`. The empty table is Cargo's own way to state that the crate does not inherit `[workspace.lints]`: upstream code keeps its bare `#[allow]`s, which the workspace's `allow_attributes_without_reason` refuses. |
| `src/util.rs`, `src/node.rs` | `Range::from_node`, `NodeWrapper::range` | `Range::from_node` no longer refuses a node with a value (0.9.1: `if node.has_value() { return None; }`). `NodeWrapper::range` keeps that rule for an edit text, whose value is what was typed. So a slider with a spoken value keeps its `RangeInfo`, `ACTION_SET_PROGRESS` (when it takes `SetValue`) and the range event of `node_updated`. Tests: `a_slider_with_a_value_keeps_its_range`, `an_edit_text_keeps_no_range`, `a_slider_value_change_raises_a_range_event`. | `framebind-core` puts a slider's spoken value (`Semantics::value`) on the node beside its range, and 0.9.1 then dropped the range. Android's `ProgressBar` (AOSP `ProgressBar.java`, `onInitializeAccessibilityNodeInfoInternal`) sets its `RangeInfo` whatever the state description, and a state description set on the view replaces its percentage; Compose's `AndroidComposeViewAccessibilityDelegateCompat` sets `RangeInfo` from `ProgressBarRangeInfo` and lets a set `StateDescription` win over its percentage (`getInfoStateDescriptionOrNull`). |
| `src/node.rs`, `src/util.rs` | `NodeWrapper::content_description`, `content_description_at`, `state_description`, `range_value` and `description_with` (new; `description_with` holds the old body), `populate_node_info`; `supports_state_description` (new) | From API 30 the value of a node with a range is its state description (`setStateDescription`), and its content description is the label alone. Below API 30 (no `setStateDescription`) the value stays in the content description, "label, value", as before. A node with a value and no range is unchanged. `content_description()` is the API 30 form, which the adapter's live-region checks use; `populate_node_info` reads `sdk_int` once. Tests: `a_ranged_value_is_the_state_description`, `a_value_without_a_range_is_unchanged`, `state_description_needs_api_30`. | Read once, in the state description, as the platform's `SeekBar` and Compose's slider read a state description set on them. The `framebind` host's `minSdk` is 30. |
| `src/node.rs`, `src/adapter.rs` | `NodeWrapper::live_text` (new), `AdapterChangeHandler::node_added`, `node_updated` | A live region's change is told by its content description and the value of a node with a range, where 0.9.1 compared the content description alone. Tests: `a_live_slider_is_announced_by_its_value`, `a_live_slider_announces_its_new_value`. | The value of a node with a range left the content description, so a live progress bar's new value would raise no live-region event. |
| `src/node.rs`, `src/util.rs` | `NodeWrapper::is_checked`, `checked_state`, `checked_call` and `set_checked` (new), `CheckedCall` (new), `PARTIALLY_CHECKED` (new), `state_description`, `populate_node_info`; `CHECKED_STATE_FALSE`, `CHECKED_STATE_TRUE`, `CHECKED_STATE_PARTIAL`, `CHECKED_STATE_KEY`, `supports_partial_checked`, `sdk_int` (now `pub(crate)`) | A `Toggled::Mixed` node has the state description "Partially checked" from API 30 upward, API 36 included. From API 36 it also gets `setChecked(int)` with `CHECKED_STATE_PARTIAL` (true and false go through `setChecked(int)` there too, as `setChecked(boolean)` is deprecated in 36). Below API 36 every checkable node gets `setChecked(boolean)` (`false` for a mixed box) and its `CHECKED_STATE_*` under the extras key that androidx's `AccessibilityNodeInfoCompat.setChecked(int)` writes below 36 for every state (`androidx.view.accessibility.AccessibilityNodeInfoCompat.CHECKED_KEY`). The choice is `NodeWrapper::checked_call` (new, with `CheckedCall`), and `set_checked` only sends it. Tests: `a_mixed_checkbox_is_not_checked`, `mixed_reads_partially_checked_from_api_30`, `mixed_uses_set_checked_int_from_api_36`, `partial_checked_needs_api_36`. | 0.9.1 reported a mixed box as checked. `setChecked(int)` and `CHECKED_STATE_PARTIAL` (2) came in API 36 (the API 36 diff of `AccessibilityNodeInfo`). Compose (`populateAccessibilityNodeInfoProperties`) leaves an `Indeterminate` node unchecked and gives it the state description `R.string.indeterminate`, "Partially checked" in English, on API 36 too, where Compose still sends `setChecked(boolean)`; so a screen reader that does not read `getChecked()` has the text on 36 too; this adapter has no texts in the app's language, so it sends the English text. Compose does not write the extras key; the adapter writes it as androidx's own `setChecked(int)` does below 36, for services that read the state through `AccessibilityNodeInfoCompat.getChecked()`. |
| `src/node.rs`, `src/util.rs` | `NodeWrapper::role_description`, `TAB_ROLE_DESCRIPTION` and `extras` (new), `populate_node_info`; `ROLE_DESCRIPTION_KEY` | A `Tab` gets the role description "Tab" under the extras key `AccessibilityNodeInfo.roleDescription`, which androidx's `AccessibilityNodeInfoCompat.setRoleDescription` writes. Its class stays `android.view.View`. Test: `a_tab_has_its_role_description`. | TalkBack's `Role.java` maps no node class to a tab (`android.app.ActionBar$Tab`, which AOSP's `ScrollingTabContainerView` reports, is matched only on an event's class). Compose gives `Role.Tab` the role description `R.string.tab` ("Tab"), and Material's `TabLayout.TabView` sets a role description too. English, as above. |
| `src/node.rs` | `NodeWrapper::class_name` | `ListBoxOption` is `android.widget.CheckedTextView` and `Menu` is `android.widget.ListView`, where both were `android.view.View`. Test: `list_box_options_and_menus_have_their_classes`. | Android's own choice rows (`simple_list_item_single_choice.xml`, `simple_spinner_dropdown_item.xml`) are `CheckedTextView`s, and its pop-up menu's list (`MenuPopupWindow.MenuDropDownListView`) is a `DropDownListView`, a `ListView`. Compose has no role for either, and Chromium's Android mapping gives both `android.view.View`. What TalkBack says for them is not verified. |
| `src/node.rs` | tests only | A test, `a_named_group_is_a_view_read_by_its_name`: a `Group` node with a name is `android.view.View`, read by its name as its content description, with no text. No code changes. | `framebind-core`'s merged element (`BuildCx::set_merge_semantics`) is such a node; the test pins what this adapter makes of it. |

Tests (new, no JVM needed; they build consumer `Tree`s):

- `node.rs`: collection and item info for lists, list boxes and horizontal tab lists, nodes with
  no set, saturation; hints for labelled inputs (empty and filled), placeholder-only inputs,
  a placeholder equal to the label, password inputs (never the value), and the unchanged
  content description of buttons, labels and date inputs; "label, value" descriptions (and no
  text) for images and progress indicators, following a changing value, with label-only nodes,
  text labels (a label with a name: "name, value") and edit fields unchanged; a labelled password input with a value gets no
  content description and no value in it (a secret's value never becomes a description);
  errors (`an_invalid_input_has_its_error_text`, `a_valid_input_has_none`,
  `an_error_never_reaches_the_content_description_of_an_edit_text`,
  `a_password_input_error_never_holds_its_value`): an invalid input's error is its
  description, a description without the invalid state is no error, an errored edit text
  still has no content description, and a password input's error holds its message and
  nothing of its value.
- `adapter.rs`: a refused selection move reverted leaves the tree as the app's (its next,
  unchanged tree raises nothing, where without the revert it raises a selection change); no
  pending move does nothing; the app's update drops the pending move; another action after a
  move drops it too; two moves then a revert undo only the second; an accepted move survives
  a late revert; the data-sensitive flag reads back through its getter, rides on update, action and
  hover events, and can be turned off again.
- `util.rs`: data-sensitive needs API 34.
- `node.rs`: a slider keeps its range beside a value and reads the value as its state
  description from API 30 (in its content description below 30); an edit text with a value
  keeps no range; a value without a range is unchanged at API 29, 30 and 36; a live slider's
  live text follows its value; a mixed checkbox is not checked, is partial from API 36 (sent
  through `setChecked(int)` there; below it `setChecked(boolean)` and the extras key, which
  holds every state) and has the state description "Partially checked" from API 30, 36
  included; a tab has its role
  description; a list box option and a menu have their classes.
- `adapter.rs`: a slider's value change raises the range event, and a live slider's raises the
  live region's change.
- `util.rs`: a state description needs API 30, the partial checked state API 36.

The JNI calls these add (`setChecked(int)`, `setStateDescription`, the extras `putInt` and
`putCharSequence`) have not run on a device: the tests reach the decisions, not the JNI layer.

Not changed, and why:

- A live region on an edit text announced its content description; an edit text now has
  none, so its label changes are not announced as a live region. Live edit texts are rare,
  and the window-content-changed event still goes out.
- `next_java_id` in `NodeIdMap` (`util.rs`) is an `i32` with no overflow check, out of reach in
  practice. (0.9.1 also never dropped a node's id; this fork does, see the table.)

## The move to jni 0.22

Taken from upstream's 0.10.0, 2026-12-26:

- Every function that calls Java takes `&mut jni::Env` and returns `jni::errors::Result`. A failed call
  is an `Err` that goes to the caller at once, where 0.9.1 called `unwrap` and panicked. A Java
  exception is still pending then, so the caller makes no other JNI call before it clears it.
- `accessibility_manager` keeps its global reference only after every call before it succeeded, so a
  failure is tried again at the next call.

Ours, moved in the same way:

- `util.rs`: `sdk_int`, `can_mark_data_sensitive` and `mark_data_sensitive` return a `Result`;
  `sdk_int` keeps the number only once it was read.
- `node.rs`: `extras` and `set_checked` return a `Result`; the calls for the hint, the error, the state
  and role descriptions and the collection infos end `populate_node_info` on the first failure.
- `event.rs`: `QueuedEvents::raise` stops at the first event that fails. The events after it are
  dropped, as they were when the panic unwound through it.

`framebind-android` clears a pending exception before it returns to Java (`guarded_a11y` in its
`lib.rs`), gives the framework the entry's empty answer and logs `a11y_error=<entry>`. Local
references are freed when the native method returns, as before: no call here runs outside one but
`InjectingAdapter`'s, which Framebind does not use.

None of it has run on a device yet: the tests reach the decisions, not the JNI layer.

## Upstream status (checked 2026-11-12; the range, mixed and role rows on 2026-12-12)

- 2026-12-12, AccessKit `main` (`d86ab45`), `adapters/android/src`: `Range::from_node` still refuses a
  node with a value, `is_checked` still reports `Toggled::Mixed` as checked, and no state
  description, role description or class for `Tab`, `ListBoxOption` or `Menu` is set.

- AccessKit `main` (`dea4384`): `adapters/android/src` is identical to 0.9.1. Neither gap is
  fixed there.
- Open pull requests: none on list positions, hints or placeholders on Android.
- Issue [#843](https://github.com/AccessKit/accesskit/issues/843) (open, "Expose tables on
  Android and AT-SPI") links patches in a gist that add `CollectionInfo` and
  `CollectionItemInfo` for **tables and grids** (`row_count`, cell `row_index`), on top of an
  unmerged consumer patch (#10, computed table information). It does not cover lists'
  `size_of_set` / `position_in_set`, hints or placeholders; our change fits beside it.
- Placeholder history: #417 exposed `placeholder` on the other adapters; #607 made the consumer
  expose it only on empty text inputs, which `hint_text` relies on.
- AccessKit takes no pull requests from external contributors (its `CONTRIBUTING.md`, read again
  on 2026-12-23): a change is proposed in an issue first, and a contributor with a reasonable plan
  is given repository membership. Nothing has been sent yet.
- 2026-12-23, AccessKit `main` and `accesskit_android` 0.10.0 (2026-12-06): 0.10.0 moves to `jni`
  0.22 and has none of these changes. The fork is based on it since 2026-12-26.
