//! The recorded public surface of the widget crate, as `framebind-core`'s `public_api` test records
//! that crate's: a later change to it is a conscious one.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate root and its public modules export. A removed or renamed item fails to
/// compile here; `surface` records the methods too.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_widgets::icons::{
        ALL, ARROW_LEFT, CHECK, CHEVRON_DOWN, CHEVRON_LEFT, CHEVRON_RIGHT, CHEVRON_UP,
        CIRCLE_CHECK, CIRCLE_EXCLAMATION_POINT, COPY, DOWNLOAD, ELLIPSIS, ELLIPSIS_VERTICAL, EYE,
        EYE_OFF, FILE_TEXT, FOLDER, FUNNEL, INFO, KEY_ROUND, LINK, LOCK, LOCK_OPEN, LOG_OUT, MENU,
        MINUS, MOON, PENCIL, PLUS, REFRESH_CW, SEARCH, SETTINGS, SHARE_2, STAR, SUN, TAG, TRASH,
        TRIANGLE_EXCLAMATION_POINT, UPLOAD, USER, X,
    };
    use framebind_widgets::{
        Button, ButtonVariant, Children, ColorRole, Colors, Dialog, DialogMotion, Flex, Icon,
        IconButton, MIN_TOUCH_DP, Navigator, ProgressBar, RADIUS, Radius, SPACE, ScrollView,
        Snackbar, SnackbarHost, Space, Spinner, SwipeEdge, SwipeRow, Text, TextField, Theme,
        TypeRole, TypeScale, TypeStyle, VirtualList, button, card, column, dialog, divider, icon,
        icon_button, navigator, progress_bar, raised_shadow_style, row, scroll_view, secret_field,
        show_snackbar, snackbar_host, spacer, spinner, swipe_row, text, text_field, theme,
        virtual_list,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-widgets");
}
