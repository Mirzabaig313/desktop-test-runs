//! The lab channel's desktop keys, read only with the override, and a refused pair counted.

use framebind_render::renderer_config::RendererConfig;

use super::*;
use crate::testing::{lines, recording_log};

fn lab_app() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
        .with_renderer(RendererConfig::new().with_lab_override(true))
}

#[test]
fn both_desktop_keys_are_read() {
    let (recorded, info) = recording_log();
    let read = || Some(b"display=x11,backend=warp".to_vec());
    let (_, choices) = lab_config(lab_app(), read, &info);
    assert_eq!(choices.display, Some(DisplayChoice::X11));
    assert_eq!(choices.backend, Some(BackendChoice::Warp));
    assert!(lines(&recorded).is_empty());
}

#[test]
fn an_app_without_the_override_never_reads_it() {
    let (_, info) = recording_log();
    let plain = AppConfig::new(framebind_gallery::gallery);
    let read = || -> Option<Vec<u8>> { panic!("read without the override") };
    let (_, choices) = lab_config(plain, read, &info);
    assert_eq!(choices, LabChoices::default());
}

#[test]
fn a_refused_pair_is_counted_not_quoted() {
    let (recorded, info) = recording_log();
    let read = || Some(b"backend=metal,secret=hunter2".to_vec());
    let (_, choices) = lab_config(lab_app(), read, &info);
    assert_eq!(choices.backend, None);
    let logged = lines(&recorded);
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].starts_with("warning=RendererProp count="));
    assert!(!logged[0].contains("hunter2"));
}
