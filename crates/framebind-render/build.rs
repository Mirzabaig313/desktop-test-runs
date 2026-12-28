//! Compiles `shaders/*.wgsl` with naga: to SPIR-V for Vulkan, and on Apple targets also to Metal
//! Shading Language. For Windows it embeds the Direct3D 11 bytecode checked in under
//! `shaders/d3d/`. No shader compiler ships in an app.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use naga::back::spv::{self, Capability, PipelineOptions, WriterFlags};
use naga::valid::{Capabilities, ModuleInfo, ValidationFlags, Validator};
use naga::{FastHashSet, ShaderStage};

/// The shaders that are compiled as they are, without the extension.
///
/// `_position` computes coordinates from the pixel's position instead of interpolating them.
/// `_clamped` also applies the clip in the vertex shader. `line` already uses the position.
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
    // The interior of an opaque quad.
    "opaque",
    "glass",
];

/// The shaders that need `clamp.wgsl` after `common.wgsl`. Only these, since naga writes unused
/// functions into the output.
const WITH_CLAMP: [&str; 4] = [
    "shadow_clamped",
    "quad_clamped",
    "glyph_clamped",
    "color_glyph_clamped",
];

/// The blur shaders. They draw no instances and use `blur_common.wgsl` in place of `common.wgsl`.
const BLUR_SHADERS: [&str; 3] = ["blur_shrink", "blur_down", "blur_up"];

// These files are shared with the crate and its tests, which must compose the same source.
#[path = "shaders/compose.rs"]
mod compose;

#[path = "shaders/backdrop.rs"]
mod backdrop;

#[path = "shaders/msl.rs"]
mod msl;
#[path = "shaders/slots.rs"]
mod slots;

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
        // The highest version that Vulkan 1.1 accepts.
        lang_version: (1, 3),
        // Without ADJUST_COORDINATE_SPACE, since the shaders already write Vulkan's y-down clip
        // space. Without DEBUG, so that no source names ship.
        flags: WriterFlags::empty(),
        // Without a binding map naga keeps each `@group` and `@binding`, as the descriptor sets
        // expect.
        fake_missing_bindings: true,
        // Vulkan 1.1 guarantees only the Shader capability. Anything else fails the build.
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
        // WGSL has no includes.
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

    // `cfg!` would describe the host that runs this script.
    if env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("apple") {
        write_msl(&prelude_of, &blur_common, shader_dir, &out_dir);
        write_picture_msl(&common, shader_dir, &out_dir);
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        write_d3d_bytecode(&out_dir);
    }
}

/// Writes `d3d_bytecode.rs`, a table of `(name, vertex, pixel)` for [`hlsl::HLSL_SHADERS`]. A
/// missing file becomes `None`: the build still succeeds, and the backend refuses to start.
fn write_d3d_bytecode(out_dir: &Path) {
    let crate_dir = env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let folder = PathBuf::from(crate_dir).join(hlsl::HLSL_FOLDER);
    let stage = |name: &str, suffix: &str| {
        let path = folder.join(format!("{name}.{suffix}.cso"));
        if path.is_file() {
            // `{:?}` escapes the backslashes of a Windows path.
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

/// Where each resource is bound, from `shaders/slots.rs`. Both entry points share the table, since
/// naga writes only what a stage uses.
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
        // The language of iOS 15 and macOS 12.
        lang_version: (2, 4),
        per_entry_point_map: [("vs_main", &resources), ("fs_main", &resources)]
            .into_iter()
            .map(|(entry_point, table)| (entry_point.to_owned(), table.clone()))
            .collect(),
        inline_samplers: Vec::new(),
        // Fails the build for a resource without a slot.
        fake_missing_bindings: false,
        ..Default::default()
    }
}

/// Writes the Metal source of every shader but the pictures. It is composed like the SPIR-V, with
/// [`msl::msl_prelude`] applied to the prelude. The blur shaders have no `to_clip` to flip.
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

/// Composes a picture shader. `common` is `common.wgsl` or the Metal prelude made from it.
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

/// The picture shader with this name.
fn picture_variant(name: &str) -> &'static compose::PictureVariant {
    compose::PICTURE_VARIANTS
        .iter()
        .find(|variant| variant.name == name)
        .unwrap_or_else(|| panic!("{name}: no such picture shader in compose.rs"))
}

/// Writes the Metal source of the picture shaders, and of the one backdrop variant that Metal
/// draws.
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

/// Translates `source` to Metal and writes `<name>.metal`. Panics when the entry points are
/// renamed, since the backend looks them up by name.
fn write_one_msl(
    name: &str,
    path: &Path,
    source: &str,
    options: &naga::back::msl::Options,
    out_dir: &Path,
) {
    use naga::back::msl::{PipelineOptions, write_string};

    // The pipelines use a vertex descriptor, so naga must not fetch the vertices itself.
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

/// `path` is only used in error messages.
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

/// Writes the SPIR-V of each entry point as `<name>.<vert|frag>.spv`.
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
