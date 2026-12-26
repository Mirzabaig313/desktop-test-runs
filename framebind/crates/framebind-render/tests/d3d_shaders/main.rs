//! The Direct3D 11 shaders' HLSL: naga's output of each shader's WGSL, composed by `shaders/hlsl.rs`
//! on the MSL step's prelude, checked in under `shaders/d3d/` with FXC's bytecode and the manifest
//! (`manifest.rs`). It reads files of this crate only, on any machine.
//!
//! `UPDATE_D3D_SHADERS=1 cargo test -p framebind-render --test d3d_shaders -- --exact
//! every_hlsl_source_matches_its_manifest_hash` writes the HLSL and its manifest lines; on Windows,
//! after FXC, `UPDATE_D3D_BYTECODE=1` with the same test lists the bytecode. The `shaders` route of
//! `scripts/build-desktop.sh` runs both.

mod manifest;
mod sha256;

use std::fs;
use std::path::{Path, PathBuf};

use naga::ResourceBinding;
use naga::back::hlsl::{BindTarget, BindingMap, Options, PipelineOptions, ShaderModel, Writer};
use naga::valid::{Capabilities, ValidationFlags, Validator};

use self::hlsl::{
    HLSL_FOLDER, HLSL_SHADERS, IMMEDIATE_PUSH, PUSH_BINDING, TEXTURE_BINDING, UNIFORM_PUSH,
    direct3d_source,
};
use self::manifest::{Folder, MANIFEST};

// The build and the backend include the same files.
#[path = "../../shaders/compose.rs"]
#[expect(
    dead_code,
    reason = "only the picture composition and the rounded rectangle's list are read here"
)]
mod compose;
#[path = "../../shaders/hlsl.rs"]
mod hlsl;
#[path = "../../shaders/msl.rs"]
#[expect(dead_code, reason = "only the prelude is read here")]
mod msl;

/// The variable that writes the HLSL and its manifest lines.
const UPDATE_SHADERS: &str = "UPDATE_D3D_SHADERS";

/// The variable that lists the bytecode FXC wrote (Windows only).
const UPDATE_BYTECODE: &str = "UPDATE_D3D_BYTECODE";

/// The crate's folder of the WGSL.
fn wgsl_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders")
}

/// The folder of the HLSL, its bytecode and the manifest.
fn hlsl_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(HLSL_FOLDER)
}

