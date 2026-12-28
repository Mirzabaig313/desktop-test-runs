//! The Platform values card: what the host tells the app about itself, the device and the system's
//! accent colour.

use framebind_core::{
    Align, AppFolders, AppVersion, BuildCx, DeviceInfo, Dimension, ElementId, LayoutStyle,
    Lifecycle, Rgba, View, Visual, app_folders, app_version, device_info, effect,
};
use framebind_widgets::{RADIUS, SPACE, column, row, switch_row, text};

use super::rebuilt;
use crate::lab::LookSwitch;
use crate::{card_header, edge_card, hide_from_readers};

const SWATCH_DP: f32 = 24.0;

/// For a value that the host did not give.
const NONE: &str = "none";

/// The "Use system accent" switch gives the accent to the look installed by `looks`, which follows
/// a change of the accent while the card is shown.
pub(crate) fn values_card(looks: LookSwitch) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let env = cx.env();
        effect(move || looks.follow_system_accent(env.system_accent.get()));
        let folders = format!("Folders: {}", folders_text(app_folders().as_ref()));
        let version = format!("App version: {}", version_text(app_version().as_ref()));
        let device = format!("Device: {}", device_text(device_info().as_ref()));
        edge_card(
            column((
                card_header("Platform values", "host values"),
                text(move || format!("Locale: {}", env.locale.get().tag())).name("Locale"),
                text(move || format!("Lifecycle: {}", lifecycle_word(env.lifecycle.get())))
                    .name("Lifecycle"),
                text(move || folders.clone()).name("Folders"),
                text(move || version.clone()).name("App version"),
                text(move || device.clone()).name("Device"),
                rebuilt(move || -> Option<Box<dyn View>> {
                    Some(match env.system_accent.get() {
                        Some(accent) => Box::new(
                            column((
                                accent_line("Accent light", accent.light),
                                accent_line("Accent dark", accent.dark),
                            ))
                            .gap(SPACE.s),
                        ),
                        None => Box::new(text(|| format!("Accent: {NONE}")).name("Accent")),
                    })
                }),
            ))
            .gap(SPACE.s),
            (switch_row("Use system accent")
                .toggled(move || looks.uses_system_accent())
                .on_change(move |on| {
                    looks.use_system_accent(on, env.system_accent.get_untracked());
                }),),
        )
        .build(cx)
    }
}

/// The last part of each folder's path.
fn folders_text(folders: Option<&AppFolders>) -> String {
    let Some(folders) = folders else {
        return NONE.to_owned();
    };
    [folders.files(), folders.cache(), folders.no_backup()]
        .iter()
        .map(|folder| {
            folder
                .file_name()
                .map_or_else(String::new, |part| part.to_string_lossy().into_owned())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The version name and the build number.
fn version_text(version: Option<&AppVersion>) -> String {
    let Some(version) = version else {
        return NONE.to_owned();
    };
    let name = if version.name().is_empty() {
        NONE
    } else {
        version.name()
    };
    format!("{name} ({})", version.build())
}

fn device_text(device: Option<&DeviceInfo>) -> String {
    let Some(d) = device else {
        return NONE.to_owned();
    };
    format!(
        "{} {} (API {}), {} {}",
        d.os_name(),
        d.os_version(),
        d.os_level(),
        d.maker(),
        d.model()
    )
}

fn lifecycle_word(state: Lifecycle) -> &'static str {
    match state {
        Lifecycle::Active => "Active",
        Lifecycle::Inactive => "Inactive",
        // `Lifecycle` is `#[non_exhaustive]`.
        _ => "Background",
    }
}

/// `#RRGGBB`, without the alpha.
fn hex(color: Rgba) -> String {
    format!("#{:02X}{:02X}{:02X}", color.0, color.1, color.2)
}

fn accent_line(name: &'static str, color: Rgba) -> impl View {
    row((
        swatch(color),
        text(move || format!("{name}: {}", hex(color))).name(name),
    ))
    .align(Align::Center)
    .gap(SPACE.s)
}

/// Hidden from screen readers, as the line beside it names the colour.
fn swatch(color: Rgba) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            width: Dimension::Dp(SWATCH_DP),
            height: Dimension::Dp(SWATCH_DP),
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, move || {
            Visual::default().background(color).radii([RADIUS.s; 4])
        });
        hide_from_readers(cx, e);
        e
    }
}
