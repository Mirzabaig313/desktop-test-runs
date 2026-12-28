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
    nointerpolation float opacity : LOC2;
    nointerpolation uint scaled : LOC3;
    nointerpolation float color_factor : LOC4;
};

cbuffer pc : register(b0) { PushConstants pc; }
Texture2D<float4> atlas : register(t0);

struct FragmentInput_fs_main {
    nointerpolation float4 bounds : LOC0;
    nointerpolation float4 uv_rect : LOC1;
    nointerpolation float opacity : LOC2;
    nointerpolation uint scaled : LOC3;
    nointerpolation float color_factor : LOC4;
    float4 position_2 : SV_Position;
};

struct VertexOutput_vs_main {
    nointerpolation float4 bounds_1 : LOC0;
    nointerpolation float4 uv_rect_1 : LOC1;
    nointerpolation float opacity_1 : LOC2;
    nointerpolation uint scaled_1 : LOC3;
    nointerpolation float color_factor_1 : LOC4;
    float4 position_3 : SV_Position;
};

float2 unit_corner(uint vertex_index_1)
{
    return float2(float((vertex_index_1 & 1u)), float(((vertex_index_1 >> 1u) & 1u)));
}

float4 to_clip(float2 pixel)
{
    float2 _e3 = pc.viewport;
    float2 clip_2 = (((pixel / _e3) * 2.0) - (1.0).xx);
    return float4(clip_2.x, -(clip_2.y), 0.0, 1.0);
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

float4 snap_clip(float4 clip_1)
{
    bool local_1 = (bool)0;

    float2 _e10 = pc.viewport;
    float2 first = clamp(ceil((clip_1.xy - (0.5).xx)), (0.0).xx, _e10);
    float2 _e23 = pc.viewport;
    float2 past = clamp(ceil(((clip_1.xy + clip_1.zw) - (0.5).xx)), (0.0).xx, _e23);
    float2 size = max((past - first), (0.0).xx);
    if (!((size.x == 0.0))) {
        local_1 = (size.y == 0.0);
    } else {
        local_1 = true;
    }
    bool _e39 = local_1;
    if (_e39) {
        return (0.0).xxxx;
    }
    return float4(first, size);
}

float sequence_z(uint sequence_1)
{
    return (1.0 - ((2.0 * float(sequence_1)) / 65535.0));
}

ColorGlyphVarying vs_base(uint vertex_index_2, ColorGlyphInput glyph_1)
{
    ColorGlyphVarying out_1 = (ColorGlyphVarying)0;

    const float2 _e2 = unit_corner(vertex_index_2);
    const float4 _e4 = snap_clip(glyph_1.clip_);
    float2 pixel_1 = (glyph_1.bounds.xy + (_e2 * glyph_1.bounds.zw));
    const float4 _e18 = to_clip(clamp(pixel_1, _e4.xy, (_e4.xy + _e4.zw)));
    out_1.position = _e18;
    out_1.bounds = glyph_1.bounds;
    float2 _e25 = pc.atlas_size;
    float2 _e28 = pc.atlas_size;
    out_1.uv_rect = (glyph_1.uv / float4(_e25, _e28));
    out_1.opacity = glyph_1.opacity;
    out_1.color_factor = glyph_1.color_factor;
    out_1.scaled = (any((glyph_1.bounds.zw != glyph_1.uv.zw)) ? 1u : 0u);
    ColorGlyphVarying _e45 = out_1;
    const ColorGlyphVarying colorglyphvarying = _e45;
    return colorglyphvarying;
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
    float2 size_1 = float2(NagaDimensions2D(t_1));
    float2 last_1 = (size_1 - (1.0).xx);
    float2 at = ((uv * size_1) - (0.5).xx);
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
    float2 size_2 = float2(NagaDimensions2D(t_2));
    float2 texel_2 = min(max(floor((uv_1 * size_2)), (0.0).xx), (size_2 - (1.0).xx));
    float4 _e15 = t_2.Load(int3(naga_f2i32(texel_2), int(0)));
    return _e15;
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    ColorGlyphVarying in_ = { fragmentinput_fs_main.position_2, fragmentinput_fs_main.bounds, fragmentinput_fs_main.uv_rect, fragmentinput_fs_main.opacity, fragmentinput_fs_main.scaled, fragmentinput_fs_main.color_factor };
    float4 texel = (float4)0;

    float2 uv_2 = (in_.uv_rect.xy + (((in_.position.xy - in_.bounds.xy) / in_.bounds.zw) * in_.uv_rect.zw));
    if ((in_.scaled != 0u)) {
        const float4 _e20 = fetch_linear(atlas, uv_2);
        texel = _e20;
    } else {
        const float4 _e22 = fetch_nearest(atlas, uv_2);
        texel = _e22;
    }
    float4 _e23 = texel;
    float _e26 = texel.w;
    float _e31 = texel.w;
    return (float4(((_e23.xyz * _e26) * in_.color_factor), _e31) * in_.opacity);
}

VertexOutput_vs_main vs_main(uint vertex_index : SV_VertexID, ColorGlyphInput glyph, uint sequence : LOC5)
{
    ColorGlyphVarying out_ = (ColorGlyphVarying)0;

    const ColorGlyphVarying _e3 = vs_base(vertex_index, glyph);
    out_ = _e3;
    const float _e7 = sequence_z(sequence);
    out_.position.z = _e7;
    ColorGlyphVarying _e8 = out_;
    const ColorGlyphVarying colorglyphvarying_1 = _e8;
    const VertexOutput_vs_main colorglyphvarying_1_ = { colorglyphvarying_1.bounds, colorglyphvarying_1.uv_rect, colorglyphvarying_1.opacity, colorglyphvarying_1.scaled, colorglyphvarying_1.color_factor, colorglyphvarying_1.position };
    return colorglyphvarying_1_;
}
