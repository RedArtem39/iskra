// Электронно-лучевой монитор. Формат Windows Terminal: сюда же подходят шейдеры, написанные для него.
Texture2D shaderTexture : register(t0);
SamplerState samplerState : register(s0);
cbuffer PixelShaderSettings : register(b0) { float Time; float Scale; float2 Resolution; float4 Background; };

static const float CURVE = 0.10;      // изгиб экрана
static const float SCANLINES = 0.22;  // глубина строк
static const float GLOW = 0.35;       // свечение

float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD) : SV_TARGET {
    float2 p = uv * 2 - 1;
    p *= 1 + CURVE * 0.25 * (p.yx * p.yx);
    uv = p * 0.5 + 0.5;
    float2 inside = step(0, uv) * step(uv, 1);
    float2 px = Scale / Resolution;
    float4 c = shaderTexture.Sample(samplerState, uv);
    c.r = shaderTexture.Sample(samplerState, uv + float2(px.x * 0.6, 0)).r;
    c.b = shaderTexture.Sample(samplerState, uv - float2(px.x * 0.6, 0)).b;
    float3 g = 0;
    [unroll] for (int i = 0; i < 12; i++) { float a = i * 0.5236; g += shaderTexture.Sample(samplerState, uv + float2(cos(a), sin(a)) * px * (2 + i % 3 * 2)).rgb; }
    c.rgb += g / 12 * GLOW;
    c.rgb *= 1 - SCANLINES * (0.5 + 0.5 * sin(uv.y * Resolution.y / Scale * 2.0944));
    c.rgb *= 1 - 0.25 * dot(p, p) * 0.5;
    c.rgb *= 1 + 0.01 * sin(Time * 50);
    return c * inside.x * inside.y;
}
