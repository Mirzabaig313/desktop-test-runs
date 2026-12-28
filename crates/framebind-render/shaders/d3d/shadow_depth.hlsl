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

struct ShadowInput {
    float4 bounds : LOC0;
    float4 color : LOC1;
    float4 clip_ : LOC2;
    float radius : LOC3;
    float blur : LOC4;
};

struct ShadowVarying {
    float4 position : SV_Position;
    nointerpolation float2 centre : LOC0;
    nointerpolation float2 half_size : LOC1;
    nointerpolation float4 color : LOC2;
    nointerpolation float radius : LOC3;
    nointerpolation float sigma : LOC4;
};

static const float PI = 3.1415927;
static const float MIN_SIGMA = 0.001;

cbuffer pc : register(b0) { PushConstants pc; }

struct FragmentInput_fs_main {
    nointerpolation float2 centre : LOC0;
    nointerpolation float2 half_size_5 : LOC1;
    nointerpolation float4 color : LOC2;
    nointerpolation float radius_4 : LOC3;
    nointerpolation float sigma_6 : LOC4;
    float4 position_2 : SV_Position;
};

struct VertexOutput_vs_main {
    nointerpolation float2 centre_1 : LOC0;
    nointerpolation float2 half_size_6 : LOC1;
    nointerpolation float4 color_1 : LOC2;
    nointerpolation float radius_5 : LOC3;
    nointerpolation float sigma_7 : LOC4;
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

ShadowVarying vs_base(uint vertex_index_2, ShadowInput shadow_1)
{
    ShadowVarying out_1 = (ShadowVarying)0;

    const float2 _e2 = unit_corner(vertex_index_2);
    float spread = (3.0 * max(shadow_1.blur, 0.0));
    float2 origin = (shadow_1.bounds.xy - (spread).xx);
    float2 size_1 = (shadow_1.bounds.zw + ((2.0 * spread)).xx);
    const float4 _e19 = snap_clip(shadow_1.clip_);
    float2 pixel_1 = (origin + (_e2 * size_1));
    const float4 _e29 = to_clip(clamp(pixel_1, _e19.xy, (_e19.xy + _e19.zw)));
    out_1.position = _e29;
    out_1.half_size = (shadow_1.bounds.zw * 0.5);
    float2 _e39 = out_1.half_size;
    out_1.centre = (shadow_1.bounds.xy + _e39);
    out_1.color = shadow_1.color;
    float _e47 = out_1.half_size.x;
    float _e50 = out_1.half_size.y;
    out_1.radius = min(shadow_1.radius, min(_e47, _e50));
    out_1.sigma = max(shadow_1.blur, MIN_SIGMA);
    ShadowVarying _e57 = out_1;
    const ShadowVarying shadowvarying = _e57;
    return shadowvarying;
}

float gaussian(float x, float sigma)
{
    return (exp((-((x * x)) / ((2.0 * sigma) * sigma))) / (2.5066283 * sigma));
}

float2 erf2_(float2 v)
{
    float2 x_1 = (float2)0;

    float2 s = sign(v);
    float2 a = abs(v);
    x_1 = ((1.0).xx + (((0.278393).xx + ((((0.230389).xx + (0.000972 * a)) + ((0.078108 * a) * a)) * a)) * a));
    float2 _e21 = x_1;
    float2 _e22 = x_1;
    x_1 = (_e21 * _e22);
    float2 _e24 = x_1;
    float2 _e25 = x_1;
    return (s - (s / (_e24 * _e25)));
}

float shadow_x(float x_2, float y, float sigma_1, float radius, float2 half_size)
{
    float delta = min(((half_size.y - radius) - abs(y)), 0.0);
    float curved = ((half_size.x - radius) + sqrt(max(0.0, ((radius * radius) - (delta * delta)))));
    const float2 _e27 = erf2_((((x_2).xx + float2(-(curved), curved)) * (0.70710677 / sigma_1)));
    float2 integral = ((0.5).xx + (0.5 * _e27));
    return (integral.y - integral.x);
}

float blurred_rect(float2 p, float sigma_2, float2 half_size_1)
{
    float scale = (0.70710677 / sigma_2);
    const float2 _e13 = erf2_((((p.x).xx + float2(-(half_size_1.x), half_size_1.x)) * scale));
    const float2 _e22 = erf2_((((p.y).xx + float2(-(half_size_1.y), half_size_1.y)) * scale));
    return ((0.25 * (_e13.y - _e13.x)) * (_e22.y - _e22.x));
}

bool on_straight_edge(float2 p_1, float sigma_3, float radius_1, float2 half_size_2)
{
    bool local_2 = (bool)0;
    bool local_3 = (bool)0;

    float2 reach = (half_size_2 - ((radius_1 + (3.0 * sigma_3))).xx);
    if ((radius_1 >= 0.0)) {
        if (!((abs(p_1.x) <= reach.x))) {
            local_3 = (abs(p_1.y) <= reach.y);
        } else {
            local_3 = true;
        }
        bool _e25 = local_3;
        local_2 = _e25;
    } else {
        local_2 = false;
    }
    bool _e27 = local_2;
    return _e27;
}

float four_samples(float2 p_2, float sigma_4, float radius_2, float2 half_size_3)
{
    float y_1 = (float)0;
    float alpha = 0.0;
    int i = int(0);

    float low = (p_2.y - half_size_3.y);
    float high = (p_2.y + half_size_3.y);
    float start = clamp((-3.0 * sigma_4), low, high);
    float end = clamp((3.0 * sigma_4), low, high);
    float step_ = ((end - start) / 4.0);
    y_1 = (start + (step_ * 0.5));
    uint2 loop_bound = uint2(4294967295u, 4294967295u);
    bool loop_init = true;
    while(true) {
        if (all(loop_bound == uint2(0u, 0u))) { break; }
        loop_bound -= uint2(loop_bound.y == 0u, 1u);
        if (!loop_init) {
            int _e44 = i;
            i = asint(asuint(_e44) + asuint(int(1)));
        }
        loop_init = false;
        int _e27 = i;
        if ((_e27 < int(4))) {
        } else {
            break;
        }
        {
            float _e30 = alpha;
            float _e33 = y_1;
            const float _e35 = shadow_x(p_2.x, (p_2.y - _e33), sigma_4, radius_2, half_size_3);
            float _e36 = y_1;
            const float _e37 = gaussian(_e36, sigma_4);
            alpha = (_e30 + ((_e35 * _e37) * step_));
            float _e41 = y_1;
            y_1 = (_e41 + step_);
        }
    }
    float _e46 = alpha;
    return _e46;
}

float shadow_alpha(float2 p_3, float sigma_5, float radius_3, float2 half_size_4)
{
    const bool _e4 = on_straight_edge(p_3, sigma_5, radius_3, half_size_4);
    if (_e4) {
        const float _e5 = blurred_rect(p_3, sigma_5, half_size_4);
        return _e5;
    }
    const float _e6 = four_samples(p_3, sigma_5, radius_3, half_size_4);
    return _e6;
}

float4 fs_main(FragmentInput_fs_main fragmentinput_fs_main) : SV_Target0
{
    ShadowVarying in_ = { fragmentinput_fs_main.position_2, fragmentinput_fs_main.centre, fragmentinput_fs_main.half_size_5, fragmentinput_fs_main.color, fragmentinput_fs_main.radius_4, fragmentinput_fs_main.sigma_6 };
    float2 p_4 = (in_.position.xy - in_.centre);
    const float _e9 = shadow_alpha(p_4, in_.sigma, in_.radius, in_.half_size);
    return (in_.color * _e9);
}

VertexOutput_vs_main vs_main(uint vertex_index : SV_VertexID, ShadowInput shadow, uint sequence : LOC5)
{
    ShadowVarying out_ = (ShadowVarying)0;

    const ShadowVarying _e3 = vs_base(vertex_index, shadow);
    out_ = _e3;
    const float _e7 = sequence_z(sequence);
    out_.position.z = _e7;
    ShadowVarying _e8 = out_;
    const ShadowVarying shadowvarying_1 = _e8;
    const VertexOutput_vs_main shadowvarying_1_ = { shadowvarying_1.centre, shadowvarying_1.half_size, shadowvarying_1.color, shadowvarying_1.radius, shadowvarying_1.sigma, shadowvarying_1.position };
    return shadowvarying_1_;
}
