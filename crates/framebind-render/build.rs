//! Compiles `shaders/*.wgsl` to SPIR-V with naga. No shader compiler ships in
//! the app; `src/shaders/mod.rs` embeds the words written here. On Apple targets it
//! also writes `<name>.metal` (MSL) for the position-coordinate shaders, which
//! `src/metal/pipelines.rs` embeds, and for the glass pass's shaders (the blur, the backdrop
//! variants and the glass surface). On Windows targets it writes `d3d_bytecode.rs`, the table of the
//! Direct3D 11 bytecode checked in under `shaders/d3d/`, which `src/d3d/shaders.rs` embeds: no
//! shader is compiled here for Direct3D.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use naga::back::spv::{self, Capability, PipelineOptions, WriterFlags};
use naga::valid::{Capabilities, ModuleInfo, ValidationFlags, Validator};
use naga::{FastHashSet, ShaderStage};

/// Each shader file, without its extension. The four `_position` files are the position
/// variants of the four before `line` (`line.wgsl` already computes from the position), and the
/// four `_clamped` files that follow are the clamped variants of those. `line_clamped` is the
/// clamped variant of `line`.
const SHADERS: [&str; 16] = [
    "shadow",
    "quad",
    "line",
    "glyph",
    "color_glyph",
    "shadow_position",
    "quad_position",
    "glyph_position",
    "color_glyph_position",
    "shadow_clamped",
    "quad_clamped",
    "glyph_clamped",
    "color_glyph_clamped",
    "line_clamped",
    // The flat interior of an opaque quad (stage 2); it has no twin and includes no `clamp.wgsl`.
    "opaque",
    // The glass surface, drawn in the main pass over its blurred backdrop.
    "glass",
];

/// The shaders that also include `clamp.wgsl` (its `snap_clip`), after `common.wgsl`. Only the
/// clamped ones: naga writes an unused function into a shader's words, so no other shader may
/// include it.
const WITH_CLAMP: [&str; 4] = [
    "shadow_clamped",
    "quad_clamped",
    "glyph_clamped",
    "color_glyph_clamped",
];

/// The glass pass's blur shaders. They take `blur_common.wgsl` as their prelude in place of
/// `common.wgsl` (they draw no instance and need no `to_clip`), in the SPIR-V build and, on Apple
/// targets, in the MSL; the Metal blur passes (`src/metal/glass.rs`) embed the MSL.
const BLUR_SHADERS: [&str; 3] = ["blur_shrink", "blur_down", "blur_up"];

// Pass B's six depth-writing variants and how their source is composed (stage 2); the layout
// test includes the same file.
#[path = "shaders/compose.rs"]
mod compose;

// The glass pass's backdrop variants and how their source is composed; the crate's tests include
// the same file.
#[path = "shaders/backdrop.rs"]
mod backdrop;

// The Metal shaders' source (the prelude with the y-flipped `to_clip`) and the slot table naga
// writes into the MSL; the Metal backend's tests include the same files.
#[path = "shaders/msl.rs"]
mod msl;
#[path = "shaders/slots.rs"]
mod slots;

// The Direct3D 11 shaders' names and folder; the backend and the test that writes their HLSL include
// the same file.
#[path = "shaders/hlsl.rs"]
#[expect(
    dead_code,
    reason = "the build reads the names and the folder; the composition serves the backend's test"
)]
mod hlsl;

