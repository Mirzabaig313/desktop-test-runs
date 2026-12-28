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

struct PictureFlat {
    float2 half_size;
    int _pad1_0;
    int _pad1_1;
    float4 radii;
    float4 uv;
    float2 size;
    float opacity;
    float color_factor;
    uint scaled;
    int _end_pad_0;
    int _end_pad_1;
    int _end_pad_2;
};

struct PictureInput {
    float4 bounds : LOC0;
    float4 uv : LOC1;
    float4 radii : LOC2;
    float4 clip_ : LOC3;
    float opacity : LOC4;
    float color_factor : LOC5;
};

struct PictureVarying {
    float4 position : SV_Position;
    nointerpolation float4 bounds : LOC0;
    nointerpolation float2 centre : LOC1;
    nointerpolation float2 half_size : LOC2;
    nointerpolation float4 radii : LOC3;
    nointerpolation float4 uv : LOC4;
    nointerpolation float2 size : LOC5;
    nointerpolation float opacity : LOC6;
    nointerpolation float color_factor : LOC7;
    nointerpolation uint scaled : LOC8;
};

cbuffer pc : register(b0) { PushConstants pc; }
Texture2D<float4> picture_texture : register(t0);

struct FragmentInput_fs_main {
    nointerpolation float4 bounds : LOC0;
    nointerpolation float2 centre : LOC1;
    nointerpolation float2 half_size_1 : LOC2;
    nointerpolation float4 radii_1 : LOC3;
    nointerpolation float4 uv_3 : LOC4;
    nointerpolation float2 size : LOC5;
    nointerpolation float opacity : LOC6;
    nointerpolation float color_factor : LOC7;
    nointerpolation uint scaled_1 : LOC8;
    float4 position_2 : SV_Position;
};

struct VertexOutput_vs_main {
    nointerpolation float4 bounds_1 : LOC0;
    nointerpolation float2 centre_1 : LOC1;
    nointerpolation float2 half_size_2 : LOC2;
    nointerpolation float4 radii_2 : LOC3;
    nointerpolation float4 uv_4 : LOC4;
    nointerpolation float2 size_1 : LOC5;
    nointerpolation float opacity_1 : LOC6;
    nointerpolation float color_factor_1 : LOC7;
    nointerpolation uint scaled_2 : LOC8;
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
    float2 size_2 = max((past - first), (0.0).xx);
    if (!((size_2.x == 0.0))) {
        local_1 = (size_2.y == 0.0);
    } else {
        local_1 = true;
    }
    bool _e39 = local_1;
    if (_e39) {
        return (0.0).xxxx;
    }
    return float4(first, size_2);
}

float corner_radius(float2 p, float4 radii)
{
    if ((p.y < 0.0)) {
        return ((p.x < 0.0) ? radii.x : radii.y);
    }
    return ((p.x < 0.0) ? radii.w : radii.z);
}

float rounded_rect_distance(float2 p_1, float2 half_size, float radius)
{
    float r = min(radius, min(half_size.x, half_size.y));
    float2 q = ((abs(p_1) - half_size) + (r).xx);
    return ((length(max(q, (0.0).xx)) + min(max(q.x, q.y), 0.0)) - r);
}

float srgb_decode(float c)
{
    if ((c <= 0.04045)) {
        return (c / 12.92);
    }
    return pow(((c + 0.055) / 1.055), 2.4);
}

float4 picture_decode(float4 s)
{
    if ((s.w <= 0.0)) {
        return (0.0).xxxx;
    }
    float3 straight = min((s.xyz / (s.w).xxx), (1.0).xxx);
    const float _e14 = srgb_decode(straight.x);
    const float _e18 = srgb_decode(straight.y);
    const float _e22 = srgb_decode(straight.z);
    return float4((_e14 * s.w), (_e18 * s.w), (_e22 * s.w), s.w);
}

float2 inset_texel(float2 texel, float4 uv)
{
    float2 inset = min((uv.zw * 0.5), (0.5).xx);
    return min(max(texel, (uv.xy + inset)), ((uv.xy + uv.zw) - inset));
}

int2 naga_f2i32(float2 value) {
    return int2(clamp(value, -2147483600.0, 2147483500.0));
}

float4 fetch_clamped(Texture2D<float4> t, float2 base, float2 offset, float2 last)
{
    float2 texel_2 = min(max((base + offset), (0.0).xx), last);
    float4 _e11 = t.Load(int3(naga_f2i32(texel_2), int(0)));
    return _e11;
}

uint2 NagaDimensions2D(Texture2D<float4> tex)
{
    uint4 ret;
    tex.GetDimensions(0, ret.x, ret.y, ret.z);
    return ret.xy;
}

float4 fetch_linear(Texture2D<float4> t_1, float2 uv_1)
{
    float2 size_3 = float2(NagaDimensions2D(t_1));
    float2 last_1 = (size_3 - (1.0).xx);
    float2 at_1 = ((uv_1 * size_3) - (0.5).xx);
    float2 base_1 = floor(at_1);
    float2 weight = (at_1 - base_1);
    const float4 _e16 = fetch_clamped(t_1, base_1, float2(0.0, 0.0), last_1);
    const float4 _e20 = fetch_clamped(t_1, base_1, float2(1.0, 0.0), last_1);
    const float4 _e24 = fetch_clamped(t_1, base_1, float2(0.0, 1.0), last_1);
    const float4 _e28 = fetch_clamped(t_1, base_1, float2(1.0, 1.0), last_1);
    float4 top = ((_e16 * (1.0 - weight.x)) + (_e20 * weight.x));
    float4 bottom = ((_e24 * (1.0 - weight.x)) + (_e28 * weight.x));
    return ((top * (1.0 - weight.y)) + (bottom * weight.y));
}

