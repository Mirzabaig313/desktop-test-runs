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

struct LineInput {
    float4 points : LOC0;
    float4 color : LOC1;
    float4 clip_ : LOC2;
    float half_width : LOC3;
};

struct LineVarying {
    float4 position : SV_Position;
    nointerpolation float4 points : LOC0;
    nointerpolation float4 color : LOC1;
    nointerpolation float4 clip_ : LOC2;
    nointerpolation float half_width : LOC3;
};

static const float FEATHER_PAD = 1.0;

cbuffer pc : register(b0) { PushConstants pc; }

struct FragmentInput_fs_main {
    nointerpolation float4 points : LOC0;
    nointerpolation float4 color : LOC1;
    nointerpolation float4 clip_1 : LOC2;
    nointerpolation float half_width : LOC3;
    float4 position_2 : SV_Position;
};

struct VertexOutput_vs_main {
    nointerpolation float4 points_1 : LOC0;
    nointerpolation float4 color_1 : LOC1;
    nointerpolation float4 clip_2 : LOC2;
    nointerpolation float half_width_1 : LOC3;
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

float sequence_z(uint sequence_1)
{
    return (1.0 - ((2.0 * float(sequence_1)) / 65535.0));
}

LineVarying vs_base(uint vertex_index_2, LineInput line_1)
{
    float2 dir = float2(1.0, 0.0);
    LineVarying out_1 = (LineVarying)0;

    float2 start = line_1.points.xy;
    float2 delta = (line_1.points.zw - start);
    float len = length(delta);
    if ((len > 0.0)) {
        dir = (delta / (len).xx);
    }
    float _e17 = dir.y;
    float _e20 = dir.x;
    float2 normal = float2(-(_e17), _e20);
    float pad = (line_1.half_width + FEATHER_PAD);
    const float2 _e25 = unit_corner(vertex_index_2);
    float along = (-(pad) + (_e25.x * (len + (2.0 * pad))));
    float across = (-(pad) + (_e25.y * (2.0 * pad)));
    float2 _e41 = dir;
    const float4 _e46 = to_clip(((start + (_e41 * along)) + (normal * across)));
    out_1.position = _e46;
    out_1.points = line_1.points;
    out_1.color = line_1.color;
    out_1.clip_ = line_1.clip_;
    out_1.half_width = line_1.half_width;
    LineVarying _e55 = out_1;
    const LineVarying linevarying = _e55;
    return linevarying;
}

float segment_distance(float2 p, float2 a, float2 b)
{
    float t = 0.0;

    float2 pa = (p - a);
    float2 ba = (b - a);
    float len2_ = dot(ba, ba);
    if ((len2_ > 0.0)) {
        t = clamp((dot(pa, ba) / len2_), 0.0, 1.0);
    }
    float _e15 = t;
    return length((pa - (ba * _e15)));
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    LineVarying in_ = { fragmentinput_fs_main.position_2, fragmentinput_fs_main.points, fragmentinput_fs_main.color, fragmentinput_fs_main.clip_1, fragmentinput_fs_main.half_width };
    const float2 _e3 = surface_px(in_.position.xy);
    const bool _e5 = outside_clip(_e3, in_.clip_);
    if (_e5) {
        discard;
    }
    const float _e10 = segment_distance(_e3, in_.points.xy, in_.points.zw);
    float d = (_e10 - in_.half_width);
    float coverage = clamp((0.5 - d), 0.0, 1.0);
    return (in_.color * coverage);
}

VertexOutput_vs_main vs_main(uint vertex_index : SV_VertexID, LineInput line_, uint sequence : LOC4)
{
    LineVarying out_ = (LineVarying)0;

    const LineVarying _e3 = vs_base(vertex_index, line_);
    out_ = _e3;
    const float _e7 = sequence_z(sequence);
    out_.position.z = _e7;
    LineVarying _e8 = out_;
    const LineVarying linevarying_1 = _e8;
    const VertexOutput_vs_main linevarying_1_ = { linevarying_1.points, linevarying_1.color, linevarying_1.clip_, linevarying_1.half_width, linevarying_1.position };
    return linevarying_1_;
}
