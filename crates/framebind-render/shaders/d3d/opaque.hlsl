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

struct OpaqueInput {
    uint4 rect : LOC0;
    float4 fill : LOC1;
    uint sequence : LOC2;
};

struct OpaqueVarying {
    float4 position : SV_Position;
    nointerpolation float4 fill : LOC0;
};

cbuffer pc : register(b0) { PushConstants pc; }

struct VertexOutput_vs_main {
    nointerpolation float4 fill : LOC0;
    float4 position_2 : SV_Position;
};

struct FragmentInput_fs_main {
    nointerpolation float4 fill_1 : LOC0;
    float4 position_3 : SV_Position;
};

float2 unit_corner(uint vertex_index_1)
{
    return float2(float((vertex_index_1 & 1u)), float(((vertex_index_1 >> 1u) & 1u)));
}

float4 to_clip(float2 pixel)
{
    float2 _e3 = pc.viewport;
    float2 clip_1 = (((pixel / _e3) * 2.0) - (1.0).xx);
    return float4(clip_1.x, -(clip_1.y), 0.0, 1.0);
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

VertexOutput_vs_main vs_main(uint vertex_index : SV_VertexID, OpaqueInput opaque)
{
    OpaqueVarying out_ = (OpaqueVarying)0;

    const float2 _e2 = unit_corner(vertex_index);
    float2 origin = float2(opaque.rect.xy);
    float2 size = float2(opaque.rect.zw);
    const float4 _e13 = to_clip((origin + (_e2 * size)));
    out_.position = _e13;
    out_.position.z = (1.0 - ((2.0 * float(opaque.sequence)) / 65535.0));
    out_.fill = opaque.fill;
    OpaqueVarying _e26 = out_;
    const OpaqueVarying opaquevarying = _e26;
    const VertexOutput_vs_main opaquevarying_1 = { opaquevarying.fill, opaquevarying.position };
    return opaquevarying_1;
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    OpaqueVarying in_ = { fragmentinput_fs_main.position_3, fragmentinput_fs_main.fill_1 };
    return in_.fill;
}