/// `<name>.wgsl`, with Windows line ends made Unix ones: the composition's anchors are written with
/// `\n`.
fn wgsl(name: &str) -> String {
    let path = wgsl_folder().join(format!("{name}.wgsl"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.replace("\r\n", "\n")
}

/// Shader `name`'s WGSL as naga reads it for Direct3D 11: composed as the MSL step composes it (on
/// the prelude with the y-up `to_clip`), then `direct3d_source`'s push block and texel fetches.
fn shader_source(name: &str) -> String {
    let common = msl::msl_prelude(&wgsl("common"));
    let composed = match compose::PICTURE_VARIANTS.iter().find(|v| v.name == name) {
        Some(variant) => {
            let (clamp, rounded_rect) = (wgsl("clamp"), wgsl("rounded_rect"));
            let (decode, shade, depth) =
                (wgsl("picture_decode"), wgsl("picture_shade"), wgsl("depth"));
            let (base, wrapper) = (wgsl(variant.base), wgsl("picture_depth"));
            let files = compose::PictureFiles {
                common: &common,
                clamp: &clamp,
                rounded_rect: &rounded_rect,
                decode: &decode,
                shade: &shade,
                depth: &depth,
                base: &base,
                wrapper: &wrapper,
            };
            compose::picture_source(variant, &files)
        }
        None if compose::WITH_ROUNDED_RECT.contains(&name) => {
            format!("{common}\n{}\n{}", wgsl("rounded_rect"), wgsl(name))
        }
        None => format!("{common}\n{}", wgsl(name)),
    };
    direct3d_source(&composed, &wgsl("texel_fetch"))
}

/// naga's HLSL options: Shader Model 5.0 (naga's lowest; the code it writes for these shaders is
/// Shader Model 4.0's, which FXC compiles it to), the texture at `t0`, the push block at `b0`, and
/// no binding left to guess.
fn hlsl_options() -> Options {
    let target = |register| BindTarget {
        register,
        ..BindTarget::default()
    };
    let mut binding_map = BindingMap::new();
    let binding = |binding| ResourceBinding { group: 0, binding };
    binding_map.insert(binding(TEXTURE_BINDING), target(0));
    binding_map.insert(binding(PUSH_BINDING), target(0));
    Options {
        shader_model: ShaderModel::V5_0,
        binding_map,
        fake_missing_bindings: false,
        ..Options::default()
    }
}

/// naga's HLSL of shader `name`, both entry points in one text. Panics, naming the shader, when naga
/// refuses it or names an entry point other than `vs_main` and `fs_main`, the names FXC compiles.
fn hlsl_of(name: &str) -> String {
    let source = shader_source(name);
    let path = format!("{name}.wgsl (composed for Direct3D 11)");
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string_with_path(&source, &path)));
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string_with_path(&source, &path)));
    let options = hlsl_options();
    let pipeline = PipelineOptions::default();
    let mut text = String::new();
    let reflection = Writer::new(&mut text, &options, &pipeline)
        .write(&module, &info, None)
        .unwrap_or_else(|e| panic!("{name}: HLSL: {e}"));
    let names: Vec<&str> = reflection
        .entry_point_names
        .iter()
        .map(|entry| {
            entry
                .as_deref()
                .unwrap_or_else(|e| panic!("{name}: an entry point has no HLSL: {e}"))
        })
        .collect();
    assert_eq!(
        names,
        ["vs_main", "fs_main"],
        "{name}: the HLSL entry point names"
    );
    text
}

/// naga's HLSL of every shader, as `(file name, text)`.
fn written() -> Vec<(String, String)> {
    HLSL_SHADERS
        .iter()
        .map(|name| (format!("{name}.hlsl"), hlsl_of(name)))
        .collect()
}

/// The files of `shaders/d3d`, by name; none when the folder is not there.
fn read_folder() -> Folder {
    let folder = hlsl_folder();
    let mut files = Folder::new();
    let Ok(entries) = fs::read_dir(&folder) else {
        return files;
    };
    for entry in entries {
        let path = entry.expect("a readable folder entry").path();
        if path.is_file() {
            let name = path.file_name().expect("a file has a name");
            let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            files.insert(name.to_string_lossy().into_owned(), bytes);
        }
    }
    files
}

/// The manifest's text, or none.
fn old_manifest(folder: &Folder) -> String {
    folder
        .get(MANIFEST)
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default()
}