const ENTRY_POINTS: [(&str, ShaderStage, &str); 2] = [
    ("vs_main", ShaderStage::Vertex, "vert"),
    ("fs_main", ShaderStage::Fragment, "frag"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shaders");

    let shader_dir = Path::new("shaders");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let common = read(&shader_dir.join("common.wgsl"));
    let clamp = read(&shader_dir.join("clamp.wgsl"));
    let rounded_rect = read(&shader_dir.join("rounded_rect.wgsl"));

    let options = spv::Options {
        // Vulkan 1.1 accepts SPIR-V up to 1.3.
        lang_version: (1, 3),
        // No ADJUST_COORDINATE_SPACE: the shaders already write Vulkan's
        // y-down clip space, and naga's flip would turn the frame upside down.
        // No DEBUG: release words carry no source names.
        flags: WriterFlags::empty(),
        // With no binding map, naga writes each @group/@binding as the
        // DescriptorSet/Binding decoration unchanged, which is what the
        // descriptor set layout expects.
        fake_missing_bindings: true,
        // Core Vulkan 1.1 shaders need nothing beyond the Shader capability;
        // anything else fails the build instead of failing on a phone.
        capabilities: Some(FastHashSet::from_iter([Capability::Shader])),
        ..spv::Options::default()
    };

    let prelude_of = |name: &str| {
        let mut prelude = common.clone();
        for (with, text) in [
            (&WITH_CLAMP[..], &clamp),
            (&compose::WITH_ROUNDED_RECT[..], &rounded_rect),
        ] {
            if with.contains(&name) {
                prelude = format!("{prelude}\n{text}");
            }
        }
        prelude
    };

    for name in SHADERS {
        let path = shader_dir.join(format!("{name}.wgsl"));
        // common.wgsl is prepended textually; WGSL has no includes.
        let source = format!("{}\n{}", prelude_of(name), read(&path));
        compile(name, &path, &source, &options, &out_dir);
    }

    let depth = read(&shader_dir.join("depth.wgsl"));
    for (name, base) in compose::DEPTH_VARIANTS {
        let wrapper_path = shader_dir.join(format!("{name}.wgsl"));
        let source = compose::depth_variant_source(
            name,
            &prelude_of(base),
            &depth,
            &read(&shader_dir.join(format!("{base}.wgsl"))),
            &read(&wrapper_path),
        );
        compile(name, &wrapper_path, &source, &options, &out_dir);
    }

    for (name, base) in backdrop::BACKDROP_VARIANTS {
        let path = shader_dir.join(format!("{base}.wgsl"));
        let source = backdrop::backdrop_source(&prelude_of(base), &read(&path));
        compile(name, &path, &source, &options, &out_dir);
    }

    let blur_common = read(&shader_dir.join("blur_common.wgsl"));
    for name in BLUR_SHADERS {
        let path = shader_dir.join(format!("{name}.wgsl"));
        let source = format!("{blur_common}\n{}", read(&path));
        compile(name, &path, &source, &options, &out_dir);
    }

    // The picture shaders, in both colour forms (compose.rs), and their backdrop variants.
    for variant in &compose::PICTURE_VARIANTS {
        let path = shader_dir.join(format!("{}.wgsl", variant.base));
        let source = picture_source(shader_dir, &common, variant);
        compile(variant.name, &path, &source, &options, &out_dir);
    }
    for (name, shader) in backdrop::BACKDROP_PICTURES {
        let variant = picture_variant(shader);
        let path = shader_dir.join(format!("{}.wgsl", variant.base));
        let source = picture_source(shader_dir, &backdrop::backdrop_prelude(&common), variant);
        compile(name, &path, &source, &options, &out_dir);
    }

    // The script runs on the host, so `cfg!(target_vendor)` here would read the Mac, not the
    // target: the target's vendor is the environment variable cargo sets for the script.
    if env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("apple") {
        write_msl(&prelude_of, &blur_common, shader_dir, &out_dir);
        write_picture_msl(&common, shader_dir, &out_dir);
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        write_d3d_bytecode(&out_dir);
    }
}

/// Writes `d3d_bytecode.rs`: for each of [`hlsl::HLSL_SHADERS`], `(name, vertex, pixel)` with each
/// stage's bytecode (`shaders/d3d/<name>.vs.cso`, `<name>.ps.cso`) as `Some(include_bytes!(..))`, or
/// `None` for a stage with no file, as before the `shaders` route of `scripts/build-desktop.sh` first
/// ran: the backend then refuses to start, and the build still type-checks. The bytes are
/// FXC's, made on a Windows machine; the integration test `every_hlsl_source_matches_its_manifest_hash`
/// (`tests/d3d_shaders/`) holds each file to the manifest.
fn write_d3d_bytecode(out_dir: &Path) {
    let crate_dir = env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let folder = PathBuf::from(crate_dir).join(hlsl::HLSL_FOLDER);
    let stage = |name: &str, suffix: &str| {
        let path = folder.join(format!("{name}.{suffix}.cso"));
        if path.is_file() {
            // `{:?}` writes the path as a Rust string literal, with its backslashes escaped.
            format!("Some(include_bytes!({path:?}))")
        } else {
            "None".to_owned()
        }
    };
    let mut table = String::from("[\n");
    for name in hlsl::HLSL_SHADERS {
        let row = format!(
            "    ({name:?}, {}, {}),\n",
            stage(name, "vs"),
            stage(name, "ps")
        );
        table.push_str(&row);
    }
    table.push_str("]\n");
    let out = out_dir.join("d3d_bytecode.rs");
    fs::write(&out, table).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}

/// The MSL options: version 2.4 and where each resource of the position shaders and of the glass
/// pass's shaders sits, from `shaders/slots.rs` (the blur's source texture, the glass surface's
/// backdrop target and their sampler use the atlas texture's and the linear sampler's bindings). Both entry points get the same table: naga writes
/// only the resources a stage uses.
fn msl_options() -> naga::back::msl::Options {
    use naga::ResourceBinding;
    use naga::back::msl::{BindSamplerTarget, BindTarget, EntryPointResources, Options};

    const { assert!(slots::PUSH_BUFFER != slots::INSTANCE_BUFFER) };
    let bind = |binding, target| (ResourceBinding { group: 0, binding }, target);
    let resources = EntryPointResources {
        resources: [
            bind(
                slots::ATLAS_BINDING,
                BindTarget {
                    texture: Some(slots::ATLAS_TEXTURE),
                    ..Default::default()
                },
            ),
            bind(
                slots::NEAREST_BINDING,
                BindTarget {
                    sampler: Some(BindSamplerTarget::Resource(slots::NEAREST_SAMPLER)),
                    ..Default::default()
                },
            ),
            bind(
                slots::LIGHT_BLUR_BINDING,
                BindTarget {
                    texture: Some(slots::LIGHT_BLUR_TEXTURE),
                    ..Default::default()
                },
            ),
            bind(
                slots::WIDE_BLURS_BINDING,
                BindTarget {
                    texture: Some(slots::WIDE_BLURS_TEXTURE),
                    ..Default::default()
                },
            ),
            bind(
                slots::LINEAR_BINDING,
                BindTarget {
                    sampler: Some(BindSamplerTarget::Resource(slots::LINEAR_SAMPLER)),
                    ..Default::default()
                },
            ),
        ]
        .into_iter()
        .collect(),
        immediates_buffer: Some(slots::PUSH_BUFFER),
        sizes_buffer: None,
    };
    Options {
        // MSL 2.4 is the language of iOS 15 and macOS 12 and later.
        lang_version: (2, 4),
        per_entry_point_map: [("vs_main", &resources), ("fs_main", &resources)]
            .into_iter()
            .map(|(entry_point, table)| (entry_point.to_owned(), table.clone()))
            .collect(),
        inline_samplers: Vec::new(),
        // A resource without a slot fails the build instead of writing MSL that cannot compile.
        fake_missing_bindings: false,
        ..Default::default()
    }
}

/// Writes `<name>.metal` for each of [`msl::MSL_SHADERS`], the glass surface, the backdrop variants
/// and [`BLUR_SHADERS`]: the source composed as the SPIR-V build composes it, but on
/// `msl::msl_prelude` of the prelude (`prelude_of` gives it by name), translated by naga. The blur
/// shaders keep `blur_common`: they have no `to_clip`.
fn write_msl(
    prelude_of: &dyn Fn(&str) -> String,
    blur_common: &str,
    shader_dir: &Path,
    out_dir: &Path,
) {
    let options = msl_options();
    let write = |name: &str, file: &str, compose: &dyn Fn(String) -> String| {
        let path = shader_dir.join(format!("{file}.wgsl"));
        write_one_msl(name, &path, &compose(read(&path)), &options, out_dir);
    };
    for name in msl::MSL_SHADERS.into_iter().chain(["glass"]) {
        write(name, name, &|body| {
            format!("{}\n{body}", msl::msl_prelude(&prelude_of(name)))
        });
    }
    for (name, base) in backdrop::BACKDROP_VARIANTS {
        write(name, base, &|body| {
            backdrop::backdrop_source(&msl::msl_prelude(&prelude_of(base)), &body)
        });
    }
    for name in BLUR_SHADERS {
        write(name, name, &|body| format!("{blur_common}\n{body}"));
    }
}

/// The source of picture shader `variant`, composed by `compose::picture_source` from the files
/// in `shader_dir` on `common` (`common.wgsl`, or the MSL prelude made from it).
fn picture_source(shader_dir: &Path, common: &str, variant: &compose::PictureVariant) -> String {
    let file = |name: &str| read(&shader_dir.join(format!("{name}.wgsl")));
    let files = compose::PictureFiles {
        common,
        clamp: &file("clamp"),
        rounded_rect: &file("rounded_rect"),
        decode: &file("picture_decode"),
        shade: &file("picture_shade"),
        depth: &file("depth"),
        base: &file(variant.base),
        wrapper: &file("picture_depth"),
    };
    compose::picture_source(variant, &files)
}

/// The picture shader `name` of `compose.rs`.
fn picture_variant(name: &str) -> &'static compose::PictureVariant {
    compose::PICTURE_VARIANTS
        .iter()
        .find(|variant| variant.name == name)
        .unwrap_or_else(|| panic!("{name}: no such picture shader in compose.rs"))
}

