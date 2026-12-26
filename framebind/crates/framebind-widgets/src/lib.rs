#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Theme tokens and the basic widgets of the native UI framework: text, row, column, card,
//! button, spacer, divider, text fields, the scroll view, the virtual list, the grids and swipe rows;
//! the icon and icon button, the spinner and progress bar, the dialog and the snackbar; and
//! the bundled icons ([`icons`]).
//!
//! Widgets are built with chained methods and take theme roles, never raw values. Colors are
//! resolved inside bindings from a [`ThemeSource`], which reads the installed look
//! ([`set_look`]) and the app's dark setting, density and display settings, so a theme or look
//! switch repaints without rebuilding the tree.

// Clippy flags every `thread_local!` on Android as "can be made `const`", even one already
// `const { .. }`: the macro expands to the OS-key implementation there and the lint misreads
// it. The host's clippy still runs the lint on the same code.
#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "false positive on Android; the host's clippy still checks it"
    )
)]

mod avatar;
mod button;
mod checkbox;
mod chip;
mod containers;
mod control_styles;
mod controls;
mod dialog;
mod empty_state;
mod expander;
mod field;
mod focus_ring;
mod grid;
mod grouped_list;
mod hover;
mod icon;
mod icon_button;
pub mod icons;
mod illustration;
mod image;
mod labelled;
mod legible;
mod level;
mod list;
mod look;
mod material;
mod navigator;
mod notice;
mod overlay_warnings;
mod progress;
mod radio;
mod refresh;
mod scaffold;
mod scroll;
mod search_field;
mod segmented;
mod settle;
mod show_when;
mod sidebar;
mod slider;
mod snackbar;
mod soft;
mod swipe;
mod switch;
mod tab_bar;
mod text;
mod text_value;
mod theme;
mod theme_override;
mod toggle_box;
mod top_bar;
mod width_layout;

#[cfg(test)]
mod tests;

pub use avatar::{Avatar, avatar};
pub use button::{Button, ButtonVariant, MIN_TOUCH_DP, button};
pub use checkbox::{Checkbox, checkbox};
pub use chip::{Chip, ChipRow, MAX_CHIPS, chip, chip_row};
pub use containers::{Children, Flex, card, column, divider, row, spacer};
pub use control_styles::{
    CheckboxStyle, ChipStyle, DEFAULT_SCROLL_BAR_STYLE, DEFAULT_SIDEBAR_STYLE, ListStyle,
    RadioStyle, ScrollBarStyle, SearchStyle, SidebarStyle, SliderStyle, SwitchStyle, TabBarStyle,
    TopBarStyle,
};
pub use controls::{
    ButtonShape, Controls, SegmentedStyle, TOUCH_CONTROLS, TOUCH_SEGMENTED, ToggleShape,
};
pub use dialog::{Dialog, DialogMotion, dialog};
pub use empty_state::{EmptyState, empty_state};
pub use expander::{Expander, expander};
pub use field::{TextField, secret_field, text_field};
pub use grid::{Grid, GridColumns, MAX_GRID_COLUMNS, VirtualGrid, grid, virtual_grid};
pub use grouped_list::{ListRow, ListSection, list_row, list_row_height, list_section};
pub use icon::{Icon, icon};
pub use icon_button::{IconButton, icon_button};
pub use illustration::{
    DEFAULT_ILLUSTRATION_DP, Illustration, MAX_ILLUSTRATION_LAYERS, MAX_ILLUSTRATION_MASK_PX,
    illustration,
};
pub use image::{ImageView, image};
pub use labelled::{Labelled, labelled};
pub use level::{Level, Levels};
pub use list::{VirtualList, virtual_list};
pub use look::on_accent;
pub use look::pressed_accent;
pub use look::{Accent, DEFAULT_LOOK, Look, LookInput, SOFT, ThemeSource, set_look, theme_source};
pub use look::{contrast_ratio, contrast_ratio_linear};
pub use material::{GlassTokens, Material, MaterialRole, Materials};
#[doc(hidden)]
pub use navigator::navigator_with_blended_dim;
pub use navigator::{Navigator, navigator};
pub use notice::{Notice, NoticeTone, notice};
pub use progress::{ProgressBar, Spinner, progress_bar, spinner};
pub use radio::{MAX_RADIOS, Radio, RadioGroup, radio, radio_group};
pub use refresh::{Refresh, refresh};
pub use scaffold::{Scaffold, scaffold};
pub use scroll::ScrollBar;
pub use scroll::ScrollHandle;
pub use scroll::ScrollPhase;
pub use scroll::{ContentInset, bars_inset};
pub use scroll::{ScrollView, scroll_view};
pub use search_field::{SearchField, search_field};
pub use segmented::{MAX_SEGMENTS, Segment, Segmented, segment, segmented};
pub use show_when::show_when;
pub use sidebar::{
    MIN_WIDTH_WITH_SIDEBAR_DP, Sidebar, SidebarPane, SidebarRow, sidebar, sidebar_button,
    sidebar_fits,
};
pub use slider::{Slider, slider};
pub use snackbar::{Snackbar, SnackbarHost, show_snackbar, snackbar, snackbar_host};
pub use swipe::{SwipeEdge, SwipeRow, swipe_row};
pub use switch::{Switch, SwitchRow, switch, switch_row};
pub use tab_bar::{MAX_TABS, TabBar, TabItem, tab_bar};
pub use text::{Text, caption, text};
pub use text_value::TextValue;
pub use theme::{
    ColorRole, Colors, RADIUS, Radius, SPACE, Space, Theme, TypeRole, TypeScale, TypeStyle,
    default_theme,
};
pub use theme_override::theme_override;
pub use top_bar::{TopBar, top_bar};
pub use width_layout::{WidthLayout, width_layout};