/// Writes `text` as `shaders/d3d/<file>`.
fn write_file(file: &str, text: &str) {
    let path = hlsl_folder().join(file);
    fs::write(&path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// Each `shaders/d3d/<shader>.hlsl` is naga's output of the shader's WGSL, and every file of the
/// folder has the hash `manifest.txt` gives it: a shader edited without regenerating, HLSL written
/// without compiling, and bytecode replaced by hand each fail. With [`UPDATE_SHADERS`] it writes the
/// HLSL and its lines instead, and with [`UPDATE_BYTECODE`] (Windows) it lists the bytecode.
#[test]
fn every_hlsl_source_matches_its_manifest_hash() {
    let written = written();
    if std::env::var_os(UPDATE_SHADERS).is_some() {
        fs::create_dir_all(hlsl_folder()).expect("make shaders/d3d");
        for (file, text) in &written {
            write_file(file, text);
        }
        let folder = read_folder();
        write_file(
            MANIFEST,
            &manifest::for_sources(&old_manifest(&folder), &folder),
        );
        return;
    }
    if std::env::var_os(UPDATE_BYTECODE).is_some() {
        assert_eq!(
            std::env::consts::OS,
            "windows",
            "{UPDATE_BYTECODE} lists FXC's bytecode, which only the Windows route makes"
        );
        let folder = read_folder();
        write_file(
            MANIFEST,
            &manifest::for_bytecode(&old_manifest(&folder), &folder),
        );
        return;
    }
    let problems = manifest::problems(&read_folder(), &written);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The check fails for a WGSL source whose HLSL was not written again, and for HLSL changed after the
/// manifest listed it, as for a file the manifest does not list.
#[test]
fn a_changed_source_fails_the_manifest_test() {
    let folder = read_folder();
    let mut written = written();
    assert!(
        manifest::problems(&folder, &written).is_empty(),
        "the folder is current"
    );

    // A shader edited without regenerating: naga's output is no longer the checked-in file.
    written[0].1.push_str("\n// edited\n");
    let problems = manifest::problems(&folder, &written);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with(&written[0].0), "{problems:?}");
    written = self::written();

    // HLSL written again without the manifest's line: its hash no longer matches.
    let mut changed = folder.clone();
    let file = &written[1].0;
    changed.get_mut(file).expect("listed").push(b'\n');
    written[1].1.push('\n');
    let problems = manifest::problems(&changed, &written);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("hash differs"), "{problems:?}");

    // A file no line lists.
    let mut extra = folder.clone();
    extra.insert("extra.vs.cso".to_owned(), vec![0x44, 0x58, 0x42, 0x43]);
    let problems = manifest::problems(&extra, &self::written());
    assert!(
        problems
            .iter()
            .any(|p| p == "extra.vs.cso is not in the manifest"),
        "{problems:?}"
    );
}

/// An update of the sources drops the bytecode lines of a shader whose HLSL changed and keeps the
/// others'; an update of the bytecode lists each `.cso` whose HLSL is listed as it is.
#[test]
fn updates_keep_only_bytecode_of_listed_hlsl() {
    let hash = |byte: u8| sha256::sha256_hex(&[byte]);
    let mut folder = Folder::new();
    folder.insert("line.hlsl".to_owned(), vec![1]);
    folder.insert("quad_position.hlsl".to_owned(), vec![2]);
    let old = format!(
        "{}  line.hlsl\n{}  line.vs.cso\n{}  quad_position.hlsl\n{}  quad_position.vs.cso\n",
        hash(1),
        hash(9),
        hash(7),
        hash(8)
    );
    let updated = manifest::for_sources(&old, &folder);
    assert_eq!(
        updated,
        format!(
            "{}  line.hlsl\n{}  line.vs.cso\n{}  quad_position.hlsl\n",
            hash(1),
            hash(9),
            hash(2)
        )
    );
    folder.insert("quad_position.vs.cso".to_owned(), vec![3]);
    folder.insert("stray.ps.cso".to_owned(), vec![4]);
    let listed = manifest::for_bytecode(&updated, &folder);
    assert_eq!(
        listed,
        format!(
            "{}  line.hlsl\n{}  quad_position.hlsl\n{}  quad_position.vs.cso\n",
            hash(1),
            hash(2),
            hash(3)
        )
    );
}

/// The composition leaves no sampler: every shader that reads a texture reads it through
/// `texel_fetch.wgsl`, and the push block is a uniform buffer.
#[test]
fn the_composed_shaders_hold_no_sampler() {
    for name in HLSL_SHADERS {
        let source = shader_source(name);
        assert!(!source.contains(": sampler;"), "{name}: a sampler binding");
        assert!(!source.contains("textureSample"), "{name}: a sampler read");
        assert!(
            !source.contains(IMMEDIATE_PUSH),
            "{name}: an immediate block"
        );
        assert!(source.contains(UNIFORM_PUSH), "{name}: the uniform block");
        let reads = source.contains("texture_2d");
        assert_eq!(reads, source.contains("fn fetch_linear("), "{name}");
    }
}