/// Writes `<name>.metal` for each of [`msl::MSL_PICTURE_SHADERS`] and for the backdrop variant of the one in
/// form U, which is the form the Metal backend draws: the picture shader composed as the SPIR-V build
/// composes it, on `msl::msl_prelude(common)`, translated by naga.
fn write_picture_msl(common: &str, shader_dir: &Path, out_dir: &Path) {
    let options = msl_options();
    let prelude = msl::msl_prelude(common);
    let write = |name: &str, prelude: &str, variant: &compose::PictureVariant| {
        let path = shader_dir.join(format!("{}.wgsl", variant.base));
        let source = picture_source(shader_dir, prelude, variant);
        write_one_msl(name, &path, &source, &options, out_dir);
    };
    for name in msl::MSL_PICTURE_SHADERS {
        write(name, &prelude, picture_variant(name));
    }
    let (name, shader) = backdrop::BACKDROP_PICTURES[0];
    let prelude = backdrop::backdrop_prelude(&prelude);
    write(name, &prelude, picture_variant(shader));
}

/// Translates `source` (the file at `path`, composed) to MSL and writes it as `<name>.metal`.
/// Panics, naming the shader, when naga refuses it, leaves a binding without a slot, or names an
/// entry point other than `vs_main` and `fs_main` (the names the Metal backend asks the library
/// for).
fn write_one_msl(
    name: &str,
    path: &Path,
    source: &str,
    options: &naga::back::msl::Options,
    out_dir: &Path,
) {
    use naga::back::msl::{PipelineOptions, write_string};

    // naga's default pulls vertices itself; the pipelines use the vertex descriptor instead.
    let pipeline = PipelineOptions {
        entry_point: None,
        vertex_pulling_transform: false,
        ..Default::default()
    };
    let (module, info) = parse_and_validate(path, source);
    let (text, translation) = write_string(&module, &info, options, &pipeline)
        .unwrap_or_else(|e| panic!("{name}.wgsl: MSL: {e}"));
    let names: Vec<&str> = translation
        .entry_point_names
        .iter()
        .map(|entry| {
            entry
                .as_deref()
                .unwrap_or_else(|e| panic!("{name}.wgsl: an entry point has no MSL: {e}"))
        })
        .collect();
    assert_eq!(
        names,
        ["vs_main", "fs_main"],
        "{name}.wgsl: the MSL entry point names"
    );
    let out = out_dir.join(format!("{name}.metal"));
    fs::write(&out, text).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}

