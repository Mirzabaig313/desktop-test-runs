//! The colours and sizes that all versions of the dashboard share, set on Framebind's own look.

use framebind_core::Rgba;
use framebind_widgets::{ColorRole, LookInput, Theme};

const BLUE: Rgba = Rgba(10, 96, 208, 255);
const WHITE: Rgba = Rgba(255, 255, 255, 255);
const INK: Rgba = Rgba(29, 29, 31, 255);
const GRAY_INK: Rgba = Rgba(110, 110, 115, 255);
const PANE: Rgba = Rgba(242, 242, 245, 255);
const LINE: Rgba = Rgba(220, 220, 224, 255);

pub(crate) fn shared_look(_: LookInput, mut theme: Theme) -> Theme {
    theme.colors = theme
        .colors
        .with_role(ColorRole::Background, WHITE)
        .with_role(ColorRole::Primary, BLUE)
        .with_role(ColorRole::OnSurface, INK)
        .with_role(ColorRole::OnSurfaceMuted, GRAY_INK)
        .with_role(ColorRole::Outline, LINE)
        .with_role(ColorRole::Separator, LINE)
        .with_role(ColorRole::Chrome, PANE)
        .with_role(ColorRole::OnChrome, INK)
        .with_role(ColorRole::SidebarSelected, BLUE)
        .with_role(ColorRole::OnSidebarSelected, WHITE);
    theme.levels.card.radius = 8.0;
    let sidebar = &mut theme.controls.sidebar;
    sidebar.width = 200.0;
    sidebar.row_inset = 12.0;
    sidebar.row_radius = 6.0;
    sidebar.content_inset = 0.0;
    sidebar.content_radius = 0.0;
    theme
}
