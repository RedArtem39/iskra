// Мягкое свечение яркого текста.
Texture2D shaderTexture : register(t0);
SamplerState samplerState : register(s0);
cbuffer PixelShaderSettings : register(b0) { float Time; float Scale; float2 Resolution; float4 Background; };

static const float STRENGTH = 0.55;
static const float RADIUS = 9;

float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD) : SV_TARGET {
    float4 c = shaderTexture.Sample(samplerState, uv);
    float3 sum = 0; float w = 0;
    [unroll] for (int i = 1; i <= 24; i++) {
        float r = sqrt(i / 24.0), a = i * 2.39996;
        float k = 1 - r * 0.8;
        float3 s = shaderTexture.Sample(samplerState, uv + float2(cos(a), sin(a)) * r * RADIUS * Scale / Resolution).rgb;
        sum += max(s - Background.rgb - 0.1, 0) * k; w += k;
    }
    float3 glow = sum / w * STRENGTH;
    c.rgb += glow;
    c.a = saturate(c.a + max(glow.r, max(glow.g, glow.b)));
    return c;
}
