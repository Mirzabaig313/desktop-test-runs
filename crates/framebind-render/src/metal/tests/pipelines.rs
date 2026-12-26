//! The layout mapping and the pipelines, built on a real Metal device.

use objc2_metal::{MTLCompileOptions, MTLMathMode, MTLPixelFormat, MTLVertexFormat};

use super::super::METAL_ALLOCATION_FAILED;
use super::super::glass::{BACKDROP_MSL, GLASS_MSL};
use super::super::layout::{vertex_descriptor, vertex_format};
use super::super::pipelines::{
    MSL_SOURCES, Pipelines, compile_library, layout_of, make_pipeline, use_strict_math,
};
use super::msl::PICTURE_MSL;
use super::with_gpu;
use crate::backend::RenderError;
use crate::pipelines::{InstanceLayout, QUAD_LAYOUT};
use crate::scene::Kind;
use crate::vertex_format::VertexFormat;

/// The format of the off-screen target.
const TARGET: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm_sRGB;

const KINDS: [Kind; 5] = [
    Kind::Shadow,
    Kind::Quad,
    Kind::Line,
    Kind::Glyph,
    Kind::ColorGlyph,
];

#[test]
fn every_layout_format_has_a_metal_format() {
    assert_eq!(vertex_format(VertexFormat::F32x4), MTLVertexFormat::Float4);
    assert_eq!(vertex_format(VertexFormat::F32), MTLVertexFormat::Float);
    assert_eq!(vertex_format(VertexFormat::U16x4), MTLVertexFormat::UShort4);
    assert_eq!(vertex_format(VertexFormat::U32), MTLVertexFormat::UInt);
}

#[test]
fn position_pipelines_build_from_msl() {
    with_gpu(|gpu| {
        let pipelines = Pipelines::new(&gpu.device, TARGET).expect("the pipelines build");
        let mut states: Vec<usize> = KINDS
            .iter()
            .chain([&Kind::Picture])
            .map(|kind| pipelines.state(*kind).expect("each kind has a pipeline"))
            .map(|state| std::ptr::from_ref(state).cast::<()>() as usize)
            .collect();
        states.sort_unstable();
        states.dedup();
        assert_eq!(states.len(), KINDS.len() + 1, "six distinct pipelines");
        assert!(pipelines.state(Kind::Glass).is_none(), "no glass pipeline");
        assert!(!std::ptr::eq(pipelines.nearest(), pipelines.linear()));
    });
}

#[test]
fn glass_pipelines_build_from_msl() {
    with_gpu(|gpu| {
        let build = |source: &str, kind: Kind| {
            let library = compile_library(&gpu.device, source).expect("the MSL compiles");
            let descriptor = vertex_descriptor(layout_of(kind)).expect("the descriptor");
            make_pipeline(&gpu.device, &library, &descriptor, TARGET).expect("the pipeline");
        };
        build(GLASS_MSL, Kind::Glass);
        for (kind, source) in BACKDROP_MSL {
            build(source, kind);
        }
        // Glass is drawn as its fallback quad.
        let mut drawn: Vec<Kind> = KINDS.to_vec();
        drawn.insert(2, Kind::Picture);
        assert_eq!(BACKDROP_MSL.map(|(kind, _)| kind).to_vec(), drawn);
    });
}

#[test]
fn picture_pipelines_build_from_msl() {
    with_gpu(|gpu| {
        for (name, source) in PICTURE_MSL {
            let library = compile_library(&gpu.device, source)
                .unwrap_or_else(|e| panic!("{name}: the MSL compiles: {e}"));
            let descriptor = vertex_descriptor(layout_of(Kind::Picture)).expect("the descriptor");
            make_pipeline(&gpu.device, &library, &descriptor, TARGET)
                .unwrap_or_else(|e| panic!("{name}: the pipeline: {e}"));
        }
    });
}

#[test]
fn too_many_attributes_are_unsupported() {
    let layout = InstanceLayout {
        stride: 128,
        attrs: &[(VertexFormat::F32, 0); 32],
    };
    assert!(matches!(
        vertex_descriptor(&layout),
        Err(RenderError::Unsupported("metal vertex attributes"))
    ));
    let layout = InstanceLayout {
        stride: 128,
        attrs: &[(VertexFormat::F32, 0); 31],
    };
    assert!(vertex_descriptor(&layout).is_ok());
}

/// MSL with one entry point of the two a pipeline needs.
const VERTEX_ONLY: &str = "#include <metal_stdlib>\n\
    vertex metal::float4 vs_main(uint id [[vertex_id]]) { return metal::float4(0.0); }\n";
const FRAGMENT_ONLY: &str = "#include <metal_stdlib>\n\
    fragment metal::float4 fs_main() { return metal::float4(0.0); }\n";

#[test]
fn a_missing_entry_point_fails_the_pipeline() {
    with_gpu(|gpu| {
        let descriptor = vertex_descriptor(&QUAD_LAYOUT).expect("the quad descriptor");
        for source in [VERTEX_ONLY, FRAGMENT_ONLY] {
            let library = compile_library(&gpu.device, source).expect("a library");
            assert!(matches!(
                make_pipeline(&gpu.device, &library, &descriptor, TARGET),
                Err(RenderError::Device(METAL_ALLOCATION_FAILED))
            ));
        }
    });
}

#[test]
fn a_missing_attribute_fails_the_pipeline() {
    with_gpu(|gpu| {
        let library = compile_library(&gpu.device, MSL_SOURCES[1].2).expect("the quad library");
        let whole = vertex_descriptor(&QUAD_LAYOUT).expect("the quad descriptor");
        assert!(make_pipeline(&gpu.device, &library, &whole, TARGET).is_ok());
        let short = InstanceLayout {
            stride: QUAD_LAYOUT.stride,
            attrs: &QUAD_LAYOUT.attrs[..5],
        };
        let short = vertex_descriptor(&short).expect("the short descriptor");
        assert!(matches!(
            make_pipeline(&gpu.device, &library, &short, TARGET),
            Err(RenderError::Device(_))
        ));
    });
}

#[test]
fn broken_msl_is_a_render_error() {
    with_gpu(|gpu| {
        let broken = MSL_SOURCES[1].2.replacen('}', "", 1);
        let Err(RenderError::Device(code)) = compile_library(&gpu.device, &broken) else {
            panic!("a library with a missing brace compiled");
        };
        let text = RenderError::Device(code).to_string();
        assert_eq!(text, format!("device error {code}"));
    });
}

#[test]
fn strict_math_is_set_on_the_compile_options() {
    let options = MTLCompileOptions::new();
    assert!(options.mathMode() != MTLMathMode::Safe, "the default");
    use_strict_math(&options);
    assert_eq!(options.mathMode(), MTLMathMode::Safe);
}