float4 fetch_nearest(Texture2D<float4> t_2, float2 uv_2)
{
    float2 size_4 = float2(NagaDimensions2D(t_2));
    float2 texel_3 = min(max(floor((uv_2 * size_4)), (0.0).xx), (size_4 - (1.0).xx));
    float4 _e15 = t_2.Load(int3(naga_f2i32(texel_3), int(0)));
    return _e15;
}

float4 picture_sample(float2 at, uint scaled)
{
    if ((scaled != 0u)) {
        const float4 _e5 = fetch_linear(picture_texture, at);
        return _e5;
    }
    const float4 _e7 = fetch_nearest(picture_texture, at);
    return _e7;
}

float4 picture_shade(float2 local_2, float2 texel_1, PictureFlat flat)
{
    const float _e5 = corner_radius(local_2, flat.radii);
    const float _e6 = rounded_rect_distance(local_2, flat.half_size, _e5);
    float coverage = clamp((0.5 - _e6), 0.0, 1.0);
    const float2 _e13 = inset_texel(texel_1, flat.uv);
    const float4 _e17 = picture_sample((_e13 / flat.size), flat.scaled);
    const float4 _e18 = picture_decode(_e17);
    return ((float4((_e18.xyz * flat.color_factor), _e18.w) * flat.opacity) * coverage);
}

float sequence_z(uint sequence_1)
{
    return (1.0 - ((2.0 * float(sequence_1)) / 65535.0));
}

PictureVarying vs_base(uint vertex_index_2, PictureInput picture_1)
{
    PictureVarying out_1 = (PictureVarying)0;

    const float2 _e2 = unit_corner(vertex_index_2);
    const float4 _e4 = snap_clip(picture_1.clip_);
    float2 pixel_1 = (picture_1.bounds.xy + (_e2 * picture_1.bounds.zw));
    const float4 _e18 = to_clip(clamp(pixel_1, _e4.xy, (_e4.xy + _e4.zw)));
    out_1.position = _e18;
    out_1.bounds = picture_1.bounds;
    out_1.half_size = (picture_1.bounds.zw * 0.5);
    float2 _e30 = out_1.half_size;
    out_1.centre = (picture_1.bounds.xy + _e30);
    out_1.radii = picture_1.radii;
    out_1.uv = picture_1.uv;
    float2 _e39 = pc.atlas_size;
    out_1.size = _e39;
    out_1.opacity = picture_1.opacity;
    out_1.color_factor = picture_1.color_factor;
    out_1.scaled = (any((picture_1.bounds.zw != picture_1.uv.zw)) ? 1u : 0u);
    PictureVarying _e54 = out_1;
    const PictureVarying picturevarying = _e54;
    return picturevarying;
}

PictureFlat ConstructPictureFlat(float2 arg0, float4 arg1, float4 arg2, float2 arg3, float arg4, float arg5, uint arg6) {
    PictureFlat ret = (PictureFlat)0;
    ret.half_size = arg0;
    ret.radii = arg1;
    ret.uv = arg2;
    ret.size = arg3;
    ret.opacity = arg4;
    ret.color_factor = arg5;
    ret.scaled = arg6;
    return ret;
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    PictureVarying in_ = { fragmentinput_fs_main.position_2, fragmentinput_fs_main.bounds, fragmentinput_fs_main.centre, fragmentinput_fs_main.half_size_1, fragmentinput_fs_main.radii_1, fragmentinput_fs_main.uv_3, fragmentinput_fs_main.size, fragmentinput_fs_main.opacity, fragmentinput_fs_main.color_factor, fragmentinput_fs_main.scaled_1 };
    float2 position_4 = in_.position.xy;
    float2 local_3 = (position_4 - in_.centre);
    float2 texel_4 = (in_.uv.xy + (((position_4 - in_.bounds.xy) / in_.bounds.zw) * in_.uv.zw));
    PictureFlat flat_1 = ConstructPictureFlat(in_.half_size, in_.radii, in_.uv, in_.size, in_.opacity, in_.color_factor, in_.scaled);
    const float4 _e25 = picture_shade(local_3, texel_4, flat_1);
    return _e25;
}

VertexOutput_vs_main vs_main(uint vertex_index : SV_VertexID, PictureInput picture, uint sequence : LOC6)
{
    PictureVarying out_ = (PictureVarying)0;

    const PictureVarying _e3 = vs_base(vertex_index, picture);
    out_ = _e3;
    const float _e7 = sequence_z(sequence);
    out_.position.z = _e7;
    PictureVarying _e8 = out_;
    const PictureVarying picturevarying_1 = _e8;
    const VertexOutput_vs_main picturevarying_1_ = { picturevarying_1.bounds, picturevarying_1.centre, picturevarying_1.half_size, picturevarying_1.radii, picturevarying_1.uv, picturevarying_1.size, picturevarying_1.opacity, picturevarying_1.color_factor, picturevarying_1.scaled, picturevarying_1.position };
    return picturevarying_1_;
}
