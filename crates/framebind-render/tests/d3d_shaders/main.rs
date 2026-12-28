//! The HLSL of the Direct3D 11 shaders: naga's output of each shader's WGSL, checked in under
//! `shaders/d3d/` with FXC's bytecode and a manifest.
//!
//! `UPDATE_D3D_SHADERS=1 cargo test -p framebind-render --test d3d_shaders -- --exact
//! every_hlsl_source_matches_its_manifest_hash` writes the HLSL and its manifest lines. After FXC
//! ran on Windows, `UPDATE_D3D_BYTECODE=1` with the same test lists the bytecode. The `shaders`
//! route of `scripts/build-desktop.sh` runs both.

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
mod compose;
#[path = "../../shaders/hlsl.rs"]
mod hlsl;
#[path = "../../shaders/msl.rs"]
#[expect(dead_code, reason = "only the prelude is read here")]
mod msl;

/// Writes the HLSL and its manifest lines.
const UPDATE_SHADERS: &str = "UPDATE_D3D_SHADERS";

/// Lists the bytecode FXC wrote (Windows only).
const UPDATE_BYTECODE: &str = "UPDATE_D3D_BYTECODE";

fn wgsl_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders")
}

fn hlsl_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(HLSL_FOLDER)
}

/// With Unix line ends, which the composition's anchors need.
fn wgsl(name: &str) -> String {
    let path = wgsl_folder().join(format!("{name}.wgsl"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.replace("\r\n", "\n")
}

/// What `build.rs` puts before shader `name`: `common`, then `clamp.wgsl` and
/// `rounded_rect.wgsl` for the shaders that need them.
fn prelude_of(common: &str, name: &str) -> String {
    let mut prelude = common.to_owned();
    for (with, file) in [
        (&compose::WITH_CLAMP[..], "clamp"),
        (&compose::WITH_ROUNDED_RECT[..], "rounded_rect"),
    ] {
        if with.contains(&name) {
            prelude = format!("{prelude}\n{}", wgsl(file));
        }
    }
    prelude
}

/// Shader `name`'s WGSL as naga reads it for Direct3D 11.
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
        None => match compose::DEPTH_VARIANTS.iter().find(|(v, _)| *v == name) {
            Some(&(_, base)) => compose::depth_variant_source(
                name,
                &prelude_of(&common, base),
                &wgsl("depth"),
                &wgsl(base),
                &wgsl(name),
            ),
            None => format!("{}\n{}", prelude_of(&common, name), wgsl(name)),
        },
    };
    direct3d_source(&composed, &wgsl("texel_fetch"))
}

/// Shader Model 5.0 is naga's lowest. The code it writes for these shaders is valid as Shader Model
/// 4.0, which FXC compiles it to.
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

/// Panics when naga refuses the shader or renames an entry point.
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
    let mut names: Vec<&str> = reflection
        .entry_point_names
        .iter()
        .map(|entry| {
            entry
                .as_deref()
                .unwrap_or_else(|e| panic!("{name}: an entry point has no HLSL: {e}"))
        })
        .collect();
    // A depth variant's vertex stage comes after its base's fragment stage.
    names.sort_unstable();
    assert_eq!(
        names,
        ["fs_main", "vs_main"],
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

/// Empty when the folder does not exist.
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

fn old_manifest(folder: &Folder) -> String {
    folder
        .get(MANIFEST)
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default()
}

fn write_file(file: &str, text: &str) {
    let path = hlsl_folder().join(file);
    fs::write(&path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// With [`UPDATE_SHADERS`] it writes the HLSL and its lines instead, and with [`UPDATE_BYTECODE`]
/// it lists the bytecode.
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

#[test]
fn a_changed_source_fails_the_manifest_test() {
    let folder = read_folder();
    let mut written = written();
    assert!(
        manifest::problems(&folder, &written).is_empty(),
        "the folder is current"
    );

    // A shader edited without writing its HLSL again.
    written[0].1.push_str("\n// edited\n");
    let problems = manifest::problems(&folder, &written);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with(&written[0].0), "{problems:?}");
    written = self::written();

    // HLSL written again without its manifest line.
    let mut changed = folder.clone();
    let file = &written[1].0;
    changed.get_mut(file).expect("listed").push(b'\n');
    written[1].1.push('\n');
    let problems = manifest::problems(&changed, &written);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("hash differs"), "{problems:?}");

    // A file the manifest does not list.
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