/// Parses and validates `source` (the file at `path`, for error messages), panicking with the
/// message of naga's first error.
fn parse_and_validate(path: &Path, source: &str) -> (naga::Module, ModuleInfo) {
    let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|e| {
        panic!(
            "{}",
            e.emit_to_string_with_path(source, &path.to_string_lossy())
        )
    });
    let info = Validator::new(ValidationFlags::all(), Capabilities::IMMEDIATES)
        .validate(&module)
        .unwrap_or_else(|e| {
            panic!(
                "{}",
                e.emit_to_string_with_path(source, &path.to_string_lossy())
            )
        });
    (module, info)
}

/// Parses and validates `source` (the file at `path`, for error messages) and writes the SPIR-V
/// words of each entry point as `<name>.<vert|frag>.spv`.
fn compile(name: &str, path: &Path, source: &str, options: &spv::Options, out_dir: &Path) {
    let (module, info) = parse_and_validate(path, source);

    for (entry_point, shader_stage, suffix) in ENTRY_POINTS {
        let pipeline = PipelineOptions {
            shader_stage,
            entry_point: entry_point.to_owned(),
        };
        let words = spv::write_vec(&module, &info, options, Some(&pipeline))
            .unwrap_or_else(|e| panic!("{name}.wgsl {entry_point}: {e}"));
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let out = out_dir.join(format!("{name}.{suffix}.spv"));
        fs::write(&out, bytes).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}
