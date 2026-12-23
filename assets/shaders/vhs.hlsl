// Старая видеокассета: сдвиг цветов, дрожание строк, полоса помех.
Texture2D shaderTexture : register(t0);
SamplerState samplerState : register(s0);
cbuffer PixelShaderSettings : register(b0) { float Time; float Scale; float2 Resolution; float4 Background; };

static const float SHIFT = 1.3;     // расхождение цветов, пикселей
static const float JITTER = 0.6;    // дрожание строк
static const float NOISE = 0.05;

float hash(float2 p) { return frac(sin(dot(p, float2(12.9898, 78.233))) * 43758.5453); }

float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD) : SV_TARGET {
    float2 px = Scale / Resolution;
    float tick = floor(Time * 20);
    float row = floor(pos.y / (2 * Scale));
    float band = frac(uv.y - Time * 0.09);
    float torn = smoothstep(0.035, 0, abs(band - 0.5));              // медленно едущая помеха
    float dx = (hash(float2(row, tick)) - 0.5) * JITTER + torn * (hash(float2(row, tick + 3)) - 0.35) * 14;
    uv.x += dx * px.x;
    float s = SHIFT * (1 + torn * 3) * px.x;
    float4 l = shaderTexture.Sample(samplerState, uv - float2(s, 0));
    float4 m = shaderTexture.Sample(samplerState, uv);
    float4 r = shaderTexture.Sample(samplerState, uv + float2(s, 0));
    float4 c = float4(l.r, m.g, r.b, max(m.a, max(l.a, r.a)));
    c.rgb *= 0.93 + 0.07 * sin(pos.y / Scale * 3.14159);
    float n = (hash(pos.xy + tick * 1.7) - 0.5) * (NOISE + torn * 0.25);
    c.rgb = saturate(c.rgb + n * c.a);
    return c;
}
