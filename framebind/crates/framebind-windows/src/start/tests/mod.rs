//! The window's title and the lab channel's backend.

use std::path::Path;

use framebind_host::AppConfig;
use framebind_host::app_config::WindowIdentity;
use framebind_host::lab_property::BackendChoice;
use framebind_host::testing::{lines, recording_log};
use framebind_render::renderer_config::RendererConfig;

use super::{apartment_entered, lab_config, window_title};

#[test]
fn the_title_is_the_programs_name() {
    let program = Path::new("C:/Apps/framebind-gallery-desktop.exe");
    assert_eq!(
        window_title(None, Some(program)),
        "framebind-gallery-desktop"
    );
}

#[test]
fn the_window_title_is_the_identity() {
    let program = Path::new("C:/Apps/framebind-gallery-desktop.exe");
    let identity = WindowIdentity::new("Framebind Gallery", "dev.framebind.gallery");
    assert_eq!(
        window_title(Some(identity), Some(program)),
        "Framebind Gallery"
    );
}

#[test]
fn a_bad_identity_is_never_the_title() {
    let program = Path::new("C:/Apps/framebind-gallery-desktop.exe");
    let bad = WindowIdentity::new("A & B", "dev.framebind.gallery");
    assert_eq!(
        window_title(Some(bad), Some(program)),
        "framebind-gallery-desktop"
    );
}

#[test]
fn a_program_with_no_name_gets_the_fallback() {
    assert_eq!(window_title(None, None), "Framebind");
    assert_eq!(window_title(None, Some(Path::new("/"))), "Framebind");
}

fn lab_app() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
        .with_renderer(RendererConfig::new().with_lab_override(true))
}

#[test]
fn the_lab_value_names_the_backend() {
    let (recorded, info) = recording_log();
    let read = || Some(b"backend=vulkan".to_vec());
    let (_, backend) = lab_config(lab_app(), read, &info);
    assert_eq!(backend, Some(BackendChoice::Vulkan));
    assert!(lines(&recorded).is_empty());
}

#[test]
fn an_app_without_the_override_never_reads_it() {
    let (_, info) = recording_log();
    let plain = AppConfig::new(framebind_gallery::gallery);
    let read = || -> Option<Vec<u8>> { panic!("read without the override") };
    let (_, backend) = lab_config(plain, read, &info);
    assert_eq!(backend, None);
}

#[test]
fn a_refused_pair_is_counted_not_quoted() {
    let (recorded, info) = recording_log();
    let read = || Some(b"backend=metal".to_vec());
    let (_, backend) = lab_config(lab_app(), read, &info);
    assert_eq!(backend, None);
    assert_eq!(lines(&recorded), ["warning=RendererProp count=1"]);
}

#[test]
fn every_success_enters_the_apartment() {
    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32.cast_signed();
    assert!(apartment_entered(S_OK));
    assert!(
        apartment_entered(S_FALSE),
        "the thread had one: it is ended once more"
    );
    assert!(!apartment_entered(RPC_E_CHANGED_MODE));
}

#[cfg(target_os = "windows")]
mod machine;
