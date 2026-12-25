//! The Platform values card: the host values (`app_folders`, `app_version`, `device_info`), read
//! once when the card is built, and the `Env` values (the locale, the lifecycle, the platform's
//! accent), followed; with the twin's texts, and "none" for a value the host did not give.

use framebind_core::{
    Align, AppFolders, AppVersion, BuildCx, DeviceInfo, Dimension, ElementId, LayoutStyle,
    Lifecycle, LiveRegion, Rgba, Semantics, View, Visual, app_folders, app_version, device_info,
    effect,
};
use framebind_widgets::{RADIUS, SPACE, card, column, row, switch_row};

use super::rebuilt;
use crate::card_header;
use crate::lab::LookSwitch;
use crate::plugins::result_line;

/// The side of an accent swatch, in dp, the twin's `SWATCH_DP`.
const SWATCH_DP: f32 = 24.0;

/// What a line shows for a value the host did not give.
const NONE: &str = "none";

/// The card. `looks` is the gallery's Look control, whose look the "Use system accent" switch
/// gives the platform's accent; while the card is shown it follows a change of that accent.
pub(crate) fn values_card(looks: LookSwitch) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let env = cx.env();
        effect(move || looks.follow_system_accent(env.system_accent.get()));
        let folders = format!("Folders: {}", folders_text(app_folders().as_ref()));
        let version = format!("App version: {}", version_text(app_version().as_ref()));
        let device = format!("Device: {}", device_text(device_info().as_ref()));
        card((
            card_header("Platform values", "host values"),
            result_line("Locale", LiveRegion::Off, move || {
                format!("Locale: {}", env.locale.get().tag())
            }),
            result_line("Lifecycle", LiveRegion::Off, move || {
                format!("Lifecycle: {}", lifecycle_word(env.lifecycle.get()))
            }),
            result_line("Folders", LiveRegion::Off, move || folders.clone()),
            result_line("App version", LiveRegion::Off, move || version.clone()),
            result_line("Device", LiveRegion::Off, move || device.clone()),
            rebuilt(move || -> Option<Box<dyn View>> {
                Some(match env.system_accent.get() {
                    Some(accent) => Box::new(
                        column((
                            accent_line("Accent light", accent.light),
                            accent_line("Accent dark", accent.dark),
                        ))
                        .gap(SPACE.s),
                    ),
                    None => Box::new(result_line("Accent", LiveRegion::Off, || {
                        format!("Accent: {NONE}")
                    })),
                })
            }),
            switch_row("Use system accent")
                .toggled(move || looks.uses_system_accent())
                .on_change(move |on| {
                    looks.use_system_accent(on, env.system_accent.get_untracked());
                }),
        ))
        .gap(SPACE.s)
        .build(cx)
    }
}

/// The last part of each folder, as the twin shows `filesDir.name` and the others.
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

/// The version name and build number, the name "none" when the host gave it empty, as the
/// twin's `versionText`.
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

/// The OS, its version and level, the maker and the model, as the twin's `deviceText`.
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

/// The twin's word for each state.
fn lifecycle_word(state: Lifecycle) -> &'static str {
    match state {
        Lifecycle::Active => "Active",
        Lifecycle::Inactive => "Inactive",
        // `Lifecycle` may grow; a state the gallery does not know reads as not shown.
        _ => "Background",
    }
}

/// An opaque colour's `#RRGGBB`, as the twin's `hex`.
fn hex(color: Rgba) -> String {
    format!("#{:02X}{:02X}{:02X}", color.0, color.1, color.2)
}

/// A swatch of `color` and the line `name: #RRGGBB`.
fn accent_line(name: &'static str, color: Rgba) -> impl View {
    row((
        swatch(color),
        result_line(name, LiveRegion::Off, move || {
            format!("{name}: {}", hex(color))
        }),
    ))
    .align(Align::Center)
    .gap(SPACE.s)
}

/// A square of `color`, the platform's accent: drawn in that colour, not a theme role, since
/// the colour is what the card shows. Hidden from accessibility services: it is decoration, and
/// the line beside it says the colour.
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
        cx.bind_semantics(e, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}
