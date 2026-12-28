//! Records the crate's public API, so that a change to it is a deliberate one.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_plugin_file_picker::platform::{
        ErrorCode, FilePickerEngine, ItemReader, PICK, PickCancel, PickReply, PickedItem,
        PickerSource, READ_CHUNK_BYTES, Shown,
    };
    use framebind_plugin_file_picker::{
        CHANNEL, FilePicker, MAX_FILE_NAME_BYTES, MAX_MESSAGE_BYTES, MAX_PICKED_FILE_BYTES,
        MAX_TYPE_BYTES, MAX_TYPES, PickError, PickOptions, PickedFile,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-plugin-file-picker");
}
