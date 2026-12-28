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

struct QuadInput {
    float4 bounds : LOC0;
    float4 radii : LOC1;
    float4 fill : LOC2;
    float4 border : LOC3;
    float4 clip_ : LOC4;
    float border_width : LOC5;
};

struct QuadVarying {
    float4 position : SV_Position;
    nointerpolation float2 centre : LOC0;
    nointerpolation float2 half_size : LOC1;
    nointerpolation float4 radii : LOC2;
    nointerpolation float4 fill : LOC3;
    nointerpolation float4 border : LOC4;
    nointerpolation float border_width : LOC5;
};

cbuffer pc : register(b0) { PushConstants pc; }

struct FragmentInput_fs_main {
    nointerpolation float2 centre : LOC0;
    nointerpolation float2 half_size_1 : LOC1;
    nointerpolation float4 radii_1 : LOC2;
    nointerpolation float4 fill : LOC3;
    nointerpolation float4 border : LOC4;
    nointerpolation float border_width : LOC5;
    float4 position_2 : SV_Position;
};

struct VertexOutput_vs_main {
    nointerpolation float2 centre_1 : LOC0;
    nointerpolation float2 half_size_2 : LOC1;
    nointerpolation float4 radii_2 : LOC2;
    nointerpolation float4 fill_1 : LOC3;
    nointerpolation float4 border_1 : LOC4;
    nointerpolation float border_width_1 : LOC5;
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

float sequence_z(uint sequence_1)
{
    return (1.0 - ((2.0 * float(sequence_1)) / 65535.0));
}

QuadVarying vs_base(uint vertex_index_2, QuadInput quad_1)
{
    QuadVarying out_1 = (QuadVarying)0;

    const float2 _e2 = unit_corner(vertex_index_2);
    float2 size_1 = quad_1.bounds.zw;
    const float4 _e6 = snap_clip(quad_1.clip_);
    float2 pixel_1 = (quad_1.bounds.xy + (_e2 * size_1));
    const float4 _e18 = to_clip(clamp(pixel_1, _e6.xy, (_e6.xy + _e6.zw)));
    out_1.position = _e18;
    out_1.half_size = (size_1 * 0.5);
    float2 _e26 = out_1.half_size;
    out_1.centre = (quad_1.bounds.xy + _e26);
    out_1.radii = quad_1.radii;
    out_1.fill = quad_1.fill;
    out_1.border = quad_1.border;
    out_1.border_width = quad_1.border_width;
    QuadVarying _e36 = out_1;
    const QuadVarying quadvarying = _e36;
    return quadvarying;
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    QuadVarying in_ = { fragmentinput_fs_main.position_2, fragmentinput_fs_main.centre, fragmentinput_fs_main.half_size_1, fragmentinput_fs_main.radii_1, fragmentinput_fs_main.fill, fragmentinput_fs_main.border, fragmentinput_fs_main.border_width };
    float2 local_2 = (in_.position.xy - in_.centre);
    const float _e7 = corner_radius(local_2, in_.radii);
    const float _e8 = rounded_rect_distance(local_2, in_.half_size, _e7);
    float outer = clamp((0.5 - _e8), 0.0, 1.0);
    float inner = clamp((0.5 - (_e8 + in_.border_width)), 0.0, 1.0);
    return ((in_.fill * inner) + (in_.border * (outer - inner)));
}

VertexOutput_vs_main vs_main(uint vertex_index : SV_VertexID, QuadInput quad, uint sequence : LOC6)
{
    QuadVarying out_ = (QuadVarying)0;

    const QuadVarying _e3 = vs_base(vertex_index, quad);
    out_ = _e3;
    const float _e7 = sequence_z(sequence);
    out_.position.z = _e7;
    QuadVarying _e8 = out_;
    const QuadVarying quadvarying_1 = _e8;
    const VertexOutput_vs_main quadvarying_1_ = { quadvarying_1.centre, quadvarying_1.half_size, quadvarying_1.radii, quadvarying_1.fill, quadvarying_1.border, quadvarying_1.border_width, quadvarying_1.position };
    return quadvarying_1_;
}
