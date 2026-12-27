struct PushConstants {
    float2 viewport;
    float2 atlas_size;
    uint sequence_base;
    uint reserved_0_;
    uint reserved_1_;
    uint reserved_2_;
    float2 surface_origin;
    float reserved_3_;
    uint reserved_4_;
};

struct ColorGlyphInput {
    float4 bounds : LOC0;
    float4 uv : LOC1;
    float4 clip_ : LOC2;
    float opacity : LOC3;
    float color_factor : LOC4;
};

struct ColorGlyphVarying {
    float4 position : SV_Position;
    nointerpolation float4 bounds : LOC0;
    nointerpolation float4 uv_rect : LOC1;
    nointerpolation float4 clip_ : LOC2;
    nointerpolation float opacity : LOC3;
    nointerpolation uint scaled : LOC4;
    nointerpolation float color_factor : LOC5;
};

cbuffer pc : register(b0) { PushConstants pc; }
Texture2D<float4> atlas : register(t0);

struct VertexOutput_vs_main {
    nointerpolation float4 bounds : LOC0;
    nointerpolation float4 uv_rect : LOC1;
    nointerpolation float4 clip_1 : LOC2;
    nointerpolation float opacity : LOC3;
    nointerpolation uint scaled : LOC4;
    nointerpolation float color_factor : LOC5;
    float4 position_2 : SV_Position;
};

struct FragmentInput_fs_main {
    nointerpolation float4 bounds_1 : LOC0;
    nointerpolation float4 uv_rect_1 : LOC1;
    nointerpolation float4 clip_2 : LOC2;
    nointerpolation float opacity_1 : LOC3;
    nointerpolation uint scaled_1 : LOC4;
    nointerpolation float color_factor_1 : LOC5;
    float4 position_3 : SV_Position;
};

float2 unit_corner(uint vertex_index_1)
{
    return float2(float((vertex_index_1 & 1u)), float(((vertex_index_1 >> 1u) & 1u)));
}

float4 to_clip(float2 pixel)
{
    float2 _e3 = pc.viewport;
    float2 clip_3 = (((pixel / _e3) * 2.0) - (1.0).xx);
    return float4(clip_3.x, -(clip_3.y), 0.0, 1.0);
}

float2 surface_px(float2 position)
{
    return position;
}

bool outside_clip(float2 position_1, float4 clip_)
{
    bool local = (bool)0;

    if (!(any((position_1 < clip_.xy)))) {
        local = any((position_1 >= (clip_.xy + clip_.zw)));
    } else {
        local = true;
    }
    bool _e14 = local;
    return _e14;
}

int2 naga_f2i32(float2 value) {
    return int2(clamp(value, -2147483600.0, 2147483500.0));
}

float4 fetch_clamped(Texture2D<float4> t, float2 base, float2 offset, float2 last)
{
    float2 texel_1 = min(max((base + offset), (0.0).xx), last);
    float4 _e11 = t.Load(int3(naga_f2i32(texel_1), int(0)));
    return _e11;
}

uint2 NagaDimensions2D(Texture2D<float4> tex)
{
    uint4 ret;
    tex.GetDimensions(0, ret.x, ret.y, ret.z);
    return ret.xy;
}

float4 fetch_linear(Texture2D<float4> t_1, float2 uv)
{
    float2 size = float2(NagaDimensions2D(t_1));
    float2 last_1 = (size - (1.0).xx);
    float2 at = ((uv * size) - (0.5).xx);
    float2 base_1 = floor(at);
    float2 weight = (at - base_1);
    const float4 _e16 = fetch_clamped(t_1, base_1, float2(0.0, 0.0), last_1);
    const float4 _e20 = fetch_clamped(t_1, base_1, float2(1.0, 0.0), last_1);
    const float4 _e24 = fetch_clamped(t_1, base_1, float2(0.0, 1.0), last_1);
    const float4 _e28 = fetch_clamped(t_1, base_1, float2(1.0, 1.0), last_1);
    float4 top = ((_e16 * (1.0 - weight.x)) + (_e20 * weight.x));
    float4 bottom = ((_e24 * (1.0 - weight.x)) + (_e28 * weight.x));
    return ((top * (1.0 - weight.y)) + (bottom * weight.y));
}

float4 fetch_nearest(Texture2D<float4> t_2, float2 uv_1)
{
    float2 size_1 = float2(NagaDimensions2D(t_2));
    float2 texel_2 = min(max(floor((uv_1 * size_1)), (0.0).xx), (size_1 - (1.0).xx));
    float4 _e15 = t_2.Load(int3(naga_f2i32(texel_2), int(0)));
    return _e15;
}

VertexOutput_vs_main vs_main(uint vertex_index : SV_VertexID, ColorGlyphInput glyph)
{
    ColorGlyphVarying out_ = (ColorGlyphVarying)0;

    const float2 _e2 = unit_corner(vertex_index);
    const float4 _e11 = to_clip((glyph.bounds.xy + (_e2 * glyph.bounds.zw)));
    out_.position = _e11;
    out_.bounds = glyph.bounds;
    float2 _e18 = pc.atlas_size;
    float2 _e21 = pc.atlas_size;
    out_.uv_rect = (glyph.uv / float4(_e18, _e21));
    out_.clip_ = glyph.clip_;
    out_.opacity = glyph.opacity;
    out_.color_factor = glyph.color_factor;
    out_.scaled = (any((glyph.bounds.zw != glyph.uv.zw)) ? 1u : 0u);
    ColorGlyphVarying _e40 = out_;
    const ColorGlyphVarying colorglyphvarying = _e40;
    const VertexOutput_vs_main colorglyphvarying_1 = { colorglyphvarying.bounds, colorglyphvarying.uv_rect, colorglyphvarying.clip_, colorglyphvarying.opacity, colorglyphvarying.scaled, colorglyphvarying.color_factor, colorglyphvarying.position };
    return colorglyphvarying_1;
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    ColorGlyphVarying in_ = { fragmentinput_fs_main.position_3, fragmentinput_fs_main.bounds_1, fragmentinput_fs_main.uv_rect_1, fragmentinput_fs_main.clip_2, fragmentinput_fs_main.opacity_1, fragmentinput_fs_main.scaled_1, fragmentinput_fs_main.color_factor_1 };
    float4 texel = (float4)0;

    const float2 _e3 = surface_px(in_.position.xy);
    const bool _e5 = outside_clip(_e3, in_.clip_);
    if (_e5) {
        discard;
    }
    float2 uv_2 = (in_.uv_rect.xy + (((_e3 - in_.bounds.xy) / in_.bounds.zw) * in_.uv_rect.zw));
    if ((in_.scaled != 0u)) {
        const float4 _e23 = fetch_linear(atlas, uv_2);
        texel = _e23;
    } else {
        const float4 _e25 = fetch_nearest(atlas, uv_2);
        texel = _e25;
    }
    float4 _e26 = texel;
    float _e29 = texel.w;
    float _e34 = texel.w;
    return (float4(((_e26.xyz * _e29) * in_.color_factor), _e34) * in_.opacity);
}
