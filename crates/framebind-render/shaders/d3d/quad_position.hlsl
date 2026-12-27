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
    nointerpolation float4 clip_ : LOC6;
};

cbuffer pc : register(b0) { PushConstants pc; }

struct VertexOutput_vs_main {
    nointerpolation float2 centre : LOC0;
    nointerpolation float2 half_size_1 : LOC1;
    nointerpolation float4 radii_1 : LOC2;
    nointerpolation float4 fill : LOC3;
    nointerpolation float4 border : LOC4;
    nointerpolation float border_width : LOC5;
    nointerpolation float4 clip_1 : LOC6;
    float4 position_2 : SV_Position;
};

struct FragmentInput_fs_main {
    nointerpolation float2 centre_1 : LOC0;
    nointerpolation float2 half_size_2 : LOC1;
    nointerpolation float4 radii_2 : LOC2;
    nointerpolation float4 fill_1 : LOC3;
    nointerpolation float4 border_1 : LOC4;
    nointerpolation float border_width_1 : LOC5;
    nointerpolation float4 clip_2 : LOC6;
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

VertexOutput_vs_main vs_main(uint vertex_index : SV_VertexID, QuadInput quad)
{
    QuadVarying out_ = (QuadVarying)0;

    const float2 _e2 = unit_corner(vertex_index);
    float2 size = quad.bounds.zw;
    const float4 _e11 = to_clip((quad.bounds.xy + (_e2 * size)));
    out_.position = _e11;
    out_.half_size = (size * 0.5);
    float2 _e19 = out_.half_size;
    out_.centre = (quad.bounds.xy + _e19);
    out_.radii = quad.radii;
    out_.fill = quad.fill;
    out_.border = quad.border;
    out_.border_width = quad.border_width;
    out_.clip_ = quad.clip_;
    QuadVarying _e31 = out_;
    const QuadVarying quadvarying = _e31;
    const VertexOutput_vs_main quadvarying_1 = { quadvarying.centre, quadvarying.half_size, quadvarying.radii, quadvarying.fill, quadvarying.border, quadvarying.border_width, quadvarying.clip_, quadvarying.position };
    return quadvarying_1;
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    QuadVarying in_ = { fragmentinput_fs_main.position_3, fragmentinput_fs_main.centre_1, fragmentinput_fs_main.half_size_2, fragmentinput_fs_main.radii_2, fragmentinput_fs_main.fill_1, fragmentinput_fs_main.border_1, fragmentinput_fs_main.border_width_1, fragmentinput_fs_main.clip_2 };
    const float2 _e3 = surface_px(in_.position.xy);
    const bool _e5 = outside_clip(_e3, in_.clip_);
    if (_e5) {
        discard;
    }
    float2 local_1 = (_e3 - in_.centre);
    const float _e10 = corner_radius(local_1, in_.radii);
    const float _e11 = rounded_rect_distance(local_1, in_.half_size, _e10);
    float outer = clamp((0.5 - _e11), 0.0, 1.0);
    float inner = clamp((0.5 - (_e11 + in_.border_width)), 0.0, 1.0);
    return ((in_.fill * inner) + (in_.border * (outer - inner)));
}
