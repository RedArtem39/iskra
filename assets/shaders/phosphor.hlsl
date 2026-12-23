// Монохромный монитор с послесвечением. Цвет меняется одной строкой.
Texture2D shaderTexture : register(t0);
SamplerState samplerState : register(s0);
cbuffer PixelShaderSettings : register(b0) { float Time; float Scale; float2 Resolution; float4 Background; };

static const float3 COLOR = float3(1.00, 0.69, 0.20);   // янтарный; зелёный: float3(0.25, 1.00, 0.45)
static const float GLOW = 0.6;
static const float SCANLINES = 0.18;

float level(float2 uv) {
    float3 c = shaderTexture.Sample(samplerState, uv).rgb;
    return max(dot(c, float3(0.35, 0.5, 0.15)), max(c.r, max(c.g, c.b)) * 0.75);
}
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD) : SV_TARGET {
    float a = shaderTexture.Sample(samplerState, uv).a;
    float v = level(uv), g = 0, w = 0;
    [unroll] for (int i = 1; i <= 16; i++) {
        float r = sqrt(i / 16.0), k = 1 - 0.8 * r, t = i * 2.39996;
        g += max(level(uv + float2(cos(t), sin(t)) * r * 7 * Scale / Resolution) - 0.2, 0) * k; w += k;
    }
    g = g / w * GLOW;
    v *= 1 - SCANLINES * (0.5 + 0.5 * sin(pos.y / Scale * 2.0944));
    float3 c = COLOR * (v + g) + pow(saturate(v), 4) * 0.25;     // самые яркие места белеют
    return float4(c, saturate(max(a, g)));
}
